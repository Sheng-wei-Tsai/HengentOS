//! Rasterizes slides with QuickLook and muxes the final mp4 with ffmpeg.

use crate::captions::Timeline;
use crate::process::{run, tool};
use crate::slides::{HEIGHT, WIDTH};
use crate::text::Lang;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const RASTER_TIMEOUT: Duration = Duration::from_secs(15);
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const ENCODE_TIMEOUT: Duration = Duration::from_secs(120);
/// Frame shown when a slide image could not be rendered.
const SOLID_FRAME: &str = "solid.png";

/// One still image and how long it is shown. `image` is a file name in the work
/// directory; `None` means rasterizing failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub image: Option<String>,
    pub duration_ms: u64,
}

/// Renders all SVGs in one `qlmanage` call. Failed slides come back as `None`.
pub fn rasterize(svgs: &[String], work_dir: &Path) -> Result<Vec<Option<String>>> {
    let mut cmd = Command::new("/usr/bin/qlmanage");
    cmd.args(["-t", "-s", &WIDTH.to_string(), "-o"])
        .arg(work_dir);
    for (i, svg) in svgs.iter().enumerate() {
        let path = work_dir.join(format!("frame-{i:02}.svg"));
        std::fs::write(&path, svg)?;
        cmd.arg(path);
    }
    // Whatever was rendered before a failure or timeout is still used.
    let _ = run(&mut cmd, RASTER_TIMEOUT);
    Ok((0..svgs.len())
        .map(|i| format!("frame-{i:02}.svg.png"))
        .map(|name| {
            let size = std::fs::metadata(work_dir.join(&name)).map_or(0, |m| m.len());
            (size > 0).then_some(name)
        })
        .collect())
}

/// Input list for ffmpeg's concat demuxer.
pub fn concat_list(frames: &[Frame]) -> String {
    let name = |f: &Frame| f.image.clone().unwrap_or_else(|| SOLID_FRAME.into());
    let mut list = String::from("ffconcat version 1.0\n");
    for frame in frames {
        let secs = frame.duration_ms as f64 / 1000.0;
        list += &format!("file '{}'\nduration {secs:.3}\n", name(frame));
    }
    // The demuxer ignores the last duration unless the file is listed again.
    if let Some(last) = frames.last() {
        list += &format!("file '{}'\n", name(last));
    }
    list
}

/// Audio graph: each narration clip is sped up by the timeline's tempo and padded
/// to its slide's display time. ffmpeg input 0 is video, so clips start at 1.
pub fn filter_graph(timeline: &Timeline) -> String {
    let mut graph = format!("[0:v]fps=25,crop={WIDTH}:{HEIGHT}:0:0,format=yuv420p,setsar=1[v];");
    let mut labels = String::new();
    for (i, slide_ms) in timeline.slide_ms.iter().enumerate() {
        let secs = *slide_ms as f64 / 1000.0;
        graph += &format!(
            "[{}:a]aresample=44100,atempo={:.4},apad,atrim=0:{secs:.3},asetpts=N/SR/TB[a{i}];",
            i + 1,
            timeline.tempo
        );
        labels += &format!("[a{i}]");
    }
    graph + &format!("{labels}concat=n={}:v=0:a=1[a]", timeline.slide_ms.len())
}

pub fn probe_ms(path: &Path) -> Result<u64> {
    let mut cmd = Command::new(tool("ffprobe"));
    cmd.args(["-v", "error", "-show_entries", "format=duration"])
        .args(["-of", "csv=p=0"])
        .arg(path);
    let out = run(&mut cmd, PROBE_TIMEOUT)?;
    let secs: f64 = out
        .trim()
        .parse()
        .with_context(|| format!("no duration in {}", path.display()))?;
    Ok((secs * 1000.0).round() as u64)
}

/// Files that make up one video. `frames` and `srt` live in `work_dir`.
pub struct EncodeJob<'a> {
    pub work_dir: &'a Path,
    pub frames: &'a [Frame],
    pub clips: &'a [PathBuf],
    pub timeline: &'a Timeline,
    pub srt: &'a str,
    pub lang: Lang,
}

pub fn encode(job: &EncodeJob, out: &Path) -> Result<()> {
    let dir = job.work_dir;
    if job.frames.iter().any(|f| f.image.is_none()) {
        let source = format!("color=c=0x0f172a:s={WIDTH}x{WIDTH}");
        let mut cmd = Command::new(tool("ffmpeg"));
        cmd.args(["-y", "-v", "error", "-f", "lavfi", "-i", &source])
            .args(["-frames:v", "1", "-pix_fmt", "rgba"])
            .arg(dir.join(SOLID_FRAME));
        run(&mut cmd, ENCODE_TIMEOUT)?;
    }
    let list = dir.join("frames.ffconcat");
    let srt = dir.join("captions.srt");
    std::fs::write(&list, concat_list(job.frames))?;
    std::fs::write(&srt, job.srt)?;

    let captions_input = format!("{}:s", job.clips.len() + 1);
    let language = match job.lang {
        Lang::ZhHant => "language=chi",
        Lang::En => "language=eng",
    };
    let secs = format!("{:.3}", job.timeline.total_ms() as f64 / 1000.0);
    let mut cmd = Command::new(tool("ffmpeg"));
    cmd.args(["-y", "-v", "error", "-f", "concat", "-i"])
        .arg(&list);
    for clip in job.clips {
        cmd.arg("-i").arg(clip);
    }
    cmd.arg("-i")
        .arg(&srt)
        .args(["-filter_complex", &filter_graph(job.timeline)])
        .args(["-map", "[v]", "-map", "[a]", "-map", &captions_input])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-tune",
            "stillimage",
        ])
        .args(["-c:a", "aac", "-b:a", "128k", "-c:s", "mov_text"])
        // Captions are burned in too. QuickTime and WebKit keep this track off until
        // the user turns subtitles on, so they are not shown twice.
        .args(["-metadata:s:s:0", language])
        .args(["-t", &secs, "-movflags", "+faststart", "-f", "mp4"])
        .arg(out);
    run(&mut cmd, ENCODE_TIMEOUT).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::plan_timeline;

    #[test]
    fn failed_slides_fall_back_to_the_solid_frame() {
        let frames = [
            Frame {
                image: Some("a.png".into()),
                duration_ms: 1_240,
            },
            Frame {
                image: None,
                duration_ms: 2_000,
            },
        ];
        assert_eq!(
            concat_list(&frames),
            "ffconcat version 1.0\nfile 'a.png'\nduration 1.240\nfile 'solid.png'\nduration 2.000\nfile 'solid.png'\n"
        );
    }

    #[test]
    fn audio_is_padded_to_slide_times() {
        let graph = filter_graph(&plan_timeline(&[1_000, 2_000], 0, 60_000));
        assert!(
            graph.contains("[1:a]aresample=44100,atempo=1.0000,apad,atrim=0:1.400"),
            "{graph}"
        );
        assert!(
            graph.contains("[2:a]") && graph.contains("atrim=0:2.400"),
            "{graph}"
        );
        assert!(graph.contains("concat=n=2:v=0:a=1[a]"), "{graph}");
        assert!(graph.contains("crop=1280:720:0:0"), "{graph}");
    }

    /// Real ffmpeg: one slide failed to rasterize, and the video is still valid.
    #[test]
    fn encodes_a_valid_video_when_rasterizing_failed() {
        let ffmpeg = tool("ffmpeg");
        if Command::new(&ffmpeg).arg("-version").output().is_err() {
            eprintln!("skipped: ffmpeg is not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("learnforge-render-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clips: Vec<PathBuf> = (0..2)
            .map(|i| {
                let clip = dir.join(format!("{i}.wav"));
                let mut cmd = Command::new(&ffmpeg);
                cmd.args(["-y", "-f", "lavfi", "-i", "sine=duration=1"])
                    .arg(&clip);
                run(&mut cmd, Duration::from_secs(20)).unwrap();
                clip
            })
            .collect();
        let clip_ms: Vec<u64> = clips.iter().map(|c| probe_ms(c).unwrap()).collect();
        assert_eq!(clip_ms, [1_000, 1_000]);

        // An SVG QuickLook cannot draw, next to a frame that was never rendered.
        let mut images = rasterize(&["not an svg".into()], &dir).unwrap();
        images.push(None);
        let timeline = plan_timeline(&clip_ms, 0, 60_000);
        let frames: Vec<Frame> = images
            .into_iter()
            .zip(&timeline.slide_ms)
            .map(|(image, ms)| Frame {
                image,
                duration_ms: *ms,
            })
            .collect();
        let out = dir.join("out.mp4");
        let job = EncodeJob {
            work_dir: &dir,
            frames: &frames,
            clips: &clips,
            timeline: &timeline,
            srt: "1\n00:00:00,000 --> 00:00:01,400\n你好\n\n",
            lang: Lang::ZhHant,
        };
        encode(&job, &out).unwrap();
        assert!(probe_ms(&out).unwrap().abs_diff(timeline.total_ms()) <= 100);

        let mut probe = Command::new(tool("ffprobe"));
        probe
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,width,height",
            ])
            .args(["-of", "csv=p=0"])
            .arg(&out);
        let streams = run(&mut probe, PROBE_TIMEOUT).unwrap();
        assert!(streams.contains("h264,1280,720"), "{streams}");
        assert!(streams.contains("aac"), "{streams}");
        assert!(streams.contains("mov_text"), "{streams}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
