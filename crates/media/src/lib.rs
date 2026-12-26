mod captions;
mod diagram;
mod process;
mod render;
mod script;
mod slides;
mod text;
mod tts;

pub use script::ShortSource;

use anyhow::{Context, Result, bail};
use learnforge_core::MediaConfig;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct ClipResult {
    pub deep_link: Option<String>,
    pub local_clip_rel_path: Option<String>,
}

/// Builds a timestamped YouTube deep-link and, when enabled, uses yt-dlp + ffmpeg
/// to extract only the 60-90s highlight segment without downloading the full video.
pub fn prepare_highlight_clip(
    source_url: &str,
    slug: &str,
    start_secs: Option<u32>,
    brain_dir: &Path,
    media_cfg: &MediaConfig,
    force_download: bool,
) -> Result<ClipResult> {
    let is_youtube = source_url.contains("youtube.com/watch") || source_url.contains("youtu.be/");
    if !is_youtube {
        return Ok(ClipResult {
            deep_link: None,
            local_clip_rel_path: None,
        });
    }

    let start = start_secs.unwrap_or(30);
    let deep_link = if source_url.contains('?') {
        format!("{source_url}&t={start}s")
    } else {
        format!("{source_url}?t={start}s")
    };

    if !(media_cfg.enable_clip_download || force_download) {
        return Ok(ClipResult {
            deep_link: Some(deep_link),
            local_clip_rel_path: None,
        });
    }

    let media_dir = brain_dir.join("media");
    std::fs::create_dir_all(&media_dir)
        .with_context(|| format!("failed to create media dir {}", media_dir.display()))?;

    let end = start.saturating_add(media_cfg.clip_duration_secs.max(30));
    let section = format!("*{start}-{end}");
    let out_file = media_dir.join(format!("{slug}-clip.mp4"));

    let status = Command::new("yt-dlp")
        .args([
            "--download-sections",
            &section,
            "--force-keyframes-at-cuts",
            "-f",
            "bestvideo[height<=720][ext=mp4]+bestaudio[ext=m4a]/best[height<=720][ext=mp4]/best",
            "--merge-output-format",
            "mp4",
            "-o",
            out_file.to_str().unwrap_or("clip.mp4"),
            source_url,
        ])
        .status();

    let local_clip_rel_path = match status {
        Ok(s) if s.success() && out_file.exists() => Some(format!("media/{slug}-clip.mp4")),
        _ => None,
    };

    Ok(ClipResult {
        deep_link: Some(deep_link),
        local_clip_rel_path,
    })
}

/// Longest short allowed, and the default.
pub const MAX_SHORT_SECS: u32 = 60;
/// Below this, five slides cannot say anything useful.
pub const MIN_SHORT_SECS: u32 = 20;

#[derive(Debug, Clone)]
pub struct ShortOptions {
    /// `say` voice name; picked from the card's language when `None`.
    pub voice: Option<String>,
    /// Hard limit. The video lasts at least 75% of it (45-60s by default).
    pub max_secs: u32,
    /// Keep slides, audio clips, and captions for debugging.
    pub keep_workdir: bool,
}

impl Default for ShortOptions {
    fn default() -> Self {
        Self {
            voice: None,
            max_secs: MAX_SHORT_SECS,
            keep_workdir: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortStage {
    Narration,
    Slides,
    Encoding,
}

#[derive(Debug, Clone)]
pub struct ShortVideo {
    pub path: PathBuf,
    pub duration_ms: u64,
    pub slides: usize,
    /// `None` when the system default voice was used.
    pub voice: Option<String>,
    /// Caption frames that fell back to a solid background.
    pub blank_frames: usize,
    pub work_dir: Option<PathBuf>,
}

/// Phase 4: renders a narrated multi-slide recap of one concept to
/// `brain/media/<slug>-short.mp4`, fully offline (`say` + QuickLook + ffmpeg).
/// Blocks for several seconds; `on_stage` is called as each stage starts.
pub fn generate_narrated_short(
    src: &ShortSource,
    brain_dir: &Path,
    options: &ShortOptions,
    mut on_stage: impl FnMut(ShortStage),
) -> Result<ShortVideo> {
    let media_dir = brain_dir.join("media");
    std::fs::create_dir_all(&media_dir)
        .with_context(|| format!("failed to create media dir {}", media_dir.display()))?;
    let work = WorkDir::create(options.keep_workdir)?;
    let max_ms = u64::from(options.max_secs.clamp(MIN_SHORT_SECS, MAX_SHORT_SECS)) * 1000;

    on_stage(ShortStage::Narration);
    // Aim at 87% so an estimate that is a little off still lands in range.
    let board = script::build_storyboard(src, max_ms as f64 / 1000.0 * 0.87);
    let voice = tts::pick_voice(&tts::list_voices(), board.lang, options.voice.as_deref())?;
    let narrations: Vec<String> = board
        .slides
        .iter()
        .map(|s| s.narration(board.lang))
        .collect();
    let clips = narrate(&narrations, voice.as_deref(), &work.path)?;
    let clip_ms = clips
        .iter()
        .map(|clip| render::probe_ms(clip))
        .collect::<Result<Vec<_>>>()?;
    if clip_ms.contains(&0) {
        bail!("macOS `say` produced an empty clip");
    }
    // AAC framing can add a few milliseconds, so stay clear of the limit.
    let timeline = captions::plan_timeline(&clip_ms, max_ms * 3 / 4, max_ms - 400);
    let cues = captions::build_cues(&narrations, &timeline, board.lang);

    on_stage(ShortStage::Slides);
    let count = board.slides.len();
    let svgs: Vec<String> = cues
        .iter()
        .map(|c| slides::build_slide_svg(src, &board.slides[c.slide], &c.text, (c.slide, count)))
        .collect();
    let frames: Vec<render::Frame> = render::rasterize(&svgs, &work.path)?
        .into_iter()
        .zip(&cues)
        .map(|(image, cue)| render::Frame {
            image,
            duration_ms: cue.end_ms - cue.start_ms,
        })
        .collect();

    on_stage(ShortStage::Encoding);
    // Written under another name first, so a failed run keeps the previous video.
    let path = media_dir.join(format!("{}-short.mp4", src.slug));
    let partial = media_dir.join(format!(".{}-short.{}.part", src.slug, std::process::id()));
    let job = render::EncodeJob {
        work_dir: &work.path,
        frames: &frames,
        clips: &clips,
        timeline: &timeline,
        srt: &captions::to_srt(&cues),
        lang: board.lang,
    };
    let finished = render::encode(&job, &partial)
        .and_then(|()| render::probe_ms(&partial))
        .and_then(|ms| Ok(std::fs::rename(&partial, &path).map(|()| ms)?));
    if finished.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    Ok(ShortVideo {
        duration_ms: finished.with_context(|| format!("failed to render {}", path.display()))?,
        path,
        slides: count,
        voice,
        blank_frames: frames.iter().filter(|f| f.image.is_none()).count(),
        work_dir: options.keep_workdir.then(|| work.path.clone()),
    })
}

/// Synthesizes one clip per slide, in parallel.
fn narrate(narrations: &[String], voice: Option<&str>, dir: &Path) -> Result<Vec<PathBuf>> {
    std::thread::scope(|scope| {
        let jobs: Vec<_> = narrations
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let clip = dir.join(format!("slide-{i}.aiff"));
                scope.spawn(move || tts::synthesize(text, voice, &clip).map(|()| clip))
            })
            .collect();
        jobs.into_iter()
            .map(|job| job.join().expect("narration thread panicked"))
            .collect()
    })
}

/// Private scratch directory, removed on drop unless it should be kept.
struct WorkDir {
    path: PathBuf,
    keep: bool,
}

impl WorkDir {
    fn create(keep: bool) -> Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let name = format!("learnforge-short-{}-{nanos}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path)
            .with_context(|| format!("failed to create {}", path.display()))?;
        Ok(Self { path, keep })
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_youtube_deep_link_without_downloading() {
        let cfg = MediaConfig {
            enable_clip_download: false,
            clip_duration_secs: 75,
        };
        let res = prepare_highlight_clip(
            "https://www.youtube.com/watch?v=abc123",
            "test-slug",
            Some(95),
            Path::new("/tmp"),
            &cfg,
            false,
        )
        .unwrap();

        assert_eq!(
            res.deep_link.as_deref(),
            Some("https://www.youtube.com/watch?v=abc123&t=95s")
        );
        assert!(res.local_clip_rel_path.is_none());
    }
}
