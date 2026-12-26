//! Runs every module adapter and normalizes the results into status cards.

use crate::{Freshness, ModuleId, ModuleReading, Severity, SourceError, StatusCard};

/// Clock difference allowed before a future timestamp counts as untrustworthy.
const CLOCK_SKEW_SECS: i64 = 300;

pub trait ModuleAdapter: Send + Sync {
    fn module(&self) -> ModuleId;
    /// Age after which the data is stale. `None` for sources read live.
    fn max_age_secs(&self) -> Option<i64>;
    fn read(&self, now: i64) -> Result<ModuleReading, SourceError>;
}

/// Placeholder for a module that is on the roadmap but has no source yet.
pub struct PlannedModule(pub ModuleId);

impl ModuleAdapter for PlannedModule {
    fn module(&self) -> ModuleId {
        self.0
    }
    fn max_age_secs(&self) -> Option<i64> {
        None
    }
    fn read(&self, _now: i64) -> Result<ModuleReading, SourceError> {
        Err(SourceError::Planned)
    }
}

#[derive(Default)]
pub struct Registry {
    adapters: Vec<Box<dyn ModuleAdapter>>,
}

impl Registry {
    /// Adds an adapter, replacing any earlier one for the same module.
    pub fn register(&mut self, adapter: impl ModuleAdapter + 'static) {
        self.adapters.retain(|a| a.module() != adapter.module());
        self.adapters.push(Box::new(adapter));
        self.adapters.sort_by_key(|a| a.module());
    }

    /// Reads all sources in parallel. Cards come back in `ModuleId` order.
    pub fn collect(&self, now: i64) -> Vec<StatusCard> {
        std::thread::scope(|scope| {
            let reads: Vec<_> = self
                .adapters
                .iter()
                .map(|adapter| (adapter, scope.spawn(|| adapter.read(now))))
                .collect();
            reads
                .into_iter()
                .map(|(adapter, handle)| {
                    // A panic in one adapter counts as an unreadable source.
                    let result = handle.join().unwrap_or(Err(SourceError::Unreadable));
                    normalize(adapter.as_ref(), result, now)
                })
                .collect()
        })
    }
}

fn normalize(
    adapter: &dyn ModuleAdapter,
    result: Result<ModuleReading, SourceError>,
    now: i64,
) -> StatusCard {
    let reading = match result {
        Ok(reading) => reading,
        Err(error) => {
            return StatusCard {
                module: adapter.module(),
                freshness: if error == SourceError::Planned {
                    Freshness::Planned
                } else {
                    Freshness::Offline
                },
                severity: Severity::Unknown,
                error: Some(error),
                updated_at: None,
                metrics: Vec::new(),
                focus: None,
            };
        }
    };
    let age = now - reading.updated_at;
    let fresh = age >= -CLOCK_SKEW_SECS && adapter.max_age_secs().is_none_or(|max| age <= max);
    StatusCard {
        module: adapter.module(),
        freshness: if fresh {
            Freshness::Live
        } else {
            Freshness::Stale
        },
        severity: if fresh {
            reading.severity
        } else {
            Severity::Unknown
        },
        error: None,
        updated_at: Some(reading.updated_at),
        metrics: reading.metrics,
        focus: reading.focus,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Metric;

    const NOW: i64 = 1_800_000_000;

    struct Fake {
        module: ModuleId,
        max_age: Option<i64>,
        result: Result<i64, SourceError>,
    }

    impl ModuleAdapter for Fake {
        fn module(&self) -> ModuleId {
            self.module
        }
        fn max_age_secs(&self) -> Option<i64> {
            self.max_age
        }
        fn read(&self, _now: i64) -> Result<ModuleReading, SourceError> {
            self.result.map(|updated_at| ModuleReading {
                updated_at,
                severity: Severity::Ok,
                metrics: vec![Metric::count("things", 3)],
                focus: None,
            })
        }
    }

    struct Panics;
    impl ModuleAdapter for Panics {
        fn module(&self) -> ModuleId {
            ModuleId::AiUsage
        }
        fn max_age_secs(&self) -> Option<i64> {
            None
        }
        fn read(&self, _now: i64) -> Result<ModuleReading, SourceError> {
            panic!("synthetic adapter bug")
        }
    }

    fn card_for(adapter: impl ModuleAdapter + 'static) -> StatusCard {
        let mut registry = Registry::default();
        registry.register(adapter);
        registry.collect(NOW).remove(0)
    }

    fn security(updated_at: i64) -> Fake {
        Fake {
            module: ModuleId::Security,
            max_age: Some(60),
            result: Ok(updated_at),
        }
    }

    #[test]
    fn recent_reading_is_live() {
        let card = card_for(security(NOW - 60));
        assert_eq!(card.freshness, Freshness::Live);
        assert_eq!(card.severity, Severity::Ok);
        assert_eq!(card.metric("things"), Some(3.0));
    }

    #[test]
    fn old_reading_is_stale_and_not_reported_as_healthy() {
        let card = card_for(security(NOW - 61));
        assert_eq!(card.freshness, Freshness::Stale);
        assert_eq!(card.severity, Severity::Unknown);
        assert_eq!(card.metric("things"), Some(3.0), "old numbers stay visible");
    }

    #[test]
    fn timestamp_from_the_future_is_stale() {
        assert_eq!(card_for(security(NOW + 299)).freshness, Freshness::Live);
        assert_eq!(card_for(security(NOW + 301)).freshness, Freshness::Stale);
    }

    #[test]
    fn missing_source_is_offline_without_numbers() {
        let card = card_for(Fake {
            module: ModuleId::Security,
            max_age: None,
            result: Err(SourceError::Missing),
        });
        assert_eq!(card.freshness, Freshness::Offline);
        assert_eq!(card.severity, Severity::Unknown);
        assert_eq!(card.error, Some(SourceError::Missing));
        assert!(card.metrics.is_empty());
    }

    #[test]
    fn planned_module_is_not_an_error_state() {
        let card = card_for(PlannedModule(ModuleId::Mailroom));
        assert_eq!(card.freshness, Freshness::Planned);
    }

    #[test]
    fn one_panicking_adapter_does_not_hide_the_others() {
        let mut registry = Registry::default();
        registry.register(Panics);
        registry.register(security(NOW));
        let cards = registry.collect(NOW);
        assert_eq!(cards[0].module, ModuleId::Security);
        assert_eq!(cards[0].freshness, Freshness::Live);
        assert_eq!(cards[1].module, ModuleId::AiUsage);
        assert_eq!(cards[1].freshness, Freshness::Offline);
    }

    #[test]
    fn registering_a_module_twice_keeps_the_latest() {
        let mut registry = Registry::default();
        registry.register(PlannedModule(ModuleId::Security));
        registry.register(security(NOW));
        let cards = registry.collect(NOW);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].freshness, Freshness::Live);
    }
}
