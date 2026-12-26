//! Where HengentOS keeps its data, and where LearnForge's data still lives.

use std::path::{Path, PathBuf};

/// Product name shown to people. Crates, the CLI and storage keys keep `learnforge`.
pub const APP_NAME: &str = "HengentOS";

#[derive(Debug, Clone)]
pub struct AppPaths {
    home: PathBuf,
}

impl AppPaths {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    fn application_support(&self) -> PathBuf {
        self.home.join("Library/Application Support")
    }

    /// LearnForge's folder. Other local tools read and write here, so its
    /// contents are used in place and never moved.
    pub fn legacy_dir(&self) -> PathBuf {
        self.application_support().join("LearnForge")
    }

    /// Folder for state that only HengentOS owns.
    pub fn state_dir(&self) -> PathBuf {
        self.application_support().join("HengentOS")
    }

    pub fn quota_hub_dir(&self) -> PathBuf {
        self.application_support().join("AIQuotaHub")
    }

    /// Record of approved actions, in a place that command-line tools expect.
    pub fn action_audit(&self) -> PathBuf {
        self.home.join(".local/state/hengentos/audit.jsonl")
    }

    pub fn settings(&self) -> PathBuf {
        self.state_dir().join("settings.json")
    }

    pub fn subscriptions(&self) -> PathBuf {
        self.state_dir().join("subscriptions.json")
    }

    /// One recorded total per local calendar month.
    pub fn spend_history(&self) -> PathBuf {
        self.state_dir().join("spend_history.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_files_stay_where_learnforge_wrote_them() {
        let paths = AppPaths::new("/tmp/synthetic-home");
        assert_eq!(
            paths.legacy_dir(),
            Path::new("/tmp/synthetic-home/Library/Application Support/LearnForge")
        );
        assert_eq!(
            crate::agentos_json_path(Path::new("/tmp/synthetic-home")),
            paths.legacy_dir().join("agentos.json")
        );
    }

    #[test]
    fn new_state_never_lands_in_the_legacy_folder() {
        let paths = AppPaths::new("/tmp/synthetic-home");
        assert_eq!(
            paths.action_audit(),
            Path::new("/tmp/synthetic-home/.local/state/hengentos/audit.jsonl")
        );
        for file in [
            paths.settings(),
            paths.subscriptions(),
            paths.spend_history(),
        ] {
            assert!(file.starts_with(paths.state_dir()), "{}", file.display());
            assert!(!file.starts_with(paths.legacy_dir()), "{}", file.display());
        }
    }

    #[test]
    fn resolving_paths_creates_nothing() {
        let home = std::env::temp_dir().join(format!("hengentos-paths-{}", std::process::id()));
        let paths = AppPaths::new(&home);
        let _ = (paths.state_dir(), paths.legacy_dir(), paths.action_audit());
        assert!(!home.exists());
    }
}
