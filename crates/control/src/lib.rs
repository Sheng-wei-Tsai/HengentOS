//! HengentOS control centre: read-only adapters over local tools, normalized
//! status cards, usage attribution, and a preview-then-approve action gate.
//!
//! Reading never uses the network; only an approved action can. Cards carry numbers and enums, so source
//! text such as finding titles, paths and company names has no way through.

pub mod actions;
pub mod ai_usage;
pub mod attribution;
pub mod billing;
pub mod budget;
pub mod catalog;
pub mod command;
pub mod confirm;
pub mod git;
pub mod health;
pub mod launch_agents;
pub mod load;
pub mod local_modules;
pub mod mission;
pub mod model;
mod notes;
pub mod open;
pub mod plan;
mod private_write;
pub mod project_tests;
pub mod redact;
pub mod registry;
pub mod renewals;
pub mod security;
pub mod security_detail;
pub mod services;
pub mod spend_history;
pub mod subscriptions;
pub mod sync;
pub mod today;
pub mod updates;

pub use model::*;
pub use registry::{ModuleAdapter, PlannedModule, Registry};

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A temporary directory removed on drop.
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new(label: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "hengentos-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
