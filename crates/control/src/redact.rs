//! Keeps personal data out of labels and command output.

use std::path::Path;

const MAX_LABEL_CHARS: usize = 60;
/// Shorter strings with a key's prefix are examples, not keys.
const MIN_KEY_CHARS: usize = 20;
const TOKEN_PREFIXES: &[&str] = &[
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "figd_",
    "AIza",
    "AKIA",
    "xoxb-",
    "xoxp-",
    "glpat-",
];

/// Returns `raw` trimmed if it is safe to show as a short name, such as a repo,
/// model or skill. Paths, email addresses, tokens and long text are refused.
pub fn safe_label(raw: &str) -> Option<String> {
    let label = raw.trim();
    let refused = label.is_empty()
        || label.chars().count() > MAX_LABEL_CHARS
        || label
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | '@'))
        || token_start(label).is_some();
    (!refused).then(|| label.to_string())
}

/// Byte offset of the first token-like string. The prefix must start a word, so
/// names such as `task-runner` are not mistaken for an `sk-` key.
fn token_start(text: &str) -> Option<usize> {
    TOKEN_PREFIXES
        .iter()
        .flat_map(|prefix| text.match_indices(prefix).map(|(at, _)| at))
        .filter(|&at| {
            !text[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
        })
        .min()
}

/// Added lines of a patch that look like they hold a real key. The prefix
/// alone is not enough, because code that looks for keys contains it too.
pub(crate) fn count_keys(patch: &str) -> usize {
    let holds_key = |line: &str| {
        let mut rest = line;
        while let Some(at) = token_start(rest) {
            let key = rest[at..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .count();
            if key >= MIN_KEY_CHARS {
                return true;
            }
            // Keeps the character before the next match, which must not be a letter.
            rest = &rest[at + key.max(1)..];
        }
        line.contains("-----BEGIN ") && line.contains("PRIVATE KEY")
    };
    patch
        .lines()
        .filter_map(|line| line.strip_prefix('+'))
        .filter(|line| holds_key(line))
        .count()
}

/// `name@host.tld` with an alphabetic TLD, which leaves `python@3.15` alone.
fn is_email(word: &str) -> bool {
    let Some((user, host)) = word.split_once('@') else {
        return false;
    };
    let tld = host.trim_end_matches('.').rsplit_once('.').map(|(_, t)| t);
    !user.is_empty()
        && tld.is_some_and(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()))
}

/// Cleans command output for display: drops terminal colours, shortens the home
/// directory to `~`, and masks email addresses and token-like strings.
pub fn redact_output(raw: &str, home: &Path) -> String {
    let mut text = strip_ansi(raw);
    let home = home.to_string_lossy();
    if home.len() > 1 {
        text = text.replace(home.as_ref(), "~");
    }
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    for c in text.chars() {
        let ends_word = c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | '(' | ')' | '<' | '>' | '=' | ',' | ';'
            );
        if ends_word {
            push_word(&mut out, &mut word);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    push_word(&mut out, &mut word);
    out
}

fn push_word(out: &mut String, word: &mut String) {
    if let Some(at) = token_start(word) {
        out.push_str(&shorten_homes(&word[..at]));
        out.push_str("[redacted]");
    } else if is_email(word) {
        out.push_str("[email]");
    } else {
        out.push_str(&shorten_homes(word));
    }
    word.clear();
}

/// Any account's home folder becomes `~`. Notes may come from another Mac.
fn shorten_homes(word: &str) -> String {
    let mut out = String::new();
    let mut rest = word;
    while let Some((at, name_at)) = ["/Users/", "/home/"]
        .iter()
        .filter_map(|root| Some((rest.find(root)?, root.len())))
        .min()
    {
        let name = &rest[at + name_at..];
        let end = name.find(['/', ':']).unwrap_or(name.len());
        // In `example.com/home/page` it is part of a web address.
        let is_path = !rest[..at].ends_with(char::is_alphanumeric);
        let end_of_home = at + name_at + end;
        if is_path && !matches!(&name[..end], "" | "Shared") {
            out.push_str(&rest[..at]);
            out.push('~');
        } else {
            out.push_str(&rest[..end_of_home]);
        }
        rest = &rest[end_of_home..];
    }
    out + rest
}

fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.next() == Some('[') {
            // Control sequence: parameters, then one final byte from @ to ~.
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_pass() {
        for name in [
            "learnforge",
            "claude-opus-4",
            "System Design",
            "C#",
            "系統設計",
        ] {
            assert_eq!(safe_label(name).as_deref(), Some(name));
        }
        assert_eq!(safe_label("  trimmed ").as_deref(), Some("trimmed"));
    }

    #[test]
    fn personal_or_secret_text_is_refused() {
        let long = "x".repeat(61);
        for bad in [
            "",
            "   ",
            "fake.person@example.com",
            "/Users/fakeuser/notes",
            "C:\\fake",
            "sk-ant-fake000",
            "key ghp_fake000",
            "line\nbreak",
            long.as_str(),
        ] {
            assert_eq!(safe_label(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn output_hides_home_emails_and_tokens() {
        let text = redact_output(
            "Would remove: /Users/fakeuser/Library/Caches/x (4KB)\nby fake.person@example.com token=sk-ant-fake000 \"ghp_fake111\"",
            Path::new("/Users/fakeuser"),
        );
        assert_eq!(
            text,
            "Would remove: ~/Library/Caches/x (4KB)\nby [email] token=[redacted] \"[redacted]\""
        );
    }

    #[test]
    fn home_folders_of_other_accounts_are_shortened_too() {
        let clean = |text| redact_output(text, Path::new("/Users/fakeuser"));
        assert_eq!(
            clean("cp /Users/other/a:/home/someone/b /Users/Shared/c"),
            "cp ~/a:~/b /Users/Shared/c"
        );
        assert_eq!(clean("open file:///Users/other"), "open file://~");
        let url = "see https://example.com/home/page";
        assert_eq!(clean(url), url);
    }

    #[test]
    fn real_looking_keys_are_found_in_added_lines_only() {
        // Built here so that no key-like text is in the source.
        let key = format!("ghp_{}", "a1B2".repeat(9));
        assert_eq!(count_keys(&format!("+token = \"{key}\"")), 1);
        assert_eq!(count_keys(&format!("-token = \"{key}\"\n {key}")), 0);
        assert_eq!(
            count_keys("+const PREFIX: &str = \"ghp_\";\n+sk-ant-fake000"),
            0
        );
        assert_eq!(count_keys(&format!("+x{key}")), 0, "must start a word");
        let header = format!("+-----BEGIN OPENSSH PRIVATE {}-----", "KEY");
        assert_eq!(count_keys(&header), 1);
    }

    #[test]
    fn package_names_with_at_signs_stay_readable() {
        let home = Path::new("/Users/fakeuser");
        assert_eq!(
            redact_output("upgrade python@3.15 mysql@8.0", home),
            "upgrade python@3.15 mysql@8.0"
        );
    }

    #[test]
    fn output_drops_terminal_colours() {
        assert_eq!(
            redact_output("\u{1b}[34m==>\u{1b}[0m done", Path::new("/Users/fakeuser")),
            "==> done"
        );
    }
}
