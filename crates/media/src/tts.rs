//! Offline narration with macOS `say`.

use crate::process::run;
use crate::text::Lang;
use anyhow::{Result, bail};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const SAY: &str = "/usr/bin/say";
/// A slide takes 1-2 s to synthesize, but `say` sometimes hangs forever.
const SAY_TIMEOUT: Duration = Duration::from_secs(8);
const SAY_ATTEMPTS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    pub name: String,
    pub locale: String,
}

pub fn parse_voices(listing: &str) -> Vec<Voice> {
    listing
        .lines()
        .filter_map(|line| {
            let (name, locale) = line.split('#').next()?.trim().rsplit_once(' ')?;
            Some(Voice {
                name: name.trim().to_string(),
                locale: locale.to_string(),
            })
        })
        .collect()
}

/// Picks the voice. `say` silently substitutes unknown voices, so a requested
/// voice must exist and be able to read the text. `None` means the system default.
pub fn pick_voice(voices: &[Voice], lang: Lang, requested: Option<&str>) -> Result<Option<String>> {
    let speaks = |v: &Voice| match lang {
        Lang::ZhHant => v.locale.starts_with("zh"),
        // Chinese voices read English acceptably, so any voice may be requested.
        Lang::En => true,
    };
    if let Some(wanted) = requested {
        let wanted = wanted.trim().to_lowercase();
        let matches = |v: &&Voice| {
            let name = v.name.to_lowercase();
            name == wanted || name.split(" (").next() == Some(wanted.as_str())
        };
        let home = if lang == Lang::ZhHant { "zh_TW" } else { "en" };
        let found = voices
            .iter()
            .filter(matches)
            .max_by_key(|v| (v.locale.starts_with(home), speaks(v)));
        return match found {
            None => bail!("voice '{wanted}' is not installed; see `say -v '?'`"),
            Some(v) if !speaks(v) => {
                bail!("voice '{}' ({}) cannot read Chinese", v.name, v.locale)
            }
            Some(v) => Ok(Some(v.name.clone())),
        };
    }
    let find = |test: &dyn Fn(&Voice) -> bool| voices.iter().find(|v| test(v));
    let voice = match lang {
        Lang::ZhHant => find(&|v| v.name.starts_with("Meijia"))
            .or_else(|| find(&|v| v.locale == "zh_TW"))
            .or_else(|| find(&speaks)),
        Lang::En => find(&|v| v.name.starts_with("Samantha")),
    };
    if voice.is_none() && lang == Lang::ZhHant && !voices.is_empty() {
        bail!(
            "no Chinese `say` voice is installed (System Settings > Accessibility > Spoken Content)"
        );
    }
    Ok(voice.map(|v| v.name.clone()))
}

pub fn list_voices() -> Vec<Voice> {
    run(Command::new(SAY).args(["-v", "?"]), SAY_TIMEOUT)
        .map(|out| parse_voices(&out))
        .unwrap_or_default()
}

/// Speaks `text` into an AIFF file. The text goes through a file so it can never
/// be read as a command-line option.
pub fn synthesize(text: &str, voice: Option<&str>, out: &Path) -> Result<()> {
    let text_path = out.with_extension("txt");
    std::fs::write(&text_path, text)?;
    let mut last = None;
    for _ in 0..SAY_ATTEMPTS {
        let mut cmd = Command::new(SAY);
        if let Some(voice) = voice {
            cmd.args(["-v", voice]);
        }
        cmd.arg("-f").arg(&text_path).arg("-o").arg(out);
        match run(&mut cmd, SAY_TIMEOUT) {
            Ok(_) => return Ok(()),
            Err(err) => last = Some(err),
        }
    }
    match last {
        Some(err) => Err(err.context("macOS `say` could not narrate the slide")),
        None => bail!("macOS `say` was not run"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "\
Bad News            en_US    # Hello! My name is Bad News.
Eddy (Chinese (Taiwan)) zh_TW    # 你好，我叫Eddy。
Meijia (Chinese (Taiwan)) zh_TW    # 你好，我叫美佳。
Samantha (English (US)) en_US    # Hello! My name is Samantha.
Tingting            zh_CN    # 你好！我叫婷婷。
";

    #[test]
    fn parses_names_with_spaces_and_parentheses() {
        let v = parse_voices(LISTING);
        assert_eq!(v.len(), 5);
        assert_eq!(
            v[0],
            Voice {
                name: "Bad News".into(),
                locale: "en_US".into()
            }
        );
        assert_eq!(v[2].name, "Meijia (Chinese (Taiwan))");
        assert_eq!(v[2].locale, "zh_TW");
    }

    #[test]
    fn default_voice_follows_language() {
        let v = parse_voices(LISTING);
        let pick = |v: &[Voice], l| pick_voice(v, l, None).unwrap();
        assert_eq!(
            pick(&v, Lang::ZhHant).as_deref(),
            Some("Meijia (Chinese (Taiwan))")
        );
        assert_eq!(
            pick(&v, Lang::En).as_deref(),
            Some("Samantha (English (US))")
        );
        assert_eq!(
            pick(&v[..2], Lang::ZhHant).as_deref(),
            Some("Eddy (Chinese (Taiwan))")
        );
        assert_eq!(pick(&v[4..], Lang::ZhHant).as_deref(), Some("Tingting"));
        assert_eq!(pick(&[], Lang::En), None);
        assert!(
            pick_voice(&v[..1], Lang::ZhHant, None).is_err(),
            "no Chinese voice"
        );
    }

    #[test]
    fn requested_voice_must_exist_and_speak_the_language() {
        let v = parse_voices(LISTING);
        let ok = pick_voice(&v, Lang::ZhHant, Some("eddy")).unwrap();
        assert_eq!(ok.as_deref(), Some("Eddy (Chinese (Taiwan))"));
        assert!(pick_voice(&v, Lang::ZhHant, Some("Nope")).is_err());
        assert!(pick_voice(&v, Lang::ZhHant, Some("Samantha")).is_err());
        assert!(pick_voice(&v, Lang::En, Some("Meijia")).is_ok());
    }
}
