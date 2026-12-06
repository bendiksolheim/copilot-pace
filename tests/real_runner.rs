//! The real `GhRunner`, exercised against fake `gh` scripts.

use std::io::ErrorKind;
use std::path::PathBuf;

use copilot_pace::fetch::{GH_ARGS, Runner, fetch};
use copilot_pace::model;
use copilot_pace::system::GhRunner;

fn fake(name: &str) -> GhRunner {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/bin")
        .join(name)
        .join("gh");
    GhRunner::with_program(path)
}

#[test]
fn passes_args_and_env_and_captures_output_and_exit_code() {
    let out = fake("echo").run(&GH_ARGS).unwrap();
    assert!(!out.success);
    assert_eq!(out.code, Some(3));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "api\n-i\n/copilot_internal/user\n"
    );
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "prompt=1 notifier=1\n"
    );
}

#[test]
fn successful_fetch_parses_fixture() {
    let response = fetch(&fake("ok")).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.header("x-ratelimit-remaining"), Some("4999"));
    let usage = model::parse(&response.body).unwrap();
    assert_eq!(usage.used, Some(4969.0));
}

#[test]
fn failing_gh() {
    let err = fetch(&fake("fail")).unwrap_err();
    assert_eq!(err.to_string(), "gh: Not Found (HTTP 404)");
}

#[test]
fn missing_program() {
    let err = GhRunner::with_program("/nonexistent/gh")
        .run(&GH_ARGS)
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::NotFound);
}
