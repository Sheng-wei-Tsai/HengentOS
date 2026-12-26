//! Resource counters stay inside the foreground desktop window.
use crate::resources;
use tauri::WebviewWindow;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub(crate) fn visible(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main"
        && window.is_visible().unwrap_or(false)
        && !window.is_minimized().unwrap_or(true)
    {
        Ok(())
    } else {
        Err("not_visible".into())
    }
}

#[tauri::command]
pub async fn resource_snapshot(window: WebviewWindow) -> Result<resources::Snapshot, String> {
    visible(&window)?;
    tauri::async_runtime::spawn_blocking(resources::snapshot)
        .await
        .map_err(|_| "sample_failed")?
}

#[tauri::command]
pub async fn confirm_resource_stop(
    window: WebviewWindow,
    pid: i32,
    started: String,
    lang: String,
) -> Result<bool, String> {
    visible(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let label = resources::stop_target(pid, &started)?;
        let (title, message, ok, cancel) = if lang == "zh" {
            (
                "要求結束這個程序？",
                format!("{label} · PID {pid}\n\n只會向這個程序送出結束要求。進行中的工作可能中斷，未儲存的資料可能遺失。"),
                "要求結束",
                "取消",
            )
        } else {
            (
                "Request this process to quit?",
                format!("{label} · PID {pid}\n\nOnly this process will receive a termination request. Running work may be interrupted and unsaved changes may be lost."),
                "Request quit",
                "Cancel",
            )
        };
        let approved = window
            .dialog()
            .message(message)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(ok.into(), cancel.into()))
            .blocking_show();
        if approved {
            visible(&window)?;
            resources::request_stop(pid, &started)?;
        }
        Ok(approved)
    })
    .await
    .map_err(|_| "dialog_failed")?
}

#[tauri::command]
pub async fn open_activity_monitor(window: WebviewWindow) -> Result<(), String> {
    visible(&window)?;
    tauri::async_runtime::spawn_blocking(|| {
        std::process::Command::new("/usr/bin/open")
            .arg("/System/Applications/Utilities/Activity Monitor.app")
            .status()
            .ok()
            .filter(|s| s.success())
            .map(|_| ())
            .ok_or_else(|| "open_failed".to_string())
    })
    .await
    .map_err(|_| "open_failed")?
}
