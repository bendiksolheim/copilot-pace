//! Pace calculation: budget by end of today, delta, remaining per working
//! day and projected end-of-period usage.

use crate::calendar::Counts;

/// Fraction above budget still shown as "near" (yellow) rather than "over" (red).
pub const NEAR_MARGIN: f64 = 0.10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// `U ≤ B`
    Under,
    /// `B < U ≤ B × (1 + NEAR_MARGIN)`
    Near,
    /// Beyond the margin.
    Over,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// Credits that may be used by the end of today: `A × D / W`.
    pub budget: f64,
    /// `U − B`; positive means over budget.
    pub delta: f64,
    /// `(A − U) / (W − P)`, never negative; `None` after the last working day.
    pub per_day: Option<f64>,
    /// `W − P`: working days left, today included.
    pub days_left: u32,
    /// `U / D × W`; `None` when `D = 0`.
    pub projection: Option<f64>,
    pub status: Status,
}

/// Compute the pace. Returns `None` when there are no working days (`W = 0`).
pub fn compute(allowance: f64, used: f64, c: Counts) -> Option<Pace> {
    if c.w == 0 {
        return None;
    }
    let (w, d) = (f64::from(c.w), f64::from(c.d));
    let budget = allowance * d / w;
    let days_left = c.w - c.p;
    let per_day = (days_left > 0).then(|| ((allowance - used) / f64::from(days_left)).max(0.0));
    let projection = (c.d > 0).then(|| used / d * w);
    let status = if used <= budget {
        Status::Under
    } else if used <= budget * (1.0 + NEAR_MARGIN) {
        Status::Near
    } else {
        Status::Over
    };
    Some(Pace {
        budget,
        delta: used - budget,
        per_day,
        days_left,
        projection,
        status,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(w: u32, d: u32, p: u32) -> Counts {
        Counts { w, d, p }
    }

    #[test]
    fn no_working_days() {
        assert_eq!(compute(1500.0, 10.0, c(0, 0, 0)), None);
    }

    #[test]
    fn d_zero() {
        let p = compute(1500.0, 0.0, c(20, 0, 0)).unwrap();
        assert_eq!(p.budget, 0.0);
        assert_eq!(p.projection, None);
        assert_eq!(p.per_day, Some(75.0));
        assert_eq!(p.days_left, 20);
        assert_eq!(p.status, Status::Under);

        let p = compute(1500.0, 5.0, c(20, 0, 0)).unwrap();
        assert_eq!(p.status, Status::Over);
    }

    #[test]
    fn first_working_day() {
        let p = compute(2000.0, 50.0, c(20, 1, 0)).unwrap();
        assert_eq!(p.budget, 100.0);
        assert_eq!(p.delta, -50.0);
        assert_eq!(p.per_day, Some(97.5));
        assert_eq!(p.projection, Some(1000.0));
    }

    #[test]
    fn mid_month_matches_plan_example() {
        // 1500 credits, 25 working days; today is the 10th working day.
        let p = compute(1500.0, 612.0, c(25, 10, 9)).unwrap();
        assert_eq!(p.budget, 600.0);
        assert_eq!(p.delta, 12.0);
        assert_eq!(p.status, Status::Near);
        assert_eq!(p.days_left, 16);
        assert_eq!(p.per_day, Some(888.0 / 16.0));
        assert_eq!(p.projection, Some(1530.0));
    }

    #[test]
    fn non_working_today_keeps_budget() {
        // Saturday after the 5th working day: D = P = 5.
        let p = compute(1000.0, 200.0, c(20, 5, 5)).unwrap();
        assert_eq!(p.budget, 250.0);
        assert_eq!(p.days_left, 15);
        assert_eq!(p.per_day, Some(800.0 / 15.0));
    }

    #[test]
    fn last_working_day_and_after() {
        let p = compute(1000.0, 900.0, c(20, 20, 19)).unwrap();
        assert_eq!(p.budget, 1000.0);
        assert_eq!(p.per_day, Some(100.0));
        assert_eq!(p.days_left, 1);

        let p = compute(1000.0, 900.0, c(20, 20, 20)).unwrap();
        assert_eq!(p.per_day, None);
        assert_eq!(p.days_left, 0);
    }

    #[test]
    fn status_thresholds() {
        let s = |used| compute(1000.0, used, c(10, 5, 4)).unwrap().status;
        assert_eq!(s(400.0), Status::Under);
        assert_eq!(s(500.0), Status::Under); // exactly on budget
        assert_eq!(s(550.0), Status::Near); // exactly at the margin
        assert_eq!(s(550.1), Status::Over);
    }

    #[test]
    fn over_allowance_clamps_per_day() {
        let p = compute(1000.0, 1200.0, c(10, 5, 4)).unwrap();
        assert_eq!(p.per_day, Some(0.0));
        assert_eq!(p.status, Status::Over);
    }
}
