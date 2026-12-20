// This file is part of Valve Oil and a port of parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// Ported from `chopper_autotune/verification_report.py` (`summarize`, `_trend`, `_line`), `check_results.comparisons`
// and `review.change_percent`. The readings come from this session's runs rather than a dataset's records.
// This file may be distributed under the terms of the GNU GPLv3 license.

//! `verification_report.py`: the candidate registers against the original ones on fresh paired moves, and the verdict.

use super::metrics::mean;
use crate::phase_correction::num::pyround;

/// Which set goes first in each round, so that each goes first twice.
pub const CANDIDATE_FIRST: [bool; 4] = [false, true, true, false];
pub const ROUNDS: usize = CANDIDATE_FIRST.len();

/// `round_order`: the items as given in even rounds, reversed in odd ones.
pub fn round_order<T: Clone>(items: &[T], index: usize) -> Vec<T> {
    let mut out = items.to_vec();
    if index % 2 == 1 {
        out.reverse();
    }
    out
}

/// `review.change_percent`
pub fn change_percent(selected: f64, reference: f64) -> f64 {
    pyround(100.0 * (selected / reference - 1.0), 1)
}

/// One verified speed and direction.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub speed: i64,
    pub dir: i32,
    /// the mean magnitudes over the rounds, original and candidate
    pub original: f64,
    pub candidate: f64,
    pub change_pct: f64,
    pub round_pct: Vec<f64>,
    pub clicks_selected: u64,
    pub clicks_reference: u64,
    pub trend: &'static str,
}

impl Point {
    pub fn direction(&self) -> &'static str {
        if self.dir == 1 {
            "forward"
        } else {
            "reverse"
        }
    }
}

/// `summarize`'s result. `outcome` is upstream's, `keep` for vibration higher in all rounds somewhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub outcome: &'static str,
    pub verdict: String,
    pub issues: Vec<String>,
    pub lines: Vec<String>,
    pub points: Vec<Point>,
    pub noise_floor_p95: Option<f64>,
}

impl Summary {
    /// A verification that couldn't be compared.
    pub fn insufficient(why: &str) -> Summary {
        Summary {
            outcome: "inconclusive",
            verdict: "Insufficient data. Check the log before retrying.".into(),
            issues: vec!["incomplete".into()],
            lines: vec![why.to_string()],
            points: Vec::new(),
            noise_floor_p95: None,
        }
    }

    /// The verdict as the reports name it, `lower`, `higher` or `inconclusive`.
    pub fn verdict_name(&self) -> &'static str {
        match self.outcome {
            "keep" => "higher",
            other => other,
        }
    }
}

/// One speed and direction's readings over the rounds: magnitude and clicks.
pub type Directions = [Option<(f64, u64)>; ROUNDS];

/// The readings of one verification: per (candidate?, speed index, direction index, round) the magnitude and clicks.
pub struct Readings {
    pub speeds: Vec<i64>,
    /// `[set][speed][direction][round]`, set 0 the original and 1 the candidate, direction 0 forward
    pub values: Vec<Vec<[Directions; 2]>>,
    /// where the first measurement that failed was, as upstream names it
    pub failed: Option<String>,
}

impl Readings {
    pub fn new(speeds: &[i64]) -> Readings {
        Readings {
            speeds: speeds.to_vec(),
            values: vec![vec![[[None; ROUNDS]; 2]; speeds.len()]; 2],
            failed: None,
        }
    }

    pub fn place(speed: i64, dir: i32, round: usize, candidate: bool) -> String {
        format!(
            "{speed} mm/s {}, round {} ({})",
            if dir == 1 { "forward" } else { "reverse" },
            round + 1,
            if candidate { "candidate" } else { "original" }
        )
    }

    pub fn set(&mut self, candidate: bool, speed: i64, dir: i32, round: usize, value: (f64, u64)) {
        if let Some(s) = self.speeds.iter().position(|x| *x == speed) {
            self.values[candidate as usize][s][if dir == 1 { 0 } else { 1 }][round] = Some(value);
        }
    }
}

fn valid_magnitude(x: f64) -> bool {
    x.is_finite() && x > 0.0 && x <= 1e9
}

/// `_trend`
fn trend(original: &[f64], candidate: &[f64], change_pct: f64, floor: f64) -> &'static str {
    if original.iter().copied().fold(f64::INFINITY, f64::min) <= floor {
        return "near_noise_floor";
    }
    if change_pct > 0.0 && candidate.iter().zip(original).all(|(a, b)| a > b) {
        return "higher";
    }
    if change_pct < 0.0 && candidate.iter().zip(original).all(|(a, b)| a < b) {
        return "lower";
    }
    "inconclusive"
}

/// `_line`
fn line(p: &Point) -> String {
    let rounds: Vec<String> = p.round_pct.iter().map(|x| format!("{x:+.1}%")).collect();
    let trend = match p.trend {
        "higher" => "higher in all rounds",
        "lower" => "lower in all rounds",
        "inconclusive" => "inconclusive",
        _ => "original near noise floor",
    };
    let mut text = format!(
        "{} mm/s {} {:+.1}% ({}) {trend}",
        p.speed,
        p.direction(),
        p.change_pct,
        rounds.join(", ")
    );
    if p.clicks_selected > 0 || p.clicks_reference > 0 {
        text.push_str(&format!(". Clicks {} vs {}", p.clicks_selected, p.clicks_reference));
    }
    text
}

/// `summarize`: the change in mean vibration at each speed and direction, its trend over the rounds, and the verdict.
/// `rest` is the measurement at rest, (median, p95).
pub fn summarize(rest: Option<(f64, f64)>, readings: &Readings) -> Summary {
    let speeds = &readings.speeds;
    let mut sorted = speeds.clone();
    sorted.sort();
    sorted.dedup();
    if speeds.is_empty() || sorted.len() != speeds.len() || speeds.iter().any(|s| *s <= 0) {
        return Summary::insufficient("Check the register sets and speeds in the verification plan");
    }
    let Some((rest_median, floor)) = rest else {
        return Summary::insufficient("Missing measurement at rest");
    };
    if !valid_magnitude(rest_median) {
        return Summary::insufficient("Invalid vibration reading at rest");
    }
    if !valid_magnitude(floor) || floor < rest_median {
        return Summary::insufficient("Invalid noise floor at rest");
    }
    if let Some(place) = &readings.failed {
        return Summary::insufficient(&format!("Measurement failed at {place}"));
    }
    let mut missing = None;
    for (s, &speed) in speeds.iter().enumerate() {
        for round in 0..ROUNDS {
            for set in 0..2 {
                for (d, dir) in [1, -1].into_iter().enumerate() {
                    match readings.values[set][s][d][round] {
                        None => {
                            missing = missing.or_else(|| Some(Readings::place(speed, dir, round, set == 1)));
                        }
                        Some((m, _)) if !valid_magnitude(m) => {
                            return Summary::insufficient(&format!(
                                "Invalid vibration reading at {}",
                                Readings::place(speed, dir, round, set == 1)
                            ));
                        }
                        Some(_) => {}
                    }
                }
            }
        }
    }
    if let Some(place) = missing {
        return Summary::insufficient(&format!("Missing measurement at {place}"));
    }
    let mut points = Vec::new();
    for (s, &speed) in speeds.iter().enumerate() {
        for (d, dir) in [1, -1].into_iter().enumerate() {
            let take = |set: usize| -> (Vec<f64>, u64) {
                let rows: Vec<(f64, u64)> = readings.values[set][s][d]
                    .iter()
                    .map(|v| v.unwrap_or((0.0, 0)))
                    .collect();
                (rows.iter().map(|r| r.0).collect(), rows.iter().map(|r| r.1).sum())
            };
            let (candidate, clicks_selected) = take(1);
            let (original, clicks_reference) = take(0);
            let round_pct: Vec<f64> = candidate
                .iter()
                .zip(&original)
                .map(|(a, b)| change_percent(*a, *b))
                .collect();
            let (mean_candidate, mean_original) = (mean(&candidate), mean(&original));
            let change_pct = change_percent(mean_candidate, mean_original);
            if !change_pct.is_finite() || round_pct.iter().any(|x| !x.is_finite()) {
                return Summary::insufficient("Invalid vibration ratio");
            }
            points.push(Point {
                speed,
                dir,
                original: mean_original,
                candidate: mean_candidate,
                trend: trend(&original, &candidate, change_pct, floor),
                change_pct,
                round_pct,
                clicks_selected,
                clicks_reference,
            });
        }
    }
    let mut lines = vec![
        "Candidate vs original. Change in mean vibration (each round in parentheses). Positive means more vibration."
            .to_string(),
    ];
    let mut issues: Vec<String> = Vec::new();
    let mut add = |issue: &str| {
        if !issues.iter().any(|i| i == issue) {
            issues.push(issue.to_string());
        }
    };
    if speeds.len() < 2 {
        add("single_speed");
        lines.push("Only one speed tested. Other speeds remain unchecked.".into());
    }
    for p in &points {
        if p.trend != "lower" {
            add(p.trend);
        }
        if p.clicks_selected > 0 || p.clicks_reference > 0 {
            add("clicks");
        }
        lines.push(line(p));
    }
    issues.sort();
    if issues.iter().any(|i| i == "near_noise_floor") {
        lines.push(format!(
            "An original reading was at or below the 95th percentile at rest ({floor:.1})."
        ));
    }
    let (outcome, verdict) = if issues.iter().any(|i| i == "higher") {
        let mut worst: Option<&Point> = None;
        for p in points.iter().filter(|p| p.trend == "higher") {
            if worst.is_none_or(|w| p.change_pct > w.change_pct) {
                worst = Some(p);
            }
        }
        let w = worst.expect("a higher point");
        (
            "keep",
            format!(
                "Keep your settings. Vibration was higher in all rounds at {} mm/s {} (mean {:+.1}%).",
                w.speed,
                w.direction(),
                w.change_pct
            ),
        )
    } else if !issues.is_empty() {
        ("inconclusive", "Inconclusive. Keep your settings for now.".to_string())
    } else {
        (
            "lower",
            "Lower vibration at the tested speeds. Compare prints or sound.".to_string(),
        )
    };
    Summary {
        outcome,
        verdict,
        issues,
        lines,
        points,
        noise_floor_p95: Some(floor),
    }
}
