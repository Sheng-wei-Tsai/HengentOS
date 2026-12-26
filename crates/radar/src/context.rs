//! Local project context extraction. Everything here stays on this Mac: the
//! context is only ever handed to SQLite FTS or a loopback Ollama embedder.

use crate::gate::branch_from_head;
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

const IGNORED_SEGMENTS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".venv",
    "data",
    "__pycache__",
];

const WATCHED_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "py", "go", "sql", "md", "toml", "json", "lua",
];

const STOP_WORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "from",
    "import",
    "export",
    "const",
    "return",
    "function",
    "async",
    "await",
    "pub",
    "fn",
    "let",
    "mut",
    "impl",
    "struct",
    "enum",
    "match",
    "use",
    "true",
    "false",
    "null",
    "undefined",
    "class",
    "interface",
    "type",
    "src",
    "index",
    "main",
    "lib",
    "mod",
    "test",
    "tests",
    "string",
    "number",
    "bool",
    "void",
    "self",
    "this",
    "feature",
    "feat",
    "fix",
    "chore",
    "refs",
    "heads",
];

const MAX_KEYWORDS: usize = 12;
const SNIPPET_CHARS: usize = 1500;

/// What the radar knows about the moment that triggered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectContext {
    pub project_name: String,
    /// Relative file, or `branch:<name>` for a branch switch.
    pub file_context: String,
    pub keywords: Vec<String>,
    /// Short local snippet (never sent to a cloud API).
    pub snippet: String,
}

impl ProjectContext {
    /// Text embedded by the local model for this context.
    pub fn embed_text(&self) -> String {
        let text = format!(
            "{} {}\n{}\n{}",
            self.project_name,
            self.file_context,
            self.keywords.join(" "),
            self.snippet
        );
        text.chars().take(2000).collect()
    }
}

/// Cheap path filter (no I/O): inside `projects_dir`, not in ignored/hidden dirs,
/// watched extension.
pub fn is_watchable_path(projects_dir: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(projects_dir) else {
        return false;
    };
    for comp in rel.components() {
        let name = comp.as_os_str().to_string_lossy();
        if IGNORED_SEGMENTS.contains(&name.as_ref()) || name.starts_with('.') {
            return false;
        }
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    WATCHED_EXTENSIONS.contains(&ext.as_str())
}

/// [`is_watchable_path`] plus "is an existing regular file".
pub fn should_inspect_path(projects_dir: &Path, path: &Path) -> bool {
    is_watchable_path(projects_dir, path) && path.is_file()
}

/// Lowercased identifier tokens (camelCase/snake_case split), stop words removed.
pub fn tokenize(text: &str) -> Vec<String> {
    let stop: HashSet<&str> = STOP_WORDS.iter().copied().collect();
    let mut out = Vec::new();
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        for part in split_camel_case(raw) {
            let lower = part.to_ascii_lowercase();
            if lower.len() < 4 || lower.len() > 32 || stop.contains(lower.as_str()) {
                continue;
            }
            if lower.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            out.push(lower);
        }
    }
    out
}

fn top_keywords(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    tokenize(text)
        .into_iter()
        .filter(|k| seen.insert(k.clone()))
        .take(MAX_KEYWORDS)
        .collect()
}

fn split_camel_case(token: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    for ch in token.chars() {
        if ch.is_ascii_uppercase()
            && !cur.is_empty()
            && cur.chars().last().is_some_and(|p| p.is_ascii_lowercase())
        {
            parts.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

/// Extracts project name, relative file path, and domain keywords from a local file.
pub fn extract_file_context(projects_dir: &Path, path: &Path) -> Option<ProjectContext> {
    let rel = path.strip_prefix(projects_dir).ok()?;
    let project_name = rel
        .components()
        .next()?
        .as_os_str()
        .to_string_lossy()
        .to_string();
    let rel_file = rel.to_string_lossy().to_string();
    let content = std::fs::read_to_string(path).unwrap_or_default();
    let snippet: String = content.chars().take(SNIPPET_CHARS).collect();
    let keywords = top_keywords(&format!(
        "{rel_file} {}",
        content.chars().take(4096).collect::<String>()
    ));
    if keywords.is_empty() {
        return None;
    }
    Some(ProjectContext {
        project_name,
        file_context: rel_file,
        keywords,
        snippet,
    })
}

/// Context for a branch switch: branch name + files touched by the new HEAD commit.
pub fn extract_branch_context(
    projects_dir: &Path,
    project_dir: &Path,
    head: &str,
) -> Option<ProjectContext> {
    let project_name = project_dir
        .strip_prefix(projects_dir)
        .ok()?
        .components()
        .next()?
        .as_os_str()
        .to_string_lossy()
        .to_string();
    let branch = branch_from_head(head);

    let mut text = branch.replace(['/', '-', '_'], " ");
    let mut snippet = String::new();
    let changed = Command::new("git")
        .arg("-C")
        .arg(project_dir)
        .args(["show", "--name-only", "--format=", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    for rel in changed.lines().take(20) {
        let path = project_dir.join(rel.trim());
        if !should_inspect_path(projects_dir, &path) {
            continue;
        }
        text.push(' ');
        text.push_str(rel);
        if snippet.len() < SNIPPET_CHARS
            && let Ok(content) = std::fs::read_to_string(&path)
        {
            let take = SNIPPET_CHARS.saturating_sub(snippet.len());
            snippet.extend(content.chars().take(take));
            text.push(' ');
            text.extend(content.chars().take(2048));
        }
    }

    let keywords = top_keywords(&text);
    if keywords.is_empty() {
        return None;
    }
    Some(ProjectContext {
        project_name,
        file_context: format!("branch:{branch}"),
        keywords,
        snippet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_paths_without_io() {
        let root = Path::new("/p");
        assert!(is_watchable_path(root, Path::new("/p/app/src/queue.rs")));
        assert!(!is_watchable_path(
            root,
            Path::new("/p/app/node_modules/x/index.js")
        ));
        assert!(!is_watchable_path(root, Path::new("/p/app/.git/HEAD")));
        assert!(!is_watchable_path(root, Path::new("/p/app/logo.png")));
        assert!(!is_watchable_path(root, Path::new("/elsewhere/app/a.rs")));
    }

    #[test]
    fn tokenizes_camel_and_snake_case() {
        let toks = tokenize("publishOutboxWebhook retry_queue fn main");
        assert_eq!(toks, vec!["publish", "outbox", "webhook", "retry", "queue"]);
    }
}
