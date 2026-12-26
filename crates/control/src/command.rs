//! Runs local programs without a shell, with a timeout and a clean environment.

use crate::SourceError;
use serde::Serialize;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Output beyond this is dropped. Plans and reports are far smaller.
pub(crate) const MAX_OUTPUT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub timeout: Duration,
    /// Where it runs. `None` for a command that doesn't depend on it.
    pub dir: Option<PathBuf>,
}

impl CommandSpec {
    pub fn new(program: &Path, args: &[&str], timeout_secs: u64) -> Self {
        Self {
            program: program.to_path_buf(),
            args: args.iter().map(|a| a.to_string()).collect(),
            timeout: Duration::from_secs(timeout_secs),
            dir: None,
        }
    }

    pub fn in_dir(mut self, dir: &Path) -> Self {
        self.dir = Some(dir.to_path_buf());
        self
    }

    /// The command as text, for showing to a person. Never executed.
    pub fn display(&self) -> String {
        let program = self.program.file_name().unwrap_or_default();
        let command = std::iter::once(program.to_string_lossy().into_owned())
            .chain(self.args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ");
        match &self.dir {
            Some(dir) => format!("cd {} && {command}", dir.display()),
            None => command,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandError {
    NotStarted,
    TimedOut,
}

impl From<CommandError> for SourceError {
    fn from(err: CommandError) -> Self {
        match err {
            CommandError::NotStarted => Self::Missing,
            CommandError::TimedOut => Self::TimedOut,
        }
    }
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError>;
}

pub struct SystemRunner {
    home: PathBuf,
}

impl SystemRunner {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
        }
    }
}

impl CommandRunner for SystemRunner {
    fn run(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
        let home = self.home.display();
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .env_clear()
            .env("HOME", &self.home)
            .env(
                "PATH",
                format!(
                    "{home}/.cargo/bin:{home}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
                ),
            )
            .env("LANG", "en_US.UTF-8")
            .env("NONINTERACTIVE", "1")
            // A preview must not update Homebrew itself.
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Its own process group, so a timeout also stops its children.
            .process_group(0);
        // The SSH socket lets git reach a remote without asking for a passphrase.
        for name in ["USER", "LOGNAME", "TMPDIR", "SSH_AUTH_SOCK"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }

        if let Some(dir) = &spec.dir {
            command.current_dir(dir);
        }

        let mut child = command.spawn().map_err(|_| CommandError::NotStarted)?;
        let deadline = Instant::now() + spec.timeout;
        let stdout = read_in_background(child.stdout.take());
        let stderr = read_in_background(child.stderr.take());
        let time_left = || deadline.saturating_duration_since(Instant::now());

        // Both pipes close when the program and its children are done.
        let (Ok(stdout), Ok(stderr)) = (
            stdout.recv_timeout(time_left()),
            stderr.recv_timeout(time_left()),
        ) else {
            stop_group(&mut child);
            return Err(CommandError::TimedOut);
        };
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return Ok(CommandOutput {
                        exit_code: status.code(),
                        stdout,
                        stderr,
                    });
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    stop_group(&mut child);
                    return Err(CommandError::TimedOut);
                }
            }
        }
    }
}

fn read_in_background(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.by_ref().take(MAX_OUTPUT_BYTES).read_to_end(&mut bytes);
            // Keep draining so the program is not blocked on a full pipe.
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        }
        let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    rx
}

/// Stops the program and everything it started.
fn stop_group(child: &mut Child) {
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn run(program: &str, args: &[&str], timeout: Duration) -> Result<CommandOutput, CommandError> {
        let mut spec = CommandSpec::new(Path::new(program), args, 0);
        spec.timeout = timeout;
        SystemRunner::new(Path::new("/tmp/synthetic-home")).run(&spec)
    }

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn arguments_are_passed_literally_not_through_a_shell() {
        let out = run("/bin/echo", &["$(whoami)", ";", "a b"], LONG).unwrap();
        assert!(out.success());
        assert_eq!(out.stdout, "$(whoami) ; a b\n");
    }

    #[test]
    fn a_command_can_run_in_a_folder() {
        let spec = CommandSpec::new(Path::new("/bin/pwd"), &["-P"], 20).in_dir(Path::new("/usr"));
        assert_eq!(spec.display(), "cd /usr && pwd -P");
        let out = SystemRunner::new(Path::new("/tmp/synthetic-home"))
            .run(&spec)
            .unwrap();
        assert_eq!(out.stdout, "/usr\n");
    }

    #[test]
    fn failure_is_reported_with_its_exit_code() {
        let out = run("/usr/bin/false", &[], LONG).unwrap();
        assert!(!out.success());
        assert_eq!(out.exit_code, Some(1));
        assert_eq!(
            run("/nonexistent/tool", &[], LONG),
            Err(CommandError::NotStarted)
        );
    }

    #[test]
    fn inherited_variables_do_not_reach_the_program() {
        // Cargo sets CARGO_* for this test process.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let out = run("/usr/bin/env", &[], LONG).unwrap().stdout;
        assert!(!out.contains("CARGO_"), "{out}");
        assert!(out.contains("HOME=/tmp/synthetic-home\n"), "{out}");
        assert!(out.contains("NONINTERACTIVE=1\n"), "{out}");
    }

    #[test]
    fn slow_programs_and_their_children_are_stopped() {
        let start = Instant::now();
        // /usr/bin/time starts sleep as a child that holds the output pipes open.
        let out = run(
            "/usr/bin/time",
            &["/bin/sleep", "15"],
            Duration::from_millis(200),
        );
        assert_eq!(out, Err(CommandError::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn input_is_closed_so_prompts_fail_instead_of_hanging() {
        let out = run("/bin/cat", &[], LONG).unwrap();
        assert_eq!(out.stdout, "");
    }

    #[test]
    fn large_output_does_not_block_the_program() {
        let out = run("/usr/bin/seq", &["1", "200000"], LONG).unwrap();
        assert!(out.stdout.ends_with("200000\n"));
    }
}
