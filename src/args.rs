//! Command-line and environment parsing into a [`Config`].

use std::ffi::OsString;

use crate::config::{Config, parse_allowance, parse_every, parse_skip_list};

pub const USAGE: &str = "\
copilot-pace — GitHub Copilot credits left this month, and whether you're on pace

Usage: copilot-pace [OPTIONS]

Options:
      --every <MINUTES>       Keep running, refreshing every MINUTES (min 1)
      --skip <DATES>          Exclude dates from working days; repeatable.
                              DATES: 2026-12-24 or 2026-12-28..2026-12-31,
                              comma-separated lists allowed
      --include-weekends      Count Saturdays and Sundays as working days
      --allowance <CREDITS>   Monthly allowance when the quota is unlimited
      --no-color              Disable colours
  -h, --help                  Print help
  -V, --version               Print version

Environment:
  COPILOT_PACE_SKIP           Extra skip dates, same syntax as --skip
  NO_COLOR                    Disable colours when set to a non-empty value

Authentication is handled by the GitHub CLI: run `gh auth login` first.
";

/// What the user asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run(Config),
    Help,
    Version,
}

/// The environment values that influence configuration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Env {
    /// `COPILOT_PACE_SKIP`
    pub skip: Option<String>,
    /// `NO_COLOR` set to a non-empty value.
    pub no_color: bool,
    /// Whether stdout is a terminal (colours are off otherwise).
    pub stdout_is_tty: bool,
}

impl Env {
    /// Build from an environment lookup function, e.g. `|k| std::env::var(k).ok()`.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>, stdout_is_tty: bool) -> Env {
        Env {
            skip: lookup("COPILOT_PACE_SKIP"),
            no_color: lookup("NO_COLOR").is_some_and(|v| !v.is_empty()),
            stdout_is_tty,
        }
    }
}

/// Parse arguments (the first item is the program name) together with the environment.
pub fn parse<I>(args: I, env: &Env) -> Result<Command, String>
where
    I: IntoIterator,
    I::Item: Into<OsString>,
{
    use lexopt::prelude::*;

    let mut cfg = Config::default();
    let mut parser = lexopt::Parser::from_iter(args);
    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        match arg {
            Long("every") => cfg.every = Some(parse_every(&value(&mut parser)?)?),
            Long("skip") => cfg.skip.extend(parse_skip_list(&value(&mut parser)?)?),
            Long("include-weekends") => cfg.include_weekends = true,
            Long("allowance") => cfg.allowance = Some(parse_allowance(&value(&mut parser)?)?),
            Long("no-color") => cfg.color = false,
            Short('h') | Long("help") => return Ok(Command::Help),
            Short('V') | Long("version") => return Ok(Command::Version),
            _ => return Err(arg.unexpected().to_string()),
        }
    }

    if let Some(s) = &env.skip {
        let ranges = parse_skip_list(s).map_err(|e| format!("COPILOT_PACE_SKIP: {e}"))?;
        cfg.skip.extend(ranges);
    }
    if env.no_color || !env.stdout_is_tty {
        cfg.color = false;
    }
    Ok(Command::Run(cfg))
}

fn value(parser: &mut lexopt::Parser) -> Result<String, String> {
    use lexopt::ValueExt;
    parser
        .value()
        .and_then(|v| v.string())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DateRange;
    use jiff::civil::date;

    fn tty() -> Env {
        Env {
            stdout_is_tty: true,
            ..Env::default()
        }
    }

    fn run(args: &[&str], env: &Env) -> Result<Config, String> {
        let mut all = vec!["copilot-pace"];
        all.extend_from_slice(args);
        match parse(all, env)? {
            Command::Run(c) => Ok(c),
            other => Err(format!("expected Run, got {other:?}")),
        }
    }

    #[test]
    fn default_is_single_run_with_color_on_tty() {
        assert_eq!(run(&[], &tty()), Ok(Config::default()));
    }

    #[test]
    fn run_helper_rejects_non_run_commands() {
        assert_eq!(
            run(&["--help"], &tty()),
            Err("expected Run, got Help".into())
        );
    }

    #[test]
    fn every() {
        assert_eq!(run(&["--every", "5"], &tty()).unwrap().every, Some(5));
        assert_eq!(run(&["--every=10"], &tty()).unwrap().every, Some(10));
        assert!(
            run(&["--every", "0"], &tty())
                .unwrap_err()
                .contains("minimum")
        );
        assert!(run(&["--every", "x"], &tty()).is_err());
        assert!(
            run(&["--every"], &tty())
                .unwrap_err()
                .contains("missing argument")
        );
    }

    #[test]
    fn skip_repeated_and_merged_with_env() {
        let env = Env {
            skip: Some("2026-12-01".into()),
            ..tty()
        };
        let c = run(
            &[
                "--skip",
                "2026-12-24",
                "--skip",
                "2026-12-28..2026-12-29,2026-12-31",
            ],
            &env,
        )
        .unwrap();
        let r = |a, b| DateRange { start: a, end: b };
        assert_eq!(
            c.skip,
            vec![
                r(date(2026, 12, 24), date(2026, 12, 24)),
                r(date(2026, 12, 28), date(2026, 12, 29)),
                r(date(2026, 12, 31), date(2026, 12, 31)),
                r(date(2026, 12, 1), date(2026, 12, 1)),
            ]
        );
    }

    #[test]
    fn skip_errors() {
        assert!(run(&["--skip", "2026-12-31..2026-12-01"], &tty()).is_err());
        let env = Env {
            skip: Some("nope".into()),
            ..tty()
        };
        assert!(
            run(&[], &env)
                .unwrap_err()
                .starts_with("COPILOT_PACE_SKIP:")
        );
    }

    #[test]
    fn include_weekends_and_allowance() {
        let c = run(&["--include-weekends", "--allowance", "300"], &tty()).unwrap();
        assert!(c.include_weekends);
        assert_eq!(c.allowance, Some(300.0));
        assert!(run(&["--allowance", "0"], &tty()).is_err());
    }

    #[test]
    fn color_switches() {
        assert!(!run(&["--no-color"], &tty()).unwrap().color);
        let no_color = Env {
            no_color: true,
            ..tty()
        };
        assert!(!run(&[], &no_color).unwrap().color);
        assert!(!run(&[], &Env::default()).unwrap().color);
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse(["x", "--help"], &tty()), Ok(Command::Help));
        assert_eq!(parse(["x", "-h"], &tty()), Ok(Command::Help));
        assert_eq!(parse(["x", "-V"], &tty()), Ok(Command::Version));
        assert_eq!(parse(["x", "--version"], &tty()), Ok(Command::Version));
    }

    #[test]
    fn unknown_and_malformed_arguments() {
        assert!(run(&["--bogus"], &tty()).unwrap_err().contains("--bogus"));
        assert!(run(&["stray"], &tty()).is_err());
        assert!(run(&["--no-color=yes"], &tty()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_value() {
        use std::os::unix::ffi::OsStringExt;
        let args = vec![
            OsString::from("x"),
            OsString::from("--skip"),
            OsString::from_vec(vec![0xff]),
        ];
        assert!(parse(args, &tty()).is_err());
    }

    #[test]
    fn env_from_lookup() {
        let vars = [("COPILOT_PACE_SKIP", "2026-12-24"), ("NO_COLOR", "1")];
        let lookup = |k: &str| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        };
        let env = Env::from_lookup(lookup, true);
        assert_eq!(env.skip.as_deref(), Some("2026-12-24"));
        assert!(env.no_color);
        assert!(env.stdout_is_tty);

        let empty = Env::from_lookup(|k| (k == "NO_COLOR").then(String::new), false);
        assert!(!empty.no_color);
        assert_eq!(empty.skip, None);
    }
}
