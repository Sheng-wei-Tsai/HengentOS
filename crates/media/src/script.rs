//! Turns a stored concept into a 5-slide storyboard that fits a time budget.
//! Pure and deterministic: no AI, no I/O.

use crate::text::{Lang, clean_for_speech, condense, detect_lang, estimate_secs, split_sentences};
use learnforge_core::RealWorldCase;
use std::collections::{HashSet, VecDeque};

/// Concept fields the storyboard needs, all read from SQLite.
#[derive(Debug, Clone, Default)]
pub struct ShortSource {
    pub slug: String,
    pub title: String,
    pub skill_domain: String,
    pub tldr: String,
    pub mental_model: String,
    pub mermaid_diagram: String,
    pub key_takeaways: Vec<String>,
    pub real_world_cases: Vec<RealWorldCase>,
    pub recall_question: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlideKind {
    Title,
    Problem,
    MentalModel,
    Takeaways,
    Recall,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slide {
    pub kind: SlideKind,
    pub heading: String,
    /// Spoken sentences, in order. Captions repeat them.
    pub lines: Vec<String>,
    /// Text shown on the slide. Not limited by the time budget.
    pub points: Vec<String>,
}

impl Slide {
    pub fn narration(&self, lang: Lang) -> String {
        self.lines.join(match lang {
            Lang::ZhHant => "",
            Lang::En => " ",
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Storyboard {
    pub lang: Lang,
    pub slides: Vec<Slide>,
}

impl Storyboard {
    #[cfg(test)]
    pub fn estimated_secs(&self) -> f64 {
        self.slides
            .iter()
            .map(|s| estimate_secs(&s.narration(self.lang), self.lang))
            .sum()
    }
}

/// Builds the storyboard so the estimated narration stays under `budget_secs`.
pub fn build_storyboard(src: &ShortSource, budget_secs: f64) -> Storyboard {
    let all_text = [&src.title, &src.tldr, &src.mental_model]
        .into_iter()
        .chain(&src.key_takeaways)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let lang = detect_lang(&all_text);
    let clean = |text: &str| clean_for_speech(text, lang);
    let sentences = |text: &str| split_sentences(&clean(text));
    let zh = lang == Lang::ZhHant;

    let case = src.real_world_cases.first();
    let tldr = sentences(&src.tldr);
    let problem = case.map(|c| sentences(&c.problem)).unwrap_or_default();
    let title = clean(&src.title);
    let mut title_pool = vec![match title.chars().last() {
        Some(c) if c.is_ascii_alphanumeric() => format!("{title}."),
        Some(c) if c.is_alphanumeric() => format!("{title}。"),
        _ => title.clone(),
    }];
    // Without a real-world case, the summary is the best statement of the problem.
    let problem_pool = if problem.is_empty() {
        tldr
    } else {
        title_pool.extend(tldr);
        problem
    };
    let question = recall_question(src, &title, budget_secs * QUESTION_SHARE, lang);
    let mut solution = case
        .map(|c| sentences(&c.how_concept_solves_it))
        .unwrap_or_default();
    solution.insert(0, question);

    let heading = |zh_text: &str, en_text: &str| if zh { zh_text } else { en_text }.to_string();
    let takeaways = src.key_takeaways.iter().take(MAX_TAKEAWAYS);
    let mut drafts: Vec<Draft> = [
        (SlideKind::Title, String::new(), title_pool),
        (
            SlideKind::Problem,
            heading("要解決的問題", "The problem"),
            problem_pool,
        ),
        (
            SlideKind::MentalModel,
            heading("心智模型", "Mental model"),
            sentences(&src.mental_model),
        ),
        (
            SlideKind::Takeaways,
            heading("重點整理", "Key takeaways"),
            takeaways.map(|t| clean(t)).collect(),
        ),
        (
            SlideKind::Recall,
            heading("實戰與回想", "In practice"),
            solution,
        ),
    ]
    .into_iter()
    .map(|(kind, heading, pool)| {
        // The title and the question have their own place on the slide.
        let own = matches!(kind, SlideKind::Title | SlideKind::Recall) as usize;
        Draft {
            slide: Slide {
                kind,
                heading,
                lines: Vec::new(),
                points: pool[own..].to_vec(),
            },
            pool: pool.into(),
        }
    })
    .collect();

    let mut seen = HashSet::new();
    for draft in &mut drafts {
        draft
            .pool
            .retain(|line| !line.is_empty() && seen.insert(line.clone()));
    }

    // Every slide first gets its opening line, shortened to a fair share.
    let mut left = budget_secs;
    for draft in &mut drafts {
        if let Some(line) = draft.pool.pop_front() {
            let share = if draft.slide.kind == SlideKind::Recall {
                QUESTION_SHARE
            } else {
                OPENING_SHARE
            };
            draft.add(condense(&line, budget_secs * share, lang), &mut left, lang);
        }
    }
    // Then slides take turns adding whole sentences while they fit, takeaways first.
    let turns = [3, 2, 1, 0, 4];
    loop {
        let before = left;
        for i in turns {
            let draft = &mut drafts[i];
            let fits = |line: &String| estimate_secs(line, lang) <= left;
            if let Some(line) = draft.pool.pop_front_if(|line| fits(line)) {
                draft.add(line, &mut left, lang);
            }
        }
        if left == before {
            break;
        }
    }
    // Last, one shortened sentence per slide fills what remains.
    for i in turns {
        let draft = &mut drafts[i];
        if left >= MIN_FILL_SECS
            && let Some(line) = draft.pool.pop_front()
        {
            let line = condense(&line, left, lang);
            if !line.ends_with('…') {
                draft.add(line, &mut left, lang);
            }
        }
    }

    let slides = drafts
        .into_iter()
        .map(|d| d.slide)
        .filter(|s| !s.lines.is_empty())
        .map(|mut s| {
            if s.kind == SlideKind::Recall {
                // The question was added first so it always fits, but it is asked last.
                s.lines.rotate_left(1);
            }
            s
        })
        .collect();
    Storyboard { lang, slides }
}

/// Share of the budget for the opening line of a slide, and for the question.
/// Four openings plus one question stay below 100%.
const OPENING_SHARE: f64 = 0.18;
const QUESTION_SHARE: f64 = 0.27;
const MAX_TAKEAWAYS: usize = 4;
const MIN_FILL_SECS: f64 = 3.0;

struct Draft {
    slide: Slide,
    /// Sentences not used yet, best first.
    pool: VecDeque<String>,
}

impl Draft {
    fn add(&mut self, line: String, left: &mut f64, lang: Lang) {
        if !line.is_empty() {
            *left -= estimate_secs(&line, lang);
            self.slide.lines.push(line);
        }
    }
}

/// The stored quiz question, or a generic one if it is missing or too long to read out.
fn recall_question(src: &ShortSource, title: &str, max_secs: f64, lang: Lang) -> String {
    let stored = src.recall_question.as_deref().unwrap_or_default();
    let stored = clean_for_speech(stored, lang);
    if !stored.is_empty() && estimate_secs(&stored, lang) <= max_secs {
        return stored;
    }
    let topic = condense(title, max_secs * 0.5, lang);
    match lang {
        Lang::ZhHant => format!("想一想：「{topic}」解決了什麼問題？"),
        Lang::En => format!("Quick recall: what problem does {topic} solve?"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn zh_source() -> ShortSource {
        ShortSource {
            slug: "分散式系統簡介與核心挑戰".into(),
            title: "分散式系統簡介與核心挑戰".into(),
            skill_domain: "system_design".into(),
            tldr: "本單元介紹為什麼要從單機架構走向分散式系統，探討當系統規模擴大時必須面對的延遲、硬體失效以及資料一致性挑戰。".into(),
            mental_model: "分散式系統就像是一群透過不可靠網路互相通訊的獨立電腦。每一個節點只知道自己的狀態，無法瞬間得知其他節點的即時真相。權衡點在於：為了追求高可用性與橫向擴展能力，我們必須犧牲單機記憶體一致性的直覺，改用非同步訊息傳遞與分散式演算法來達成最終一致性或強一致性。".into(),
            mermaid_diagram: "flowchart TD\nClient[\"Client Request\"]\nLB[\"Load Balancer\"]\nClient --> LB".into(),
            key_takeaways: vec![
                "分散式系統的核心驅動力是擴展性與容錯能力，而非追求架構複雜度。".into(),
                "網路永遠是不可靠的，封包可能會延遲、重複、遺失或亂序。".into(),
                "時間與順序在分散式系統中並非絕對，因為沒有單一全域的實體時鐘。".into(),
            ],
            real_world_cases: vec![RealWorldCase {
                company_or_system: "Discord".into(),
                problem: "當單一資料庫無法承受每日數十億則聊天訊息的寫入量時，系統面臨瓶頸。".into(),
                how_concept_solves_it: "透過分散式架構將聊天服務水平切分（Sharding），利用分散式 ID 產生器確保訊息順序。".into(),
                interview_pitch: "When scaling chat workloads...".into(),
            }],
            recall_question: Some("當你在設計一個分散式系統時，為什麼不能假設網路傳輸永遠是即時且可靠的？".into()),
        }
    }

    pub(crate) fn en_source() -> ShortSource {
        ShortSource {
            slug: "outbox".into(),
            title: "Transactional Outbox Pattern".into(),
            skill_domain: "system_design".into(),
            tldr: "The outbox pattern avoids dual-write bugs between a database and a message broker. It stores events next to the data they describe.".into(),
            mental_model: "Write the domain row and the event row in one ACID transaction. A relay then reads the outbox table and publishes each event at least once. Consumers must therefore be idempotent, because the relay can crash after publishing and send the same event again.".into(),
            mermaid_diagram: String::new(),
            key_takeaways: vec![
                "One transaction covers both the state change and the event.".into(),
                "Delivery is at least once, so consumers need an idempotency key.".into(),
                "Change data capture can replace a polling relay when latency matters.".into(),
            ],
            real_world_cases: vec![RealWorldCase {
                company_or_system: "Checkout service".into(),
                problem: "An order was saved, but the process crashed before the payment event reached the broker, so the customer was never charged.".into(),
                how_concept_solves_it: "The event is stored with the order, and the relay publishes it after the restart.".into(),
                interview_pitch: String::new(),
            }],
            recall_question: Some("Why must consumers of an outbox be idempotent?".into()),
        }
    }

    fn slide(b: &Storyboard, kind: SlideKind) -> &Slide {
        b.slides.iter().find(|s| s.kind == kind).unwrap()
    }

    #[test]
    fn full_cards_fill_the_budget_in_five_ordered_slides() {
        for src in [zh_source(), en_source()] {
            let b = build_storyboard(&src, 52.0);
            let kinds: Vec<_> = b.slides.iter().map(|s| s.kind).collect();
            assert_eq!(
                kinds,
                [
                    SlideKind::Title,
                    SlideKind::Problem,
                    SlideKind::MentalModel,
                    SlideKind::Takeaways,
                    SlideKind::Recall
                ]
            );
            assert!(b.slides.iter().all(|s| !s.lines.is_empty()));
            let est = b.estimated_secs();
            assert!((43.0..=52.0).contains(&est), "{est:.1}s for {}", src.slug);
            assert_eq!(b, build_storyboard(&src, 52.0), "deterministic");
        }
    }

    #[test]
    fn huge_cards_never_exceed_the_budget() {
        let mut src = zh_source();
        src.title = "很長的標題".repeat(40);
        src.tldr = "沒有標點的超長文字".repeat(60);
        src.mental_model = format!("模型{}", src.tldr);
        src.key_takeaways = (0..12).map(|i| format!("{i}{}", src.tldr)).collect();
        src.real_world_cases[0].problem = format!("問題{}", src.tldr);
        src.recall_question = Some(format!("回想{}", src.tldr));
        for budget in [18.0, 52.0] {
            let b = build_storyboard(&src, budget);
            assert_eq!(b.slides.len(), 5);
            assert!(b.estimated_secs() <= budget, "{}", b.estimated_secs());
        }
    }

    #[test]
    fn text_only_card_still_gets_four_slides_without_repeats() {
        let src = ShortSource {
            slug: "x".into(),
            title: "Backpressure".into(),
            tldr: "Slow consumers must be able to slow producers down.".into(),
            mental_model: "Bound every queue.".into(),
            ..Default::default()
        };
        let b = build_storyboard(&src, 52.0);
        assert_eq!(b.slides.len(), 4, "{b:?}");
        let mut lines: Vec<_> = b.slides.iter().flat_map(|s| s.lines.clone()).collect();
        let n = lines.len();
        lines.sort();
        lines.dedup();
        assert_eq!(lines.len(), n, "nothing is said twice");
        assert!(
            slide(&b, SlideKind::Recall)
                .lines
                .last()
                .unwrap()
                .ends_with('?')
        );
    }

    #[test]
    fn last_line_is_the_recall_question_kept_whole() {
        let src = zh_source();
        let b = build_storyboard(&src, 52.0);
        let last = b.slides.last().unwrap().lines.last().unwrap();
        assert_eq!(last, src.recall_question.as_ref().unwrap());

        let mut long = zh_source();
        long.recall_question = Some(format!("{}，為什麼？", "背景說明很長".repeat(30)));
        let b = build_storyboard(&long, 52.0);
        let last = b.slides.last().unwrap().lines.last().unwrap();
        assert!(
            last.contains("分散式系統") && last.ends_with('？'),
            "{last}"
        );
    }

    #[test]
    fn slides_show_everything_while_narration_favours_takeaways() {
        let src = zh_source();
        let b = build_storyboard(&src, 52.0);
        let takeaways = slide(&b, SlideKind::Takeaways);
        assert_eq!(takeaways.points, src.key_takeaways);
        assert!(takeaways.lines.len() >= 2, "{:?}", takeaways.lines);
        assert!(slide(&b, SlideKind::Title).points[0].starts_with("本單元介紹"));
        assert!(slide(&b, SlideKind::Recall).points[0].starts_with("透過分散式架構"));
    }

    #[test]
    fn latin_title_on_a_chinese_card_ends_with_an_ascii_period() {
        let mut src = zh_source();
        src.title = "Limited Data".into();
        let b = build_storyboard(&src, 52.0);
        assert_eq!(b.slides[0].lines[0], "Limited Data.");
    }
}
