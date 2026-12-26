//! The question the app asks outside its web view before an action runs.
//!
//! The gate builds the request from the plan it just recomputed, so the web
//! view can't change what the question says. The desktop app shows it as a
//! native macOS dialog; a click inside the web view can't answer it.

use crate::catalog::Effect;
use crate::plan::{Undo, UndoKind};
use serde::Serialize;

/// Plan lines shown in the dialog. The full plan is in the app's preview.
const PLAN_LINES: usize = 12;
const LINE_CHARS: usize = 160;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfirmRequest {
    pub action_id: String,
    pub effect: Effect,
    /// Redacted, one command per line.
    pub command: String,
    pub undo: Undo,
    /// Redacted dry-run lines.
    pub plan: Vec<String>,
    pub truncated: bool,
}

/// Asks the user. Must answer `false` when no one can answer.
pub trait Confirm: Send + Sync {
    fn confirm(&self, request: &ConfirmRequest) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Zh,
}

impl Lang {
    /// Anything but Chinese gets English.
    pub fn parse(code: Option<&str>) -> Self {
        match code {
            Some(code) if code.starts_with("zh") => Self::Zh,
            _ => Self::En,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfirmText {
    pub title: String,
    pub body: String,
    pub ok: String,
    pub cancel: String,
}

pub fn confirm_text(request: &ConfirmRequest, lang: Lang) -> ConfirmText {
    let zh = lang == Lang::Zh;
    let pick = |en: &'static str, zh_text: &'static str| if zh { zh_text } else { en };
    let permanent = request.undo.kind == UndoKind::Permanent;

    let mut body = Vec::new();
    if permanent {
        body.push(pick("This can't be undone.", "這個操作無法復原。").to_string());
    }
    body.push(effect_text(request.effect, zh).to_string());
    body.push(format!(
        "{}{}",
        pick("Action: ", "操作："),
        request.action_id
    ));
    body.push(String::new());
    body.push(pick("Runs:", "會執行：").to_string());
    body.extend(request.command.lines().map(shorten));

    if !request.plan.is_empty() {
        body.push(String::new());
        body.push(pick("Preview:", "預覽：").to_string());
        body.extend(
            request
                .plan
                .iter()
                .take(PLAN_LINES)
                .map(|line| shorten(line)),
        );
        let hidden = request.plan.len().saturating_sub(PLAN_LINES);
        if hidden > 0 || request.truncated {
            body.push(pick("… more in the app", "…其餘內容請看 App").to_string());
        }
    }

    body.push(String::new());
    let mut undo = undo_text(request.undo.kind, zh).to_string();
    if let Some(command) = &request.undo.command {
        undo.push(' ');
        undo.push_str(&shorten(command));
    }
    body.push(undo);

    ConfirmText {
        title: pick("Run this action?", "要執行這個操作嗎？").to_string(),
        body: body.join("\n"),
        ok: if permanent {
            pick("Delete for good", "永久刪除")
        } else {
            pick("Run", "執行")
        }
        .to_string(),
        cancel: pick("Cancel", "取消").to_string(),
    }
}

fn shorten(line: &str) -> String {
    if line.chars().count() <= LINE_CHARS {
        return line.to_string();
    }
    let mut short: String = line.chars().take(LINE_CHARS - 1).collect();
    short.push('…');
    short
}

fn effect_text(effect: Effect, zh: bool) -> &'static str {
    match (effect, zh) {
        (Effect::RefreshesData, false) => "Reads only.",
        (Effect::RefreshesData, true) => "只讀取資料。",
        (Effect::ChangesSoftware, false) => "Changes installed software.",
        (Effect::ChangesSoftware, true) => "會變更已安裝的軟體。",
        (Effect::DeletesCache, false) => "Deletes cached files.",
        (Effect::DeletesCache, true) => "會刪除快取檔。",
        (Effect::DeletesFiles, false) => "Deletes files for good.",
        (Effect::DeletesFiles, true) => "會永久刪除檔案。",
        (Effect::ChangesService, false) => "Starts or stops something on this Mac.",
        (Effect::ChangesService, true) => "會啟動或停止這台 Mac 上的程式。",
        (Effect::SendsToRemote, false) => "Sends commits to GitHub.",
        (Effect::SendsToRemote, true) => "會把 commit 送到 GitHub。",
        (Effect::ChangesRepo, false) => "Changes the main branch of a repo on this Mac.",
        (Effect::ChangesRepo, true) => "會變更這台 Mac 上某個 repo 的主分支。",
    }
}

fn undo_text(kind: UndoKind, zh: bool) -> &'static str {
    match (kind, zh) {
        (UndoKind::NotNeeded, false) => "Nothing to undo.",
        (UndoKind::NotNeeded, true) => "不需要復原。",
        (UndoKind::RunCommand, false) => "To undo it, run:",
        (UndoKind::RunCommand, true) => "要復原，請執行：",
        (UndoKind::DownloadsAgain, false) => "No undo needed. Tools download these files again.",
        (UndoKind::DownloadsAgain, true) => "不需要復原，工具需要時會重新下載。",
        (UndoKind::ReinstallOlder, false) => "To undo it, install the older version again by hand.",
        (UndoKind::ReinstallOlder, true) => "要復原，請手動重新安裝舊版本。",
        (UndoKind::Published, false) => "Can't be fully undone. Others may already have it.",
        (UndoKind::Published, true) => "無法完全復原，別人可能已經取得送出的內容。",
        (UndoKind::Permanent, false) => "Can't be undone.",
        (UndoKind::Permanent, true) => "無法復原。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(undo: UndoKind) -> ConfirmRequest {
        ConfirmRequest {
            action_id: "workstation.upgrade".into(),
            effect: Effect::ChangesSoftware,
            command: "/synthetic/bin/mac-sentinel upgrade".into(),
            undo: undo.into(),
            plan: vec!["dry-run: formulae jq".into()],
            truncated: false,
        }
    }

    #[test]
    fn dialog_shows_the_exact_command_and_how_to_undo() {
        let text = confirm_text(&request(UndoKind::ReinstallOlder), Lang::En);
        assert_eq!(text.title, "Run this action?");
        assert_eq!(text.ok, "Run");
        assert!(text.body.contains("Changes installed software."));
        assert!(text.body.contains("Action: workstation.upgrade"));
        assert!(text.body.contains("/synthetic/bin/mac-sentinel upgrade"));
        assert!(text.body.contains("dry-run: formulae jq"));
        assert!(
            text.body
                .ends_with("install the older version again by hand.")
        );
    }

    #[test]
    fn permanent_deletion_says_so_first_and_on_the_button() {
        let mut req = request(UndoKind::Permanent);
        req.effect = Effect::DeletesFiles;
        let text = confirm_text(&req, Lang::En);
        assert!(text.body.starts_with("This can't be undone."));
        assert_eq!(text.ok, "Delete for good");
        let zh = confirm_text(&req, Lang::Zh);
        assert!(zh.body.starts_with("這個操作無法復原。"));
        assert_eq!(zh.ok, "永久刪除");
    }

    #[test]
    fn undo_command_is_shown() {
        let mut req = request(UndoKind::RunCommand);
        req.undo.command = Some("git revert -m 1 abc123".into());
        let text = confirm_text(&req, Lang::En);
        assert!(
            text.body
                .ends_with("To undo it, run: git revert -m 1 abc123")
        );
    }

    #[test]
    fn long_plans_and_lines_are_cut_short() {
        let mut req = request(UndoKind::DownloadsAgain);
        req.plan = (0..40).map(|i| format!("line {i}")).collect();
        req.command = "x".repeat(500);
        let text = confirm_text(&req, Lang::En);
        assert!(text.body.contains("line 11"));
        assert!(!text.body.contains("line 12"));
        assert!(text.body.contains("… more in the app"));
        assert!(
            text.body
                .lines()
                .all(|line| line.chars().count() <= LINE_CHARS)
        );
    }

    #[test]
    fn chinese_is_used_only_when_asked_for() {
        assert_eq!(Lang::parse(Some("zh")), Lang::Zh);
        assert_eq!(Lang::parse(Some("zh-TW")), Lang::Zh);
        for code in [None, Some("en"), Some(""), Some("fr")] {
            assert_eq!(Lang::parse(code), Lang::En);
        }
        let zh = confirm_text(&request(UndoKind::NotNeeded), Lang::Zh);
        assert_eq!(
            (zh.title.as_str(), zh.ok.as_str()),
            ("要執行這個操作嗎？", "執行")
        );
        assert!(zh.body.contains("會執行：") && zh.body.contains("操作：workstation.upgrade"));
    }
}
