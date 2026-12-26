//! Picks the three things most worth doing today.

use crate::ai_usage::QUOTA_EXHAUSTED_PCT;
use crate::local_modules::DISK_LOW_PCT;
use crate::{Freshness, ModuleId, Severity, StatusCard};
use serde::Serialize;

const MAX_ITEMS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TodayKind {
    SecurityCritical,
    FollowupsDue,
    InterviewPrep,
    RenewalsDue,
    DiskLow,
    QuotaExhausted,
    SecurityHigh,
    ApplicationGap,
    ReviewsDue,
    SecurityScanStale,
    PackagesOutdated,
    BudgetAlert,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TodayItem {
    pub kind: TodayKind,
    pub module: ModuleId,
    pub severity: Severity,
    /// How many, or the percentage for disk and quota items.
    pub amount: f64,
    pub focus: Option<String>,
    /// Action that helps, if the catalog has one.
    pub action_id: Option<&'static str>,
}

/// At most one item per module, so one noisy source cannot fill the list.
/// Only live cards count, apart from the reminder that the scan itself is old.
pub fn top_three(cards: &[StatusCard]) -> Vec<TodayItem> {
    use ModuleId::*;
    use Severity::{Attention, Critical};
    use TodayKind::*;

    let live = |module| {
        cards
            .iter()
            .find(|c| c.module == module && c.freshness == Freshness::Live)
    };
    // A positive metric from a live card.
    let count = |module, key| {
        live(module)
            .and_then(|c| c.metric(key))
            .filter(|value| *value > 0.0)
    };
    let gap = live(Career)
        .and_then(|c| Some(c.metric("weekly_target")? - c.metric("applied_this_week")?))
        .filter(|left| *left > 0.0);
    let disk = live(Workstation)
        .and_then(|c| c.metric("disk_free_pct"))
        .filter(|free| *free < DISK_LOW_PCT);
    let quota = count(AiUsage, "peak_used_pct").filter(|used| *used >= QUOTA_EXHAUSTED_PCT);
    let old_scan = cards
        .iter()
        .any(|c| c.module == Security && c.freshness == Freshness::Stale)
        .then_some(1.0);
    let patch = count(Security, "patchable").map(|_| "security.patch");

    // Most urgent first. Keep in step with section 6 of docs/HENGENTOS-PLAN.md.
    // A budget alert sits with subscriptions, so that module still gives one item.
    let candidates = [
        (
            SecurityCritical,
            Security,
            Critical,
            count(Security, "critical"),
            patch,
        ),
        (
            FollowupsDue,
            Career,
            Attention,
            count(Career, "followups_due"),
            None,
        ),
        (
            InterviewPrep,
            Career,
            Attention,
            count(Career, "interviews"),
            None,
        ),
        (
            BudgetAlert,
            Subscriptions,
            Attention,
            count(Subscriptions, "budget_used_pct").filter(|pct| *pct >= 80.0),
            None,
        ),
        (
            RenewalsDue,
            Subscriptions,
            Attention,
            count(Subscriptions, "renewals_7d"),
            None,
        ),
        (
            DiskLow,
            Workstation,
            Critical,
            disk,
            Some("workstation.brew_cleanup"),
        ),
        (QuotaExhausted, AiUsage, Attention, quota, None),
        (
            SecurityHigh,
            Security,
            Attention,
            count(Security, "high"),
            patch,
        ),
        (ApplicationGap, Career, Attention, gap, None),
        (
            ReviewsDue,
            Learning,
            Attention,
            count(Learning, "due_now"),
            None,
        ),
        (
            SecurityScanStale,
            Security,
            Attention,
            old_scan,
            Some("security.rescan"),
        ),
        (
            PackagesOutdated,
            Workstation,
            Severity::Ok,
            count(Workstation, "outdated_packages"),
            Some("workstation.upgrade"),
        ),
    ];

    let mut items: Vec<TodayItem> = Vec::new();
    for (kind, module, severity, amount, action_id) in candidates {
        let Some(amount) = amount else { continue };
        if items.len() == MAX_ITEMS || items.iter().any(|i| i.module == module) {
            continue;
        }
        items.push(TodayItem {
            kind,
            module,
            severity,
            amount,
            focus: live(module).and_then(|c| c.focus.clone()),
            action_id,
        });
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Metric, Unit};

    fn card(module: ModuleId, freshness: Freshness, metrics: &[(&'static str, f64)]) -> StatusCard {
        StatusCard {
            module,
            freshness,
            severity: Severity::Ok,
            error: None,
            updated_at: Some(0),
            metrics: metrics
                .iter()
                .map(|(key, value)| Metric::new(key, *value, Unit::Count))
                .collect(),
            focus: Some("synthetic".into()),
        }
    }

    fn live(module: ModuleId, metrics: &[(&'static str, f64)]) -> StatusCard {
        card(module, Freshness::Live, metrics)
    }

    fn kinds(cards: &[StatusCard]) -> Vec<TodayKind> {
        top_three(cards).into_iter().map(|i| i.kind).collect()
    }

    #[test]
    fn urgent_items_come_first_and_the_list_stops_at_three() {
        let cards = [
            live(
                ModuleId::Workstation,
                &[("disk_free_pct", 50.0), ("outdated_packages", 9.0)],
            ),
            live(ModuleId::Learning, &[("due_now", 4.0)]),
            live(ModuleId::Subscriptions, &[("renewals_7d", 2.0)]),
            live(
                ModuleId::Career,
                &[
                    ("followups_due", 1.0),
                    ("applied_this_week", 0.0),
                    ("weekly_target", 10.0),
                ],
            ),
            live(ModuleId::Security, &[("critical", 1.0), ("high", 5.0)]),
        ];
        assert_eq!(
            kinds(&cards),
            [
                TodayKind::SecurityCritical,
                TodayKind::FollowupsDue,
                TodayKind::RenewalsDue
            ]
        );
    }

    #[test]
    fn interviews_count_once_no_followup_is_overdue() {
        let career = |followups| {
            live(
                ModuleId::Career,
                &[("followups_due", followups), ("interviews", 2.0)],
            )
        };
        let items = top_three(&[career(0.0)]);
        assert_eq!(
            (items[0].kind, items[0].amount),
            (TodayKind::InterviewPrep, 2.0)
        );
        assert_eq!(kinds(&[career(1.0)]), [TodayKind::FollowupsDue]);
    }

    #[test]
    fn dated_bills_come_before_a_weekly_target() {
        let cards = [
            live(
                ModuleId::Career,
                &[("applied_this_week", 0.0), ("weekly_target", 10.0)],
            ),
            live(ModuleId::Subscriptions, &[("renewals_7d", 1.0)]),
            live(ModuleId::AiUsage, &[("peak_used_pct", 98.0)]),
            live(ModuleId::Security, &[("high", 1.0)]),
        ];
        assert_eq!(
            kinds(&cards),
            [
                TodayKind::RenewalsDue,
                TodayKind::QuotaExhausted,
                TodayKind::SecurityHigh
            ]
        );
    }

    #[test]
    fn each_module_appears_once() {
        let cards = [
            live(
                ModuleId::Career,
                &[
                    ("followups_due", 1.0),
                    ("applied_this_week", 0.0),
                    ("weekly_target", 10.0),
                ],
            ),
            live(ModuleId::Security, &[("critical", 1.0), ("high", 5.0)]),
            live(
                ModuleId::Workstation,
                &[("disk_free_pct", 3.0), ("outdated_packages", 9.0)],
            ),
        ];
        assert_eq!(
            kinds(&cards),
            [
                TodayKind::SecurityCritical,
                TodayKind::FollowupsDue,
                TodayKind::DiskLow
            ]
        );
    }

    #[test]
    fn application_gap_is_what_is_left_this_week() {
        let items = top_three(&[live(
            ModuleId::Career,
            &[
                ("followups_due", 0.0),
                ("applied_this_week", 7.0),
                ("weekly_target", 10.0),
            ],
        )]);
        assert_eq!(items[0].kind, TodayKind::ApplicationGap);
        assert_eq!(items[0].amount, 3.0);
        let done = live(
            ModuleId::Career,
            &[("applied_this_week", 12.0), ("weekly_target", 10.0)],
        );
        assert!(top_three(&[done]).is_empty());
    }

    #[test]
    fn old_or_missing_data_creates_no_task() {
        for freshness in [Freshness::Stale, Freshness::Offline, Freshness::Planned] {
            let cards = [
                card(ModuleId::Career, freshness, &[("followups_due", 9.0)]),
                card(ModuleId::AiUsage, freshness, &[("peak_used_pct", 100.0)]),
            ];
            assert!(top_three(&cards).is_empty(), "{freshness:?}");
        }
    }

    #[test]
    fn old_security_scan_suggests_a_new_one() {
        let items = top_three(&[card(
            ModuleId::Security,
            Freshness::Stale,
            &[("critical", 4.0)],
        )]);
        assert_eq!(items[0].kind, TodayKind::SecurityScanStale);
        assert_eq!(items[0].action_id, Some("security.rescan"));
        let offline = card(ModuleId::Security, Freshness::Offline, &[]);
        assert!(top_three(&[offline]).is_empty());
    }

    #[test]
    fn patch_is_offered_only_when_there_is_something_to_patch() {
        let without = live(ModuleId::Security, &[("critical", 1.0), ("patchable", 0.0)]);
        assert_eq!(top_three(&[without])[0].action_id, None);
        let with = live(ModuleId::Security, &[("critical", 1.0), ("patchable", 2.0)]);
        assert_eq!(top_three(&[with])[0].action_id, Some("security.patch"));
    }

    #[test]
    fn budget_alert_follows_security_and_takes_the_subscriptions_slot() {
        let cards = [
            live(ModuleId::Security, &[("critical", 1.0)]),
            live(
                ModuleId::Subscriptions,
                &[("budget_used_pct", 80.0), ("renewals_7d", 2.0)],
            ),
            live(ModuleId::Career, &[("followups_due", 1.0)]),
            live(ModuleId::Learning, &[("due_now", 4.0)]),
        ];
        assert_eq!(
            kinds(&cards),
            [
                TodayKind::SecurityCritical,
                TodayKind::FollowupsDue,
                TodayKind::BudgetAlert
            ]
        );
        let close = live(ModuleId::Subscriptions, &[("budget_used_pct", 79.0)]);
        assert!(top_three(&[close]).is_empty());
        let over = live(ModuleId::Subscriptions, &[("budget_used_pct", 100.1)]);
        assert_eq!(top_three(&[over])[0].kind, TodayKind::BudgetAlert);
        let at_limit = live(ModuleId::Subscriptions, &[("budget_used_pct", 100.0)]);
        assert_eq!(top_three(&[at_limit])[0].kind, TodayKind::BudgetAlert);
    }

    #[test]
    fn quota_item_names_the_agent() {
        let items = top_three(&[live(ModuleId::AiUsage, &[("peak_used_pct", 97.0)])]);
        assert_eq!(items[0].kind, TodayKind::QuotaExhausted);
        assert_eq!(items[0].focus.as_deref(), Some("synthetic"));
        assert!(top_three(&[live(ModuleId::AiUsage, &[("peak_used_pct", 96.9)])]).is_empty());
    }
}
