// This file is part of Valve Oil and a port of parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// Ported from `chopper_autotune/peaks.py`, without `find_valleys`, which nothing here uses.
// This file may be distributed under the terms of the GNU GPLv3 license.

//! `peaks.py`: the speed scan's peak, and the checkpoints a tuned result is verified at.

use serde_json::{json, Value};

/// share of the curve's span a peak's prominence must reach
pub const PROMINENCE_RATIO: f64 = 0.15;

/// A speed a tuned result is compared at, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub speed: i64,
    pub reason: String,
    pub uncertain: bool,
}

impl Point {
    pub fn to_json(&self) -> Value {
        json!({"speed": self.speed, "reason": self.reason, "uncertain": self.uncertain})
    }
}

/// `smooth`: three-point means, the end points kept.
pub fn smooth(values: &[f64]) -> Vec<f64> {
    if values.len() < 3 {
        return values.to_vec();
    }
    let mut out = vec![values[0]];
    out.extend((1..values.len() - 1).map(|i| (values[i - 1] + values[i] + values[i + 1]) / 3.0));
    out.push(values[values.len() - 1]);
    out
}

/// `_peak_bases`: each maximum and the higher of its two surrounding valleys.
fn peak_bases(m: &[f64], edges: bool) -> Vec<(usize, f64)> {
    let n = m.len();
    let mut out = Vec::new();
    for (i, &height) in m.iter().enumerate() {
        if !edges && (i == 0 || i == n - 1) {
            continue;
        }
        if i > 0 && m[i - 1] > height {
            continue;
        }
        if i + 1 < n && m[i + 1] >= height {
            continue;
        }
        let mut valleys = Vec::new();
        let left: Vec<usize> = (0..i).rev().collect();
        let right: Vec<usize> = (i + 1..n).collect();
        for side in [left, right] {
            if side.is_empty() {
                continue;
            }
            let mut valley = height;
            for j in side {
                if m[j] > height {
                    break;
                }
                valley = valley.min(m[j]);
            }
            valleys.push(valley);
        }
        if let Some(base) = valleys.into_iter().reduce(f64::max) {
            out.push((i, base));
        }
    }
    out
}

/// `find_peaks`: indices of local maxima whose prominence reaches `PROMINENCE_RATIO` of the curve's span.
pub fn find_peaks(m: &[f64]) -> Vec<usize> {
    if m.len() < 3 {
        return Vec::new();
    }
    let high = m.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let low = m.iter().copied().fold(f64::INFINITY, f64::min);
    let span = high - low;
    if span <= 0.0 {
        return Vec::new();
    }
    peak_bases(m, false)
        .into_iter()
        .filter(|&(i, base)| m[i] - base >= PROMINENCE_RATIO * span)
        .map(|(i, _)| i)
        .collect()
}

/// `recommend`: the lowest peak speed at least half as strong as the strongest peak.
pub fn recommend(curve: &[(i64, f64)], peaks: &[usize]) -> Option<i64> {
    let strongest = peaks.iter().map(|&i| curve[i].1).reduce(f64::max)?;
    peaks
        .iter()
        .find(|&&i| curve[i].1 >= 0.5 * strongest)
        .map(|&i| curve[i].0)
}

/// `_check_peaks`: the peaks with a prominence of 15 % of their own height, and the required ones.
fn check_peaks(smoothed: &[f64], required: &[usize]) -> Vec<(usize, f64)> {
    peak_bases(smoothed, true)
        .into_iter()
        .filter(|&(i, base)| smoothed[i] > base && (smoothed[i] - base >= 0.15 * smoothed[i] || required.contains(&i)))
        .collect()
}

fn peak_warnings(i: usize, base: f64, raw: &[f64], sides: &[Vec<(usize, f64)>; 2]) -> Vec<String> {
    let mut warnings = Vec::new();
    if i <= 1 || i + 2 >= raw.len() {
        warnings.push("near scan edge".to_string());
    }
    // A single spike can fill all three points of a smoothed maximum.
    let window = &raw[i.saturating_sub(1)..(i + 2).min(raw.len())];
    if !window.windows(2).any(|w| w[0] > base && w[1] > base) {
        warnings.push("possible single spike".to_string());
    }
    // Allow a shift of one scan step between the two directions.
    let near =
        |side: &Vec<(usize, f64)>| (i as i64 - 1..i as i64 + 2).any(|j| side.iter().any(|&(k, _)| k as i64 == j));
    let (fwd, rev) = (near(&sides[0]), near(&sides[1]));
    if fwd != rev {
        warnings.push(if fwd { "forward only" } else { "reverse only" }.to_string());
    } else if !fwd {
        warnings.push("neither direction meets the local peak threshold".to_string());
    }
    warnings
}

/// `add_speeds`: the points with the primary and extra speeds added, in speed order.
pub fn add_speeds(points: &[Point], primary: Option<i64>, extra: &[i64]) -> Vec<Point> {
    let mut by_speed: Vec<Point> = Vec::new();
    for p in points {
        if let Some(existing) = by_speed.iter_mut().find(|q| q.speed == p.speed) {
            *existing = p.clone();
        } else {
            by_speed.push(p.clone());
        }
    }
    let mut add = |speed: i64, reason: &str| {
        if !by_speed.iter().any(|q| q.speed == speed) {
            by_speed.push(Point {
                speed,
                reason: reason.into(),
                uncertain: false,
            });
        }
    };
    if let Some(p) = primary {
        add(p, "tuning speed");
    }
    for &s in extra {
        add(s, "user speed");
    }
    by_speed.sort_by_key(|p| p.speed);
    by_speed
}

/// `checkpoints`: the speeds to compare from a complete scan of one motor, in speed order.
pub fn checkpoints(
    curve: &[(i64, f64)],
    forward: &[f64],
    reverse: &[f64],
    primary: Option<i64>,
    extra: &[i64],
) -> Result<Vec<Point>, String> {
    if forward.len() != curve.len() || reverse.len() != curve.len() {
        return Err("incomplete scan directions".into());
    }
    let mut requested = extra.to_vec();
    requested.extend(primary);
    if requested
        .iter()
        .any(|s| curve.is_empty() || !(curve[0].0 <= *s && *s <= curve[curve.len() - 1].0))
    {
        return Err("check speeds must be integers within the scanned range".into());
    }
    let raw: Vec<f64> = curve.iter().map(|c| c.1).collect();
    let smoothed = smooth(&raw);
    let tuning = find_peaks(&smoothed);
    let sides = [check_peaks(&smooth(forward), &[]), check_peaks(&smooth(reverse), &[])];
    let mut required: Vec<usize> = (0..curve.len()).filter(|&i| requested.contains(&curve[i].0)).collect();
    if primary.is_some() {
        // On a high background, a peak reported by Tune can miss the local threshold.
        required.extend(tuning.iter().copied());
    }
    let mut points = Vec::new();
    for (i, base) in check_peaks(&smoothed, &required) {
        let speed = curve[i].0;
        let peak = if tuning.contains(&i) || i == 0 || i == curve.len() - 1 {
            "peak"
        } else {
            "weak peak"
        };
        let mut reasons: Vec<String> = if Some(speed) == primary {
            vec!["tuning speed".into()]
        } else {
            Vec::new()
        };
        reasons.push(format!(
            "{peak} ({:.0}% prominence)",
            100.0 * (smoothed[i] - base) / smoothed[i]
        ));
        let warnings = peak_warnings(i, base, &raw, &sides);
        let uncertain = !warnings.is_empty();
        reasons.extend(warnings);
        points.push(Point {
            speed,
            reason: reasons.join(", "),
            uncertain,
        });
    }
    Ok(add_speeds(&points, primary, extra))
}
