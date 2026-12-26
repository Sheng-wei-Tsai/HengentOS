//! Child processes with a hard timeout.

use anyhow::{Context, Result, bail};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Runs a command to completion and returns stdout. Kills it after `timeout`.
pub fn run(cmd: &mut Command, timeout: Duration) -> Result<String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to start {name}"))?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{name} timed out after {:.1}s", timeout.as_secs_f64());
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    if !status.success() {
        let log = stderr.join().unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(5).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        bail!("{name} failed ({status}): {}", tail.join("\n"));
    }
    Ok(stdout.join().unwrap_or_default())
}

/// Finds a Homebrew tool. Apps started from Finder do not have Homebrew on `PATH`.
pub fn tool(name: &str) -> PathBuf {
    ["/opt/homebrew/bin", "/usr/local/bin"]
        .iter()
        .map(|dir| PathBuf::from(dir).join(name))
        .find(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Reads a pipe on its own thread so a full pipe cannot block the child.
fn drain(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_stdout_and_reports_stderr() {
        let sh = |script: &str| {
            run(
                Command::new("/bin/sh").args(["-c", script]),
                Duration::from_secs(10),
            )
        };
        assert_eq!(sh("echo hi").unwrap(), "hi\n");
        // More than a pipe buffer must not deadlock.
        assert_eq!(
            sh("head -c 300000 /dev/zero | tr '\\0' x").unwrap().len(),
            300_000
        );
        let err = sh("echo broken >&2; exit 3").unwrap_err().to_string();
        assert!(err.contains("broken"), "{err}");
    }

    #[test]
    fn kills_a_hung_process() {
        let start = Instant::now();
        let err = run(
            Command::new("/bin/sleep").arg("30"),
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
