//! Read-only login agent helper. The caller handles quiet hours, delivery and
//! marking a notification key as delivered only after a successful send.
use hengentos_control::renewals;
use learnforge_core::{AppPaths, unix_seconds_now};
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return ExitCode::FAILURE;
    };
    let Some(json) = renewals::notifications(&AppPaths::new(home), unix_seconds_now())
        .ok()
        .and_then(|rows| serde_json::to_string(&rows).ok())
    else {
        eprintln!("Renewal data unavailable");
        return ExitCode::FAILURE;
    };
    println!("{json}");
    ExitCode::SUCCESS
}
