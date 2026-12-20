// This file is part of Valve Oil and a port of parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// Ported from `chopper_autotune/find_speed.py` (`cruise_for`, `fit_max_speed`, `build_speed_plan`, `rising_at_edge`),
// `collect.py` (`travel_for`, `fit_measure_time`) and `rail.py` (`RailMove`'s stroke through the centre). The travel
// a stroke may take is what fits the calibration area around its centre, not 0.4 of the axis.
// This file may be distributed under the terms of the GNU GPLv3 license.

//! The strokes: where a motor's stroke runs, how far it may go, and which speeds and cruise times fit.

use crate::phase_correction::num::pyround;

/// `find_speed`'s defaults: 20 to 120 mm/s in steps of 2, a 1 s cruise
pub const SCAN_MIN_SPEED: i64 = 20;
pub const SCAN_MAX_SPEED: i64 = 120;
pub const SCAN_STEP: i64 = 2;
pub const SCAN_MEASURE_TIME: f64 = 1.0;
/// the least cruise a scan speed keeps
pub const MIN_CRUISE_SEC: f64 = 0.25;
/// `collect`'s cruise per move, and the least it shrinks to
pub const MEASURE_TIME: f64 = 1.25;
pub const MIN_MEASURE_TIME: f64 = 0.4;
/// a guard of this share of the cruise at each end of the steady window (the streamed capture's trim)
pub const TRIM: f64 = 0.1;
/// the time a move costs beyond its own, streamed (`collect.OVERHEAD_STREAM_SEC`)
pub const OVERHEAD_STREAM_SEC: f64 = 0.3;
/// seconds of dwell after the travel to a stroke's start, of capture before the stroke, and after it
pub const SETTLE: [f64; 3] = [0.1, 0.1, 0.05];

/// `cruise_for`: the cruise time that keeps the whole move within the travel limit.
pub fn cruise_for(speed: f64, accel: f64, limit: f64, requested: f64) -> f64 {
    if speed <= 0.0 {
        return 0.0;
    }
    let available = (limit - speed * speed / accel) / speed;
    requested.min(available)
}

/// `travel_for`: the motor travel of a move with `measure_time` of cruise.
pub fn travel_for(speed: f64, accel: f64, measure_time: f64) -> f64 {
    speed * speed / accel + speed * measure_time
}

/// `fit_max_speed`: the highest scannable speed, whose move with a `MIN_CRUISE_SEC` cruise still fits.
pub fn fit_max_speed(accel: f64, limit: f64, measure_time: f64, step: i64) -> i64 {
    let mut speed = step;
    while cruise_for((speed + step) as f64, accel, limit, measure_time) >= MIN_CRUISE_SEC {
        speed += step;
    }
    speed
}

#[cfg(test)]
/// `build_speed_plan`: (speed, cruise) of the speeds from `low` to `high` whose move fits the travel limit.
pub fn build_speed_plan(
    low: i64,
    high: i64,
    step: i64,
    measure_time: f64,
    accel: f64,
    limit: f64,
) -> Result<Vec<(i64, f64)>, String> {
    let mut plan = Vec::new();
    let mut speed = low;
    while speed <= high {
        let cruise = cruise_for(speed as f64, accel, limit, measure_time);
        if cruise >= MIN_CRUISE_SEC {
            plan.push((speed, cruise));
        }
        speed += step;
    }
    if plan.is_empty() {
        return Err(format!(
            "no speeds fit into {limit:.0}mm travel; lower --min-speed or raise --accel"
        ));
    }
    Ok(plan)
}

/// `fit_measure_time`: the cruise that fits the travel limit at the fastest speed, shrunk from `requested` down to
/// `MIN_MEASURE_TIME`. `keep_limit` rounds down rather than to the nearest hundredth.
pub fn fit_measure_time(
    speeds: &[i64],
    accel: f64,
    limit: f64,
    requested: f64,
    keep_limit: bool,
) -> Result<f64, String> {
    let fit = speeds
        .iter()
        .map(|&s| (limit - (s * s) as f64 / accel) / s as f64)
        .fold(f64::INFINITY, f64::min);
    if fit >= requested {
        return Ok(requested);
    }
    if fit < MIN_MEASURE_TIME {
        return Err(format!(
            "even a {MIN_MEASURE_TIME:.2}s cruise does not fit {limit:.0}mm at {} mm/s — raise --accel",
            speeds.iter().max().copied().unwrap_or(0)
        ));
    }
    Ok(if keep_limit {
        (fit * 100.0).trunc() / 100.0
    } else {
        pyround(fit, 2)
    })
}

/// `rising_at_edge`: the strongest point sits at the top of the scanned range.
pub fn rising_at_edge(curve: &[(i64, f64)], max_speed: i64, step: i64) -> bool {
    if curve.len() < 3 {
        return false;
    }
    let mut top = curve[0];
    for &point in &curve[1..] {
        if point.1 > top.1 {
            top = point;
        }
    }
    top.0 >= max_speed - step
}

/// Where a motor's strokes run: through the calibration centre along the motor's toolhead direction, inside the box.
#[derive(Debug, Clone)]
pub struct Geometry {
    /// the toolhead's displacement per mm of this motor, and its length
    pub u: [f64; 3],
    pub un: f64,
    pub center: [f64; 2],
    /// the motor travel of a stroke through the centre that stays inside the box
    pub limit: f64,
    /// the fastest motor speed the toolhead's max_velocity allows
    pub cap: i64,
    /// motor acceleration of the strokes, `max_accel / 10` as upstream's default
    pub accel: f64,
}

impl Geometry {
    pub fn new(
        u: [f64; 3],
        center: [f64; 2],
        lo: [f64; 2],
        hi: [f64; 2],
        max_velocity: f64,
        max_accel: f64,
    ) -> Geometry {
        let mut half = f64::INFINITY;
        for i in 0..2 {
            if u[i].abs() > 1e-9 {
                half = half.min((center[i] - lo[i]).min(hi[i] - center[i]) / u[i].abs());
            }
        }
        let un = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
        Geometry {
            u,
            un,
            center,
            limit: 2.0 * half,
            cap: (max_velocity / un + 1e-6).floor() as i64,
            accel: max_accel / 10.0,
        }
    }

    /// A stroke of `travel` motor mm in direction `dir` through the centre: the toolhead's start and end.
    pub fn stroke(&self, dir: i32, travel: f64) -> ([f64; 2], [f64; 2]) {
        let s = dir as f64 * travel / 2.0;
        let c = self.center;
        (
            [c[0] - self.u[0] * s, c[1] - self.u[1] * s],
            [c[0] + self.u[0] * s, c[1] + self.u[1] * s],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_runs_through_the_centre_inside_the_box() {
        let g = Geometry::new(
            [0.5, 0.5, 0.0],
            [162.0, 162.0],
            [10.0, 10.0],
            [316.0, 310.0],
            500.0,
            20000.0,
        );
        assert!((g.limit - 2.0 * 148.0 / 0.5).abs() < 1e-9);
        assert_eq!(g.cap, 707);
        let (a, b) = g.stroke(-1, g.limit);
        for p in [a, b] {
            assert!(p[0] >= 10.0 - 1e-9 && p[0] <= 316.0 + 1e-9 && p[1] >= 10.0 - 1e-9 && p[1] <= 310.0 + 1e-9);
        }
        assert!(a[0] > b[0]);
    }

    #[test]
    fn speeds_that_dont_fit_are_left_out() {
        let plan = build_speed_plan(20, 120, 2, 1.0, 2000.0, 30.0).unwrap();
        assert!(plan
            .iter()
            .all(|&(s, c)| travel_for(s as f64, 2000.0, c) <= 30.0 + 1e-9));
        assert!(plan.last().unwrap().0 < 120);
        assert!(build_speed_plan(20, 120, 2, 1.0, 2000.0, 4.0).is_err());
    }
}
