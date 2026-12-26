//! Foreground-only local Mac overview. The optional monitor supplies history,
//! never action targets. Current processes and services come from macOS.
use crate::command_center::{self, ControlState};
use crate::resource_commands::visible;
use hengentos_control::actions::ActionError;
use hengentos_control::launch_agents::plist_path;
use plist::Value;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
    process::Command,
};
use tauri::{State, WebviewWindow};

#[derive(Serialize, Default)]
struct Process {
    name: String,
    count: u32,
    rss: u64,
    cpu: f64,
    observations: usize,
    peak: u64,
}

#[derive(Serialize)]
struct Service {
    label: String,
    mode: &'static str,
    state: &'static str,
    user: bool,
    enabled: Option<bool>,
}

#[derive(Serialize)]
pub struct Snapshot {
    time: Option<String>,
    samples: usize,
    processes: Vec<Process>,
    startup: Vec<Service>,
}

fn processes(raw: &str) -> Vec<Process> {
    let mut groups = BTreeMap::new();
    for line in raw.lines() {
        let Some((rss, tail)) = line.trim_start().split_once(char::is_whitespace) else {
            continue;
        };
        let Some((cpu, cmd)) = tail.trim_start().split_once(char::is_whitespace) else {
            continue;
        };
        let (Ok(kb), Ok(cpu)) = (rss.parse::<u64>(), cpu.parse::<f64>()) else {
            continue;
        };
        if !cpu.is_finite() || cpu < 0.0 {
            continue;
        }
        let cmd = cmd.trim();
        // Do not surface an executable's full path or process arguments.
        let name = cmd
            .split_once(".app/")
            .map_or_else(
                || cmd.split_whitespace().next().unwrap_or(""),
                |(app, _)| app,
            )
            .rsplit('/')
            .next()
            .unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let group = groups.entry(name).or_insert_with(|| Process {
            name: name.into(),
            ..Default::default()
        });
        group.count += 1;
        group.rss = group.rss.saturating_add(kb);
        group.cpu += cpu;
    }
    let mut rows: Vec<_> = groups.into_values().collect();
    for row in &mut rows {
        row.rss = row.rss.div_ceil(1024);
        row.cpu = (row.cpu * 10.).round() / 10.;
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.rss));
    rows
}

fn jobs(raw: &str) -> BTreeMap<&str, &'static str> {
    raw.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?;
            fields.next()?;
            let label = fields.next()?;
            if fields.next().is_some() {
                return None;
            }
            let state = match pid {
                "-" | "0" => "idle",
                s if s.parse::<u32>().is_ok() => "running",
                _ => return None,
            };
            Some((label, state))
        })
        .collect()
}

fn mode(p: &plist::Dictionary) -> &'static str {
    let active = |key: &str| {
        p.get(key)
            .is_some_and(|value| value.as_boolean() != Some(false))
    };
    if active("KeepAlive") {
        "keep-alive"
    } else if active("StartInterval") || active("StartCalendarInterval") {
        "scheduled"
    } else if active("RunAtLoad") {
        "login"
    } else {
        "on-demand"
    }
}

fn launchctl(args: &[&str]) -> String {
    Command::new("/bin/launchctl")
        .args(args)
        .output()
        .ok()
        .filter(|r| r.status.success())
        .map(|r| String::from_utf8_lossy(&r.stdout).into_owned())
        .unwrap_or_default()
}

fn disabled_labels(raw: &str) -> BTreeSet<&str> {
    raw.lines()
        .filter_map(|line| {
            let (key, value) = line.trim().split_once(" => ")?;
            (value == "disabled").then(|| key.trim_matches('"'))
        })
        .collect()
}

fn services(home: &Path, allowed: &[String]) -> Vec<Service> {
    let gui_text = launchctl(&["list"]);
    let system_text = launchctl(&["print", "system"]);
    let gui = jobs(&gui_text);
    let system = jobs(&system_text);
    let overrides = launchctl(&[
        "print-disabled",
        &format!("gui/{}", unsafe { libc::getuid() }),
    ]);
    let disabled = disabled_labels(&overrides);
    let mut rows = vec![];
    for (root, user, active, loaded) in [
        (home.join("Library/LaunchAgents"), true, true, &gui),
        (
            home.join("Library/LaunchAgents-disabled"),
            true,
            false,
            &gui,
        ),
        ("/Library/LaunchAgents".into(), false, true, &gui),
        ("/Library/LaunchDaemons".into(), false, true, &system),
    ] {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for file in entries.flatten() {
            let path = file.path();
            if path.extension().is_none_or(|ext| ext != "plist")
                || !file.file_type().is_ok_and(|k| k.is_file())
            {
                continue;
            }
            let Some(p) = Value::from_file(&path)
                .ok()
                .and_then(Value::into_dictionary)
            else {
                continue;
            };
            let Some(label) = p.get("Label").and_then(Value::as_string) else {
                continue;
            };
            let enabled = (user
                && !disabled.contains(label)
                && allowed.iter().any(|l| l == label)
                && path == plist_path(home, label, active)
                && !plist_path(home, label, !active).exists()
                && fs::canonicalize(&path).is_ok_and(|canonical| canonical == path))
            .then_some(active);
            rows.push(Service {
                label: label.into(),
                mode: mode(&p),
                state: loaded.get(label).copied().unwrap_or("unknown"),
                user,
                enabled,
            });
        }
    }
    rows.sort_by(|a, b| b.user.cmp(&a.user).then(a.label.cmp(&b.label)));
    rows
}

fn history(home: &Path, live: &mut [Process]) -> (Option<String>, usize) {
    let path = home.join(".local/share/mac-review/history.jsonl");
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 8_000_000) {
        return (None, 0);
    }
    let mut text = String::new();
    if fs::File::open(path)
        .and_then(|f| f.take(8_000_000).read_to_string(&mut text))
        .is_err()
    {
        return (None, 0);
    }
    let mut latest = None;
    let mut samples = 0;
    #[derive(serde::Deserialize)]
    struct Sample {
        time: String,
        #[serde(default)]
        apps: BTreeMap<String, u64>,
    }
    // Match only live group names. Historical data must never identify action targets.
    let mut groups: BTreeMap<_, _> = live.iter_mut().map(|p| (p.name.clone(), p)).collect();
    for line in text.lines() {
        let Ok(row) = serde_json::from_str::<Sample>(line) else {
            continue;
        };
        if chrono::NaiveDateTime::parse_from_str(&row.time, "%Y-%m-%dT%H:%M:%S").is_ok() {
            latest = Some(row.time);
            samples += 1;
            for (name, rss) in row.apps {
                if let Some(group) = groups.get_mut(&name) {
                    group.observations += 1;
                    group.peak = group.peak.max(rss);
                }
            }
        }
    }
    (latest, samples)
}

#[tauri::command]
pub async fn mac_snapshot(
    window: WebviewWindow,
    state: State<'_, ControlState>,
) -> Result<Snapshot, String> {
    visible(&window)?;
    let home = std::env::var_os("HOME").ok_or("failed")?;
    let allowed = state.switchable_agents().to_vec();
    tauri::async_runtime::spawn_blocking(move || {
        let home = Path::new(&home);
        let result = Command::new("/bin/ps")
            .args(["-axww", "-o", "rss=,pcpu=,comm="])
            .output()
            .map_err(|_| "failed")?;
        if !result.status.success() {
            return Err("failed".into());
        }
        let mut processes = processes(&String::from_utf8_lossy(&result.stdout));
        let startup = services(home, &allowed);
        let (time, samples) = history(home, &mut processes);
        Ok(Snapshot {
            time,
            samples,
            processes,
            startup,
        })
    })
    .await
    .map_err(|_| "failed")?
}

#[tauri::command]
pub async fn startup_action(
    window: WebviewWindow,
    app: tauri::AppHandle,
    state: State<'_, ControlState>,
    label: String,
    enabled: bool,
    zh: bool,
) -> Result<(), String> {
    visible(&window)?;
    let allowed = state.switchable_agents().to_vec();
    let home = std::env::var_os("HOME").ok_or("failed")?;
    let id = tauri::async_runtime::spawn_blocking(move || {
        let rows = services(Path::new(&home), &allowed);
        if !rows
            .iter()
            .any(|r| r.label == label && r.user && r.enabled == Some(!enabled))
        {
            return Err("blocked");
        }
        let verb = if enabled { "on" } else { "off" };
        Ok(format!("workstation.agent.{label}.{verb}"))
    })
    .await
    .map_err(|_| "failed")??;
    // Reuse Command Center's fixed catalog, expiring approval, native dialog,
    // load check, revalidation of plist contents and audit log.
    let preview = command_center::preview_action(state.clone(), id)
        .await
        .map_err(|_| "blocked")?;
    let token = preview.approval.ok_or("stale")?.token;
    visible(&window)?;
    let lang = if zh { "zh" } else { "en" };
    let result = command_center::approve_action(app, state, token, Some(lang.into()))
        .await
        .map_err(|err| match err {
            ActionError::Declined => "cancelled",
            ActionError::PlanChanged => "stale",
            _ => "failed",
        })?;
    if result.success {
        Ok(())
    } else {
        Err("failed".into())
    }
}

#[tauri::command]
pub async fn open_login_items(window: WebviewWindow) -> Result<(), String> {
    visible(&window)?;
    if Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
        .status()
        .is_ok_and(|s| s.success())
    {
        Ok(())
    } else {
        Err("failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_helpers_and_keeps_local_paths_out() {
        let list = processes(
            "  1024 10.1 /Applications/Test Browser.app/Contents/MacOS/Browser\n2048 3.2 /Applications/Test Browser.app/Contents/Helpers/Worker.app/Contents/h\n  400 1.2 /bin/zsh\n  42 NaN /bin/x",
        );
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Test Browser");
        assert_eq!((list[0].count, list[0].rss, list[0].cpu), (2, 3, 13.3));
        assert_eq!(list[1].name, "zsh");
    }
    #[test]
    fn separates_registration_running_and_disabled() {
        let list = jobs(
            "PID Status Label\n123\t0\tuser.running\n-\t-9\tuser.idle\n    0   -   system.idle\n  291   -    system.running\n",
        );
        assert_eq!(list.len(), 4);
        assert_eq!(list["user.running"], "running");
        assert_eq!(list["system.idle"], "idle");
        assert_eq!(list["user.idle"], "idle");
        let overrides =
            disabled_labels("    \"local.other\" => enabled\n   \"local.task\" => disabled");
        assert_eq!(overrides, BTreeSet::from(["local.task"]));
    }
    #[test]
    fn malformed_incomplete_and_missing_history_are_not_samples() {
        let home = std::env::temp_dir().join(format!("mac-history-{}", std::process::id()));
        assert_eq!(history(&home, &mut []), (None, 0));
        let dir = home.join(".local/share/mac-review");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("history.jsonl"),
            r#"{"time":"not a date"}
{"time":"2026-12-26T14:00:00","apps":{"Example":123}}
{"time":"2026-"#,
        )
        .unwrap();
        let mut live = processes("1000 1.5 /Applications/Example.app/Contents/MacOS/Example");
        assert_eq!(
            history(&home, &mut live),
            (Some("2026-12-26T14:00:00".into()), 1)
        );
        assert_eq!((live[0].observations, live[0].peak), (1, 123));
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    #[ignore = "read only, no launchd changes"]
    fn local_read_counts() {
        let home = std::env::var_os("HOME").unwrap();
        let home = Path::new(&home);
        let allowed = hengentos_control::launch_agents::switchable(home);
        let rows = services(home, &allowed);
        let (_, samples) = history(home, &mut []);
        println!(
            "startup={} switchable={} samples={}",
            rows.len(),
            rows.iter().filter(|r| r.enabled.is_some()).count(),
            samples
        );
        assert!(
            rows.iter()
                .filter(|r| !r.user || r.label.starts_with("com.apple."))
                .all(|r| r.enabled.is_none())
        );
    }
}
