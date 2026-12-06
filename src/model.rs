//! Deserialization of `/copilot_internal/user` into a [`Usage`] domain value.
//!
//! The endpoint is undocumented, so every field is optional and unknown
//! fields are ignored. Missing values surface as `None` and render as `?`.

use jiff::civil::Date;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct RawUser {
    quota_reset_date: Option<String>,
    quota_snapshots: Option<RawSnapshots>,
}

#[derive(Debug, Deserialize)]
struct RawSnapshots {
    premium_interactions: Option<RawSnapshot>,
}

#[derive(Debug, Deserialize)]
struct RawSnapshot {
    entitlement: Option<f64>,
    credits_used: Option<f64>,
    quota_remaining: Option<f64>,
    unlimited: Option<bool>,
}

/// The monthly allowance as reported by the API.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Allowance {
    Limited(f64),
    Unlimited,
    Unknown,
}

/// Credits usage for the current billing period.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub used: Option<f64>,
    pub allowance: Allowance,
    /// First day of the next billing period.
    pub reset_date: Option<Date>,
}

impl Usage {
    /// The allowance to pace against: the API's, or `fallback` if the API
    /// reports unlimited or nothing.
    pub fn effective_allowance(&self, fallback: Option<f64>) -> Option<f64> {
        match self.allowance {
            Allowance::Limited(a) => Some(a),
            Allowance::Unlimited | Allowance::Unknown => fallback,
        }
    }
}

/// Parse a response body.
pub fn parse(body: &str) -> Result<Usage, String> {
    let raw: RawUser = serde_json::from_str(body).map_err(|e| format!("invalid JSON: {e}"))?;
    let reset_date = raw
        .quota_reset_date
        .and_then(|s| s.get(..10).and_then(|d| d.parse::<Date>().ok()));
    let snap = raw.quota_snapshots.and_then(|s| s.premium_interactions);
    let (used, allowance) = match snap {
        None => (None, Allowance::Unknown),
        Some(s) => {
            let allowance = match (s.unlimited, s.entitlement) {
                (Some(true), _) => Allowance::Unlimited,
                (_, Some(e)) if e > 0.0 => Allowance::Limited(e),
                _ => Allowance::Unknown,
            };
            let used = s.credits_used.or(match (s.entitlement, s.quota_remaining) {
                (Some(e), Some(r)) => Some((e - r).max(0.0)),
                _ => None,
            });
            (used, allowance)
        }
    };
    Ok(Usage {
        used,
        allowance,
        reset_date,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    pub const FIXTURE: &str = include_str!("../tests/fixtures/copilot_internal_user.json");

    #[test]
    fn real_fixture() {
        let u = parse(FIXTURE).unwrap();
        assert_eq!(u.used, Some(4969.0));
        assert_eq!(u.allowance, Allowance::Limited(13900.0));
        assert_eq!(u.reset_date, Some(date(2027, 1, 1)));
        assert_eq!(u.effective_allowance(Some(1.0)), Some(13900.0));
    }

    #[test]
    fn no_access_account_has_no_quota() {
        let u = parse(r#"{"login":"x","access_type_sku":"no_access","copilot_plan":"individual"}"#)
            .unwrap();
        assert_eq!(
            u,
            Usage {
                used: None,
                allowance: Allowance::Unknown,
                reset_date: None
            }
        );
        assert_eq!(u.effective_allowance(None), None);
        assert_eq!(u.effective_allowance(Some(300.0)), Some(300.0));
    }

    #[test]
    fn snapshots_without_premium() {
        let u = parse(r#"{"quota_snapshots":{"chat":{"unlimited":true}}}"#).unwrap();
        assert_eq!(u.allowance, Allowance::Unknown);
    }

    #[test]
    fn unlimited_quota_uses_fallback() {
        let u = parse(
            r#"{"quota_snapshots":{"premium_interactions":{"unlimited":true,"entitlement":0,"credits_used":12}}}"#,
        )
        .unwrap();
        assert_eq!(u.allowance, Allowance::Unlimited);
        assert_eq!(u.used, Some(12.0));
        assert_eq!(u.effective_allowance(None), None);
        assert_eq!(u.effective_allowance(Some(500.0)), Some(500.0));
    }

    #[test]
    fn used_falls_back_to_entitlement_minus_remaining() {
        let u = parse(
            r#"{"quota_snapshots":{"premium_interactions":{"entitlement":300,"quota_remaining":120.5}}}"#,
        )
        .unwrap();
        assert_eq!(u.used, Some(179.5));
        assert_eq!(u.allowance, Allowance::Limited(300.0));

        let u = parse(
            r#"{"quota_snapshots":{"premium_interactions":{"entitlement":300,"quota_remaining":400}}}"#,
        )
        .unwrap();
        assert_eq!(u.used, Some(0.0));
    }

    #[test]
    fn missing_fields() {
        let u = parse(r#"{"quota_snapshots":{"premium_interactions":{}}}"#).unwrap();
        assert_eq!(u.used, None);
        assert_eq!(u.allowance, Allowance::Unknown);
        let u = parse(r#"{"quota_snapshots":{"premium_interactions":{"entitlement":0}}}"#).unwrap();
        assert_eq!(u.allowance, Allowance::Unknown);
    }

    #[test]
    fn reset_date_variants() {
        let p = |s: &str| {
            parse(&format!(r#"{{"quota_reset_date":"{s}"}}"#))
                .unwrap()
                .reset_date
        };
        assert_eq!(p("2027-01-01"), Some(date(2027, 1, 1)));
        assert_eq!(p("2027-01-01T00:00:00Z"), Some(date(2027, 1, 1)));
        assert_eq!(p("soon"), None);
        assert_eq!(p("not-a-date"), None);
    }

    #[test]
    fn unknown_fields_ignored_and_invalid_json() {
        assert!(parse(r#"{"brand_new":{"x":[1,2]}}"#).is_ok());
        assert!(parse("{").unwrap_err().starts_with("invalid JSON"));
        assert!(parse(r#"{"quota_snapshots":"nope"}"#).is_err());
    }
}
