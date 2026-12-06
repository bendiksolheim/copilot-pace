//! Single run and loop mode, generic over every side effect.

use std::fmt;
use std::io::Write;
use std::time::Duration;

use jiff::ZonedDateTime;
use jiff::civil::Date;

use crate::args::{self, Command, Env, USAGE};
use crate::calendar::{self, Period, Rules};
use crate::config::Config;
use crate::fetch::{self, FetchError, Runner};
use crate::model::{self, Usage};
use crate::pace;
use crate::ratelimit::{Backoff, Outcome};
use crate::render::{self, Line, PaceView, Style};

/// Current time in the local time zone.
pub trait Clock {
    fn now(&self) -> ZonedDateTime;
}

/// Blocks for a duration.
pub trait Sleeper {
    fn sleep(&mut self, d: Duration);
}

/// The output terminal.
pub trait Terminal {
    /// Width in columns, if known.
    fn width(&self) -> Option<usize>;
}

/// All side effects the app needs.
pub struct Io<'a> {
    pub runner: &'a dyn Runner,
    pub clock: &'a dyn Clock,
    pub sleeper: &'a mut dyn Sleeper,
    pub terminal: &'a dyn Terminal,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

/// Exit codes.
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAILURE: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

/// Clears the line and returns the cursor to column 0.
const REDRAW: &str = "\r\x1b[2K";

#[derive(Debug, Clone, PartialEq)]
pub enum AppError {
    Fetch(FetchError),
    Parse(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Fetch(e) => e.fmt(f),
            AppError::Parse(e) => write!(f, "could not parse response: {e}"),
        }
    }
}

/// Parse arguments and run. `max_iterations` bounds loop mode (for tests);
/// `None` loops forever. Returns the process exit code.
pub fn main<I>(args: I, env: &Env, io: &mut Io, max_iterations: Option<usize>) -> i32
where
    I: IntoIterator,
    I::Item: Into<std::ffi::OsString>,
{
    match args::parse(args, env) {
        Err(e) => {
            let _ = writeln!(io.err, "copilot-pace: {e}\nRun with --help for usage.");
            EXIT_USAGE
        }
        Ok(Command::Help) => print(io, USAGE.trim_end()),
        Ok(Command::Version) => print(io, concat!("copilot-pace ", env!("CARGO_PKG_VERSION"))),
        Ok(Command::Run(cfg)) => match cfg.every {
            None => run_once(&cfg, io),
            Some(minutes) => run_loop(&cfg, minutes, io, max_iterations),
        },
    }
}

fn print(io: &mut Io, text: &str) -> i32 {
    match writeln!(io.out, "{text}") {
        Ok(()) => EXIT_OK,
        Err(_) => EXIT_FAILURE,
    }
}

/// Fetch and parse the current usage.
pub fn load(runner: &dyn Runner) -> Result<Usage, AppError> {
    let response = fetch::fetch(runner).map_err(AppError::Fetch)?;
    model::parse(&response.body).map_err(AppError::Parse)
}

/// Combine usage, configuration and dates into a renderable line.
pub fn build_line(
    cfg: &Config,
    usage: &Usage,
    fetched_at: &ZonedDateTime,
    today: Date,
    stale: bool,
) -> Line {
    let period = usage
        .reset_date
        .map_or_else(|| Period::month_of(today), Period::from_reset);
    let rules = Rules {
        include_weekends: cfg.include_weekends,
        skip: &cfg.skip,
    };
    let counts = calendar::counts(period, rules, today);
    let allowance = usage.effective_allowance(cfg.allowance);
    let pace = match (allowance, usage.used) {
        (Some(a), Some(u)) => {
            pace::compute(a, u, counts).map_or(PaceView::NoWorkingDays, PaceView::Known)
        }
        _ => PaceView::Unknown,
    };
    let t = fetched_at.time();
    Line {
        used: usage.used,
        allowance,
        pace,
        updated: format!("{:02}:{:02}", t.hour(), t.minute()),
        stale,
    }
}

fn style(cfg: &Config, terminal: &dyn Terminal) -> Style {
    Style {
        color: cfg.color,
        width: terminal.width(),
    }
}

/// Fetch once and print one line. Non-zero exit on failure.
pub fn run_once(cfg: &Config, io: &mut Io) -> i32 {
    let now = io.clock.now();
    match load(io.runner) {
        Ok(usage) => {
            let line = build_line(cfg, &usage, &now, now.date(), false);
            print(io, &render::render(&line, style(cfg, io.terminal)))
        }
        Err(e) => {
            let _ = writeln!(io.err, "copilot-pace: {e}");
            EXIT_FAILURE
        }
    }
}

/// Fetch, redraw in place, sleep; repeat. On failure the last good data is
/// kept with a stale marker. Returns when `max_iterations` is reached or
/// output can no longer be written.
pub fn run_loop(cfg: &Config, minutes: u64, io: &mut Io, max_iterations: Option<usize>) -> i32 {
    let every = Duration::from_secs(minutes.saturating_mul(60));
    let mut last: Option<(Usage, ZonedDateTime)> = None;
    let mut backoff = Backoff::default();
    let mut iterations = 0;
    loop {
        let now = io.clock.now();
        let error = match load(io.runner) {
            Ok(usage) => {
                last = Some((usage, now.clone()));
                None
            }
            Err(e) => Some(e),
        };
        let style = style(cfg, io.terminal);
        let text = match &last {
            Some((usage, at)) => render::render(
                &build_line(cfg, usage, at, now.date(), error.is_some()),
                style,
            ),
            None => render::render_error(
                &error.as_ref().map(ToString::to_string).unwrap_or_default(),
                style,
            ),
        };
        if write!(io.out, "{REDRAW}{text}")
            .and_then(|()| io.out.flush())
            .is_err()
        {
            return EXIT_FAILURE;
        }
        iterations += 1;
        if max_iterations.is_some_and(|max| iterations >= max) {
            return EXIT_OK;
        }
        let outcome = match &error {
            None => Outcome::Success,
            Some(AppError::Fetch(e)) => e
                .rate_limited_response()
                .map_or(Outcome::Failed, Outcome::RateLimited),
            Some(AppError::Parse(_)) => Outcome::Failed,
        };
        let wait = backoff.next(every, outcome, now.timestamp().as_second());
        io.sleeper.sleep(wait);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::tests::{FakeRunner, fail_output, http, ok_output};
    use crate::model::Allowance;
    use jiff::civil::date;
    use jiff::tz::{TimeZone, offset};
    use std::cell::{Cell, RefCell};
    use std::io;

    const FIXTURE: &str = include_str!("../tests/fixtures/copilot_internal_user.json");

    fn at(d: Date, h: i8, m: i8) -> ZonedDateTime {
        d.at(h, m, 0, 0)
            .to_zoned_datetime(TimeZone::fixed(offset(1)))
            .unwrap()
    }

    /// Returns the given times in order; the last one repeats.
    struct StepClock {
        times: Vec<ZonedDateTime>,
        next: Cell<usize>,
    }

    impl StepClock {
        fn new(times: Vec<ZonedDateTime>) -> Self {
            StepClock {
                times,
                next: Cell::new(0),
            }
        }
    }

    impl Clock for StepClock {
        fn now(&self) -> ZonedDateTime {
            let i = self.next.get().min(self.times.len() - 1);
            self.next.set(i + 1);
            self.times[i].clone()
        }
    }

    #[derive(Default)]
    struct RecordingSleeper(Vec<Duration>);

    impl Sleeper for RecordingSleeper {
        fn sleep(&mut self, d: Duration) {
            self.0.push(d);
        }
    }

    struct Width(Option<usize>);

    impl Terminal for Width {
        fn width(&self) -> Option<usize> {
            self.0
        }
    }

    /// A writer that fails after `ok` successful writes.
    struct FailingWriter {
        ok: RefCell<usize>,
    }

    impl Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut ok = self.ok.borrow_mut();
            if *ok == 0 {
                return Err(io::Error::other("closed"));
            }
            *ok -= 1;
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Harness {
        runner: FakeRunner,
        clock: StepClock,
        sleeper: RecordingSleeper,
        width: Width,
        out: Vec<u8>,
        err: Vec<u8>,
    }

    impl Harness {
        fn new(results: Vec<io::Result<crate::fetch::RunOutput>>) -> Self {
            Harness {
                runner: FakeRunner::new(results),
                clock: StepClock::new(vec![at(date(2026, 12, 7), 11, 20)]),
                sleeper: RecordingSleeper::default(),
                width: Width(None),
                out: Vec::new(),
                err: Vec::new(),
            }
        }

        fn main(&mut self, args: &[&str], max: Option<usize>) -> i32 {
            let mut all = vec!["copilot-pace", "--no-color"];
            all.extend_from_slice(args);
            let mut io = Io {
                runner: &self.runner,
                clock: &self.clock,
                sleeper: &mut self.sleeper,
                terminal: &self.width,
                out: &mut self.out,
                err: &mut self.err,
            };
            main(all, &Env::default(), &mut io, max)
        }

        fn out(&self) -> String {
            String::from_utf8(self.out.clone()).unwrap()
        }

        fn err(&self) -> String {
            String::from_utf8(self.err.clone()).unwrap()
        }
    }

    fn good() -> io::Result<crate::fetch::RunOutput> {
        ok_output(&http("200 OK", &[], FIXTURE))
    }

    fn not_found() -> io::Result<crate::fetch::RunOutput> {
        fail_output(
            &http("404 Not Found", &[], "{}"),
            "gh: Not Found (HTTP 404)",
        )
    }

    const MON_DEC_7: &str = "Copilot ▕████░░░░░░▏ 4969/13900 · today ≤ 3022 (+1947 ▲) · 470/day for 19 days · → 22857 EOM · 11:20";

    #[test]
    fn single_run_success() {
        let mut h = Harness::new(vec![good()]);
        assert_eq!(h.main(&[], None), EXIT_OK);
        assert_eq!(h.out(), format!("{MON_DEC_7}\n"));
        assert_eq!(h.err(), "");
        assert!(h.sleeper.0.is_empty());
    }

    #[test]
    fn single_run_respects_width() {
        let mut h = Harness::new(vec![good()]);
        h.width = Width(Some(20));
        h.main(&[], None);
        assert_eq!(h.out(), "Copilot ▕████░░░░░░…\n");
    }

    #[test]
    fn single_run_fetch_failure() {
        let mut h = Harness::new(vec![not_found()]);
        assert_eq!(h.main(&[], None), EXIT_FAILURE);
        assert_eq!(h.out(), "");
        assert_eq!(h.err(), "copilot-pace: gh: Not Found (HTTP 404)\n");
    }

    #[test]
    fn single_run_parse_failure() {
        let mut h = Harness::new(vec![ok_output(&http("200 OK", &[], "<html>"))]);
        assert_eq!(h.main(&[], None), EXIT_FAILURE);
        assert!(
            h.err()
                .starts_with("copilot-pace: could not parse response: invalid JSON")
        );
    }

    #[test]
    fn single_run_write_failure() {
        let runner = FakeRunner::new(vec![good()]);
        let clock = StepClock::new(vec![at(date(2026, 12, 7), 11, 20)]);
        let mut sleeper = RecordingSleeper::default();
        let mut out = FailingWriter {
            ok: RefCell::new(0),
        };
        let mut err = Vec::new();
        let mut io = Io {
            runner: &runner,
            clock: &clock,
            sleeper: &mut sleeper,
            terminal: &Width(None),
            out: &mut out,
            err: &mut err,
        };
        assert_eq!(main(["x"], &Env::default(), &mut io, None), EXIT_FAILURE);
    }

    #[test]
    fn usage_error_help_and_version() {
        let mut h = Harness::new(vec![good()]);
        assert_eq!(h.main(&["--every", "0"], None), EXIT_USAGE);
        assert!(h.err().contains("minimum"));
        assert!(h.err().contains("--help"));

        let mut h = Harness::new(vec![good()]);
        assert_eq!(h.main(&["--help"], None), EXIT_OK);
        assert!(h.out().starts_with("copilot-pace — "));

        let mut h = Harness::new(vec![good()]);
        assert_eq!(h.main(&["--version"], None), EXIT_OK);
        assert_eq!(
            h.out(),
            format!("copilot-pace {}\n", env!("CARGO_PKG_VERSION"))
        );
        assert!(h.runner.calls.borrow().is_empty());
    }

    #[test]
    fn loop_success_redraws_in_place() {
        let mut h = Harness::new(vec![good()]);
        h.clock = StepClock::new(vec![
            at(date(2026, 12, 7), 11, 20),
            at(date(2026, 12, 7), 11, 25),
        ]);
        assert_eq!(h.main(&["--every", "5"], Some(2)), EXIT_OK);
        let line2 = MON_DEC_7.replace("11:20", "11:25");
        assert_eq!(h.out(), format!("{REDRAW}{MON_DEC_7}{REDRAW}{line2}"));
        assert_eq!(h.sleeper.0, vec![Duration::from_secs(300)]);
    }

    #[test]
    fn loop_failure_keeps_last_good_value_as_stale() {
        let mut h = Harness::new(vec![good(), not_found(), good()]);
        h.clock = StepClock::new(vec![
            at(date(2026, 12, 7), 11, 20),
            at(date(2026, 12, 7), 11, 25),
            at(date(2026, 12, 7), 11, 30),
        ]);
        assert_eq!(h.main(&["--every", "5"], Some(3)), EXIT_OK);
        let frames: Vec<String> = h.out().split(REDRAW).skip(1).map(String::from).collect();
        assert_eq!(frames[0], MON_DEC_7);
        assert!(frames[1].ends_with(" · stale 11:20"), "{}", frames[1]);
        assert!(frames[2].ends_with(" · 11:30"), "{}", frames[2]);
        assert_eq!(h.sleeper.0, vec![Duration::from_secs(300); 2]);
    }

    #[test]
    fn loop_error_without_data_shows_error_line() {
        let mut h = Harness::new(vec![ok_output(&http("200 OK", &[], "[]"))]);
        assert_eq!(h.main(&["--every", "1"], Some(2)), EXIT_OK);
        let frames: Vec<&str> = h.out().leak().split(REDRAW).skip(1).collect();
        assert_eq!(frames.len(), 2);
        assert!(frames[0].starts_with("Copilot · error: could not parse response"));
        assert_eq!(h.sleeper.0, vec![Duration::from_secs(60)]);
    }

    #[test]
    fn loop_rate_limit_wait_passed_to_sleeper() {
        let limited = fail_output(
            &http("429 Too Many Requests", &["Retry-After: 900"], ""),
            "gh: HTTP 429",
        );
        let mut h = Harness::new(vec![limited, not_found(), good()]);
        assert_eq!(h.main(&["--every", "5"], Some(4)), EXIT_OK);
        assert_eq!(
            h.sleeper.0,
            vec![
                Duration::from_secs(900),
                Duration::from_secs(300),
                Duration::from_secs(300)
            ]
        );
        assert_eq!(h.runner.calls.borrow().len(), 4);
    }

    #[test]
    fn loop_stops_when_output_closes() {
        let runner = FakeRunner::new(vec![good()]);
        let clock = StepClock::new(vec![at(date(2026, 12, 7), 11, 20)]);
        let mut sleeper = RecordingSleeper::default();
        let mut out = FailingWriter {
            ok: RefCell::new(2),
        };
        let mut err = Vec::new();
        let mut io = Io {
            runner: &runner,
            clock: &clock,
            sleeper: &mut sleeper,
            terminal: &Width(None),
            out: &mut out,
            err: &mut err,
        };
        assert_eq!(
            main(["x", "--every", "5"], &Env::default(), &mut io, None),
            EXIT_FAILURE
        );
        assert_eq!(sleeper.0.len(), 1);
    }

    #[test]
    fn build_line_cases() {
        let cfg = Config::default();
        let now = at(date(2026, 12, 7), 9, 5);
        let usage = Usage {
            used: Some(100.0),
            allowance: Allowance::Unlimited,
            reset_date: None,
        };
        // Unlimited without --allowance: unknown pace.
        let line = build_line(&cfg, &usage, &now, now.date(), false);
        assert_eq!(line.pace, PaceView::Unknown);
        assert_eq!(line.allowance, None);
        assert_eq!(line.updated, "09:05");

        // With --allowance and no reset date: the calendar month is used.
        let cfg = Config {
            allowance: Some(2300.0),
            ..Config::default()
        };
        let line = build_line(&cfg, &usage, &now, now.date(), true);
        let counts = calendar::Counts { w: 23, d: 5, p: 4 }; // Monday 7 December
        let expected = pace::compute(2300.0, 100.0, counts).map(PaceView::Known);
        assert_eq!(Some(line.pace), expected);
        assert!(line.stale);

        // Everything skipped.
        let cfg = Config {
            allowance: Some(2300.0),
            include_weekends: true,
            skip: crate::config::parse_skip_list("2026-12-01..2026-12-31").unwrap(),
            ..Config::default()
        };
        assert_eq!(
            build_line(&cfg, &usage, &now, now.date(), false).pace,
            PaceView::NoWorkingDays
        );
    }

    #[test]
    fn app_error_display() {
        assert_eq!(
            AppError::Parse("x".into()).to_string(),
            "could not parse response: x"
        );
        assert_eq!(
            AppError::Fetch(FetchError::GhNotFound).to_string(),
            "gh not found; install the GitHub CLI"
        );
    }
}
