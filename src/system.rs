//! Real implementations of the injected seams. `GhRunner` is covered by the
//! integration tests in `tests/real_runner.rs`.

use std::ffi::OsString;
use std::io;
use std::process::{Command, Stdio};
use std::time::Duration;

use jiff::ZonedDateTime;

use crate::app::{Clock, Sleeper};
use crate::fetch::{RunOutput, Runner};

/// Runs the GitHub CLI.
#[derive(Debug, Clone)]
pub struct GhRunner {
    program: OsString,
}

impl GhRunner {
    /// Run `program` instead of `gh` (used by tests).
    pub fn with_program(program: impl Into<OsString>) -> Self {
        GhRunner {
            program: program.into(),
        }
    }
}

impl Default for GhRunner {
    fn default() -> Self {
        GhRunner::with_program("gh")
    }
}

impl Runner for GhRunner {
    fn run(&self, args: &[&str]) -> io::Result<RunOutput> {
        let out = Command::new(&self.program)
            .args(args)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .output()?;
        Ok(RunOutput {
            success: out.status.success(),
            code: out.status.code(),
            stdout: out.stdout,
            stderr: out.stderr,
        })
    }
}

/// The system clock in the system time zone.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> ZonedDateTime {
        ZonedDateTime::now()
    }
}

/// Sleeps the current thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreadSleeper;

impl Sleeper for ThreadSleeper {
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Terminal width from the tty (if known and non-zero), else `$COLUMNS`.
pub fn resolve_width(tty: Option<usize>, columns: Option<&str>) -> Option<usize> {
    tty.filter(|w| *w > 0).or_else(|| {
        columns
            .and_then(|c| c.trim().parse::<usize>().ok())
            .filter(|w| *w > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn system_clock_is_now() {
        let before = jiff::Timestamp::now();
        let now = SystemClock.now().timestamp();
        assert!(now >= before);
    }

    #[test]
    fn thread_sleeper_sleeps() {
        let start = Instant::now();
        ThreadSleeper.sleep(Duration::from_millis(5));
        assert!(start.elapsed() >= Duration::from_millis(5));
    }

    #[test]
    fn default_runner_is_gh() {
        assert_eq!(GhRunner::default().program, "gh");
    }

    #[test]
    fn width_resolution() {
        assert_eq!(resolve_width(Some(80), Some("100")), Some(80));
        assert_eq!(resolve_width(Some(0), Some("100")), Some(100));
        assert_eq!(resolve_width(None, Some(" 120 ")), Some(120));
        assert_eq!(resolve_width(None, Some("0")), None);
        assert_eq!(resolve_width(None, Some("wide")), None);
        assert_eq!(resolve_width(None, None), None);
    }
}
