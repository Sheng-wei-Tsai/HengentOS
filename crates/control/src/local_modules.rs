//! Modules whose numbers come from this Mac or from LearnForge's own store.
//!
//! Loaders are passed in, so this crate doesn't depend on the storage or
//! portfolio crates, and tests never touch real data.

use crate::redact::safe_label;
use crate::security::outdated_packages;
use crate::sync::RepoSync;
use crate::{Metric, ModuleAdapter, ModuleId, ModuleReading, Severity, SourceError, Unit};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use sysinfo::{Disks, ProcessRefreshKind, ProcessesToUpdate, System};

pub const DISK_LOW_PCT: f64 = 10.0;
const DISK_CRITICAL_PCT: f64 = 5.0;

type Read = Box<dyn Fn(i64) -> Result<ModuleReading, SourceError> + Send + Sync>;

type Summary = (Severity, Vec<Metric>, Option<String>);

/// A source read on the spot, so it is never stale.
pub struct LiveModule {
    module: ModuleId,
    read: Read,
}

impl ModuleAdapter for LiveModule {
    fn module(&self) -> ModuleId {
        self.module
    }
    fn max_age_secs(&self) -> Option<i64> {
        None
    }
    fn read(&self, now: i64) -> Result<ModuleReading, SourceError> {
        (self.read)(now)
    }
}

impl LiveModule {
    fn new<T: 'static>(
        module: ModuleId,
        load: impl Fn() -> Result<T, SourceError> + Send + Sync + 'static,
        summarize: fn(T) -> Summary,
    ) -> Self {
        Self {
            module,
            read: Box::new(move |now| {
                let (severity, metrics, focus) = summarize(load()?);
                Ok(ModuleReading {
                    updated_at: now,
                    severity,
                    metrics,
                    focus,
                })
            }),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LearningCounts {
    pub due_now: usize,
    pub due_in_7_days: usize,
    pub streak_days: usize,
    pub open_hints: usize,
    /// XP per skill domain.
    pub domains: Vec<(String, i64)>,
}

pub fn learning(
    load: impl Fn() -> Result<LearningCounts, SourceError> + Send + Sync + 'static,
) -> LiveModule {
    LiveModule::new(ModuleId::Learning, load, |c| {
        let weakest = c.domains.iter().min_by_key(|(_, xp)| *xp);
        (
            if c.due_now > 0 {
                Severity::Attention
            } else {
                Severity::Ok
            },
            vec![
                Metric::count("due_now", c.due_now),
                Metric::count("due_7d", c.due_in_7_days),
                Metric::new("streak_days", c.streak_days as f64, Unit::Days),
                Metric::count("open_hints", c.open_hints),
            ],
            weakest.and_then(|(domain, _)| safe_label(domain)),
        )
    })
}

#[derive(Debug, Clone, Default)]
pub struct CareerCounts {
    pub applied_this_week: usize,
    pub weekly_target: usize,
    pub followups_due: usize,
    pub interviews: usize,
    pub resume_documents: usize,
    /// Skills that shortlisted roles ask for and the résumé lacks, with repeats.
    pub missing_skills: Vec<String>,
}

pub fn career(
    load: impl Fn() -> Result<CareerCounts, SourceError> + Send + Sync + 'static,
) -> LiveModule {
    LiveModule::new(ModuleId::Career, load, |c| {
        (
            if c.followups_due > 0 {
                Severity::Attention
            } else {
                Severity::Ok
            },
            vec![
                Metric::count("applied_this_week", c.applied_this_week),
                Metric::count("weekly_target", c.weekly_target),
                Metric::count("followups_due", c.followups_due),
                Metric::count("interviews", c.interviews),
                Metric::count("resume_documents", c.resume_documents),
            ],
            most_common(&c.missing_skills),
        )
    })
}

/// Most frequent label ignoring case, shown as first written. Ties keep the
/// earlier one.
fn most_common(labels: &[String]) -> Option<String> {
    let mut counts: BTreeMap<String, (usize, usize, String)> = BTreeMap::new();
    for (order, label) in labels.iter().filter_map(|l| safe_label(l)).enumerate() {
        counts
            .entry(label.to_lowercase())
            .or_insert((0, order, label))
            .0 += 1;
    }
    counts
        .into_values()
        .max_by_key(|(count, order, _)| (*count, std::cmp::Reverse(*order)))
        .map(|(_, _, label)| label)
}

#[derive(Debug, Clone, Default)]
pub struct WorkstationFacts {
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
    pub launch_agents: usize,
    pub dev_services_running: usize,
    /// From the last security scan. `None` if there isn't one.
    pub outdated_packages: Option<usize>,
    /// Across the configuration repos. `None` if they were never checked.
    pub config_behind: Option<usize>,
    pub config_uncommitted: Option<usize>,
}

pub fn workstation(
    load: impl Fn() -> Result<WorkstationFacts, SourceError> + Send + Sync + 'static,
) -> LiveModule {
    LiveModule::new(ModuleId::Workstation, load, |f| {
        let free_pct = if f.disk_total_gb > 0.0 {
            f.disk_free_gb / f.disk_total_gb * 100.0
        } else {
            0.0
        };
        let mut metrics = vec![
            Metric::new("disk_free_pct", free_pct, Unit::Percent),
            Metric::new("disk_free_gb", f.disk_free_gb, Unit::Gigabytes),
            Metric::count("dev_services_running", f.dev_services_running),
            Metric::count("launch_agents", f.launch_agents),
        ];
        for (key, value) in [
            ("config_uncommitted", f.config_uncommitted),
            ("config_behind", f.config_behind),
            ("outdated_packages", f.outdated_packages),
        ] {
            if let Some(value) = value {
                metrics.insert(2, Metric::count(key, value));
            }
        }
        (
            if free_pct < DISK_CRITICAL_PCT {
                Severity::Critical
            } else if free_pct < DISK_LOW_PCT {
                Severity::Attention
            } else {
                Severity::Ok
            },
            metrics,
            None,
        )
    })
}

/// Names of the processes running now.
pub fn running_processes() -> BTreeSet<String> {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let processes = system.processes().values();
    processes
        .map(|process| process.name().to_string_lossy().into_owned())
        .collect()
}

/// Measures this Mac.
pub fn probe_workstation(home: &Path, sentinel_db: &Path) -> Result<WorkstationFacts, SourceError> {
    const BYTES_PER_GB: f64 = 1e9; // As Finder counts.

    let disks = Disks::new_with_refreshed_list();
    let disk = ["/System/Volumes/Data", "/"]
        .iter()
        .find_map(|mount| disks.iter().find(|d| d.mount_point() == Path::new(mount)))
        .ok_or(SourceError::Unreadable)?;

    let launch_agents = std::fs::read_dir(home.join("Library/LaunchAgents"))
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "plist"))
                .count()
        })
        .unwrap_or(0);

    Ok(WorkstationFacts {
        disk_free_gb: disk.available_space() as f64 / BYTES_PER_GB,
        disk_total_gb: disk.total_space() as f64 / BYTES_PER_GB,
        launch_agents,
        dev_services_running: count_dev_services(running_processes().iter().map(String::as_str)),
        outdated_packages: outdated_packages(sentinel_db).ok().map(|(_, count)| count),
        config_behind: None,
        config_uncommitted: None,
    })
}

impl WorkstationFacts {
    /// Adds up the repos. One unknown number makes its total unknown.
    pub fn with_config(mut self, repos: &[RepoSync]) -> Self {
        self.config_uncommitted = repos.iter().map(|repo| repo.uncommitted).sum();
        self.config_behind = repos.iter().map(|repo| repo.behind).sum();
        self
    }
}

/// Databases and watchers running now. Several processes of one service count once.
fn count_dev_services<'a>(process_names: impl Iterator<Item = &'a str>) -> usize {
    process_names
        .filter(|name| matches!(*name, "mysqld" | "postgres" | "watchman"))
        .collect::<BTreeSet<_>>()
        .len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const NOW: i64 = 1_800_000_000;

    fn metric(reading: &ModuleReading, key: &str) -> Option<f64> {
        reading
            .metrics
            .iter()
            .find(|m| m.key == key)
            .map(|m| m.value)
    }

    #[test]
    fn config_is_up_to_date_only_if_every_repo_was_checked() {
        let repo = |uncommitted, behind| RepoSync {
            name: "dotfiles".into(),
            light: crate::sync::RepoLight::Unknown,
            uncommitted: Some(uncommitted),
            unpushed: None,
            behind,
            checked_at: None,
        };
        let facts = WorkstationFacts::default().with_config(&[repo(2, Some(3)), repo(1, Some(0))]);
        assert_eq!(
            (facts.config_uncommitted, facts.config_behind),
            (Some(3), Some(3))
        );
        let facts = WorkstationFacts::default().with_config(&[repo(0, Some(0)), repo(0, None)]);
        assert_eq!(facts.config_behind, None);
    }

    #[test]
    fn tied_skills_name_the_one_listed_first() {
        let labels = ["Terraform", "Go", "go", "terraform", "AWS"].map(String::from);
        assert_eq!(most_common(&labels).as_deref(), Some("Terraform"));
    }

    #[test]
    fn learning_points_at_the_weakest_domain() {
        let reading = learning(|| {
            Ok(LearningCounts {
                due_now: 2,
                due_in_7_days: 5,
                streak_days: 6,
                open_hints: 1,
                domains: vec![("rust_systems".into(), 90), ("reverse_eng".into(), 40)],
            })
        })
        .read(NOW)
        .unwrap();
        assert_eq!(reading.focus.as_deref(), Some("reverse_eng"));
        assert_eq!(reading.severity, Severity::Attention);
        assert_eq!(metric(&reading, "due_now"), Some(2.0));
        assert_eq!(metric(&reading, "streak_days"), Some(6.0));
        assert_eq!(reading.updated_at, NOW);
    }

    #[test]
    fn career_names_the_most_requested_missing_skill() {
        let reading = career(|| {
            Ok(CareerCounts {
                applied_this_week: 4,
                weekly_target: 10,
                followups_due: 0,
                interviews: 1,
                resume_documents: 3,
                missing_skills: [
                    "aws",
                    "Kubernetes",
                    "AWS",
                    "fake.person@example.com",
                    "fake.person@example.com",
                    "fake.person@example.com",
                ]
                .map(String::from)
                .to_vec(),
            })
        })
        .read(NOW)
        .unwrap();
        assert_eq!(reading.focus.as_deref(), Some("aws"));
        assert_eq!(reading.severity, Severity::Ok);
        assert_eq!(metric(&reading, "weekly_target"), Some(10.0));
    }

    #[test]
    fn career_needs_attention_when_followups_are_due() {
        let reading = career(|| {
            Ok(CareerCounts {
                followups_due: 1,
                ..CareerCounts::default()
            })
        })
        .read(NOW)
        .unwrap();
        assert_eq!(reading.severity, Severity::Attention);
    }

    #[test]
    fn disk_space_sets_the_workstation_severity() {
        for (free, expected) in [
            (4.9, Severity::Critical),
            (5.0, Severity::Attention),
            (9.9, Severity::Attention),
            (10.0, Severity::Ok),
        ] {
            let reading = workstation(move || {
                Ok(WorkstationFacts {
                    disk_free_gb: free,
                    disk_total_gb: 100.0,
                    ..WorkstationFacts::default()
                })
            })
            .read(NOW)
            .unwrap();
            assert_eq!(reading.severity, expected, "{free}% free");
            assert_eq!(
                metric(&reading, "outdated_packages"),
                None,
                "unknown is left out"
            );
        }
    }

    #[test]
    fn probe_counts_launch_agents_and_reads_the_disk() {
        let dir = TempDir::new("probe");
        let agents = dir.path().join("Library/LaunchAgents");
        std::fs::create_dir_all(&agents).unwrap();
        for name in ["a.plist", "b.plist", "notes.txt"] {
            std::fs::write(agents.join(name), "").unwrap();
        }
        let facts = probe_workstation(dir.path(), &dir.path().join("none.db")).unwrap();
        assert_eq!(facts.launch_agents, 2);
        assert_eq!(facts.outdated_packages, None);
        assert!(facts.disk_total_gb > 0.0);
        assert!(facts.disk_free_gb <= facts.disk_total_gb);
    }

    #[test]
    fn one_service_with_many_processes_counts_once() {
        let names = [
            "postgres",
            "postgres",
            "mysqld",
            "postgres-helper",
            "Finder",
        ];
        assert_eq!(count_dev_services(names.into_iter()), 2);
    }

    #[test]
    fn loader_errors_pass_through() {
        let module = learning(|| Err(SourceError::Missing));
        assert_eq!(module.read(NOW), Err(SourceError::Missing));
    }
}
