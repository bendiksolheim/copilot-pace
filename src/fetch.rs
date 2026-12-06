//! Running `gh api -i` and splitting its output into status, headers and body.

use std::fmt;
use std::io;

/// Arguments passed to `gh`.
pub const GH_ARGS: [&str; 3] = ["api", "-i", "/copilot_internal/user"];

/// Captured result of running a process.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `gh` with the given arguments.
pub trait Runner {
    fn run(&self, args: &[&str]) -> io::Result<RunOutput>;
}

/// An HTTP response as printed by `gh api -i`.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: u16,
    /// Header names are lower-cased.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    /// Case-insensitive header lookup.
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FetchError {
    /// `gh` is not installed / not on `PATH`.
    GhNotFound,
    /// `gh` could not be started for another reason.
    Spawn(String),
    /// The API answered with a non-2xx status.
    Http { response: Response, message: String },
    /// `gh` failed without printing an HTTP response (e.g. not logged in).
    Exit { code: Option<i32>, message: String },
    /// `gh` succeeded but its output could not be understood.
    Malformed(String),
}

impl FetchError {
    /// 403 or 429: back off according to the rate-limit headers.
    pub fn rate_limited_response(&self) -> Option<&Response> {
        match self {
            FetchError::Http { response, .. } if matches!(response.status, 403 | 429) => {
                Some(response)
            }
            _ => None,
        }
    }
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::GhNotFound => write!(f, "gh not found; install the GitHub CLI"),
            FetchError::Spawn(e) => write!(f, "failed to run gh: {e}"),
            FetchError::Http { response, message } if message.is_empty() => {
                write!(f, "HTTP {}", response.status)
            }
            FetchError::Http { message, .. } => f.write_str(message),
            FetchError::Exit { code, message } => {
                match code {
                    Some(c) => write!(f, "gh exited with code {c}")?,
                    None => write!(f, "gh was terminated")?,
                }
                if !message.is_empty() {
                    write!(f, ": {message}")?;
                }
                Ok(())
            }
            FetchError::Malformed(e) => write!(f, "unexpected gh output: {e}"),
        }
    }
}

/// Split `gh api -i` output into a [`Response`].
pub fn split(raw: &str) -> Result<Response, String> {
    let raw = raw.replace("\r\n", "\n");
    let (head, body) = raw.split_once("\n\n").unwrap_or((raw.as_str(), ""));
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .strip_prefix("HTTP/")
        .and_then(|rest| rest.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("no HTTP status line (got '{}')", truncate(status_line, 40)))?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Ok(Response {
        status,
        headers,
        body: body.to_string(),
    })
}

/// Run `gh api -i /copilot_internal/user` and return a successful response.
pub fn fetch(runner: &dyn Runner) -> Result<Response, FetchError> {
    let out = runner.run(&GH_ARGS).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => FetchError::GhNotFound,
        _ => FetchError::Spawn(e.to_string()),
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let message = first_line(&String::from_utf8_lossy(&out.stderr));
    match split(&stdout) {
        Ok(response) if (200..300).contains(&response.status) => Ok(response),
        Ok(response) => Err(FetchError::Http { response, message }),
        Err(_) if !out.success => Err(FetchError::Exit {
            code: out.code,
            message,
        }),
        Err(e) => Err(FetchError::Malformed(e)),
    }
}

fn first_line(s: &str) -> String {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A runner returning canned results in order (the last one repeats).
    pub struct FakeRunner {
        results: RefCell<Vec<io::Result<RunOutput>>>,
        pub calls: RefCell<Vec<Vec<String>>>,
    }

    impl FakeRunner {
        pub fn new(results: Vec<io::Result<RunOutput>>) -> Self {
            FakeRunner {
                results: RefCell::new(results),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Runner for FakeRunner {
        fn run(&self, args: &[&str]) -> io::Result<RunOutput> {
            self.calls
                .borrow_mut()
                .push(args.iter().map(|s| s.to_string()).collect());
            let mut results = self.results.borrow_mut();
            if results.len() > 1 {
                return results.remove(0);
            }
            match &results[0] {
                Ok(o) => Ok(o.clone()),
                Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
            }
        }
    }

    pub fn ok_output(stdout: &str) -> io::Result<RunOutput> {
        Ok(RunOutput {
            success: true,
            code: Some(0),
            stdout: stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
        })
    }

    pub fn fail_output(stdout: &str, stderr: &str) -> io::Result<RunOutput> {
        Ok(RunOutput {
            success: false,
            code: Some(1),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        })
    }

    pub fn http(status: &str, headers: &[&str], body: &str) -> String {
        let mut s = format!("HTTP/2.0 {status}\r\n");
        for h in headers {
            s.push_str(h);
            s.push_str("\r\n");
        }
        s.push_str("\r\n");
        s.push_str(body);
        s
    }

    #[test]
    fn split_crlf_response() {
        let r = split(&http(
            "200 OK",
            &[
                "Content-Type: application/json",
                "X-Ratelimit-Remaining: 4999",
            ],
            "{\"a\":1}",
        ))
        .unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.header("x-ratelimit-remaining"), Some("4999"));
        assert_eq!(r.header("Content-Type"), Some("application/json"));
        assert_eq!(r.header("retry-after"), None);
        assert_eq!(r.body, "{\"a\":1}");
    }

    #[test]
    fn split_lf_response_and_odd_header_lines() {
        let r = split("HTTP/1.1 404 Not Found\nWeird line\nA: b: c\n\nbody\n\nmore").unwrap();
        assert_eq!(r.status, 404);
        assert_eq!(r.headers, vec![("a".to_string(), "b: c".to_string())]);
        assert_eq!(r.body, "body\n\nmore");
    }

    #[test]
    fn split_headers_only() {
        let r = split("HTTP/2.0 304 Not Modified\nEtag: x").unwrap();
        assert_eq!(r.status, 304);
        assert_eq!(r.body, "");
    }

    #[test]
    fn split_malformed() {
        assert!(split("").unwrap_err().contains("no HTTP status line"));
        assert!(split("{\"json\":true}").is_err());
        assert!(split("HTTP/2.0 abc").is_err());
        assert!(split("HTTP/2.0").is_err());
    }

    #[test]
    fn fetch_success_passes_args() {
        let runner = FakeRunner::new(vec![ok_output(&http("200 OK", &[], "{}"))]);
        let r = fetch(&runner).unwrap();
        assert_eq!(r.body, "{}");
        assert_eq!(
            runner.calls.borrow()[0],
            vec!["api", "-i", "/copilot_internal/user"]
        );
    }

    #[test]
    fn fetch_http_error_with_and_without_message() {
        let runner = FakeRunner::new(vec![fail_output(
            &http("404 Not Found", &[], "{}"),
            "\ngh: Not Found (HTTP 404)\n",
        )]);
        let e = fetch(&runner).unwrap_err();
        assert_eq!(e.to_string(), "gh: Not Found (HTTP 404)");
        assert!(e.rate_limited_response().is_none());

        let runner = FakeRunner::new(vec![fail_output(&http("500 Oops", &[], ""), "")]);
        assert_eq!(fetch(&runner).unwrap_err().to_string(), "HTTP 500");
    }

    #[test]
    fn fetch_rate_limited() {
        for status in ["403 Forbidden", "429 Too Many Requests"] {
            let runner = FakeRunner::new(vec![fail_output(
                &http(status, &["Retry-After: 30"], ""),
                "",
            )]);
            let e = fetch(&runner).unwrap_err();
            let resp = e.rate_limited_response().unwrap();
            assert_eq!(resp.header("retry-after"), Some("30"));
        }
    }

    #[test]
    fn fetch_non_zero_exit_without_response() {
        let runner = FakeRunner::new(vec![fail_output(
            "",
            "To get started with GitHub CLI, please run:  gh auth login\n",
        )]);
        assert_eq!(
            fetch(&runner).unwrap_err().to_string(),
            "gh exited with code 1: To get started with GitHub CLI, please run:  gh auth login"
        );

        let runner = FakeRunner::new(vec![Ok(RunOutput::default())]);
        assert_eq!(fetch(&runner).unwrap_err().to_string(), "gh was terminated");
    }

    #[test]
    fn fetch_malformed_output() {
        let runner = FakeRunner::new(vec![ok_output("garbage")]);
        let e = fetch(&runner).unwrap_err();
        assert!(matches!(e, FetchError::Malformed(_)));
        assert!(
            e.to_string()
                .starts_with("unexpected gh output: no HTTP status line")
        );
    }

    #[test]
    fn fetch_gh_not_found_and_spawn_error() {
        let runner = FakeRunner::new(vec![Err(io::Error::from(io::ErrorKind::NotFound))]);
        assert_eq!(fetch(&runner).unwrap_err(), FetchError::GhNotFound);
        assert_eq!(
            fetch(&runner).unwrap_err().to_string(),
            "gh not found; install the GitHub CLI"
        );

        let runner = FakeRunner::new(vec![Err(io::Error::other("boom"))]);
        assert_eq!(
            fetch(&runner).unwrap_err().to_string(),
            "failed to run gh: boom"
        );
    }

    #[test]
    fn fake_runner_sequences_results() {
        let runner = FakeRunner::new(vec![ok_output("a"), ok_output("b")]);
        assert_eq!(runner.run(&[]).unwrap().stdout, b"a");
        assert_eq!(runner.run(&[]).unwrap().stdout, b"b");
        assert_eq!(runner.run(&[]).unwrap().stdout, b"b");
    }
}
