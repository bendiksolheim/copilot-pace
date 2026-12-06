//! End-to-end: the built binary with a fake `gh` first on `PATH`.

use std::path::PathBuf;
use std::process::{Command, Output};

fn run(fake_dir: &str, args: &[&str]) -> Output {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/bin")
        .join(fake_dir);
    Command::new(env!("CARGO_BIN_EXE_copilot-pace"))
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env_remove("COPILOT_PACE_SKIP")
        .env_remove("NO_COLOR")
        .env_remove("COLUMNS")
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}

#[test]
fn single_run_prints_one_plain_line() {
    let o = run("ok", &[]);
    assert_eq!(o.status.code(), Some(0), "stderr: {}", stderr(&o));
    let out = stdout(&o);
    assert!(out.starts_with("Copilot ▕"), "{out}");
    assert!(out.contains(" 4969/13900 · "), "{out}");
    assert!(out.ends_with('\n'));
    assert_eq!(out.lines().count(), 1);
    assert!(!out.contains('\x1b'), "no colours when piped: {out:?}");
}

#[test]
fn single_run_with_columns_truncates() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin/ok");
    let o = Command::new(env!("CARGO_BIN_EXE_copilot-pace"))
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("COLUMNS", "20")
        .output()
        .unwrap();
    assert_eq!(stdout(&o), "Copilot ▕████░░░░░░…\n");
}

#[test]
fn failing_gh_exits_non_zero() {
    let o = run("fail", &[]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(stdout(&o), "");
    assert_eq!(stderr(&o), "copilot-pace: gh: Not Found (HTTP 404)\n");
}

#[test]
fn missing_gh() {
    let o = Command::new(env!("CARGO_BIN_EXE_copilot-pace"))
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        stderr(&o),
        "copilot-pace: gh not found; install the GitHub CLI\n"
    );
}

#[test]
fn usage_error_and_help() {
    let o = run("ok", &["--every", "0"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("minimum"));

    let o = run("ok", &["--help"]);
    assert_eq!(o.status.code(), Some(0));
    assert!(stdout(&o).contains("--every <MINUTES>"));
}
