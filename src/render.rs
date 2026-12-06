//! Formatting usage and pace into one width-aware terminal line.

use crate::pace::{Pace, Status};

const LABEL: &str = "Copilot";
const SEP: &str = " · ";
const BAR_CELLS: usize = 10;
const ELLIPSIS: char = '…';

const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RED: &str = "\x1b[31m";
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

/// The pace part of a line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PaceView {
    Known(Pace),
    /// Every day in the period is excluded.
    NoWorkingDays,
    /// Usage or allowance is missing.
    Unknown,
}

/// Everything shown on one line.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub used: Option<f64>,
    pub allowance: Option<f64>,
    pub pace: PaceView,
    /// Local time of the data, `HH:MM`.
    pub updated: String,
    /// The data is from an earlier fetch; the latest one failed.
    pub stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub color: bool,
    /// Terminal width in columns; `None` means don't truncate.
    pub width: Option<usize>,
}

/// One piece of the line, optionally coloured. `optional` pieces are
/// dropped before anything is truncated.
struct Segment {
    /// Separator printed before this segment (ignored for the first one).
    lead: &'static str,
    text: String,
    color: Option<&'static str>,
    optional: bool,
}

fn seg(text: impl Into<String>, color: Option<&'static str>) -> Segment {
    Segment {
        lead: SEP,
        text: text.into(),
        color,
        optional: false,
    }
}

fn joined(text: impl Into<String>, color: Option<&'static str>) -> Segment {
    Segment {
        lead: " ",
        ..seg(text, color)
    }
}

fn lead_len(i: usize, s: &Segment) -> usize {
    if i == 0 { 0 } else { s.lead.chars().count() }
}

fn status_color(s: Status) -> &'static str {
    match s {
        Status::Under => GREEN,
        Status::Near => YELLOW,
        Status::Over => RED,
    }
}

fn num(v: Option<f64>) -> String {
    v.map_or_else(|| "?".to_string(), |v| format!("{:.0}", v.round()))
}

fn bar(used: Option<f64>, allowance: Option<f64>) -> String {
    let filled = match (used, allowance) {
        (Some(u), Some(a)) => ((u / a * BAR_CELLS as f64).round().max(0.0) as usize).min(BAR_CELLS),
        _ => 0,
    };
    format!("▕{}{}▏", "█".repeat(filled), "░".repeat(BAR_CELLS - filled))
}

fn segments(line: &Line) -> Vec<Segment> {
    let color = match line.pace {
        PaceView::Known(p) => Some(status_color(p.status)),
        _ => None,
    };
    let mut out = vec![
        seg(LABEL, None),
        joined(bar(line.used, line.allowance), color),
        joined(format!("{}/{}", num(line.used), num(line.allowance)), None),
    ];
    match line.pace {
        PaceView::Known(p) => {
            let delta = p.delta.round();
            let delta = if delta > 0.0 {
                format!("+{delta:.0} ▲")
            } else if delta < 0.0 {
                format!("−{:.0} ▼", -delta)
            } else {
                "±0".to_string()
            };
            out.push(seg(
                format!("today ≤ {} ({delta})", num(Some(p.budget))),
                color,
            ));
            out.push(seg(
                match p.per_day {
                    Some(v) => format!(
                        "{}/day for {} {}",
                        num(Some(v)),
                        p.days_left,
                        days(p.days_left)
                    ),
                    None => "—/day".to_string(),
                },
                None,
            ));
            if let Some(proj) = p.projection {
                out.push(Segment {
                    optional: true,
                    ..seg(format!("→ {} EOM", num(Some(proj))), None)
                });
            }
        }
        PaceView::NoWorkingDays => out.push(seg("no working days this period", Some(YELLOW))),
        PaceView::Unknown => {
            out.push(seg("today ≤ ?", None));
            out.push(seg("?/day", None));
        }
    }
    if line.stale {
        out.push(seg(format!("stale {}", line.updated), Some(YELLOW)));
    } else {
        out.push(seg(line.updated.clone(), Some(DIM)));
    }
    out
}

fn days(n: u32) -> &'static str {
    if n == 1 { "day" } else { "days" }
}

/// Render a data line.
pub fn render(line: &Line, style: Style) -> String {
    layout(segments(line), style)
}

/// Render an error line (no data available yet).
pub fn render_error(message: &str, style: Style) -> String {
    layout(
        vec![
            seg(LABEL, None),
            seg(format!("error: {message}"), Some(RED)),
        ],
        style,
    )
}

fn plain_len(segs: &[Segment]) -> usize {
    segs.iter()
        .enumerate()
        .map(|(i, s)| lead_len(i, s) + s.text.chars().count())
        .sum()
}

fn layout(mut segs: Vec<Segment>, style: Style) -> String {
    if let Some(width) = style.width {
        if plain_len(&segs) > width {
            segs.retain(|s| !s.optional);
        }
        truncate(&mut segs, width);
    }
    let mut out = String::new();
    for (i, s) in segs.iter().enumerate() {
        if i > 0 {
            out.push_str(s.lead);
        }
        match (style.color, s.color) {
            (true, Some(c)) => {
                out.push_str(c);
                out.push_str(&s.text);
                out.push_str(RESET);
            }
            _ => out.push_str(&s.text),
        }
    }
    out
}

/// Cut segments so the plain text fits in `width` columns, ending with `…`.
fn truncate(segs: &mut Vec<Segment>, width: usize) {
    if plain_len(segs) <= width {
        return;
    }
    if width == 0 {
        segs.clear();
        return;
    }
    let mut budget = width.saturating_sub(1); // room for the ellipsis
    let mut kept = Vec::new();
    for (i, mut s) in std::mem::take(segs).into_iter().enumerate() {
        let sep = lead_len(i, &s);
        if budget <= sep {
            break;
        }
        budget -= sep;
        let len = s.text.chars().count();
        if len < budget {
            budget -= len;
            kept.push(s);
        } else {
            s.text = s.text.chars().take(budget).collect();
            kept.push(s);
            break;
        }
    }
    match kept.last_mut() {
        Some(last) => last.text.push(ELLIPSIS),
        None => kept.push(seg(ELLIPSIS.to_string(), None)),
    }
    *segs = kept;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pace(status: Status, delta: f64) -> Pace {
        Pace {
            budget: 600.0,
            delta,
            per_day: Some(68.4),
            days_left: 13,
            projection: Some(1530.0),
            status,
        }
    }

    fn line(p: PaceView) -> Line {
        Line {
            used: Some(612.0),
            allowance: Some(1500.0),
            pace: p,
            updated: "11:20".into(),
            stale: false,
        }
    }

    const PLAIN: Style = Style {
        color: false,
        width: None,
    };

    #[test]
    fn plan_example() {
        assert_eq!(
            render(&line(PaceView::Known(pace(Status::Near, 12.0))), PLAIN),
            "Copilot ▕████░░░░░░▏ 612/1500 · today ≤ 600 (+12 ▲) · 68/day for 13 days · → 1530 EOM · 11:20"
        );
    }

    #[test]
    fn under_exact_and_singular_day() {
        let mut p = pace(Status::Under, -88.4);
        p.days_left = 1;
        let s = render(&line(PaceView::Known(p)), PLAIN);
        assert!(s.contains("(−88 ▼)"), "{s}");
        assert!(s.contains("68/day for 1 day ·"), "{s}");

        let s = render(&line(PaceView::Known(pace(Status::Under, 0.2))), PLAIN);
        assert!(s.contains("(±0)"), "{s}");
    }

    #[test]
    fn no_per_day_and_no_projection() {
        let mut p = pace(Status::Over, 300.0);
        p.per_day = None;
        p.projection = None;
        let s = render(&line(PaceView::Known(p)), PLAIN);
        assert!(s.ends_with("(+300 ▲) · —/day · 11:20"), "{s}");
    }

    #[test]
    fn colors_by_status() {
        let style = Style {
            color: true,
            width: None,
        };
        for (status, color) in [
            (Status::Under, GREEN),
            (Status::Near, YELLOW),
            (Status::Over, RED),
        ] {
            let s = render(&line(PaceView::Known(pace(status, 1.0))), style);
            assert!(s.contains(&format!("{color}▕")), "{s}");
            assert!(s.contains(&format!("{color}today ≤ 600")), "{s}");
            assert!(s.contains(&format!("{DIM}11:20{RESET}")), "{s}");
        }
    }

    #[test]
    fn unknown_values() {
        let l = Line {
            used: None,
            allowance: None,
            pace: PaceView::Unknown,
            updated: "09:05".into(),
            stale: false,
        };
        assert_eq!(
            render(&l, PLAIN),
            "Copilot ▕░░░░░░░░░░▏ ?/? · today ≤ ? · ?/day · 09:05"
        );
    }

    #[test]
    fn bar_fill() {
        assert_eq!(bar(Some(0.0), Some(100.0)), "▕░░░░░░░░░░▏");
        assert_eq!(bar(Some(100.0), Some(100.0)), "▕██████████▏");
        assert_eq!(bar(Some(250.0), Some(100.0)), "▕██████████▏");
        assert_eq!(bar(Some(-5.0), Some(100.0)), "▕░░░░░░░░░░▏");
        assert_eq!(bar(Some(5.0), None), "▕░░░░░░░░░░▏");
    }

    #[test]
    fn no_working_days() {
        let s = render(&line(PaceView::NoWorkingDays), PLAIN);
        assert_eq!(
            s,
            "Copilot ▕████░░░░░░▏ 612/1500 · no working days this period · 11:20"
        );
    }

    #[test]
    fn stale_marker() {
        let mut l = line(PaceView::Known(pace(Status::Under, -1.0)));
        l.stale = true;
        assert!(render(&l, PLAIN).ends_with(" · stale 11:20"));
        let colored = render(
            &l,
            Style {
                color: true,
                width: None,
            },
        );
        assert!(colored.ends_with(&format!("{YELLOW}stale 11:20{RESET}")));
    }

    #[test]
    fn error_line() {
        assert_eq!(render_error("HTTP 500", PLAIN), "Copilot · error: HTTP 500");
        assert_eq!(
            render_error(
                "HTTP 500",
                Style {
                    color: true,
                    width: None
                }
            ),
            format!("Copilot · {RED}error: HTTP 500{RESET}")
        );
    }

    #[test]
    fn width_drops_projection_first() {
        let l = line(PaceView::Known(pace(Status::Near, 12.0)));
        let full = render(&l, PLAIN);
        let full_len = full.chars().count();
        let fits = render(
            &l,
            Style {
                color: false,
                width: Some(full_len),
            },
        );
        assert_eq!(fits, full);

        let narrower = render(
            &l,
            Style {
                color: false,
                width: Some(full_len - 1),
            },
        );
        assert_eq!(
            narrower,
            "Copilot ▕████░░░░░░▏ 612/1500 · today ≤ 600 (+12 ▲) · 68/day for 13 days · 11:20"
        );
    }

    #[test]
    fn width_truncates_with_ellipsis() {
        let l = line(PaceView::Known(pace(Status::Near, 12.0)));
        let t = |w| {
            render(
                &l,
                Style {
                    color: false,
                    width: Some(w),
                },
            )
        };
        for w in 0..120 {
            assert!(t(w).chars().count() <= w, "width {w}: {}", t(w));
        }
        assert_eq!(t(0), "");
        assert_eq!(t(1), "…");
        assert_eq!(t(7), "Copilo…");
        assert_eq!(t(8), "Copilot…");
        assert_eq!(t(9), "Copilot…");
        assert_eq!(t(10), "Copilot ▕…");
        assert_eq!(t(24), "Copilot ▕████░░░░░░▏ 61…");
        assert_eq!(t(30), "Copilot ▕████░░░░░░▏ 612/1500…");
    }

    #[test]
    fn truncation_keeps_colors_balanced() {
        let l = line(PaceView::Known(pace(Status::Over, 12.0)));
        let s = render(
            &l,
            Style {
                color: true,
                width: Some(15),
            },
        );
        assert_eq!(s, format!("Copilot {RED}▕████░…{RESET}"));
    }
}
