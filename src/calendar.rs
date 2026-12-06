//! Working-day rules for a billing period: weekends, skip dates and the
//! counts `W`, `D` and `P` used by the pace calculation.

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

use crate::config::DateRange;

/// An inclusive range of dates making up one billing period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    pub start: Date,
    pub end: Date,
}

impl Period {
    /// The period ending the day before `reset` (the first day of the next period).
    pub fn from_reset(reset: Date) -> Period {
        let end = reset.yesterday().unwrap_or(reset);
        let start = reset
            .checked_sub(1.month())
            .map_or(end.first_of_month(), |d| d.min(end));
        Period { start, end }
    }

    /// The calendar month containing `today`; used when the API gives no reset date.
    pub fn month_of(today: Date) -> Period {
        Period {
            start: today.first_of_month(),
            end: today.last_of_month(),
        }
    }

    fn days(&self) -> impl Iterator<Item = Date> + '_ {
        self.start.series(1.day()).take_while(|d| *d <= self.end)
    }
}

/// Which days count as working days.
#[derive(Debug, Clone, Copy)]
pub struct Rules<'a> {
    pub include_weekends: bool,
    pub skip: &'a [DateRange],
}

impl Rules<'_> {
    pub fn is_working(&self, d: Date) -> bool {
        let weekend = matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday);
        (self.include_weekends || !weekend) && !self.skip.iter().any(|r| r.contains(d))
    }
}

/// Working-day counts for a period, relative to today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    /// Working days in the period.
    pub w: u32,
    /// Working days from the start up to and including today.
    pub d: u32,
    /// Working days strictly before today.
    pub p: u32,
}

pub fn counts(period: Period, rules: Rules, today: Date) -> Counts {
    let (mut w, mut d, mut p) = (0, 0, 0);
    for day in period.days().filter(|day| rules.is_working(*day)) {
        w += 1;
        if day <= today {
            d += 1;
        }
        if day < today {
            p += 1;
        }
    }
    Counts { w, d, p }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const WEEKDAYS: Rules = Rules {
        include_weekends: false,
        skip: &[],
    };

    fn c(w: u32, d: u32, p: u32) -> Counts {
        Counts { w, d, p }
    }

    fn r(a: Date, b: Date) -> DateRange {
        DateRange { start: a, end: b }
    }

    #[test]
    fn period_from_reset() {
        assert_eq!(
            Period::from_reset(date(2027, 1, 1)),
            Period {
                start: date(2026, 12, 1),
                end: date(2026, 12, 31)
            }
        );
        assert_eq!(
            Period::from_reset(date(2028, 3, 1)),
            Period {
                start: date(2028, 2, 1),
                end: date(2028, 2, 29)
            }
        );
    }

    #[test]
    fn period_from_extreme_reset_does_not_panic() {
        let p = Period::from_reset(Date::MIN);
        assert_eq!(p.start, Date::MIN);
        assert_eq!(p.end, Date::MIN);
    }

    #[test]
    fn period_month_of() {
        assert_eq!(
            Period::month_of(date(2026, 12, 6)),
            Period {
                start: date(2026, 12, 1),
                end: date(2026, 12, 31)
            }
        );
    }

    #[test]
    fn table() {
        // December 2026 starts on a Tuesday: 23 weekdays.
        let dec = Period::month_of(date(2026, 12, 1));
        // August 2026 starts on a Saturday: 21 weekdays.
        let aug = Period::month_of(date(2026, 8, 1));
        // November 2026 starts on a Sunday: 21 weekdays.
        let nov = Period::month_of(date(2026, 11, 1));
        // Leap February 2028: 21 weekdays, 29 days.
        let feb = Period::month_of(date(2028, 2, 1));

        let christmas = [
            r(date(2026, 12, 24), date(2026, 12, 24)),
            r(date(2026, 12, 28), date(2026, 12, 31)),
        ];
        let crossing = [
            r(date(2026, 11, 25), date(2026, 12, 2)),
            r(date(2026, 12, 31), date(2027, 1, 5)),
        ];
        let everything = [r(date(2026, 1, 1), date(2027, 12, 31))];
        let all_days = Rules {
            include_weekends: true,
            skip: &[],
        };

        let cases: Vec<(&str, Period, Rules, Date, Counts)> = vec![
            (
                "dec first day",
                dec,
                WEEKDAYS,
                date(2026, 12, 1),
                c(23, 1, 0),
            ),
            (
                "dec sunday 6th",
                dec,
                WEEKDAYS,
                date(2026, 12, 6),
                c(23, 4, 4),
            ),
            (
                "dec monday 7th",
                dec,
                WEEKDAYS,
                date(2026, 12, 7),
                c(23, 5, 4),
            ),
            (
                "dec last day",
                dec,
                WEEKDAYS,
                date(2026, 12, 31),
                c(23, 23, 22),
            ),
            (
                "dec with weekends",
                dec,
                all_days,
                date(2026, 12, 6),
                c(31, 6, 5),
            ),
            (
                "dec christmas skipped",
                dec,
                Rules {
                    include_weekends: false,
                    skip: &christmas,
                },
                date(2026, 12, 24),
                c(18, 17, 17),
            ),
            (
                "skip ranges crossing month boundaries",
                dec,
                Rules {
                    include_weekends: false,
                    skip: &crossing,
                },
                date(2026, 12, 3),
                c(20, 1, 0),
            ),
            (
                "everything skipped",
                dec,
                Rules {
                    include_weekends: true,
                    skip: &everything,
                },
                date(2026, 12, 10),
                c(0, 0, 0),
            ),
            (
                "aug starts saturday, on the 1st",
                aug,
                WEEKDAYS,
                date(2026, 8, 1),
                c(21, 0, 0),
            ),
            (
                "aug starts saturday, on the 3rd",
                aug,
                WEEKDAYS,
                date(2026, 8, 3),
                c(21, 1, 0),
            ),
            (
                "nov starts sunday",
                nov,
                WEEKDAYS,
                date(2026, 11, 1),
                c(21, 0, 0),
            ),
            (
                "leap feb last day",
                feb,
                WEEKDAYS,
                date(2028, 2, 29),
                c(21, 21, 20),
            ),
            (
                "leap feb with weekends",
                feb,
                all_days,
                date(2028, 2, 29),
                c(29, 29, 28),
            ),
            (
                "today before period",
                dec,
                WEEKDAYS,
                date(2026, 11, 30),
                c(23, 0, 0),
            ),
            (
                "today after period",
                dec,
                WEEKDAYS,
                date(2027, 1, 1),
                c(23, 23, 23),
            ),
        ];
        for (name, period, rules, today, want) in cases {
            assert_eq!(counts(period, rules, today), want, "{name}");
        }
    }

    #[test]
    fn is_working() {
        assert!(WEEKDAYS.is_working(date(2026, 12, 4))); // Friday
        assert!(!WEEKDAYS.is_working(date(2026, 12, 5))); // Saturday
        assert!(!WEEKDAYS.is_working(date(2026, 12, 6))); // Sunday
        let skip = [r(date(2026, 12, 4), date(2026, 12, 4))];
        let rules = Rules {
            include_weekends: true,
            skip: &skip,
        };
        assert!(!rules.is_working(date(2026, 12, 4)));
        assert!(rules.is_working(date(2026, 12, 5)));
    }
}
