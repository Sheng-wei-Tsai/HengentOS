//! Local, on-demand inventory. No user-supplied paths, shell or persistent cache.
use plist::{Dictionary, Value};
use serde::Serialize;
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    name: String,
    id: String,
    category: String,
    location: &'static str,
    bytes: Option<u64>,
    last: Option<u64>,
    uses: Option<u64>,
    running: bool,
    protected: bool,
    key: String,
    can_quit: bool,
    can_trash: bool,
    #[serde(skip)]
    path: PathBuf,
}
#[derive(Serialize, Default)]
pub(crate) struct Inventory {
    apps: Vec<Entry>,
    incomplete: bool,
}

fn bundles(root: &Path, paths: &mut Vec<PathBuf>, incomplete: &mut bool) {
    let Ok(dir) = fs::read_dir(root) else {
        *incomplete = true;
        return;
    };
    for child in dir {
        let Ok(child) = child else {
            *incomplete = true;
            continue;
        };
        let Ok(kind) = child.file_type() else {
            *incomplete = true;
            continue;
        };
        if !kind.is_dir() || child.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = child.path();
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("app"))
        {
            paths.push(path);
        } else {
            bundles(&path, paths, incomplete);
        }
    }
}

fn usage(dict: &Dictionary) -> (Option<u64>, Option<u64>) {
    let last = dict
        .get("kMDItemLastUsedDate")
        .and_then(Value::as_date)
        .map(SystemTime::from)
        .filter(|t| *t <= SystemTime::now())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    (
        last,
        dict.get("kMDItemUseCount")
            .and_then(Value::as_unsigned_integer),
    )
}

fn measure(path: &Path) -> (Option<u64>, Option<u64>, Option<u64>) {
    let metadata = Command::new("/usr/bin/mdls")
        .args([
            "-plist",
            "-",
            "-name",
            "kMDItemLastUsedDate",
            "-name",
            "kMDItemUseCount",
        ])
        .arg(path)
        .output()
        .ok()
        .filter(|r| r.status.success())
        .and_then(|r| Value::from_reader(std::io::Cursor::new(r.stdout)).ok());
    let (last, uses) = metadata
        .as_ref()
        .and_then(Value::as_dictionary)
        .map(usage)
        .unwrap_or_default();
    let bytes = Command::new("/usr/bin/du")
        .args(["-skx"])
        .arg(path)
        .output()
        .ok()
        .filter(|r| r.status.success())
        .and_then(|r| {
            String::from_utf8_lossy(&r.stdout)
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        });
    (last, uses, bytes)
}

fn inspect(path: &Path, location: &'static str, processes: Option<&str>) -> Entry {
    let info = Value::from_file(path.join("Contents/Info.plist"))
        .ok()
        .and_then(Value::into_dictionary)
        .unwrap_or_default();
    let field = |k: &str| {
        info.get(k)
            .and_then(Value::as_string)
            .unwrap_or("")
            .to_owned()
    };
    let id = field("CFBundleIdentifier");
    let running =
        processes.is_some_and(|ps| ps.lines().any(|p| Path::new(p.trim()).starts_with(path)));
    let restricted = location == "system"
        || id.eq_ignore_ascii_case("org.hengentos.desktop")
        || path.file_name().is_some_and(|s| s == "HengentOS.app")
        || std::env::current_exe().is_ok_and(|exe| exe.starts_with(path))
        || path
            .file_stem()
            .is_none_or(|s| s.to_str().is_none_or(|s| s.chars().any(char::is_control)))
        || id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        || id.to_ascii_lowercase().starts_with("com.apple.")
        || processes.is_none()
        || ["LSUIElement", "LSBackgroundOnly", "NSExtension"]
            .iter()
            .any(|k| info.contains_key(k) && info[*k].as_boolean() != Some(false))
        || path.join("Contents/Library/SystemExtensions").exists()
        || path.join("Contents/Resources/uninstall.sh").exists();
    let protected = restricted
        || info.contains_key("SMPrivilegedExecutables")
        || [
            "Library/LoginItems",
            "Library/LaunchAgents",
            "Library/LaunchDaemons",
            "Library/LaunchServices",
            "PlugIns",
        ]
        .iter()
        .any(|d| path.join("Contents").join(d).exists());
    Entry {
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        id,
        category: field("LSApplicationCategoryType"),
        location,
        bytes: None,
        last: None,
        uses: None,
        key: String::new(),
        can_quit: running && !restricted,
        can_trash: false,
        path: path.to_owned(),
        running,
        protected,
    }
}

// Opaque locator, never authorization. Rebuild the inventory both before and
// after the native prompt. A replaced bundle or changed path invalidates a key.
fn identity(path: &Path, id: &str) -> Option<String> {
    if fs::canonicalize(path).ok()? != path {
        return None;
    }
    let mut h = DefaultHasher::new();
    (path, id).hash(&mut h);
    for p in [path.to_owned(), path.join("Contents/Info.plist")] {
        let m = fs::symlink_metadata(&p).ok()?;
        if m.file_type().is_symlink() {
            return None;
        }
        (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()).hash(&mut h);
    }
    Some(format!("{:016x}", h.finish()))
}

fn grant_actions(home: &Path, inventory: &mut Inventory) {
    let mut counts = std::collections::HashMap::new();
    for row in &inventory.apps {
        *counts.entry(row.id.to_lowercase()).or_insert(0usize) += 1;
    }
    for row in &mut inventory.apps {
        let direct = row
            .path
            .parent()
            .is_some_and(|p| p == Path::new("/Applications") || p == home.join("Applications"));
        let may_quit = std::mem::take(&mut row.can_quit);
        if inventory.incomplete
            || (row.protected && !may_quit)
            || !direct
            || counts[&row.id.to_lowercase()] != 1
        {
            continue;
        }
        if let Some(key) = identity(&row.path, &row.id) {
            row.key = key;
            row.can_quit = may_quit;
            row.can_trash = !row.protected && !row.running && Path::new("/usr/bin/trash").is_file();
        }
    }
}

fn enumerate(home: &Path) -> Inventory {
    let mut result = Inventory::default();
    let ps = Command::new("/bin/ps")
        .args(["-axww", "-o", "comm="])
        .output()
        .ok()
        .filter(|r| r.status.success())
        .map(|r| String::from_utf8_lossy(&r.stdout).into_owned());
    for (location, root) in [
        ("shared", PathBuf::from("/Applications")),
        ("user", home.join("Applications")),
        ("system", PathBuf::from("/System/Applications")),
        (
            "system",
            PathBuf::from("/System/Library/CoreServices/Applications"),
        ),
    ] {
        if location == "user" && matches!(root.try_exists(), Ok(false)) {
            continue;
        }
        let mut paths = Vec::new();
        bundles(&root, &mut paths, &mut result.incomplete);
        for path in paths {
            result.apps.push(inspect(&path, location, ps.as_deref()));
        }
    }
    grant_actions(home, &mut result);
    result
}

fn scan(home: &Path) -> Inventory {
    let mut result = enumerate(home);
    // Bound concurrent disk work while keeping slower Xcode bundles off the UI thread.
    let chunk = result.apps.len().div_ceil(4).max(1);
    std::thread::scope(|scope| {
        for rows in result.apps.chunks_mut(chunk) {
            scope.spawn(move || {
                for row in rows {
                    (row.last, row.uses, row.bytes) = measure(&row.path);
                }
            });
        }
    });
    result
}

#[tauri::command]
pub async fn local_app_inventory(window: tauri::WebviewWindow) -> Result<Inventory, String> {
    if window.label() != "main" || !window.is_visible().unwrap_or(false) {
        return Err("not_visible".into());
    }
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let home = std::env::var_os("HOME").ok_or("home")?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = LOCK.try_lock().map_err(|_| "busy".to_string())?;
        Ok(scan(Path::new(&home)))
    })
    .await
    .map_err(|_| "scan_failed".to_string())?
}

// NSRunningApplication sends a normal quit request, so unsaved documents
// can prompt. Never ask Launch Services to open an absent app by bundle ID.
const QUIT: &str = r#"
ObjC.import('AppKit')
function run(argv) {
  const apps = $.NSWorkspace.sharedWorkspace.runningApplications
  const matches = []
  for (let i = 0; i < apps.count; i++) {
    const app = apps.objectAtIndex(i)
    if (app.bundleURL && ObjC.unwrap(app.bundleURL.path) === argv[0]
      && ObjC.unwrap(app.bundleIdentifier) === argv[1]) matches.push(app)
  }
  if (matches.length !== 1 || !matches[0].terminate) throw Error('quit refused')
  for (let i = 0; i < 25; i++) {
    delay(0.1)
    if (matches[0].terminated) return 'done'
  }
  return 'running'
}
"#;

fn select(inventory: Inventory, key: &str, action: &str) -> Result<Entry, String> {
    if key.is_empty() {
        return Err("blocked".into());
    }
    let mut rows = inventory.apps.into_iter().filter(|a| a.key == key);
    let row = rows.next().ok_or("stale")?;
    if rows.next().is_some() {
        return Err("blocked".into());
    }
    match action {
        "trash" if row.running => Err("running".into()),
        "trash" if row.can_trash => Ok(row),
        "quit" if row.can_quit => Ok(row),
        _ => Err("blocked".into()),
    }
}

#[tauri::command]
pub async fn app_action(
    window: tauri::WebviewWindow,
    key: String,
    action: String,
    zh: bool,
) -> Result<(), String> {
    crate::resource_commands::visible(&window)?;
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("failed")?);
    tauri::async_runtime::spawn_blocking(move || confirm_and_act(window, &home, &key, &action, zh))
        .await
        .map_err(|_| "failed")?
}

fn confirm_and_act(
    window: tauri::WebviewWindow,
    home: &Path,
    key: &str,
    action: &str,
    zh: bool,
) -> Result<(), String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.try_lock().map_err(|_| "blocked")?;
    let expected = select(enumerate(home), key, action)?;
    let (label, note) = match (action, zh) {
        ("quit", true) => ("要求結束", "程式可能要求儲存文件，正在進行的工作可能中斷。"),
        ("quit", false) => (
            "Request quit",
            "The app may prompt to save. Work may be interrupted.",
        ),
        ("trash", true) => (
            "移到垃圾桶",
            "只移除這個 App。個人資料與設定會保留，可從垃圾桶放回。",
        ),
        ("trash", false) => (
            "Move to Trash",
            "Only the app will be moved. Its external data and settings stay in place. Use Put Back to restore.",
        ),
        _ => return Err("blocked".into()),
    };
    let message = format!(
        "{label} {}?\n{}\n{}\n\n{note}",
        expected.name,
        expected.path.display(),
        expected.id
    );
    if !window
        .dialog()
        .message(message)
        .title("HengentOS")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            label.into(),
            if zh { "取消" } else { "Cancel" }.into(),
        ))
        .blocking_show()
    {
        return Err("cancelled".into());
    }
    crate::resource_commands::visible(&window)?;
    let current = select(enumerate(home), key, action)?;
    if current.path != expected.path || current.id != expected.id {
        return Err("stale".into());
    }
    let output = if action == "quit" {
        Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", QUIT])
            .arg(&current.path)
            .arg(&current.id)
            .output()
    } else {
        Command::new("/usr/bin/trash").arg(&current.path).output()
    }
    .map_err(|_| "failed")?;
    if action == "quit" && output.stdout.starts_with(b"running") {
        return Err("running".into());
    }
    if !output.status.success() || (action == "trash" && current.path.try_exists().unwrap_or(true))
    {
        return Err("failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str, id: &str) -> (PathBuf, PathBuf) {
        let home = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("mac-app-{name}-{}", std::process::id()));
        let app = home.join("Applications").join(format!("{name}.app"));
        fs::create_dir_all(app.join("Contents")).unwrap();
        let mut dict = Dictionary::new();
        dict.insert("CFBundleIdentifier".into(), Value::String(id.into()));
        Value::Dictionary(dict)
            .to_file_xml(app.join("Contents/Info.plist"))
            .unwrap();
        (home, app)
    }

    #[test]
    fn duplicates_self_and_system_never_receive_an_action_key() {
        let (home, app) = fixture("Duplicate", "org.example.demo");
        let copy = inspect(&app, "user", Some(""));
        let mut inv = Inventory {
            apps: vec![copy, inspect(&app, "shared", Some(""))],
            incomplete: false,
        };
        grant_actions(&home, &mut inv);
        assert!(inv.apps.iter().all(|a| a.key.is_empty()));
        assert!(inspect(&app, "system", Some("")).protected);
        assert!(inspect(&app, "user", None).protected);
        assert!(select(inv, "", "trash").is_err());
        fs::remove_dir_all(home).unwrap();
        let (home, app) = fixture("HengentOS", "org.hengentos.desktop");
        assert!(inspect(&app, "user", Some("")).protected);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn action_rechecks_state_and_identity_and_never_accepts_a_path() {
        let (home, app) = fixture("Ordinary", "org.example.demo");
        let fresh = |ps: &str| {
            let mut inv = Inventory {
                apps: vec![inspect(&app, "user", Some(ps))],
                incomplete: false,
            };
            grant_actions(&home, &mut inv);
            inv
        };
        let command = format!("{}/Contents/MacOS/Demo", app.display());
        let key = fresh(&command).apps[0].key.clone();
        assert!(!key.is_empty());
        assert!(select(fresh(&command), &key, "quit").is_ok());
        assert!(select(fresh(&command), &key, "trash").is_err());
        assert!(select(fresh(""), &key, "quit").is_err());
        assert!(select(fresh(""), app.to_str().unwrap(), "trash").is_err());
        assert!(select(fresh(""), &key, "delete").is_err());
        assert!(
            !serde_json::to_string(&fresh(""))
                .unwrap()
                .contains(home.to_str().unwrap())
        );
        let info = app.join("Contents/Info.plist");
        fs::rename(&info, app.join("before")).unwrap();
        fs::copy(app.join("before"), &info).unwrap();
        assert_ne!(key, fresh("").apps[0].key);
        fs::create_dir_all(app.join("Contents/Library/LaunchDaemons")).unwrap();
        assert!(!fresh("").apps[0].can_trash);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    #[ignore = "read local apps without metadata or mutations"]
    fn local_action_counts() {
        let r = enumerate(Path::new(&std::env::var_os("HOME").unwrap()));
        println!(
            "apps={} incomplete={} can_quit={} can_trash={}",
            r.apps.len(),
            r.incomplete,
            r.apps.iter().filter(|a| a.can_quit).count(),
            r.apps.iter().filter(|a| a.can_trash).count()
        );
        assert!(
            r.apps
                .iter()
                .filter(|a| a.location == "system")
                .all(|a| a.key.is_empty())
        );
    }

    #[test]
    fn missing_is_not_zero() {
        assert_eq!(usage(&Dictionary::new()), (None, None));
        let mut d = Dictionary::new();
        d.insert("kMDItemUseCount".into(), Value::Integer(0.into()));
        d.insert(
            "kMDItemLastUsedDate".into(),
            Value::Date(SystemTime::UNIX_EPOCH.into()),
        );
        assert_eq!(usage(&d), (Some(0), Some(0)));
    }
    #[test]
    fn ignores_symlinks_and_embedded_helpers() {
        let root = std::env::temp_dir().join(format!("inventory-{}", std::process::id()));
        let app = root.join("Tools/Demo.app");
        fs::create_dir_all(app.join("Contents/Nested.app")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
        let mut paths = vec![];
        let mut incomplete = false;
        bundles(&root, &mut paths, &mut incomplete);
        assert_eq!(paths, [app]);
        assert!(!incomplete);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    #[ignore = "read local bundles, print counts only"]
    fn local_counts() {
        let r = scan(Path::new(&std::env::var_os("HOME").unwrap()));
        for loc in ["shared", "user", "system"] {
            let rows: Vec<_> = r.apps.iter().filter(|a| a.location == loc).collect();
            println!(
                "{} count={} sizes={} dated={} use_counts={} running={}",
                loc,
                rows.len(),
                rows.iter().filter(|a| a.bytes.is_some()).count(),
                rows.iter().filter(|a| a.last.is_some()).count(),
                rows.iter().filter(|a| a.uses.is_some()).count(),
                rows.iter().filter(|a| a.running).count()
            );
            if loc == "system" {
                assert!(!rows.is_empty() && rows.iter().all(|a| a.protected));
            }
        }
        assert!(!r.incomplete);
    }
}
