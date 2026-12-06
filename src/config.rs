//! Configuration type, defaults and validation of individual values.

use jiff::civil::Date;

/// Smallest accepted `--every` value, in minutes.
pub const MIN_EVERY_MINUTES: u64 = 1;

/// An inclusive range of dates. A single date is a range where `start == end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    pub start: Date,
    pub end: Date,
}

impl DateRange {
    pub fn contains(&self, d: Date) -> bool {
        self.start <= d && d <= self.end
    }
}

/// Everything the application needs to know from the command line and environment.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Loop interval in minutes; `None` means single run.
    pub every: Option<u64>,
    /// Dates excluded from working days.
    pub skip: Vec<DateRange>,
    /// Count Saturdays and Sundays as working days.
    pub include_weekends: bool,
    /// Allowance used when the response reports an unlimited (or missing) quota.
    pub allowance: Option<f64>,
    /// Emit ANSI colours.
    pub color: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            every: None,
            skip: Vec::new(),
            include_weekends: false,
            allowance: None,
            color: true,
        }
    }
}

/// Parse `--every` minutes; must be a whole number `>= MIN_EVERY_MINUTES`.
pub fn parse_every(s: &str) -> Result<u64, String> {
    let n: u64 = s
        .trim()
        .parse()
        .map_err(|_| format!("--every: '{s}' is not a whole number of minutes"))?;
    if n < MIN_EVERY_MINUTES {
        return Err(format!(
            "--every: minimum is {MIN_EVERY_MINUTES} minute, got {n}"
        ));
    }
    Ok(n)
}

/// Parse `--allowance`; must be a positive number.
pub fn parse_allowance(s: &str) -> Result<f64, String> {
    match s.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && n > 0.0 => Ok(n),
        _ => Err(format!("--allowance: '{s}' is not a positive number")),
    }
}

/// Parse a skip list: comma-separated dates (`2026-12-24`) or inclusive
/// ranges (`2026-12-28..2026-12-31`). Empty items are ignored.
pub fn parse_skip_list(s: &str) -> Result<Vec<DateRange>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(parse_skip_item)
        .collect()
}

fn parse_skip_item(item: &str) -> Result<DateRange, String> {
    let (start, end) = match item.split_once("..") {
        Some((a, b)) => (parse_date(a)?, parse_date(b)?),
        None => {
            let d = parse_date(item)?;
            (d, d)
        }
    };
    if start > end {
        return Err(format!("reversed date range '{item}'"));
    }
    Ok(DateRange { start, end })
}

fn parse_date(s: &str) -> Result<Date, String> {
    let s = s.trim();
    s.parse::<Date>()
        .map_err(|_| format!("invalid date '{s}' (expected YYYY-MM-DD)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn range(a: Date, b: Date) -> DateRange {
        DateRange { start: a, end: b }
    }

    #[test]
    fn defaults() {
        let c = Config::default();
        assert_eq!(c.every, None);
        assert!(c.skip.is_empty());
        assert!(!c.include_weekends);
        assert_eq!(c.allowance, None);
        assert!(c.color);
    }

    #[test]
    fn every_valid() {
        assert_eq!(parse_every("5"), Ok(5));
        assert_eq!(parse_every(" 1 "), Ok(1));
    }

    #[test]
    fn every_below_minimum() {
        assert!(parse_every("0").unwrap_err().contains("minimum"));
    }

    #[test]
    fn every_non_numeric() {
        assert!(
            parse_every("five")
                .unwrap_err()
                .contains("not a whole number")
        );
        assert!(parse_every("1.5").is_err());
        assert!(parse_every("-1").is_err());
    }

    #[test]
    fn allowance() {
        assert_eq!(parse_allowance("1500"), Ok(1500.0));
        assert_eq!(parse_allowance("300.5"), Ok(300.5));
        assert!(parse_allowance("0").is_err());
        assert!(parse_allowance("-3").is_err());
        assert!(parse_allowance("inf").is_err());
        assert!(parse_allowance("lots").is_err());
    }

    #[test]
    fn skip_single_date() {
        let d = date(2026, 12, 24);
        assert_eq!(parse_skip_list("2026-12-24"), Ok(vec![range(d, d)]));
    }

    #[test]
    fn skip_range() {
        assert_eq!(
            parse_skip_list("2026-12-25..2026-12-31"),
            Ok(vec![range(date(2026, 12, 25), date(2026, 12, 31))])
        );
    }

    #[test]
    fn skip_comma_list_with_spaces_and_empty_items() {
        let d = date(2026, 12, 24);
        assert_eq!(
            parse_skip_list(" 2026-12-24 , 2026-12-28 .. 2026-12-31,,"),
            Ok(vec![
                range(d, d),
                range(date(2026, 12, 28), date(2026, 12, 31))
            ])
        );
        assert_eq!(parse_skip_list(""), Ok(vec![]));
    }

    #[test]
    fn skip_reversed_range() {
        assert!(
            parse_skip_list("2026-12-31..2026-12-25")
                .unwrap_err()
                .contains("reversed")
        );
    }

    #[test]
    fn skip_invalid_date() {
        assert!(
            parse_skip_list("2026-13-01")
                .unwrap_err()
                .contains("invalid date")
        );
        assert!(parse_skip_list("2026-12-01..x").is_err());
        assert!(parse_skip_list("x..2026-12-01").is_err());
    }

    #[test]
    fn range_contains() {
        let r = range(date(2026, 12, 2), date(2026, 12, 4));
        assert!(!r.contains(date(2026, 12, 1)));
        assert!(r.contains(date(2026, 12, 2)));
        assert!(r.contains(date(2026, 12, 4)));
        assert!(!r.contains(date(2026, 12, 5)));
    }
}
