//! Finds "where did I leave off" and "what is next" in the notes a repo
//! already has, so nobody has to keep a second list.

use crate::redact::redact_output;
use chrono::NaiveDate;
use serde::Serialize;
use std::path::Path;

const MAX_NOTE_CHARS: usize = 140;

/// Lines local tools write by themselves. They say nothing about the work.
const FILLER: [&str; 5] = [
    "auto-saved on",
    "verify with local lint",
    "review shipped features above",
    "pick the next",
    "continue cleanly in fresh",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Handoff {
    pub phase: Option<String>,
    pub updated: Option<NaiveDate>,
    /// Newest first, with its date if the line has one.
    pub shipped: Vec<(Option<NaiveDate>, String)>,
    pub next: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// One line of someone's notes, made short and safe to show on this Mac:
/// no home path, email address or key. `None` if nothing useful is left.
pub(crate) fn clean(raw: &str, home: &Path) -> Option<String> {
    let text = strip_marker(raw).replace("**", "").replace(['`', '✅'], "");
    let text = text.trim();
    let text = text.split(" (Proof:").next().unwrap_or(text);
    let text = text.split_once(": ").map_or(text, |(first, rest)| {
        // `2026-12-19: Feature` already carries its date elsewhere.
        if first.parse::<NaiveDate>().is_ok() {
            rest
        } else {
            text
        }
    });
    let text = redact_output(text, home);
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > MAX_NOTE_CHARS {
        text = text.chars().take(MAX_NOTE_CHARS - 1).collect();
        text.push('…');
    }
    text.chars().any(char::is_alphanumeric).then_some(text)
}

/// Drops a leading `-`, `*`, `1.` or checkbox.
fn strip_marker(line: &str) -> &str {
    let line = line.trim();
    let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let line = match digits.strip_prefix(". ") {
        Some(rest) if digits.len() < line.len() => rest,
        _ => line
            .strip_prefix("- ")
            .or(line.strip_prefix("* "))
            .unwrap_or(line),
    };
    let line = line.trim_start();
    ["[ ] ", "[x] ", "[X] "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark))
        .unwrap_or(line)
}

pub(crate) fn is_filler(text: &str) -> bool {
    let text = text.to_lowercase();
    FILLER.iter().any(|filler| text.contains(filler))
}

/// The first `YYYY-MM-DD` in a line.
fn find_date(line: &str) -> Option<NaiveDate> {
    line.char_indices()
        .filter(|(_, c)| c.is_ascii_digit())
        .find_map(|(at, _)| line.get(at..at + 10)?.parse().ok())
}

/// Lines outside code blocks.
fn prose(text: &str) -> impl Iterator<Item = &str> {
    let mut in_code = false;
    text.lines().filter(move |line| {
        let is_fence = line.trim_start().starts_with("```");
        in_code ^= is_fence;
        !in_code && !is_fence
    })
}

pub(crate) fn parse_handoff(text: &str, home: &Path) -> Handoff {
    let mut handoff = Handoff::default();
    let mut section = "";
    for line in prose(text) {
        if let Some(heading) = line.strip_prefix("## ") {
            section = heading;
            continue;
        }
        let is_item = line.trim_start().starts_with(['-', '*', '1', '2', '3']);
        if line.starts_with("# ") || line.contains("**Last Updated**") {
            handoff.updated = handoff.updated.or(find_date(line));
        } else if let Some((_, phase)) = line.split_once("**Current Phase**:") {
            handoff.phase = clean(phase, home);
        } else if is_item && section.starts_with("Shipped Features") {
            let item = clean(line, home).map(|text| (find_date(line), text));
            handoff.shipped.extend(item);
        } else if is_item
            && (section.starts_with("Immediate Next Action")
                || section.starts_with("Next Scoped Ticket"))
        {
            handoff
                .next
                .extend(clean(line, home).filter(|text| !is_filler(text)));
        }
    }
    handoff
}

/// Ticked and all checkboxes, and the first open one.
pub(crate) fn checkboxes(text: &str, home: &Path) -> (Progress, Option<String>) {
    let mut progress = Progress { done: 0, total: 0 };
    let mut next = None;
    for line in prose(text) {
        let item = line.trim_start();
        let Some(item) = item.strip_prefix("- ").or(item.strip_prefix("* ")) else {
            continue;
        };
        if item.starts_with("[x] ") || item.starts_with("[X] ") {
            progress.done += 1;
        } else if item.starts_with("[ ] ") {
            next = next.or_else(|| clean(line, home));
        } else {
            continue;
        }
        progress.total += 1;
    }
    (progress, next)
}

/// Finds the numbered lesson that `last_work` is about.
/// Returns its place in `names`, which must be sorted.
pub(crate) fn match_chapter(names: &[String], last_work: &str) -> Option<usize> {
    let work = words(last_work);
    let shared = |name: &String| {
        let mut name = words(name);
        name.sort();
        name.dedup();
        name.iter().filter(|word| work.contains(word)).count()
    };
    let best = names.iter().map(shared).max().filter(|best| *best >= 2)?;
    let mut fits = (0..names.len()).filter(|at| shared(&names[*at]) == best);
    let first = fits.next();
    first.filter(|_| fits.next().is_none())
}

/// `02-Tool-Calling.md` becomes `2 · Tool Calling`. `None` without a number.
pub(crate) fn chapter_title(file_name: &str) -> Option<String> {
    let rest = file_name.trim_start_matches(|c: char| c.is_ascii_digit());
    let number = &file_name[..file_name.len() - rest.len()];
    if !(1..=3).contains(&number.len()) {
        return None;
    }
    let name = rest.strip_prefix(['-', '_', '.', ' '])?;
    let name = [".md", ".mdx", ".txt", ".ipynb"]
        .iter()
        .find_map(|ending| name.strip_suffix(ending))
        .unwrap_or(name);
    let name = name.replace(['-', '_'], " ");
    let number: u16 = number.parse().ok()?;
    Some(format!("{number} · {}", name.trim()))
}

/// Lower-case words of at least three letters, without the most common ones.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3)
        .map(str::to_lowercase)
        .filter(|word| !["the", "and", "for", "with"].contains(&word.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> &'static Path {
        Path::new("/Users/fakeuser")
    }

    fn day(text: &str) -> Option<NaiveDate> {
        Some(text.parse().unwrap())
    }

    #[test]
    fn agentos_handoff_gives_phase_shipped_and_next() {
        let handoff = parse_handoff(
            "# HANDOFF.md — app\n\n- **Last Updated**: 2026-12-20\n- **Current Phase**: Phase 5\n\n\
             ## Shipped Features (AgentOS Log)\n\
             - ✅ **2026-12-19**: Weekly **report** export (Proof: PR #27 abc1234, 62 pass)\n\
             - ✅ **2026-12-17**: Older thing\n\n\
             ## Immediate Next Actions (For Next Session)\n1. Build the import screen\n2. Then tests\n",
            home(),
        );
        assert_eq!(handoff.phase.as_deref(), Some("Phase 5"));
        assert_eq!(handoff.updated, day("2026-12-20"));
        assert_eq!(
            handoff.shipped[0],
            (day("2026-12-19"), "Weekly report export".to_string())
        );
        assert_eq!(handoff.next, ["Build the import screen", "Then tests"]);
    }

    #[test]
    fn auto_saved_handoff_has_no_next_action() {
        let handoff = parse_handoff(
            "# HANDOFF — app (2026-12-18 18:28)\n\n- **Branch**: `main` @ `abc1234`\n\n\
             ## Recent Commits\n```text\nabc1234 feat: x\n```\n\n## Next Scoped Ticket\n\
             - Auto-saved on Dumb Zone alert; continue cleanly in fresh Orca tab\n\
             - Verify with local lint/tests before handoff; single reviewer inspects `git diff`\n",
            home(),
        );
        assert_eq!(handoff.next, Vec::<String>::new());
        assert_eq!(handoff.phase, None, "a branch name is not a phase");
        assert_eq!(handoff.updated, day("2026-12-18"));
    }

    #[test]
    fn notes_are_short_and_hold_no_personal_data() {
        assert_eq!(
            clean(
                "- `Ask` fake.person@example.com about /Users/fakeuser/app",
                home()
            )
            .as_deref(),
            Some("Ask [email] about ~/app")
        );
        assert_eq!(
            clean("use sk-ant-fake000", home()).as_deref(),
            Some("use [redacted]")
        );
        let long = clean(&"字".repeat(500), home()).unwrap();
        assert_eq!(long.chars().count(), MAX_NOTE_CHARS);
        assert!(long.ends_with('…'));
        assert_eq!(clean(" - ** ", home()), None);
    }

    #[test]
    fn first_open_checkbox_is_next() {
        let (progress, next) = checkboxes(
            "# Plan\n- [x] Schema\n  * [X] Import\n- [ ] Export to CSV\n- [ ] Docs\n- not a box\n\
             ```\n- [ ] example in code\n```\n",
            home(),
        );
        assert_eq!(progress, Progress { done: 2, total: 4 });
        assert_eq!(next.as_deref(), Some("Export to CSV"));
        assert_eq!(checkboxes("no boxes", home()).0.total, 0);
    }

    fn lessons() -> Vec<String> {
        [
            "01-Intro-to-Agents.md",
            "02-Tool-Calling.md",
            "03-Single-Turn-Evals.md",
            "04-The-Agent-Loop.md",
            "05-Multi-turn-Evals.md",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn last_commit_finds_its_lesson() {
        assert_eq!(match_chapter(&lessons(), "calling a tool"), Some(1));
        assert_eq!(match_chapter(&lessons(), "finish agent loop"), Some(3));
        // One shared word is not enough to name a lesson.
        assert_eq!(match_chapter(&lessons(), "fix the turn counter"), None);
        // Two lessons fit equally well, so neither is claimed.
        assert_eq!(match_chapter(&lessons(), "turn evals"), None);
        assert_eq!(match_chapter(&[], "calling a tool"), None);
    }

    #[test]
    fn lesson_titles_keep_their_number() {
        assert_eq!(
            chapter_title("02-Tool-Calling.md").as_deref(),
            Some("2 · Tool Calling")
        );
        assert_eq!(chapter_title("10_grid").as_deref(), Some("10 · grid"));
        assert_eq!(chapter_title("README.md"), None);
        assert_eq!(chapter_title("2026-12-20.md"), None);
    }
}
