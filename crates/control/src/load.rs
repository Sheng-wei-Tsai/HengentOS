//! Whether this Mac can take heavy work now: a full scan, updates or a test run.

use learnforge_core::{GuardConfig, MemoryPressure, SystemSnapshot, ThermalLevel};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Load {
    /// Heavy work must wait.
    pub too_busy: bool,
    pub reasons: Vec<String>,
}

/// Asked right before heavy work is previewed and again before it runs.
pub type LoadCheck = Box<dyn Fn() -> Load + Send + Sync>;

/// Stops heavy work only when it could freeze the Mac or drain it. High swap
/// alone is a warning: macOS keeps swap in use long after memory is free
/// again, so a limit on it would block scans for days.
pub fn assess(now: &SystemSnapshot, limits: &GuardConfig) -> Load {
    let mut stop = Vec::new();
    let mut warn = Vec::new();
    match now.memory_pressure {
        MemoryPressure::Critical => stop.push("memory pressure is critical".to_string()),
        MemoryPressure::Warning => warn.push("memory pressure is high".to_string()),
        MemoryPressure::Normal | MemoryPressure::Unknown => {}
    }
    if matches!(
        now.thermal_level,
        ThermalLevel::Serious | ThermalLevel::Critical
    ) {
        stop.push("this Mac is too hot".to_string());
    }
    if let Some(left) = now.battery_percent
        && !now.on_ac_power
        && left < limits.min_battery_percent
    {
        stop.push(format!("the battery is at {left:.0}% and not charging"));
    }
    if now.cpu_usage_percent > limits.max_cpu_percent {
        warn.push(format!("CPU is at {:.0}%", now.cpu_usage_percent));
    }
    if now.swap_used_gb > limits.max_swap_used_gb {
        warn.push(format!("{:.0} GB of swap is in use", now.swap_used_gb));
    }
    Load {
        too_busy: !stop.is_empty(),
        reasons: stop.into_iter().chain(warn).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle() -> SystemSnapshot {
        SystemSnapshot {
            captured_at: chrono::Utc::now(),
            cpu_usage_percent: 10.0,
            ram_used_gb: 10.0,
            ram_total_gb: 36.0,
            ram_usage_percent: 28.0,
            swap_used_gb: 0.0,
            memory_pressure: MemoryPressure::Normal,
            thermal_level: ThermalLevel::Nominal,
            on_ac_power: true,
            battery_percent: Some(90.0),
            ollama_running: false,
            ollama_rss_mb: 0.0,
            ollama_cpu_percent: 0.0,
        }
    }

    fn check(change: impl FnOnce(&mut SystemSnapshot)) -> Load {
        let mut now = idle();
        change(&mut now);
        assess(&now, &GuardConfig::default())
    }

    #[test]
    fn an_idle_mac_has_nothing_to_report() {
        assert_eq!(check(|_| ()), Load::default());
    }

    #[test]
    fn danger_stops_heavy_work() {
        assert!(check(|s| s.memory_pressure = MemoryPressure::Critical).too_busy);
        assert!(check(|s| s.thermal_level = ThermalLevel::Serious).too_busy);
        let low = |on_ac_power| {
            check(move |s| (s.battery_percent, s.on_ac_power) = (Some(12.0), on_ac_power))
        };
        assert!(low(false).too_busy);
        assert!(!low(true).too_busy);
    }

    #[test]
    fn a_busy_mac_only_gets_a_warning() {
        let load = check(|s| {
            s.memory_pressure = MemoryPressure::Warning;
            s.swap_used_gb = 30.0;
            s.cpu_usage_percent = 95.0;
        });
        assert!(!load.too_busy);
        assert_eq!(load.reasons.len(), 3);
    }
}
