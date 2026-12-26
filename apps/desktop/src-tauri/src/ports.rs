//! Local TCP listeners. Only the native side selects process identities and launch arguments.
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    thread,
    time::Duration,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[derive(Default, Serialize, Clone, PartialEq, Debug)]
pub struct Server {
    pid: i32,
    process: String,
    project: String,
    addresses: BTreeSet<String>,
    key: String,
    stopped: bool,
    missing: bool,
}

#[derive(Clone, PartialEq)]
struct Launch {
    cwd: PathBuf,
    program: PathBuf,
    args: Vec<String>,
}

#[derive(Default)]
struct Registry {
    live: BTreeMap<String, (Server, Launch)>,
    stopped: BTreeMap<String, (Server, Launch)>,
}
static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    live: BTreeMap::new(),
    stopped: BTreeMap::new(),
});

fn lsof(args: &[&str]) -> Result<String, String> {
    let output = Command::new("/usr/sbin/lsof")
        .args(args)
        .output()
        .map_err(|_| "scan")?;
    if !output.status.success() && output.stdout.is_empty() {
        return Err("scan".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn listeners(raw: &str) -> BTreeMap<i32, Server> {
    let mut rows = BTreeMap::new();
    let mut pid = 0;
    for field in raw.split('\0').map(|s| s.trim_start_matches('\n')) {
        if let Some(value) = field.strip_prefix('p') {
            pid = value.parse().unwrap_or(0);
        } else if pid > 0 {
            let row = rows.entry(pid).or_insert_with(|| Server {
                pid,
                ..Default::default()
            });
            if let Some(name) = field.strip_prefix('c') {
                row.process = name.into();
            } else if let Some(addr) = field.strip_prefix('n') {
                row.addresses.insert(addr.into());
            }
        }
    }
    rows.retain(|_, row| !row.addresses.is_empty());
    rows
}

fn identity(pid: i32) -> Option<String> {
    // SAFETY: proc_pidinfo writes at most the supplied size into a C-layout struct.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of_val(&info) as i32;
        if pid <= 1
            || pid as u32 == std::process::id()
            || libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                (&mut info as *mut libc::proc_bsdinfo).cast(),
                size,
            ) != size
            || info.pbi_uid != libc::getuid()
            || info.pbi_ruid != info.pbi_uid
        {
            return None;
        }
        Some(format!(
            "{pid}-{}-{}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        ))
    }
}

fn command_line(pid: i32) -> Option<(PathBuf, Vec<String>)> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut data = vec![0u8; 1024 * 1024];
    let mut len = data.len();
    // SAFETY: both buffers are writable and their exact capacities are passed to Darwin.
    unsafe {
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            data.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return None;
        }
    }
    let bytes = data.get(..len)?;
    let count = u32::from_ne_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    if !(2..=64).contains(&count) {
        return None;
    }
    // Executable path, padding, argv. Never persist or forward the environment.
    let rest = &bytes[4..];
    let end = rest.iter().position(|b| *b == 0)?;
    let executable = PathBuf::from(std::str::from_utf8(&rest[..end]).ok()?);
    let rest = &rest[end..];
    let start = rest.iter().position(|b| *b != 0)?;
    let mut fields = rest[start..].split(|b| *b == 0);
    let argv0 = PathBuf::from(std::str::from_utf8(fields.next()?).ok()?);
    let args = (1..count)
        .map(|_| Some(std::str::from_utf8(fields.next()?).ok()?.to_owned()))
        .collect::<Option<Vec<_>>>()?;
    // Preserve a virtual environment's interpreter when it resolves to this executable.
    let program =
        if argv0.is_absolute() && argv0.canonicalize().ok()? == executable.canonicalize().ok()? {
            argv0
        } else {
            executable
        };
    Some((program, args))
}

fn recipe(row: &Server, cwd: &Path) -> Option<Launch> {
    let port = row.addresses.first()?.rsplit_once(':')?.1;
    if port.parse::<u16>().ok()? < 1024
        || !row
            .addresses
            .iter()
            .all(|a| matches!(a.rsplit_once(':'),Some(("127.0.0.1"|"[::1]",p)) if p==port))
    {
        return None;
    }
    let (program, mut args) = command_line(row.pid)?;
    if !program.is_absolute() || !program.is_file() {
        return None;
    }
    let exe = program.file_name()?.to_str()?.to_lowercase();
    let script = Path::new(args.first()?);
    let name = script.file_name()?.to_str()?;
    if exe == "node"
        && matches!(name, "vite" | "vite.js")
        && (cwd.join(script).is_file() || (row.missing && script.starts_with(cwd)))
    {
        // A busy configured port may have made Vite move to another one.
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--port" => {
                    *args.get_mut(i + 1)? = port.to_owned();
                    i += 2;
                }
                "--host"
                    if matches!(args.get(i + 1)?.as_str(), "localhost" | "127.0.0.1" | "::1") =>
                {
                    i += 2
                }
                "--strictPort" => i += 1,
                _ => return None,
            }
        }
        if !args.iter().any(|s| s == "--port") {
            args.extend(["--port".into(), port.into()]);
        }
        if !args.iter().any(|s| s == "--strictPort") {
            args.push("--strictPort".into());
        }
    } else if exe.starts_with("python")
        && args == ["-m", "http.server", port, "--bind", "127.0.0.1"]
    {
        // Explicit loopback only.
    } else if !(((exe.starts_with("python") && name == "server.py")
        || (exe == "node" && matches!(name, "server.js" | "server.mjs")))
        && args.len() == 2
        && args[1] == port
        && cwd.join(script).is_file())
    {
        return None;
    }
    Some(Launch {
        cwd: cwd.into(),
        program,
        args,
    })
}

fn worktree<'a>(dir: &'a Path, home: &Path) -> Option<&'a Path> {
    let base = home.join("orca/workspaces");
    let mut parts = dir.strip_prefix(&base).ok()?.components();
    parts.next()?;
    parts.next()?;
    dir.ancestors()
        .find(|path| path.parent().and_then(Path::parent) == Some(base.as_path()))
}

fn scan() -> Result<Vec<(Server, Option<Launch>)>, String> {
    let mut rows = listeners(&lsof(&["-nP", "-iTCP", "-sTCP:LISTEN", "-F0pcn"])?);
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let ids = rows
        .keys()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut pid = 0;
    let mut paths = BTreeMap::new();
    for field in lsof(&["-a", "-p", &ids, "-d", "cwd", "-F0pn"])?
        .split('\0')
        .map(|s| s.trim_start_matches('\n'))
    {
        if let Some(p) = field.strip_prefix('p') {
            pid = p.parse().unwrap_or(0);
        }
        if let Some(path) = field.strip_prefix("n/") {
            paths.insert(pid, PathBuf::from("/").join(path));
        }
    }
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("scan")?);
    let mut result = vec![];
    for row in rows.values_mut() {
        let mut launch = None;
        if let Some(dir) = paths
            .get(&row.pid)
            .filter(|d| d.starts_with(&home) && **d != home && !d.starts_with(home.join("Library")))
        {
            let root = dir
                .ancestors()
                .take_while(|p| *p != home)
                .find(|p| p.join(".git").exists());
            let Some(project) = root
                .or_else(|| worktree(dir, &home))
                .or_else(|| dir.join("package.json").is_file().then_some(dir))
            else {
                result.push((row.clone(), None));
                continue;
            };
            row.missing = matches!(dir.try_exists(), Ok(false));
            row.project = project
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into();
            if project.parent().and_then(Path::parent)
                == Some(home.join("orca/workspaces").as_path())
            {
                row.project = format!(
                    "{} / {}",
                    project
                        .parent()
                        .unwrap()
                        .file_name()
                        .unwrap()
                        .to_string_lossy(),
                    row.project
                );
            }
            if (row.process == "node" || row.process.to_lowercase().starts_with("python"))
                && let Some(key) = identity(row.pid)
            {
                launch = recipe(row, dir);
                if launch.is_some() {
                    row.key = key;
                }
            }
        }
        result.push((row.clone(), launch));
    }
    Ok(result)
}

impl Registry {
    fn refresh(&mut self) -> Result<Vec<Server>, String> {
        let rows = scan()?;
        self.live.clear();
        let mut view = vec![];
        for (row, launch) in rows {
            if let Some(cmd) = launch {
                self.live.insert(row.key.clone(), (row.clone(), cmd));
            }
            view.push(row);
        }
        view.extend(self.stopped.values().map(|(s, _)| s.clone()));
        Ok(view)
    }

    fn act(&mut self, key: &str, action: &str) -> Result<(), String> {
        if matches!(action, "stop" | "restart") {
            let expected = self.live.get(key).cloned().ok_or("changed")?;
            if expected.0.missing && action != "stop" {
                return Err("changed".into());
            }
            self.refresh()?;
            if self.live.get(key) != Some(&expected)
                || identity(expected.0.pid).as_deref() != Some(key)
            {
                return Err("changed".into());
            }
            let (mut row, cmd) = expected;
            // SAFETY: only a positive, freshly verified same-user listener PID.
            if unsafe { libc::kill(row.pid, libc::SIGTERM) } != 0 {
                return Err("changed".into());
            }
            for _ in 0..40 {
                if identity(row.pid).as_deref() != Some(key) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            if identity(row.pid).as_deref() == Some(key) {
                return Err("timeout".into());
            }
            self.live.remove(key);
            if row.missing {
                return Ok(());
            }
            row.stopped = true;
            self.stopped.insert(key.to_owned(), (row, cmd));
            if action == "stop" {
                return Ok(());
            }
        } else if action != "start" {
            return Err("changed".into());
        }
        let (row, cmd) = self.stopped.get(key).ok_or("changed")?;
        let port = row.addresses.first().unwrap().rsplit_once(':').unwrap().1;
        if self.refresh_ports_in_use(port)? {
            return Err("busy".into());
        }
        let mut child = Command::new(&cmd.program)
            .args(&cmd.args)
            .current_dir(&cmd.cwd)
            .env_clear()
            .env("HOME", std::env::var_os("HOME").ok_or("launch")?)
            .env(
                "PATH",
                format!(
                    "{}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
                    cmd.program.parent().unwrap().display()
                ),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "launch")?;
        let pid = child.id() as i32;
        thread::spawn(move || {
            let _ = child.wait();
        });
        for _ in 0..30 {
            thread::sleep(Duration::from_millis(200));
            if identity(pid).is_none() {
                return Err("launch".into());
            }
            if let Ok(raw) = lsof(&[
                "-nP",
                "-a",
                "-p",
                &pid.to_string(),
                "-iTCP",
                "-sTCP:LISTEN",
                "-F0pcn",
            ]) && listeners(&raw)
                .get(&pid)
                .is_some_and(|s| s.addresses == row.addresses)
            {
                self.stopped.remove(key);
                return Ok(());
            }
        }
        self.stopped.remove(key);
        Err("unverified".into())
    }

    fn refresh_ports_in_use(&self, port: &str) -> Result<bool, String> {
        Ok(scan()?.iter().any(|(s, _)| {
            s.addresses
                .iter()
                .any(|a| a.rsplit_once(':').is_some_and(|(_, p)| p == port))
        }))
    }
}

#[tauri::command]
pub async fn local_servers() -> Result<Vec<Server>, String> {
    tauri::async_runtime::spawn_blocking(|| REGISTRY.lock().map_err(|_| "scan")?.refresh())
        .await
        .map_err(|_| "scan")?
}
#[tauri::command]
pub async fn server_action(
    app: tauri::AppHandle,
    key: String,
    action: String,
    zh: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || confirm_and_act(app, key, action, zh))
        .await
        .map_err(|_| "scan")?
}

fn confirm_and_act(
    app: tauri::AppHandle,
    key: String,
    action: String,
    zh: bool,
) -> Result<(), String> {
    let label = match (action.as_str(), zh) {
        ("stop", true) => "停止",
        ("stop", false) => "Stop",
        ("restart", true) => "重新啟動",
        ("restart", false) => "Restart",
        ("start", true) => "啟動",
        ("start", false) => "Start",
        _ => return Err("changed".into()),
    };
    let expected = {
        let registry = REGISTRY.lock().map_err(|_| "scan")?;
        let source = if action == "start" {
            &registry.stopped
        } else {
            &registry.live
        };
        source.get(&key).cloned().ok_or("changed")?
    };
    let (row, cmd) = &expected;
    let warning = if row.missing {
        if zh {
            "工作目錄已移除。停止後無法從此處重新啟動。"
        } else {
            "The working directory is gone. You cannot restart here after stopping."
        }
    } else if zh {
        "停止會中斷連線。啟動時將執行專案程式碼，不沿用終端機環境變數。"
    } else {
        "Stopping disconnects clients. Starting runs project code without your terminal environment."
    };
    let message = format!(
        "{label} {} · PID {}\n{}\n{}\n\n{warning}",
        row.process,
        row.pid,
        cmd.cwd.display(),
        row.addresses.iter().cloned().collect::<Vec<_>>().join(", ")
    );
    if !app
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
        return Err("cancel".into());
    }
    let mut registry = REGISTRY.lock().map_err(|_| "scan")?;
    let source = if action == "start" {
        &registry.stopped
    } else {
        &registry.live
    };
    if source.get(&key) != Some(&expected) {
        return Err("changed".into());
    }
    registry.act(&key, &action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_worktree_keeps_project_and_refuses_restart() {
        let home = Path::new("/tmp/test-home");
        let dir = home.join("orca/workspaces/demo/old/frontend");
        assert_eq!(worktree(&dir, home), dir.parent());
        let mut registry = Registry::default();
        registry.live.insert(
            "old".into(),
            (
                Server {
                    missing: true,
                    ..Default::default()
                },
                Launch {
                    cwd: dir,
                    program: PathBuf::new(),
                    args: vec![],
                },
            ),
        );
        assert_eq!(registry.act("old", "restart").unwrap_err(), "changed");
    }

    #[test]
    fn groups_dual_stack_and_protects_wildcard() {
        let rows = listeners("p12\0cnode\0\nf4\0n*:5000\0\nf5\0n*:5000\0\nf6\0n[::1]:5000\0");
        assert_eq!(rows[&12].addresses.len(), 2);
        assert!(recipe(&rows[&12], Path::new("/")).is_none());
        assert!(identity(std::process::id() as i32).is_none());
        assert!(Registry::default().act("123", "stop").is_err());
    }

    #[test]
    #[ignore = "manual loopback integration test"]
    fn python_lifecycle() {
        lifecycle(false);
    }

    #[test]
    #[ignore = "requires desktop dependencies and loopback"]
    fn vite_fallback_port_lifecycle() {
        lifecycle(true);
    }

    fn lifecycle(vite: bool) {
        use std::net::TcpListener;
        let dir = PathBuf::from(std::env::var_os("HOME").unwrap())
            .join(format!(".heng-test-{vite}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(dir.join(".git")).unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let addr = format!("127.0.0.1:{port}");
        let guard = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut command = if vite {
            let mut cmd = Command::new("node");
            cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../node_modules/vite/bin/vite.js"))
                .args([
                    "--host",
                    "127.0.0.1",
                    "--port",
                    &guard.local_addr().unwrap().port().to_string(),
                ]);
            cmd
        } else {
            let mut cmd = Command::new("python3");
            cmd.args([
                "-m",
                "http.server",
                &port.to_string(),
                "--bind",
                "127.0.0.1",
            ]);
            cmd
        };
        let mut child = command
            .stdout(Stdio::null())
            .current_dir(&dir)
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        thread::spawn(move || {
            let _ = child.wait();
        });
        let mut r = Registry::default();
        let locate = |r: &mut Registry| {
            for _ in 0..20 {
                if let Some(row) = r.refresh().unwrap().into_iter().find(|s| {
                    !s.stopped
                        && (vite || s.addresses.contains(&addr))
                        && s.project == dir.file_name().unwrap().to_string_lossy()
                }) {
                    return row;
                }
                thread::sleep(Duration::from_millis(100));
            }
            panic!("listener missing")
        };
        let a = locate(&mut r);
        assert_eq!(a.pid, pid);
        let addr = a.addresses.first().unwrap().clone();
        drop(guard);
        assert!(!a.key.is_empty());
        r.act(&a.key, "restart").unwrap();
        assert!(r.act(&a.key, "stop").is_err());
        let b = locate(&mut r);
        assert_ne!(a.pid, b.pid);
        assert_eq!(a.addresses, b.addresses);
        r.act(&b.key, "stop").unwrap();
        let occupied = TcpListener::bind(&addr).unwrap();
        assert_eq!(r.act(&b.key, "start").unwrap_err(), "busy");
        drop(occupied);
        r.act(&b.key, "start").unwrap();
        let c = locate(&mut r);
        r.act(&c.key, "stop").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
