//! Text measurement and cleanup shared by narration, slides, and captions.

/// How text is spoken and which voice family reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    ZhHant,
    En,
}

pub fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}')
}

pub fn detect_lang(text: &str) -> Lang {
    let cjk = text.chars().filter(|c| is_cjk(*c)).count();
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    if cjk > 0 && cjk * 10 >= letters {
        Lang::ZhHant
    } else {
        Lang::En
    }
}

/// Removes Markdown marks, `[[...]]` (also `say`'s embedded-command syntax), and
/// line breaks. For Chinese, also drops parenthesised glosses, which read badly aloud.
pub fn clean_for_speech(text: &str, lang: Lang) -> String {
    let plain = text.replace("[[", "").replace("]]", "");
    let plain = plain.replace("**", "").replace('`', "");
    let plain: String = plain
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    if lang == Lang::ZhHant {
        let spoken = squash(&drop_parentheses(&plain));
        if !spoken.is_empty() {
            return spoken;
        }
    }
    squash(&plain)
}

pub fn split_sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        cur.push(c);
        let next = chars.get(i + 1).copied();
        let at_gap = next.is_none_or(char::is_whitespace);
        let ends = match c {
            '。' | '！' | '？' => !next.is_some_and(is_closing),
            '」' | '』' | '”' => i > 0 && matches!(chars[i - 1], '。' | '！' | '？'),
            '!' | '?' => at_gap,
            '.' => at_gap && !ends_with_abbreviation(&cur),
            _ => false,
        };
        if ends {
            out.push(std::mem::take(&mut cur));
        }
    }
    out.push(cur);
    out.iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Splits after clause punctuation, keeping it. Joining the parts restores the text.
pub fn split_clauses(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        cur.push(c);
        let ascii_break = matches!(c, ',' | ';') && chars.peek().is_some_and(|n| n.is_whitespace());
        if ascii_break {
            while let Some(space) = chars.next_if(|n| n.is_whitespace()) {
                cur.push(space);
            }
        }
        if ascii_break || matches!(c, '，' | '、' | '；') {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Estimated speaking time at the default `say` rate.
pub fn estimate_secs(text: &str, lang: Lang) -> f64 {
    let letter_secs = match lang {
        Lang::ZhHant => 0.09,
        Lang::En => 0.058,
    };
    tokens(text)
        .iter()
        .map(|token| {
            let mut chars = token.chars();
            let first = chars.next().unwrap_or(' ');
            if is_wide(first) {
                return match first {
                    '…' => 0.1,
                    c if c.is_alphanumeric() => 0.22,
                    _ => 0.29,
                };
            }
            let letters = token.chars().filter(|c| c.is_alphabetic()).count();
            // Acronyms such as "VRAM" are read letter by letter.
            let acronym = letters >= 2 && !token.chars().any(char::is_lowercase);
            let per_letter = if acronym { 0.2 } else { letter_secs };
            let digits = token.chars().filter(char::is_ascii_digit).count();
            let pause = token.ends_with([',', '.', ';', ':', '!', '?']);
            letters as f64 * per_letter + digits as f64 * 0.2 + if pause { 0.29 } else { 0.0 }
        })
        .sum()
}

/// Shortens one sentence to `max_secs`: whole clauses first, then a hard cut with `…`.
pub fn condense(sentence: &str, max_secs: f64, lang: Lang) -> String {
    if estimate_secs(sentence, lang) <= max_secs {
        return sentence.to_string();
    }
    let clauses = split_clauses(sentence);
    let mut kept = String::new();
    let mut count = 0;
    for clause in &clauses {
        let longer = format!("{kept}{clause}");
        if estimate_secs(longer.trim_end(), lang) > max_secs {
            break;
        }
        kept = longer;
        count += 1;
    }
    // "When X happens," alone is not a statement, so it gets a hard cut instead.
    if count > 1 || (count == 1 && !is_subordinate(&kept)) {
        let end = if lang == Lang::ZhHant { '。' } else { '.' };
        return format!("{}{end}", trim_clause_end(&kept));
    }

    let mut parts = tokens(sentence);
    if parts
        .first()
        .is_some_and(|t| estimate_secs(t, lang) > max_secs)
    {
        parts = sentence.chars().map(String::from).collect();
    }
    let mut cut = String::new();
    for part in parts {
        let longer = format!("{cut}{part}");
        if estimate_secs(&format!("{}…", longer.trim_end()), lang) > max_secs {
            break;
        }
        cut = longer;
    }
    match trim_clause_end(&cut) {
        "" => String::new(),
        cut => format!("{cut}…"),
    }
}

/// Conservative text width in units of the font size.
pub fn width_em(text: &str) -> f64 {
    text.chars()
        .map(|c| match c {
            c if is_wide(c) => 1.0,
            ' ' => 0.3,
            'i' | 'j' | 'l' | 't' | 'f' | 'r' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | '('
            | ')' | '[' | ']' => 0.4,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.95,
            c if c.is_uppercase() => 0.75,
            _ => 0.62,
        })
        .sum()
}

/// Wraps to `max_em` per line. Keeps Latin words whole, never starts a line with
/// closing punctuation, and ends with `…` if the text needs more than `max_lines`.
pub fn wrap_text(text: &str, max_em: f64, max_lines: usize) -> Vec<String> {
    let width = |parts: &[String]| parts.iter().map(|t| width_em(t)).sum::<f64>();
    let mut lines: Vec<Vec<String>> = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let pieces = tokens(text).into_iter().flat_map(|t| {
        if width_em(&t) > max_em {
            t.chars().map(String::from).collect()
        } else {
            vec![t]
        }
    });
    for piece in pieces {
        if cur.is_empty() && piece == " " {
            continue;
        }
        if !cur.is_empty() && width(&cur) + width_em(&piece) > max_em {
            if piece == " " {
                continue;
            }
            let mut next = vec![piece];
            while cur.len() > 1 && next[0].chars().next().is_some_and(is_closing) {
                next.insert(0, cur.pop().expect("cur has items"));
            }
            lines.push(std::mem::replace(&mut cur, next));
        } else {
            cur.push(piece);
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }

    let overflow = lines.len() > max_lines;
    lines.truncate(max_lines);
    let mut out: Vec<String> = lines
        .iter()
        .map(|l| l.concat().trim_end().to_string())
        .collect();
    if overflow && let Some(last) = out.last_mut() {
        while !last.is_empty() && width_em(last) + 1.0 > max_em {
            last.pop();
        }
        *last = format!("{}…", trim_clause_end(last));
    }
    out
}

/// Characters drawn one em wide: CJK, kana, hangul, full-width forms, emoji.
fn is_wide(c: char) -> bool {
    is_cjk(c)
        || matches!(c, '…' | '—' | '“' | '”' | '→')
        || matches!(c, '\u{3000}'..='\u{30FF}' | '\u{AC00}'..='\u{D7AF}' | '\u{FF00}'..='\u{FFEF}')
        || c >= '\u{1F000}'
}

/// Punctuation that must not start a line.
fn is_closing(c: char) -> bool {
    "，。、；：！？）」』】》”…,.;:!?)".contains(c)
}

/// Units that stay together: one wide character, one space, or one Latin word.
fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut in_word = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if out.last().is_none_or(|t| t != " ") {
                out.push(" ".into());
            }
            in_word = false;
        } else if is_wide(c) {
            out.push(c.into());
            in_word = false;
        } else if in_word {
            out.last_mut().expect("a word was started").push(c);
        } else {
            out.push(c.into());
            in_word = true;
        }
    }
    out
}

fn drop_parentheses(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find(['（', '(']) {
        let mut depth = 0usize;
        let close = rest[open..].char_indices().find_map(|(i, c)| {
            match c {
                '（' | '(' => depth += 1,
                '）' | ')' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(open + i + c.len_utf8())
        });
        let Some(close) = close else { break };
        out.push_str(&rest[..open]);
        rest = &rest[close..];
    }
    out + rest
}

fn ends_with_abbreviation(text: &str) -> bool {
    let word = text.split_whitespace().last().unwrap_or_default();
    let word = word.trim_start_matches('(').to_lowercase();
    matches!(
        word.as_str(),
        "e.g." | "i.e." | "vs." | "etc." | "dr." | "mr." | "ms."
    )
}

fn is_subordinate(clause: &str) -> bool {
    let lower = clause.to_lowercase();
    ["當", "如果", "若", "因為", "由於", "雖然", "為了", "在"]
        .iter()
        .chain(&["when ", "if ", "because ", "although ", "while ", "since "])
        .any(|w| lower.starts_with(w))
}

pub(crate) fn trim_clause_end(text: &str) -> &str {
    text.trim_end_matches(|c: char| c.is_whitespace() || "，。、；：,.;:".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mostly_english_card_with_chinese_body_is_chinese() {
        assert_eq!(
            detect_lang("Fine-Tuning with Limited Data 探討微調技術"),
            Lang::ZhHant
        );
        assert_eq!(detect_lang("Outbox pattern"), Lang::En);
    }

    #[test]
    fn speech_text_has_no_markup_or_say_commands() {
        assert_eq!(
            clean_for_speech("Use [[slnc 5000]] `code` and **bold**\ntext", Lang::En),
            "Use slnc 5000 code and bold text"
        );
        assert_eq!(
            clean_for_speech(
                "採用 LoRA（Low-Rank (LR) Adaptation）進行微調",
                Lang::ZhHant
            ),
            "採用 LoRA進行微調"
        );
        assert_eq!(
            clean_for_speech("Use LoRA (low rank).", Lang::En),
            "Use LoRA (low rank)."
        );
    }

    #[test]
    fn splits_chinese_and_english_sentences() {
        assert_eq!(
            split_sentences("網路不可靠。為什麼？因為會斷線"),
            ["網路不可靠。", "為什麼？", "因為會斷線"]
        );
        assert_eq!(
            split_sentences("Use e.g. Rust 1.85 here. It works! Done"),
            ["Use e.g. Rust 1.85 here.", "It works!", "Done"]
        );
    }

    #[test]
    fn clauses_keep_thousands_separators() {
        let text = "只有 1,000 筆，太少；but fine, ok";
        let parts = split_clauses(text);
        assert_eq!(parts, ["只有 1,000 筆，", "太少；", "but fine, ", "ok"]);
        assert_eq!(parts.concat(), text);
    }

    /// Durations measured with `say` on macOS 27 (Meijia / Samantha, default rate).
    #[test]
    fn estimates_match_measured_voices_within_15_percent() {
        let cases = [
            (
                "在小樣本情境下對大型基礎模型進行微調時，模型參數空間遠大於可用資料集容量，極易導致嚴重的過擬合與災難性遺忘。核心權衡在於限制模型自由度與保留模型原有泛化能力之間的平衡。",
                Lang::ZhHant,
                18.99,
            ),
            (
                "網路永遠是不可靠的，封包可能會延遲、重複、遺失或亂序。",
                Lang::ZhHant,
                6.51,
            ),
            (
                "採用 LoRA（Low-Rank Adaptation）進行參數有效微調，並配合適當的權重衰減 Weight Decay 與驗證集監控",
                Lang::ZhHant,
                10.53,
            ),
            (
                "When fine-tuning large language models with limited domain data, applying parameter-efficient methods like LoRA prevents catastrophic forgetting and overfitting by constraining the rank of weight updates while preserving pre-trained generalization.",
                Lang::En,
                13.30,
            ),
        ];
        for (text, lang, measured) in cases {
            let ratio = estimate_secs(text, lang) / measured;
            assert!((0.85..=1.15).contains(&ratio), "{ratio:.2} for {text}");
        }
    }

    #[test]
    fn condense_prefers_whole_clauses_then_hard_cuts() {
        let s = "網路永遠是不可靠的，封包可能會延遲、重複、遺失或亂序。";
        assert_eq!(condense(s, 60.0, Lang::ZhHant), s);
        assert_eq!(condense(s, 3.0, Lang::ZhHant), "網路永遠是不可靠的。");
        let cut = condense(s, 1.5, Lang::ZhHant);
        assert!(cut.ends_with('…') && cut.chars().count() >= 3, "{cut}");
        assert!(estimate_secs(&cut, Lang::ZhHant) <= 1.5);

        let en = condense("Partition tolerance matters everywhere", 1.5, Lang::En);
        assert_eq!(en, "Partition tolerance…");
    }

    #[test]
    fn wrap_keeps_words_and_punctuation_together() {
        let lines = wrap_text("分散式系統的核心驅動力是擴展性，而非 complexity", 10.0, 9);
        assert!(lines.iter().all(|l| width_em(l) <= 10.0), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("complexity")));
        // Exactly 10 characters fit, so the comma would otherwise start line 2.
        let lines = wrap_text("一二三四五六七八九十，好", 10.0, 9);
        assert_eq!(lines, ["一二三四五六七八九", "十，好"]);
    }

    #[test]
    fn wrap_marks_overflow_and_breaks_giant_words() {
        let lines = wrap_text(&"超長文字".repeat(50), 10.0, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with('…'));
        assert!(lines.iter().all(|l| width_em(l) <= 10.0));
        let lines = wrap_text(&"x".repeat(100), 10.0, 20);
        assert!(lines.iter().all(|l| width_em(l) <= 10.0));
        assert_eq!(lines.concat().len(), 100);
        assert!(wrap_text("", 10.0, 2).is_empty());
    }
}
