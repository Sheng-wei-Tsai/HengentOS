//! Slide timing, caption cues, and SRT output.

use crate::text::{Lang, estimate_secs, split_clauses, split_sentences, width_em, wrap_text};

/// One video frame at 25 fps. All times are multiples of this, so image, audio,
/// and captions share exact boundaries.
pub const FRAME_MS: u64 = 40;
/// Silence after each slide's narration.
const GAP_MS: u64 = 400;
/// Widest caption cue; fits one line of the caption band.
const CUE_MAX_EM: f64 = 37.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    /// Playback speed applied to the narration (1.0 = as recorded).
    pub tempo: f64,
    /// Display time of each slide.
    pub slide_ms: Vec<u64>,
    /// Part of each slide with speech.
    pub speech_ms: Vec<u64>,
}

impl Timeline {
    pub fn total_ms(&self) -> u64 {
        self.slide_ms.iter().sum()
    }
}

/// Derives slide display times from measured clip durations. Speeds narration up
/// only if it would pass `max_ms`; stretches pauses if it would miss `min_ms`.
pub fn plan_timeline(clip_ms: &[u64], min_ms: u64, max_ms: u64) -> Timeline {
    let n = clip_ms.len().max(1) as u64;
    let spoken: u64 = clip_ms.iter().sum();
    let to_frame = |ms: f64| (ms / FRAME_MS as f64).ceil() as u64 * FRAME_MS;

    let at_normal_speed: u64 = clip_ms.iter().map(|ms| to_frame(*ms as f64) + GAP_MS).sum();
    let tempo = if at_normal_speed > max_ms {
        // Leaves one frame per slide for rounding.
        let room = max_ms.saturating_sub(n * (GAP_MS + FRAME_MS)).max(1);
        (spoken as f64 / room as f64).max(1.0)
    } else {
        1.0
    };
    let speech_ms: Vec<u64> = clip_ms
        .iter()
        .map(|ms| to_frame(*ms as f64 / tempo))
        .collect();
    let total: u64 = speech_ms.iter().map(|ms| ms + GAP_MS).sum();
    let hold = to_frame(min_ms.saturating_sub(total) as f64 / n as f64);
    Timeline {
        tempo,
        slide_ms: speech_ms.iter().map(|ms| ms + GAP_MS + hold).collect(),
        speech_ms,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub slide: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Splits narration into caption-sized chunks at clause boundaries.
pub fn split_caption(narration: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for sentence in split_sentences(narration) {
        let mut cur = String::new();
        for clause in split_clauses(&sentence) {
            for part in wrap_text(&clause, CUE_MAX_EM, usize::MAX) {
                // Wrapping trims the space after an English comma.
                let space = if cur.ends_with(|c: char| c.is_ascii()) {
                    " "
                } else {
                    ""
                };
                let longer = format!("{cur}{space}{part}");
                if !cur.is_empty() && width_em(&longer) > CUE_MAX_EM {
                    out.push(std::mem::replace(&mut cur, part));
                } else {
                    cur = longer;
                }
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// Times every chunk inside its slide, in proportion to estimated speaking time.
pub fn build_cues(narrations: &[String], timeline: &Timeline, lang: Lang) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut slide_start = 0;
    for (slide, narration) in narrations.iter().enumerate() {
        let slide_end = slide_start + timeline.slide_ms[slide];
        let mut chunks = split_caption(narration);
        if chunks.is_empty() {
            chunks.push(String::new());
        }
        let weights: Vec<f64> = chunks
            .iter()
            .map(|c| estimate_secs(c, lang).max(0.1))
            .collect();
        let total: f64 = weights.iter().sum();
        let count = chunks.len();
        let mut start_ms = slide_start;
        let mut spoken = 0.0;
        for (i, text) in chunks.into_iter().enumerate() {
            spoken += weights[i];
            // The last caption stays up during the pause after the narration.
            let end_ms = if i + 1 == count {
                slide_end
            } else {
                let at = timeline.speech_ms[slide] as f64 * spoken / total;
                let at = slide_start + (at / FRAME_MS as f64).round() as u64 * FRAME_MS;
                at.max(start_ms + FRAME_MS)
            };
            cues.push(Cue {
                slide,
                start_ms,
                end_ms,
                text,
            });
            start_ms = end_ms;
        }
        slide_start = slide_end;
    }
    cues
}

pub fn to_srt(cues: &[Cue]) -> String {
    let stamp = |ms: u64| {
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1_000 % 60,
            ms % 1_000
        )
    };
    cues.iter()
        .filter(|c| !c.text.is_empty())
        .enumerate()
        .map(|(i, c)| {
            let text = c.text.replace("-->", "→");
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            format!(
                "{}\n{} --> {}\n{text}\n\n",
                i + 1,
                stamp(c.start_ms),
                stamp(c.end_ms)
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_range_narration_keeps_its_speed() {
        let t = plan_timeline(&[10_010, 9_000, 12_000, 11_000, 8_000], 45_000, 59_600);
        assert_eq!(t.tempo, 1.0);
        assert_eq!(t.speech_ms[0], 10_040, "rounded up to a frame");
        assert_eq!(t.slide_ms[0], 10_440);
        assert_eq!(t.total_ms(), 52_040);
    }

    #[test]
    fn long_narration_is_sped_up_below_the_cap() {
        let t = plan_timeline(&[20_000; 5], 45_000, 59_600);
        assert!(t.tempo > 1.0);
        assert!(t.total_ms() <= 59_600 && t.total_ms() > 58_000, "{t:?}");
        for (slide, speech) in t.slide_ms.iter().zip(&t.speech_ms) {
            assert!(*speech as f64 >= 20_000.0 / t.tempo, "speech is never cut");
            assert!(slide > speech);
        }
    }

    #[test]
    fn short_narration_is_held_to_the_minimum() {
        let t = plan_timeline(&[3_000; 4], 45_000, 59_600);
        assert_eq!(t.tempo, 1.0);
        assert!((45_000..45_200).contains(&t.total_ms()), "{t:?}");
        assert!(t.slide_ms.iter().all(|ms| ms % FRAME_MS == 0));
    }

    #[test]
    fn caption_chunks_fit_the_band_and_lose_nothing() {
        let text = format!(
            "短句，接著{}。Then an English sentence follows here.",
            "很長的子句".repeat(30)
        );
        let chunks = split_caption(&text);
        assert!(
            chunks.iter().all(|c| width_em(c) <= 1120.0 / 30.0),
            "{chunks:?}"
        );
        let squash = |s: &str| s.split_whitespace().collect::<String>();
        assert_eq!(squash(&chunks.concat()), squash(&text));
    }

    #[test]
    fn cues_cover_each_slide_without_gaps() {
        let narr = vec![
            "網路永遠是不可靠的，封包可能會延遲、重複、遺失或亂序。時間與順序並非絕對，因為沒有單一全域的實體時鐘。所以要設計重試。".to_string(),
            "為什麼？".to_string(),
        ];
        let t = plan_timeline(&[14_000, 1_000], 0, 60_000);
        let cues = build_cues(&narr, &t, Lang::ZhHant);
        assert!(cues.len() >= 3);
        assert_eq!(cues[0].start_ms, 0);
        for pair in cues.windows(2) {
            assert_eq!(pair[0].end_ms, pair[1].start_ms);
            assert!(pair[0].end_ms > pair[0].start_ms);
        }
        let first_of_second = cues.iter().find(|c| c.slide == 1).unwrap();
        assert_eq!(first_of_second.start_ms, t.slide_ms[0]);
        assert_eq!(cues.last().unwrap().end_ms, t.total_ms());
    }

    #[test]
    fn srt_format() {
        let cues = [
            Cue {
                slide: 0,
                start_ms: 0,
                end_ms: 1_240,
                text: "你好".into(),
            },
            Cue {
                slide: 0,
                start_ms: 1_240,
                end_ms: 3_661_005,
                text: "a --> b\n\nc".into(),
            },
        ];
        assert_eq!(
            to_srt(&cues),
            "1\n00:00:00,000 --> 00:00:01,240\n你好\n\n2\n00:00:01,240 --> 01:01:01,005\na → b c\n\n"
        );
    }
}
