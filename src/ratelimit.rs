//! Deciding how long to wait before the next fetch in loop mode.

use std::time::Duration;

use crate::fetch::Response;

/// Minimum wait after a rate-limited response without useful headers.
pub const BACKOFF_BASE: Duration = Duration::from_secs(60);
/// Upper bound for exponential backoff.
pub const BACKOFF_CAP: Duration = Duration::from_secs(30 * 60);

/// What happened on the last fetch.
#[derive(Debug, Clone, Copy)]
pub enum Outcome<'a> {
    Success,
    /// HTTP 403 or 429.
    RateLimited(&'a Response),
    /// Any other failure: retry at the normal interval.
    Failed,
}

/// Tracks consecutive rate-limited responses.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Backoff {
    attempts: u32,
}

impl Backoff {
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// The wait before the next fetch; never shorter than `every`.
    /// `now_unix` is the current time in Unix seconds.
    pub fn next(&mut self, every: Duration, outcome: Outcome, now_unix: i64) -> Duration {
        match outcome {
            Outcome::Success => {
                self.attempts = 0;
                every
            }
            Outcome::Failed => every,
            Outcome::RateLimited(r) => {
                self.attempts = self.attempts.saturating_add(1);
                rate_limit_wait(r, now_unix, self.attempts).max(every)
            }
        }
    }
}

/// Wait suggested by a rate-limited response: `retry-after`, else the
/// rate-limit reset when nothing remains, else exponential backoff.
fn rate_limit_wait(r: &Response, now_unix: i64, attempt: u32) -> Duration {
    if let Some(secs) = r.header("retry-after").and_then(|v| v.parse::<u64>().ok()) {
        return Duration::from_secs(secs);
    }
    let reset = r
        .header("x-ratelimit-reset")
        .and_then(|v| v.parse::<i64>().ok());
    if let (Some("0"), Some(reset)) = (r.header("x-ratelimit-remaining"), reset) {
        return Duration::from_secs(reset.saturating_sub(now_unix).max(0) as u64);
    }
    backoff(attempt)
}

/// `BACKOFF_BASE × 2^(attempt − 1)`, capped at `BACKOFF_CAP`.
pub fn backoff(attempt: u32) -> Duration {
    let factor = 1u32
        .checked_shl(attempt.saturating_sub(1))
        .unwrap_or(u32::MAX);
    BACKOFF_BASE.saturating_mul(factor).min(BACKOFF_CAP)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const FIVE_MIN: Duration = Duration::from_secs(300);
    const ONE_MIN: Duration = Duration::from_secs(60);

    fn resp(headers: &[(&str, &str)]) -> Response {
        Response {
            status: 429,
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: String::new(),
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn success_waits_interval_and_resets() {
        let mut b = Backoff::default();
        let r = resp(&[]);
        b.next(ONE_MIN, Outcome::RateLimited(&r), NOW);
        assert_eq!(b.attempts(), 1);
        assert_eq!(b.next(FIVE_MIN, Outcome::Success, NOW), FIVE_MIN);
        assert_eq!(b.attempts(), 0);
    }

    #[test]
    fn other_failure_waits_interval_and_keeps_attempts() {
        let mut b = Backoff::default();
        let r = resp(&[]);
        b.next(ONE_MIN, Outcome::RateLimited(&r), NOW);
        assert_eq!(b.next(FIVE_MIN, Outcome::Failed, NOW), FIVE_MIN);
        assert_eq!(b.attempts(), 1);
    }

    #[test]
    fn retry_after() {
        let r = resp(&[("retry-after", "900")]);
        assert_eq!(
            Backoff::default().next(ONE_MIN, Outcome::RateLimited(&r), NOW),
            secs(900)
        );
    }

    #[test]
    fn remaining_zero_waits_until_reset() {
        let reset = (NOW + 1234).to_string();
        let r = resp(&[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", &reset),
        ]);
        assert_eq!(
            Backoff::default().next(ONE_MIN, Outcome::RateLimited(&r), NOW),
            secs(1234)
        );

        // A reset in the past still waits at least the interval.
        let past = (NOW - 10).to_string();
        let r = resp(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", &past)]);
        assert_eq!(
            Backoff::default().next(ONE_MIN, Outcome::RateLimited(&r), NOW),
            ONE_MIN
        );
    }

    #[test]
    fn generic_403_429_backs_off_exponentially() {
        let reset = (NOW + 1234).to_string();
        // Remaining > 0, or reset unparsable: fall back to backoff.
        let r1 = resp(&[
            ("x-ratelimit-remaining", "10"),
            ("x-ratelimit-reset", &reset),
        ]);
        let r2 = resp(&[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "soon"),
        ]);
        let r3 = resp(&[("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT")]);
        let mut b = Backoff::default();
        let waits: Vec<_> = [&r1, &r2, &r3, &r1, &r1, &r1, &r1]
            .iter()
            .map(|r| b.next(ONE_MIN, Outcome::RateLimited(r), NOW))
            .collect();
        assert_eq!(
            waits,
            vec![
                secs(60),
                secs(120),
                secs(240),
                secs(480),
                secs(960),
                secs(1800),
                secs(1800)
            ]
        );
    }

    #[test]
    fn never_below_interval() {
        let r = resp(&[("retry-after", "5")]);
        assert_eq!(
            Backoff::default().next(FIVE_MIN, Outcome::RateLimited(&r), NOW),
            FIVE_MIN
        );
        let r = resp(&[]);
        let hour = secs(3600);
        assert_eq!(
            Backoff::default().next(hour, Outcome::RateLimited(&r), NOW),
            hour
        );
    }

    #[test]
    fn backoff_extremes() {
        assert_eq!(backoff(0), BACKOFF_BASE);
        assert_eq!(backoff(1), BACKOFF_BASE);
        assert_eq!(backoff(40), BACKOFF_CAP);
        assert_eq!(backoff(u32::MAX), BACKOFF_CAP);
    }
}
