//! Phase 2 menu bar presence: live tray status lines, once-a-day native
//! notifications for due reviews / unfinished daily quest, and launch at login.

use crate::radar_service;
use chrono::{DateTime, NaiveDate, Timelike, Utc};
use learnforge_core::AppConfig;
use learnforge_storage::{StatusSummary, Store};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry, include_image};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_notification::NotificationExt as _;

/// Daily quest stages (matches `daily_quests.completed_stages` cap).
const QUEST_STAGES: i64 = 3;
/// Review reminders start from this local hour.
const REVIEW_NUDGE_HOUR: u32 = 9;
/// Unfinished-quest reminder fires from this local hour.
const QUEST_NUDGE_HOUR: u32 = 18;
/// How often the background loop refreshes the tray and checks nudges.
const TICK: Duration = Duration::from_secs(5 * 60);

/// Tray "Snooze Radar" duration.
pub const RADAR_SNOOZE_HOURS: f64 = 2.0;

/// Frontend event asking the main window to switch tabs.
pub const NAVIGATE_EVENT: &str = "navigate";

/// Disabled status rows at the top of the tray menu.
pub struct TrayStatus {
    flame: MenuItem<Wry>,
    quest: MenuItem<Wry>,
    reviews: MenuItem<Wry>,
    radar: MenuItem<Wry>,
    radar_status: MenuItem<Wry>,
    radar_toggle: CheckMenuItem<Wry>,
}

/// Tray label for the radar snooze toggle.
pub fn radar_menu_label(snoozed_until: Option<DateTime<Utc>>) -> String {
    match snoozed_until {
        Some(until) => format!(
            "Resume Radar (snoozed until {})",
            until
                .with_timezone(&learnforge_core::local_zone())
                .format("%H:%M")
        ),
        None => "Snooze Radar 2h".to_string(),
    }
}

/// Sets (`Some(hours)`) or clears (`None`) the radar snooze shared with `learnforge watch`.
pub fn set_radar_snooze(hours: Option<f64>) -> Result<Option<DateTime<Utc>>, String> {
    let store = open_store()?;
    match hours {
        Some(h) if h.is_finite() && h > 0.0 && h <= 24.0 * 14.0 => {
            let until = Utc::now() + chrono::Duration::seconds((h * 3600.0).round() as i64);
            store.snooze_radar_until(until).map_err(|e| e.to_string())?;
            Ok(Some(until))
        }
        Some(_) => Err("snooze hours must be between 0 and 336".into()),
        None => {
            store.clear_radar_snooze().map_err(|e| e.to_string())?;
            Ok(None)
        }
    }
}

fn toggle_radar_enabled(app: &AppHandle) {
    let enabled = open_store().and_then(|s| s.radar_enabled().map_err(|e| e.to_string()));
    if let Ok(enabled) = enabled {
        let _ = radar_service::set_enabled(app, !enabled);
    }
    // macOS flips the check mark on click; this puts it back if saving failed.
    refresh_tray(app);
}

fn toggle_radar_snooze(app: &AppHandle) {
    let snoozed = open_store()
        .ok()
        .and_then(|s| s.radar_snoozed_until(Utc::now()).ok().flatten())
        .is_some();
    let _ = set_radar_snooze(if snoozed {
        None
    } else {
        Some(RADAR_SNOOZE_HOURS)
    });
    refresh_tray(app);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nudge {
    pub kind: &'static str,
    pub title: String,
    pub body: String,
}

/// Three glanceable lines: flame/streak, today's quest, reviews due.
pub fn tray_lines(s: &StatusSummary) -> [String; 3] {
    let flame = if s.flame_lit_today {
        format!("🔥 {}-day flame · lit today", s.current_streak)
    } else {
        format!(
            "○ {}-day flame · not lit yet ({} freeze(s))",
            s.current_streak, s.streak_freezes
        )
    };
    let stages = s.today_stages_completed.clamp(0, QUEST_STAGES);
    let quest = format!(
        "🎯 Today's quest {stages}/{QUEST_STAGES} · {} XP total",
        s.total_xp
    );
    let reviews = match s.due_now {
        0 => format!("✅ No reviews due · {} this week", s.due_within_7_days),
        n => format!("🧠 {n} review(s) due now"),
    };
    [flame, quest, reviews]
}

/// Which nudges are eligible at local `hour` (dedup per day happens in storage).
pub fn eligible_nudges(s: &StatusSummary, hour: u32) -> Vec<Nudge> {
    let mut out = Vec::new();
    if hour >= REVIEW_NUDGE_HOUR && s.due_now > 0 {
        out.push(Nudge {
            kind: "reviews_due",
            title: "HengentOS · Reviews due".into(),
            body: format!(
                "{} concept card(s) are ready for active recall. 30 seconds each keeps them.",
                s.due_now
            ),
        });
    }
    let stages = s.today_stages_completed.clamp(0, QUEST_STAGES);
    if hour >= QUEST_NUDGE_HOUR && stages < QUEST_STAGES {
        let flame = if s.flame_lit_today {
            String::new()
        } else {
            format!(" Your {}-day flame isn't lit yet.", s.current_streak)
        };
        out.push(Nudge {
            kind: "quest_nudge",
            title: "HengentOS · Daily quest".into(),
            body: format!(
                "{stages}/{QUEST_STAGES} stages done today.{flame} One 5-minute quiz finishes the next stage."
            ),
        });
    }
    out
}

fn open_store() -> Result<Store, String> {
    let cfg: AppConfig = crate::load_config()?;
    Store::open(&cfg.db_path()).map_err(|e| e.to_string())
}

fn show_main(app: &AppHandle, tab: Option<&str>) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
    if let Some(tab) = tab {
        let _ = app.emit_to("main", NAVIGATE_EVENT, tab);
    }
}

/// Re-reads status from SQLite and updates the tray rows. Cheap; safe to call
/// after any command that changes XP, stages, reviews or the flame.
pub fn refresh_tray(app: &AppHandle) {
    let Some(rows) = app.try_state::<TrayStatus>() else {
        return;
    };
    let Ok(store) = open_store() else { return };
    let Ok(status) = store.status_summary() else {
        return;
    };
    let [flame, quest, reviews] = tray_lines(&status);
    let _ = rows.flame.set_text(flame);
    let _ = rows.quest.set_text(quest);
    let _ = rows.reviews.set_text(reviews);
    let snoozed = store.radar_snoozed_until(Utc::now()).ok().flatten();
    let _ = rows.radar.set_text(radar_menu_label(snoozed));
    if let Ok(radar) = radar_service::current_status(app, &store) {
        let _ = rows.radar_status.set_text(radar.tray_line());
        let on = radar.state != "off";
        let _ = rows.radar_toggle.set_checked(on);
        let _ = rows.radar.set_enabled(on);
        let _ = app.emit(radar_service::CHANGED_EVENT, ());
    }
    if let Some(tray) = app.tray_by_id("main") {
        let tip = if status.due_now > 0 {
            format!("HengentOS · {} review(s) due", status.due_now)
        } else {
            "HengentOS".to_string()
        };
        let _ = tray.set_tooltip(Some(tip));
    }
}

fn send_due_nudges(app: &AppHandle) {
    let Ok(store) = open_store() else { return };
    let Ok(status) = store.status_summary() else {
        return;
    };
    let now = Utc::now().with_timezone(&learnforge_core::local_zone());
    let today: NaiveDate = now.date_naive();
    for nudge in eligible_nudges(&status, now.hour()) {
        // Claim first so a failing notifier can never turn into a spam loop.
        if store
            .claim_notification_on(nudge.kind, today)
            .unwrap_or(false)
        {
            let _ = app
                .notification()
                .builder()
                .title(&nudge.title)
                .body(&nudge.body)
                .show();
        }
    }
}

/// Builds the tray (status rows + actions) and starts the background tick.
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let handle = app;
    let flame = MenuItem::with_id(handle, "status_flame", "…", false, None::<&str>)?;
    let quest = MenuItem::with_id(handle, "status_quest", "…", false, None::<&str>)?;
    let reviews = MenuItem::with_id(handle, "status_reviews", "…", false, None::<&str>)?;
    let radar_status =
        MenuItem::with_id(handle, "status_radar", "📡 Radar: …", false, None::<&str>)?;
    let radar_toggle = CheckMenuItem::with_id(
        handle,
        "radar_toggle",
        "Project Radar",
        true,
        true,
        None::<&str>,
    )?;
    let start_quest =
        MenuItem::with_id(handle, "quest", "Start Today's Quest", true, None::<&str>)?;
    let review_now = MenuItem::with_id(handle, "reviews", "Review Due Cards", true, None::<&str>)?;
    let radar = MenuItem::with_id(
        handle,
        "radar_snooze",
        radar_menu_label(None),
        true,
        None::<&str>,
    )?;
    let show = MenuItem::with_id(handle, "show", "Open HengentOS", true, None::<&str>)?;
    let autostart_on = handle.autolaunch().is_enabled().unwrap_or(false);
    let autostart = CheckMenuItem::with_id(
        handle,
        "autostart",
        "Launch at Login",
        true,
        autostart_on,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(handle, "quit", "Quit HengentOS", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(handle)?;
    let sep2 = PredefinedMenuItem::separator(handle)?;
    let menu = Menu::with_items(
        handle,
        &[
            &flame,
            &quest,
            &reviews,
            &radar_status,
            &sep1,
            &start_quest,
            &review_now,
            &radar_toggle,
            &radar,
            &show,
            &sep2,
            &autostart,
            &quit,
        ],
    )?;

    let autostart_item = autostart.clone();
    TrayIconBuilder::with_id("main")
        .icon_templated(include_image!("icons/tray-icon.png"))
        .tooltip("HengentOS")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "show" => show_main(app, None),
            "quest" | "reviews" => show_main(app, Some("quest")),
            "radar_toggle" => toggle_radar_enabled(app),
            "radar_snooze" => toggle_radar_snooze(app),
            "autostart" => {
                let launcher = app.autolaunch();
                let enabled = launcher.is_enabled().unwrap_or(false);
                let result = if enabled {
                    launcher.disable()
                } else {
                    launcher.enable()
                };
                let now_on = launcher.is_enabled().unwrap_or(!enabled && result.is_ok());
                let _ = autostart_item.set_checked(now_on);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle(), None);
            }
        })
        .build(app)?;

    app.manage(TrayStatus {
        flame,
        quest,
        reviews,
        radar,
        radar_status,
        radar_toggle,
    });
    refresh_tray(handle);

    let bg = handle.clone();
    std::thread::spawn(move || {
        loop {
            refresh_tray(&bg);
            send_due_nudges(&bg);
            std::thread::sleep(TICK);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(stages: i64, due_now: i64, lit: bool) -> StatusSummary {
        StatusSummary {
            total_concepts: 4,
            total_quizzes: 4,
            due_now,
            due_within_7_days: due_now + 2,
            total_xp: 320,
            current_streak: 5,
            today_stages_completed: stages,
            streak_freezes: 1,
            flame_lit_today: lit,
            builder_xp: 0,
            repo_applies: 0,
            slop_blocked_today: 0,
        }
    }

    #[test]
    fn tray_lines_show_flame_quest_and_reviews() {
        let [flame, quest, reviews] = tray_lines(&status(2, 3, true));
        assert_eq!(flame, "🔥 5-day flame · lit today");
        assert_eq!(quest, "🎯 Today's quest 2/3 · 320 XP total");
        assert_eq!(reviews, "🧠 3 review(s) due now");

        let [flame, _, reviews] = tray_lines(&status(0, 0, false));
        assert!(flame.starts_with("○ 5-day flame · not lit yet"));
        assert_eq!(reviews, "✅ No reviews due · 2 this week");
    }

    #[test]
    fn radar_menu_label_toggles_between_snooze_and_resume() {
        assert_eq!(radar_menu_label(None), "Snooze Radar 2h");
        let until = Utc::now() + chrono::Duration::hours(2);
        let label = radar_menu_label(Some(until));
        assert!(label.starts_with("Resume Radar (snoozed until "), "{label}");
        assert!(
            label.contains(
                &until
                    .with_timezone(&learnforge_core::local_zone())
                    .format("%H:%M")
                    .to_string()
            )
        );
    }

    #[test]
    fn nudges_respect_hours_and_completion() {
        // Too early for anything.
        assert!(eligible_nudges(&status(0, 3, false), 8).is_empty());
        // Morning: only the review reminder.
        let kinds: Vec<_> = eligible_nudges(&status(0, 3, false), 9)
            .into_iter()
            .map(|n| n.kind)
            .collect();
        assert_eq!(kinds, vec!["reviews_due"]);
        // Evening with unfinished quest and due reviews: both.
        let evening = eligible_nudges(&status(1, 2, false), 19);
        assert_eq!(evening.len(), 2);
        assert!(evening[1].body.contains("1/3 stages"));
        assert!(evening[1].body.contains("5-day flame"));
        // Quest done and nothing due: silent.
        assert!(eligible_nudges(&status(3, 0, true), 21).is_empty());
    }
}
