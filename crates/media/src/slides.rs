//! SVG slides. The canvas is square because `qlmanage` crops anything else;
//! only the top 1280×720 is used and ffmpeg crops the rest.

use crate::diagram::{Graph, NodeBox, layout, parse_mermaid};
use crate::script::{ShortSource, Slide, SlideKind};
use crate::text::wrap_text;

pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;

/// Renders one slide with `caption` burned into the band at the bottom.
/// `position` is the 0-based slide index and the slide count.
pub fn build_slide_svg(
    src: &ShortSource,
    slide: &Slide,
    caption: &str,
    position: (usize, usize),
) -> String {
    let (index, count) = position;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{WIDTH}" viewBox="0 0 {WIDTH} {WIDTH}">
<defs>
<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#0f172a"/><stop offset="100%" stop-color="#1e1b4b"/></linearGradient>
<marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path d="M0 0L10 5L0 10z" fill="{ACCENT}"/></marker>
</defs>
<rect width="{WIDTH}" height="{WIDTH}" fill="#0f172a"/>
<rect width="{WIDTH}" height="{HEIGHT}" fill="url(#bg)"/>
"##
    );

    let domain = src.skill_domain.replace('_', " ").to_uppercase();
    let badge = wrap_text(&format!("LEARNFORGE · {domain}"), 44.0, 1);
    svg += &text_block(&badge, LEFT, 76.0, 20.0, 0.0, ACCENT, 600);
    svg += &text_block(
        &[format!("{} / {count}", index + 1)],
        1140.0,
        76.0,
        20.0,
        0.0,
        MUTED,
        600,
    );
    let progress = WIDTH as f64 * (index + 1) as f64 / count.max(1) as f64;
    svg += &format!(r#"<rect width="{progress:.0}" height="6" fill="{ACCENT}"/>"#);
    svg += &text_block(
        std::slice::from_ref(&slide.heading),
        LEFT,
        144.0,
        38.0,
        0.0,
        "#f8fafc",
        700,
    );

    let company = src
        .real_world_cases
        .first()
        .map(|c| wrap_text(&c.company_or_system, 44.0, 1))
        .unwrap_or_default();
    match slide.kind {
        SlideKind::Title => {
            let title = wrap_text(&src.title, WIDE / 60.0, 3);
            let below = 220.0 + title.len() as f64 * 76.0;
            svg += &text_block(&title, LEFT, 220.0, 60.0, 76.0, "#f8fafc", 700);
            let summary = wrap_text(&slide.points.join(" "), WIDE / 28.0, 3);
            svg += &text_block(&summary, LEFT, below + 6.0, 28.0, 40.0, BODY, 400);
        }
        SlideKind::Problem => {
            svg += &text_block(&company, LEFT, 192.0, 24.0, 0.0, ACCENT, 600);
            svg += &paragraph(&slide.points);
        }
        SlideKind::MentalModel => match parse_mermaid(&src.mermaid_diagram) {
            Some(graph) => svg += &diagram(&graph),
            None => svg += &paragraph(&slide.points),
        },
        SlideKind::Takeaways => {
            let n = slide.points.len() as f64;
            let height = ((350.0 - (n - 1.0) * 14.0) / n).min(120.0);
            for (i, line) in slide.points.iter().enumerate() {
                let y = 180.0 + i as f64 * (height + 14.0);
                let mid = y + height / 2.0;
                svg += &card(LEFT, y, WIDE, height, "#334155");
                let number = (i + 1).to_string();
                svg += &text_block(&[number], 106.0, mid + 13.0, 36.0, 0.0, ACCENT, 700);
                let lines = wrap_text(line, 1010.0 / 28.0, 2);
                let first = mid + 10.0 - (lines.len() as f64 - 1.0) * 17.0;
                svg += &text_block(&lines, 160.0, first, 28.0, 34.0, BODY, 400);
            }
        }
        SlideKind::Recall => {
            if !slide.points.is_empty() {
                svg += &text_block(&company, LEFT, 192.0, 24.0, 0.0, ACCENT, 600);
                let solution = wrap_text(&slide.points.join(" "), WIDE / 26.0, 3);
                svg += &text_block(&solution, LEFT, 234.0, 26.0, 38.0, BODY, 400);
            }
            svg += &card(LEFT, 340.0, WIDE, 190.0, "#a78bfa");
            let question = slide.lines.last().map_or("", String::as_str);
            let lines = wrap_text(question, 1030.0 / 34.0, 3);
            let first = 447.0 - (lines.len() as f64 - 1.0) * 24.0;
            svg += &text_block(&lines, 120.0, first, 34.0, 48.0, "#f8fafc", 600);
        }
    }

    let caption = wrap_text(caption, WIDE / 30.0, 2);
    if !caption.is_empty() {
        svg += r##"<rect y="560" width="1280" height="130" fill="#000000" fill-opacity="0.6"/>"##;
        let first = 636.0 - (caption.len() as f64 - 1.0) * 21.0;
        for (i, line) in caption.iter().enumerate() {
            svg += &centered(line, 640.0, first + i as f64 * 42.0, 30.0, "#ffffff");
        }
    }
    svg + "</svg>"
}

const FONT: &str = "PingFang TC, -apple-system, Helvetica Neue, sans-serif";
const ACCENT: &str = "#38bdf8";
const MUTED: &str = "#94a3b8";
const BODY: &str = "#e2e8f0";
const LEFT: f64 = 80.0;
/// Usable text width.
const WIDE: f64 = 1120.0;

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn text_block(
    lines: &[String],
    x: f64,
    first_y: f64,
    size: f64,
    line_height: f64,
    color: &str,
    weight: u32,
) -> String {
    let line = |(i, text): (usize, &String)| {
        let y = first_y + i as f64 * line_height;
        let text = escape(text);
        format!(
            r#"<text x="{x:.1}" y="{y:.1}" font-size="{size}" font-weight="{weight}" fill="{color}" font-family="{FONT}">{text}</text>"#
        )
    };
    lines.iter().enumerate().map(line).collect()
}

fn centered(text: &str, x: f64, y: f64, size: f64, color: &str) -> String {
    let text = escape(text);
    format!(
        r#"<text x="{x:.1}" y="{y:.1}" font-size="{size}" font-weight="600" fill="{color}" font-family="{FONT}" text-anchor="middle">{text}</text>"#
    )
}

fn card(x: f64, y: f64, w: f64, h: f64, stroke: &str) -> String {
    format!(
        r##"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="16" fill="#111827" stroke="{stroke}" stroke-width="2"/>"##
    )
}

fn paragraph(lines: &[String]) -> String {
    let lines = wrap_text(&lines.join(" "), WIDE / 36.0, 6);
    text_block(&lines, LEFT, 256.0, 36.0, 54.0, BODY, 400)
}

fn diagram(graph: &Graph) -> String {
    let boxes = layout(graph, LEFT, 190.0, WIDE, 330.0);
    let mut svg = String::new();
    for (from, to) in &graph.edges {
        let (x1, y1) = border_point(&boxes[*from], &boxes[*to]);
        let (x2, y2) = border_point(&boxes[*to], &boxes[*from]);
        svg += &format!(
            r##"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{ACCENT}" stroke-width="3" marker-end="url(#arrow)"/>"##
        );
    }
    for b in &boxes {
        svg += &card(b.x, b.y, b.w, b.h, ACCENT);
        let max_lines = ((b.h - 12.0) / 26.0).floor() as usize;
        let lines = wrap_text(&b.label, (b.w - 20.0) / 21.0, max_lines);
        let first = b.y + b.h / 2.0 + 7.0 - (lines.len() as f64 - 1.0) * 13.0;
        for (i, line) in lines.iter().enumerate() {
            let y = first + i as f64 * 26.0;
            svg += &centered(line, b.x + b.w / 2.0, y, 21.0, "#f8fafc");
        }
    }
    svg
}

/// Where the line between two box centers leaves `from`.
fn border_point(from: &NodeBox, to: &NodeBox) -> (f64, f64) {
    let (cx, cy) = (from.x + from.w / 2.0, from.y + from.h / 2.0);
    let (dx, dy) = (to.x + to.w / 2.0 - cx, to.y + to.h / 2.0 - cy);
    let scale = (from.w / 2.0 / dx.abs()).min(from.h / 2.0 / dy.abs());
    (cx + dx * scale, cy + dy * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::build_storyboard;
    use crate::script::tests::{en_source, zh_source};
    use crate::text::width_em;

    /// `(right edge, y, text)` of every text element.
    fn texts(svg: &str) -> Vec<(f64, f64, String)> {
        let attr = |tag: &str, name: &str| -> f64 {
            let key = format!(" {name}=\"");
            let at = tag.find(&key).unwrap_or_else(|| panic!("{name} in {tag}")) + key.len();
            tag[at..].split('"').next().unwrap().parse().unwrap()
        };
        svg.split("<text")
            .skip(1)
            .map(|t| {
                let (tag, rest) = t.split_once('>').unwrap();
                let body = rest.split("</text>").next().unwrap();
                let body = body
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .replace("&amp;", "&");
                let w = width_em(&body) * attr(tag, "font-size");
                let shown = if tag.contains("middle") { w / 2.0 } else { w };
                (attr(tag, "x") + shown, attr(tag, "y"), body)
            })
            .collect()
    }

    #[test]
    fn canvas_is_square_for_quicklook() {
        let src = zh_source();
        let b = build_storyboard(&src, 52.0);
        let svg = build_slide_svg(&src, &b.slides[0], "字幕", (0, 5));
        assert!(svg.contains(r#"width="1280" height="1280" viewBox="0 0 1280 1280""#));
    }

    #[test]
    fn no_text_leaves_the_frame_even_for_huge_input() {
        let mut huge = zh_source();
        huge.title = "很長的標題 VeryLongTitle ".repeat(20);
        huge.real_world_cases[0].company_or_system = "超長公司名稱".repeat(30);
        huge.skill_domain = "domain_".repeat(30);
        for src in [zh_source(), en_source(), huge] {
            for budget in [52.0, 300.0] {
                let b = build_storyboard(&src, budget);
                for (i, slide) in b.slides.iter().enumerate() {
                    let caption = "字幕內容".repeat(14);
                    let svg = build_slide_svg(&src, slide, &caption, (i, b.slides.len()));
                    for (right, y, text) in texts(&svg) {
                        assert!(right <= 1240.0, "{:?} {text} ends at {right}", slide.kind);
                        assert!(y <= 700.0, "{text} at {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn caption_is_burned_in_and_escaped() {
        let src = en_source();
        let b = build_storyboard(&src, 52.0);
        let svg = build_slide_svg(&src, &b.slides[1], "a < b & \"c\"\u{0}", (1, 5));
        assert!(svg.contains("a &lt; b &amp; &quot;c&quot;</text>"));
        assert!(!svg.contains('\u{0}'), "control characters break the XML");
    }

    #[test]
    fn mental_model_slide_draws_the_diagram_or_falls_back_to_text() {
        let src = zh_source();
        let b = build_storyboard(&src, 52.0);
        let svg = build_slide_svg(&src, &b.slides[2], "", (2, 5));
        assert!(svg.contains("Load Balancer") && svg.contains("marker-end"));

        let mut plain = zh_source();
        plain.mermaid_diagram.clear();
        let svg = build_slide_svg(&plain, &b.slides[2], "", (2, 5));
        assert!(!svg.contains("marker-end"));
        assert!(svg.contains("分散式系統就像"));
    }
}
