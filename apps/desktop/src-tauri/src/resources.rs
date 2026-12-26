//! On-demand, local-only resource samples. Only the selected simulator tools are inspected for matching device IDs.
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub struct Snapshot {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub seconds: f64,
    pub cores: u32,
    pub processes: Vec<Process>,
}

#[derive(Serialize)]
pub struct Process {
    pub pid: i32,
    pub started: String,
    pub name: String,
    pub work: String,
    pub project: Option<String>,
    pub cpu: f64,
    pub gpu_ms: Option<f64>,
    pub energy_mw: Option<f64>,
    pub memory: u64,
    pub can_stop: bool,
}

#[cfg(target_os = "macos")]
pub use mac::{request_stop, snapshot, stop_target};

#[cfg(not(target_os = "macos"))]
pub fn snapshot() -> Result<Snapshot, String> {
    Err("unsupported".into())
}
#[cfg(not(target_os = "macos"))]
pub fn stop_target(_: i32, _: &str) -> Result<String, String> {
    Err("unsupported".into())
}
#[cfg(not(target_os = "macos"))]
pub fn request_stop(_: i32, _: &str) -> Result<(), String> {
    Err("unsupported".into())
}

#[derive(Default)]
struct Gpu {
    load: Option<f64>,
    clients: HashMap<i32, u64>,
}

fn gpu_stats(text: &str) -> Gpu {
    let mut gpu = Gpu::default();
    for block in text.split("+-o ") {
        if let Some((_, v)) = block.split_once("\"Device Utilization %\"=") {
            gpu.load = v
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|n| *n <= 100)
                .map(f64::from);
        }
        if !block.starts_with("AGXDeviceUserClient ") {
            continue;
        }
        let Some(pid) = block
            .split_once("\"IOUserClientCreator\" = \"pid ")
            .and_then(|(_, s)| s.split_once(','))
            .and_then(|(n, _)| n.parse::<i32>().ok())
            .filter(|pid| *pid > 0)
        else {
            continue;
        };
        for counter in block.split("\"accumulatedGPUTime\"=").skip(1) {
            if let Some(n) = counter
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|s| s.parse::<u64>().ok())
            {
                let total = gpu.clients.entry(pid).or_default();
                *total = total.saturating_add(n);
            }
        }
    }
    gpu
}

fn delta(now: Option<u64>, before: Option<u64>) -> Option<u64> {
    now?.checked_sub(before?)
}

fn busy(now: [u32; 4], before: [u32; 4]) -> Option<f64> {
    let diffs: [u64; 4] = std::array::from_fn(|i| u64::from(now[i].wrapping_sub(before[i])));
    let total = diffs.iter().sum::<u64>();
    (total > 0).then(|| (total - diffs[2]) as f64 * 100.0 / total as f64)
}

// Only project names and the immediate worktree may cross IPC, never the cwd.
fn project(path: &str) -> Option<String> {
    if let Some((_, suffix)) = path.split_once("/orca/workspaces/") {
        let mut parts = suffix.split('/').filter(|s| !s.is_empty());
        let repo = parts.next()?;
        let repo = if repo == "learnforge" {
            "HengentOS"
        } else {
            repo
        };
        if let Some(child) = parts.next() {
            return Some(format!("{repo} / {child}"));
        }
        return Some(repo.into());
    }
    let (_, suffix) = path.split_once("/projects/")?;
    let name = suffix.split('/').next().filter(|s| !s.is_empty())?;
    Some(
        if name == "learnforge" {
            "HengentOS"
        } else {
            name
        }
        .into(),
    )
}

fn dialog_label(name: &str, work: &str) -> String {
    let clean = |s: &str| {
        s.chars()
            .filter(|c| {
                !c.is_control() && !matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            .take(128)
            .collect::<String>()
    };
    if name == work {
        clean(name)
    } else {
        format!("{} · {}", clean(name), clean(work))
    }
}

fn allowed(path: &str, in_project: bool) -> bool {
    if !path.starts_with('/')
        || path.starts_with("/System/")
        || path.starts_with("/usr/bin/")
        || path.contains("/../")
        || path.contains("/Contents/Frameworks/")
    {
        return false;
    }
    let exe = path.rsplit('/').next().unwrap_or_default();
    match exe {
        "node" | "vite" | "deno" | "bun" | "cargo" | "rustc" | "esbuild" => in_project,
        "chrome-headless-shell" | "Google Chrome for Testing" => path.contains("/ms-playwright/"),
        "qemu-system-aarch64-headless" | "qemu-system-x86_64-headless" => {
            path.contains("/sdk/emulator/qemu/")
        }
        _ => false,
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::{
        collections::HashSet,
        mem::{size_of, size_of_val},
        process::Command,
        sync::{Mutex, OnceLock},
        time::Instant,
    };

    // Darwin sys/resource.h: libc currently stops at rusage_info_v4. The
    // v6 record has 57 u64 words, including the 16-byte UUID and reserved tail.
    #[repr(C)]
    struct UsageV6 {
        v4: libc::rusage_info_v4,
        flags_and_perf_counters: [u64; 5],
        energy_nj: u64,
        tail: [u64; 14],
    }
    const _: () = assert!(std::mem::offset_of!(UsageV6, energy_nj) == 336);
    const _: () = assert!(size_of::<UsageV6>() == 456);

    fn usage(pid: i32) -> Option<UsageV6> {
        // SAFETY: proc_pid_rusage takes a pointer to the entire writable record.
        unsafe {
            let mut info: UsageV6 = std::mem::zeroed();
            (libc::proc_pid_rusage(pid, 6, (&raw mut info).cast()) == 0).then_some(info)
        }
    }

    fn task(pid: i32) -> Option<libc::proc_taskallinfo> {
        // SAFETY: matching libproc flavor, record size and initialized output.
        unsafe {
            let mut info: libc::proc_taskallinfo = std::mem::zeroed();
            let len = size_of_val(&info) as i32;
            let n = libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTASKALLINFO,
                0,
                (&raw mut info).cast(),
                len,
            );
            (n == len && info.pbsd.pbi_pid == pid as u32).then_some(info)
        }
    }

    fn chars(buf: &[libc::c_char]) -> String {
        let bytes: Vec<u8> = buf
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn cwd_project(pid: i32) -> Option<String> {
        // SAFETY: PROC_PIDVNODEPATHINFO fills exactly this libproc record.
        unsafe {
            let mut info: libc::proc_vnodepathinfo = std::mem::zeroed();
            let len = size_of_val(&info) as i32;
            if libc::proc_pidinfo(
                pid,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                (&raw mut info).cast(),
                len,
            ) != len
            {
                return None;
            }
            project(&chars(info.pvi_cdir.vip_path.as_flattened()))
        }
    }

    fn executable(pid: i32) -> String {
        let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: bounded writable byte buffer. No argv or environment reads.
        let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
        String::from_utf8_lossy(&path[..(len.max(0) as usize).min(path.len())]).into_owned()
    }

    fn pids() -> Result<Vec<i32>, String> {
        let mut pids = vec![0i32; 8192];
        // SAFETY: proc_listallpids writes at most the supplied buffer's byte count.
        let count = unsafe {
            libc::proc_listallpids(
                pids.as_mut_ptr().cast(),
                size_of_val(pids.as_slice()) as i32,
            )
        };
        if count <= 0 {
            return Err("processes_unavailable".into());
        }
        pids.truncate(count as usize);
        Ok(pids)
    }

    #[allow(deprecated)]
    fn host() -> Result<([u32; 4], u64, u64), String> {
        // Keep exactly one host send right for the whole app lifetime.
        static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
        // SAFETY: each Mach flavor receives its matching struct and word count.
        unsafe {
            let port = *HOST.get_or_init(|| libc::mach_host_self());
            let mut load: libc::host_cpu_load_info = std::mem::zeroed();
            let mut vm: libc::vm_statistics64 = std::mem::zeroed();
            let mut n = libc::HOST_CPU_LOAD_INFO_COUNT;
            let mut m = libc::HOST_VM_INFO64_COUNT;
            let mut total = 0u64;
            let mut size = size_of_val(&total);
            let page = libc::sysconf(libc::_SC_PAGESIZE);
            if page <= 0
                || libc::host_statistics(
                    port,
                    libc::HOST_CPU_LOAD_INFO,
                    (&raw mut load).cast(),
                    &mut n,
                ) != 0
                || libc::host_statistics64(port, libc::HOST_VM_INFO64, (&raw mut vm).cast(), &mut m)
                    != 0
                || libc::sysctlbyname(
                    c"hw.memsize".as_ptr(),
                    (&raw mut total).cast(),
                    &mut size,
                    std::ptr::null_mut(),
                    0,
                ) != 0
                || total == 0
            {
                return Err("host_unavailable".into());
            }
            // Same definition as sysinfo on Darwin. Reclaimable file cache excluded.
            let used = u64::from(vm.internal_page_count.saturating_sub(vm.purgeable_count))
                + u64::from(vm.wire_count)
                + u64::from(vm.compressor_page_count);
            Ok((load.cpu_ticks, (used * page as u64).min(total), total))
        }
    }

    fn started(info: &libc::proc_bsdinfo) -> String {
        format!("{}.{:06}", info.pbi_start_tvsec, info.pbi_start_tvusec)
    }

    fn own_user(info: &libc::proc_bsdinfo) -> bool {
        // SAFETY: geteuid takes no arguments.
        let uid = unsafe { libc::geteuid() };
        uid != 0
            && info.pbi_uid == uid
            && info.pbi_ruid == uid
            && info.pbi_svuid == uid
            && info.pbi_start_tvsec != 0
            && info.pbi_pid > 1
    }

    // Failure to verify our ancestry disables all stop controls.
    fn protected() -> Option<HashSet<i32>> {
        let mut pid = std::process::id() as i32;
        let mut ids = HashSet::new();
        while pid > 1 {
            if !ids.insert(pid) {
                return None;
            }
            pid = task(pid)?.pbsd.pbi_ppid as i32;
        }
        Some(ids)
    }

    #[derive(Default)]
    struct Reading {
        start: String,
        parent: i32,
        name: String,
        app: Option<String>,
        project: Option<String>,
        ticks: u64,
        energy: Option<u64>,
        gpu: Option<u64>,
        memory: u64,
        eligible: bool,
        same_user: bool,
    }

    struct Sample {
        when: Instant,
        ticks: u64,
        load: [u32; 4],
        rows: HashMap<i32, Reading>,
    }

    static PREVIOUS: Mutex<Option<Sample>> = Mutex::new(None);

    fn assignment(pid: i32, rows: &HashMap<i32, Reading>) -> (String, Option<String>) {
        let first = &rows[&pid];
        let mut id = pid;
        let mut app = None;
        for _ in 0..32 {
            let Some(row) = rows.get(&id) else { break };
            if let Some(project) = &row.project {
                return (
                    project.clone(),
                    project.split(" / ").next().map(String::from),
                );
            }
            if row.name == "launchd_sim" {
                return (format!("iOS Simulator · {id}"), None);
            }
            if app.is_none() {
                app = row.app.as_ref();
            }
            if row.parent <= 1 || row.parent == id {
                break;
            }
            id = row.parent;
        }
        (app.unwrap_or(&first.name).clone(), None)
    }

    // Project attribution is independent of stop permissions. A simulator has
    // launchd as its parent. Link it only while exactly one live test workspace
    // explicitly targets the same device. Never infer ownership from timing.
    fn device_id(arg: &str) -> Option<String> {
        let candidate = arg
            .split_once("/CoreSimulator/Devices/")
            .map(|(_, tail)| tail.split('/').next().unwrap_or(""))
            .unwrap_or_else(|| arg.strip_prefix("id=").unwrap_or(arg));
        if candidate.len() == 36
            && candidate.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
        {
            Some(candidate.to_ascii_lowercase())
        } else {
            None
        }
    }

    fn sim_links(rows: &HashMap<i32, Reading>, text: &str) -> HashMap<i32, String> {
        let mut owners: HashMap<String, HashSet<Option<String>>> = HashMap::new();
        let mut devices = HashMap::new();
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let Some(pid) = fields.next().and_then(|v| v.parse::<i32>().ok()) else {
                continue;
            };
            let Some(row) = rows.get(&pid) else { continue };
            match row.name.as_str() {
                "launchd_sim" => {
                    if let Some(id) = fields
                        .filter(|s| s.contains("/CoreSimulator/Devices/"))
                        .find_map(device_id)
                    {
                        devices.insert(pid, id);
                    }
                }
                "xcodebuild" | "simctl" => {
                    let (work, repo) = assignment(pid, rows);
                    let workspace = repo.map(|_| work);
                    for id in fields.flat_map(|a| a.split(',')).filter_map(device_id) {
                        owners.entry(id).or_default().insert(workspace.clone());
                    }
                }
                _ => {}
            }
        }
        devices
            .into_iter()
            .filter_map(|(pid, id)| {
                let set = owners.get(&id)?;
                if set.len() != 1 {
                    return None;
                }
                Some((pid, set.iter().next()?.clone()?))
            })
            .collect()
    }

    fn attribute_simulators(rows: &mut HashMap<i32, Reading>) {
        let mut ids = Vec::new();
        let (mut has_sim, mut has_tool) = (false, false);
        for (&pid, row) in rows.iter() {
            match row.name.as_str() {
                "launchd_sim" => has_sim = true,
                "xcodebuild" | "simctl" => has_tool = true,
                _ => continue,
            }
            if row.same_user {
                ids.push(pid.to_string());
            }
        }
        if !has_sim || !has_tool || ids.is_empty() {
            return;
        }
        // Only these developer tools, never the process list, shell or environment.
        // Drop transient output immediately. No UUID, path or arguments cross IPC.
        let Ok(out) = Command::new("/bin/ps")
            .args(["-ww", "-p", &ids.join(","), "-o", "pid=,args="])
            .output()
        else {
            return;
        };
        if !out.status.success() {
            return;
        }
        for (pid, work) in sim_links(rows, &String::from_utf8_lossy(&out.stdout)) {
            if let Some(row) = rows.get_mut(&pid) {
                row.project = Some(format!("{work} / iOS Simulator"));
            }
        }
    }

    #[test]
    fn simulator_requires_a_unique_current_workspace() {
        let mut rows = HashMap::from([
            (
                7,
                Reading {
                    name: "launchd_sim".into(),
                    ..Reading::default()
                },
            ),
            (
                8,
                Reading {
                    name: "simctl".into(),
                    project: Some("Atlas / yoga".into()),
                    ..Reading::default()
                },
            ),
            (
                9,
                Reading {
                    name: "xcodebuild".into(),
                    parent: 8,
                    ..Reading::default()
                },
            ),
        ]);
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        let text = format!(
            "7 launchd_sim /Library/Developer/CoreSimulator/Devices/{id}/data/x\n8 simctl boot {id}\n9 xcodebuild -destination platform=iOS,id={id}"
        );
        assert_eq!(sim_links(&rows, &text).get(&7).unwrap(), "Atlas / yoga");
        rows.get_mut(&9).unwrap().project = Some("Atlas / other".into());
        assert!(sim_links(&rows, &text).is_empty());
        assert!(sim_links(&rows, "7 launchd_sim 1234\n8 simctl boot 1234").is_empty());
    }

    fn read_process(
        pid: i32,
        gpu: Option<u64>,
        protected: Option<&HashSet<i32>>,
    ) -> Option<Reading> {
        let task = task(pid);
        if task.is_none() && gpu.is_none() {
            return None;
        }
        let path = executable(pid);
        let name = path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                task.as_ref()
                    .map(|t| chars(&t.pbsd.pbi_name))
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| format!("PID {pid}"));
        let app = path
            .split_once(".app/")
            .and_then(|(p, _)| p.rsplit('/').next())
            .map(String::from);
        let Some(t) = task else {
            // Protected clients like WindowServer can still expose GPU counters.
            return Some(Reading {
                name,
                app,
                gpu,
                ..Reading::default()
            });
        };
        let info = &t.pbsd;
        let project = cwd_project(pid);
        let eligible = own_user(info)
            && protected.is_some_and(|set| !set.contains(&pid))
            && allowed(&path, project.is_some());
        let usage = usage(pid);
        Some(Reading {
            start: started(info),
            parent: info.pbi_ppid as i32,
            name,
            app,
            project,
            ticks: t
                .ptinfo
                .pti_total_system
                .saturating_add(t.ptinfo.pti_total_user),
            memory: usage
                .as_ref()
                .map_or(t.ptinfo.pti_resident_size, |u| u.v4.ri_phys_footprint),
            energy: usage.map(|u| u.energy_nj),
            gpu,
            eligible,
            same_user: own_user(info),
        })
    }

    #[cfg(test)]
    #[test]
    fn group_helpers_by_project_app_or_simulator() {
        let mut rows = HashMap::from([
            (
                7,
                Reading {
                    name: "node".into(),
                    project: Some("demo / test".into()),
                    ..Reading::default()
                },
            ),
            (
                8,
                Reading {
                    name: "Chrome Helper".into(),
                    parent: 7,
                    app: Some("Browser".into()),
                    ..Reading::default()
                },
            ),
            (
                9,
                Reading {
                    name: "worker".into(),
                    parent: 8,
                    ..Reading::default()
                },
            ),
        ]);
        assert_eq!(
            assignment(9, &rows),
            ("demo / test".into(), Some("demo".into()))
        );
        rows.get_mut(&7).unwrap().project = None;
        assert_eq!(assignment(9, &rows).0, "Browser");
        rows.get_mut(&7).unwrap().name = "launchd_sim".into();
        assert_eq!(assignment(9, &rows).0, "iOS Simulator · 7");
    }

    #[allow(deprecated)]
    pub fn snapshot() -> Result<Snapshot, String> {
        let mut state = PREVIOUS.lock().map_err(|_| "sampler_unavailable")?;
        let gpu = Command::new("/usr/sbin/ioreg")
            .args(["-l", "-w0", "-r", "-c", "IOAccelerator"])
            .output()
            .ok()
            .filter(|r| r.status.success())
            .map(|r| gpu_stats(&String::from_utf8_lossy(&r.stdout)))
            .unwrap_or_default();
        let (load, memory_used, memory_total) = host()?;
        let when = Instant::now();
        // SAFETY: Darwin proc_taskinfo CPU times and mach_absolute_time use identical ticks.
        let ticks = unsafe { libc::mach_absolute_time() };
        let protected = protected();
        let mut rows: HashMap<_, _> = pids()?
            .into_iter()
            .filter(|&pid| pid > 0)
            .filter_map(|pid| {
                read_process(pid, gpu.clients.get(&pid).copied(), protected.as_ref())
                    .map(|r| (pid, r))
            })
            .collect();
        attribute_simulators(&mut rows);
        let before = state
            .as_ref()
            .filter(|p| when.duration_since(p.when).as_secs_f64() <= 15.0 && ticks > p.ticks);
        let seconds = before.map_or(0.0, |p| when.duration_since(p.when).as_secs_f64());
        let cores = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as u32;
        let processes = rows
            .iter()
            .map(|(&pid, row)| {
                let old = before
                    .and_then(|p| p.rows.get(&pid))
                    .filter(|prev| prev.start == row.start && prev.name == row.name);
                let cpu = old.zip(before).map_or(0.0, |(r, p)| {
                    (row.ticks.saturating_sub(r.ticks) as f64 * 100.0 / (ticks - p.ticks) as f64)
                        .min(cores as f64 * 100.0)
                });
                let (work, project) = assignment(pid, &rows);
                Process {
                    pid,
                    name: row.name.clone(),
                    started: row.start.clone(),
                    work,
                    project,
                    cpu,
                    memory: row.memory,
                    can_stop: row.eligible,
                    gpu_ms: delta(row.gpu, old.and_then(|r| r.gpu)).map(|v| v as f64 / 1e6),
                    energy_mw: delta(row.energy, old.and_then(|r| r.energy))
                        .filter(|_| seconds > 0.0)
                        .map(|v| v as f64 / seconds / 1e6),
                }
            })
            .collect();
        let cpu = before.and_then(|p| busy(load, p.load));
        *state = Some(Sample {
            when,
            ticks,
            load,
            rows,
        });
        Ok(Snapshot {
            cpu,
            gpu: gpu.load,
            memory_used,
            memory_total,
            seconds,
            cores,
            processes,
        })
    }

    pub fn stop_target(pid: i32, identity: &str) -> Result<String, String> {
        if pid <= 1 || identity.is_empty() {
            return Err("protected".into());
        }
        let state = PREVIOUS.lock().map_err(|_| "sampler_unavailable")?;
        let sample = state
            .as_ref()
            .filter(|s| s.when.elapsed().as_secs() < 60)
            .ok_or("stale")?;
        let prior = sample
            .rows
            .get(&pid)
            .filter(|r| r.eligible && r.start == identity)
            .ok_or("stale")?;
        let current = read_process(pid, None, protected().as_ref()).ok_or("stale")?;
        if !current.eligible
            || current.start != identity
            || prior.name != current.name
            || prior.project != current.project
        {
            return Err("stale".into());
        }
        Ok(dialog_label(
            &current.name,
            &assignment(pid, &sample.rows).0,
        ))
    }

    pub fn request_stop(pid: i32, identity: &str) -> Result<(), String> {
        stop_target(pid, identity)?;
        let current = task(pid).ok_or("stale")?;
        if !own_user(&current.pbsd) || started(&current.pbsd) != identity {
            return Err("stale".into());
        }
        // SAFETY: one positive PID, checked again after confirmation. No SIGKILL,
        // process group signals, privilege changes or user-supplied commands.
        if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
            return Err("stop_failed".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_attribution_sums_queues_and_clients_without_crossing_owners() {
        let stats = gpu_stats(
            r#"
+-o AGX
  "PerformanceStatistics" = {"Device Utilization %"=23,"Renderer Utilization %"=55}
  +-o AGXDeviceUserClient  <class AGXDeviceUserClient>
    "AppUsage" = ({"accumulatedGPUTime"=1000},{"accumulatedGPUTime"=250})
    "IOUserClientCreator" = "pid 41, GPU"
  +-o AGXDeviceUserClient  <class AGXDeviceUserClient>
    "IOUserClientCreator" = "pid 41, GPU"
    "AppUsage" = ({"accumulatedGPUTime"=750})
  +-o AGXDeviceUserClient  <class AGXDeviceUserClient>
    "AppUsage" = ({"accumulatedGPUTime"=550})
    "IOUserClientCreator" = "pid 42, Other"
  +-o AGXDeviceUserClient  <class AGXDeviceUserClient>
    "AppUsage" = ({"accumulatedGPUTime"=999})
"#,
        );
        assert_eq!(stats.load, Some(23.0));
        assert_eq!(stats.clients, HashMap::from([(41, 2000), (42, 550)]));
        assert!(gpu_stats("").load.is_none());
        assert!(gpu_stats("\"Device Utilization %\"=110").load.is_none());
    }

    #[test]
    fn missing_and_reset_counters_are_not_zero_samples() {
        assert_eq!(delta(Some(9), None), None);
        assert_eq!(delta(None, Some(9)), None);
        assert_eq!(delta(Some(10), Some(11)), None);
        assert_eq!(delta(Some(10), Some(10)), Some(0));
        assert_eq!(delta(Some(50), Some(30)), Some(20));
        assert_eq!(busy([1, 2, 3, 4], [1, 2, 3, 4]), None);
        assert_eq!(busy([1, 0, 3, 0], [u32::MAX, 0, 1, 0]), Some(50.0));
    }

    #[test]
    fn labels_do_not_disclose_full_paths() {
        assert_eq!(
            project("/tmp/example/orca/workspaces/acme/task-a/fixtures/private").as_deref(),
            Some("acme / task-a")
        );
        assert_eq!(
            project("/tmp/example/projects/learnforge/apps").as_deref(),
            Some("HengentOS")
        );
        assert_eq!(project("/tmp/example/Downloads/sensitive"), None);
    }

    #[test]
    fn no_blanket_stop_by_pid_or_process_name() {
        assert_eq!(
            dialog_label("node\n", "Project\u{202e} / task\t"),
            "node · Project / task"
        );
        assert!(allowed("/opt/homebrew/bin/node", true));
        assert!(allowed(
            "/tmp/test/Library/Caches/ms-playwright/bin/chrome-headless-shell",
            false
        ));
        assert!(!allowed("/opt/homebrew/bin/node", false));
        for path in [
            "/sbin/launchd",
            "/System/bin/node",
            "/usr/bin/node",
            "/Applications/Other.app/Contents/Frameworks/node",
            "/bin/zsh",
            "node",
            "/bin/learnforge-desktop",
        ] {
            assert!(!allowed(path, true));
        }
        for pid in [-1, 0, 1, std::process::id() as i32] {
            assert!(stop_target(pid, "0.000000").is_err());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "starts and stops only a disposable local Node child"]
    fn stop_disposable_child() {
        use std::{
            io::{BufRead, BufReader},
            os::unix::process::ExitStatusExt,
            process::{Command, Stdio},
        };
        let mut child = Command::new("node")
            .args(["-e", "console.log('ready');setTimeout(()=>{},15000)"])
            .env_remove("NODE_OPTIONS")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), "ready");
        let pid = child.id() as i32;
        let sample = snapshot().unwrap();
        let row = sample.processes.iter().find(|p| p.pid == pid).unwrap();
        assert!(row.can_stop);
        assert_eq!(row.project.as_deref(), Some("HengentOS"));
        assert!(request_stop(pid, "wrong-start").is_err());
        assert!(child.try_wait().unwrap().is_none());
        assert!(stop_target(pid, &row.started).unwrap().contains("node"));
        request_stop(pid, &row.started).unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
        assert!(stop_target(pid, &row.started).is_err());
    }

    // Read-only smoke check, never capture a snapshot as a fixture or log names.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "reads live Mac counters"]
    fn live_two_samples() {
        let a = snapshot().unwrap();
        assert!(a.memory_total > 0 && a.memory_used <= a.memory_total);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let b = snapshot().unwrap();
        assert!(b.seconds > 0.0 && b.cores > 0);
        assert!(b.processes.iter().all(|p| p.project.as_ref().is_none_or(
            |repo| !repo.contains('/') && !repo.is_empty() && p.work.starts_with(repo)
        )));
        assert!(b.cpu.is_some_and(|x| (0.0..=100.).contains(&x)));
        assert!(
            b.processes
                .iter()
                .any(|p| p.pid == std::process::id() as i32 && !p.can_stop && p.memory > 0)
        );
        assert!(
            b.processes
                .iter()
                .all(|p| p.cpu.is_finite() && !p.name.starts_with('/') && !p.work.starts_with('/'))
        );
        eprintln!(
            "CPU {:?}, GPU {:?}, processes {}, projects {}, attributed {}, GPU counters {}, power counters {}, stoppable {}, sum {:.1}% cores, peak {:.1}% cores, power {:.1}mW, GPU {:.1}ms in {:.3}s",
            b.cpu,
            b.gpu,
            b.processes.len(),
            b.processes
                .iter()
                .filter_map(|p| p.project.as_ref())
                .collect::<std::collections::HashSet<_>>()
                .len(),
            b.processes.iter().filter(|p| p.project.is_some()).count(),
            b.processes.iter().filter(|p| p.gpu_ms.is_some()).count(),
            b.processes.iter().filter(|p| p.energy_mw.is_some()).count(),
            b.processes.iter().filter(|p| p.can_stop).count(),
            b.processes.iter().map(|p| p.cpu).sum::<f64>(),
            b.processes.iter().map(|p| p.cpu).fold(0.0, f64::max),
            b.processes.iter().filter_map(|p| p.energy_mw).sum::<f64>(),
            b.processes.iter().filter_map(|p| p.gpu_ms).sum::<f64>(),
            b.seconds
        );
    }
}
