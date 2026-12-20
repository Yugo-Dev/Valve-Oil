// This file is part of Valve Oil and a port of parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// Ported from `chopper_autotune/metrics.py` and `collect.steady_window`, with numpy's median and linear percentile
// and Python's `statistics.mean` written out. Samples come as rows of a capture rather than an array.
// This file may be distributed under the terms of the GNU GPLv3 license.

//! `metrics.py`: a move's vibration from its accelerometer samples, the steady window it is scored on, and the clicks
//! over the whole move.

use crate::phase_correction::num::{median, pyround, sum};

/// Real audible clicks peak at 22-69x the move's median, threshold-noise events stay below about 13x (upstream's
/// docs/SCIENCE.md, the clicks case).
pub const CLICK_RATIO: f64 = 15.0;
/// fewer samples than this in a window fail the measurement (`collect.MIN_STEADY_SAMPLES`)
pub const MIN_STEADY_SAMPLES: usize = 32;

/// A sample: print time, x, y, z in mm/s².
pub type Row = [f64; 4];

/// `vibration_score` of a window, untrimmed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    pub samples: usize,
    pub sample_rate_hz: Option<f64>,
    pub median: f64,
    pub p95: f64,
    pub rms: f64,
}

/// `window`: the rows whose time falls into [start, end].
pub fn window(rows: &[Row], start: f64, end: f64) -> Vec<Row> {
    rows.iter().filter(|r| r[0] >= start && r[0] <= end).copied().collect()
}

/// `collect.steady_window`: the cruise of a trapezoidal move that finished at print time `t_end`, less a guard of
/// `guard_fraction` of the cruise at each end.
pub fn steady_window(t_end: f64, speed: f64, accel: f64, measure_time: f64, guard_fraction: f64) -> (f64, f64) {
    let accel_time = speed / accel;
    let guard = guard_fraction * measure_time;
    (t_end - accel_time - measure_time + guard, t_end - accel_time - guard)
}

/// The vector norm of each row's acceleration less the rows' mean, as `np.linalg.norm(accel - accel.mean(0), axis=1)`.
fn magnitudes(rows: &[Row]) -> (Vec<f64>, Vec<[f64; 3]>) {
    let n = rows.len() as f64;
    let mean: Vec<f64> = (1..4).map(|k| sum(rows.iter().map(|r| r[k])) / n).collect();
    let centred: Vec<[f64; 3]> = rows
        .iter()
        .map(|r| [r[1] - mean[0], r[2] - mean[1], r[3] - mean[2]])
        .collect();
    let norm = centred
        .iter()
        .map(|a| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt())
        .collect();
    (norm, centred)
}

/// `np.percentile(values, q)` with numpy's linear method.
pub fn percentile(values: &[f64], q: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        return f64::NAN;
    }
    let virtual_index = (n - 1) as f64 * (q / 100.0);
    let previous = virtual_index.floor();
    let gamma = virtual_index - previous;
    let i = (previous as usize).min(n - 1);
    let (a, b) = (v[i], v[(i + 1).min(n - 1)]);
    let diff = b - a;
    if gamma >= 0.5 {
        b - diff * (1.0 - gamma)
    } else {
        a + diff * gamma
    }
}

/// `vibration_score(rows, 0.0)`: the median, 95th percentile and RMS of the vector norm of the acceleration less its
/// mean. `rows` must hold at least two samples.
pub fn vibration_score(rows: &[Row]) -> Score {
    let (norm, centred) = magnitudes(rows);
    let duration = rows[rows.len() - 1][0] - rows[0][0];
    let squares: Vec<f64> = centred
        .iter()
        .map(|a| a[0] * a[0] + a[1] * a[1] + a[2] * a[2])
        .collect();
    Score {
        samples: rows.len(),
        sample_rate_hz: (duration > 0.0).then(|| pyround(rows.len() as f64 / duration, 1)),
        median: median(&norm),
        p95: percentile(&norm, 95.0),
        rms: (sum(squares.iter().copied()) / squares.len() as f64).sqrt(),
    }
}

/// `transients`: the clicks over the whole move, ramps included, counted as rising crossings of `CLICK_RATIO` times
/// the move's median, and the peak's ratio to the median.
pub fn transients(rows: &[Row]) -> (u64, Option<f64>) {
    let (norm, _) = magnitudes(rows);
    let median = median(&norm);
    if median <= 0.0 || norm.is_empty() {
        return (0, None);
    }
    let above: Vec<bool> = norm.iter().map(|m| *m > CLICK_RATIO * median).collect();
    let clicks = above.windows(2).filter(|w| w[1] && !w[0]).count() as u64;
    let peak = norm.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (clicks, Some(pyround(peak / median, 1)))
}

/// Python's `statistics.mean` of floats: the exact mean, rounded once.
pub fn mean(values: &[f64]) -> f64 {
    let n = values.len();
    if n == 0 {
        return f64::NAN;
    }
    exact_mean(values).unwrap_or_else(|| crate::phase_correction::num::mean(values))
}

/// A float as (mantissa, exponent): x = m · 2^e.
fn decompose(x: f64) -> (i128, i32) {
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = (bits & ((1u64 << 52) - 1)) as i128;
    let (m, e) = if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1i128 << 52), exponent - 1075)
    };
    (if x.is_sign_negative() { -m } else { m }, e)
}

/// The mean as an exact sum over a common exponent, divided and rounded to nearest, ties to even. None where the
/// values span too wide a range for 128 bits.
fn exact_mean(values: &[f64]) -> Option<f64> {
    if values.len() > 1 << 16 || values.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let parts: Vec<(i128, i32)> = values.iter().map(|v| decompose(*v)).filter(|p| p.0 != 0).collect();
    let Some(low) = parts.iter().map(|p| p.1).min() else {
        return Some(0.0);
    };
    if parts.iter().any(|p| p.1 - low > 56) {
        return None;
    }
    let total: i128 = parts.iter().map(|(m, e)| m << (e - low)).sum();
    if total == 0 {
        return Some(0.0);
    }
    let negative = total < 0;
    let a = total.unsigned_abs();
    let n = values.len() as u128;
    let bits = 128 - a.leading_zeros() as i32;
    let n_bits = 128 - n.leading_zeros() as i32;
    let shift = (55 + n_bits - bits).max(0);
    let scaled = a << shift;
    let (q, sticky) = (scaled / n, !scaled.is_multiple_of(n));
    let q_bits = 128 - q.leading_zeros() as i32;
    let drop = q_bits - 53;
    let mut mantissa = q >> drop;
    let rest = q & ((1u128 << drop) - 1);
    let half = 1u128 << (drop - 1);
    if rest > half || (rest == half && (sticky || mantissa & 1 == 1)) {
        mantissa += 1;
    }
    let exponent = low - shift + drop;
    let value = mantissa as f64 * 2f64.powi(exponent);
    if !value.is_normal() {
        return None;
    }
    Some(if negative { -value } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mean_is_exact() {
        assert_eq!(mean(&[0.1, 0.2, 0.30000000000000004, 1e-3, 7.7]), 1.6602000000000001);
        assert_eq!(mean(&[1.0, 2.0, 3.0, 4.0, 4.0]), 2.8);
        assert_eq!(mean(&[1366.7, 1370.6]), (1366.7 + 1370.6) / 2.0);
        assert_eq!(mean(&[-3.0, 1.0]), -1.0);
    }

    #[test]
    fn percentiles_follow_numpy() {
        assert_eq!(percentile(&[1.0, 2.0, 3.0, 4.0, 5.0], 95.0), 4.8);
        assert_eq!(percentile(&[3.0, 1.0], 95.0), 2.9);
    }

    #[test]
    fn a_click_counts_once_however_long() {
        let mut rows: Vec<Row> = (0..100).map(|i| [i as f64, (i % 7) as f64 + 1.0, 0.0, 0.0]).collect();
        for r in &mut rows[40..43] {
            r[1] = 500.0;
        }
        assert_eq!(transients(&rows).0, 1);
    }
}
