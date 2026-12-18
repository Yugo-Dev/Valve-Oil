// This file is part of Valve Oil and a port of parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// Ported from `chopper_autotune/tmc.py`. Hearing has no skip, and the drivers are named as Klipper names them.
// This file may be distributed under the terms of the GNU GPLv3 license.

//! `tmc.py`: the drivers, the chopper registers and their datasheet rules, the chopper frequency estimate, the search
//! space and the edge penalty.

use serde_json::{json, Map, Value};

pub const BLANK_TIME_CLOCKS: [u32; 4] = [16, 24, 36, 54];
/// TMC2208/2209 use a different blank-time table than the rest of the family
pub const BLANK_TIME_CLOCKS_220X: [u32; 4] = [16, 24, 32, 40];
/// Chopper frequencies below this count as audible, judged on the estimate, an upper bound. In upstream #157 a whine
/// stopped between 26.8 and 31.3 kHz.
pub const AUDIBLE_LIMIT_HZ: f64 = 30000.0;
pub const AUDIBLE_WEIGHT: f64 = 0.25;
/// from the audible limit up to this multiple of it the chopper is ultrasonic but with little margin
pub const CAUTION_RATIO: f64 = 1.5;
/// datasheet max effective hysteresis
pub const HYST_CAP: i32 = 16;
pub const FREQ_MARGIN_WEIGHT: f64 = 0.05;
pub const HYST_EDGE_WEIGHT: f64 = 0.05;
/// the 4-bit TPFD register of the TMC2240/5160
pub const TPFD_VALUES: Range = Range { lo: 0, hi: 15 };
/// The register names in the order Klipper writes them.
pub const FIELDS: [&str; 5] = ["tbl", "toff", "hstrt", "hend", "tpfd"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Range {
    pub lo: i32,
    pub hi: i32,
}

impl Range {
    pub fn values(self) -> std::ops::RangeInclusive<i32> {
        self.lo..=self.hi
    }

    /// As TBL= takes it: '1:3', or '1' for one value.
    pub fn text(self) -> String {
        if self.lo == self.hi {
            self.lo.to_string()
        } else {
            format!("{}:{}", self.lo, self.hi)
        }
    }
}

/// A set of chopper registers. `tpfd` is None where the run leaves the register alone (a driver without it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chopper {
    pub tbl: i32,
    pub toff: i32,
    pub hstrt: i32,
    pub hend: i32,
    pub tpfd: Option<i32>,
}

impl Chopper {
    pub const fn new(tbl: i32, toff: i32, hstrt: i32, hend: i32, tpfd: Option<i32>) -> Chopper {
        Chopper {
            tbl,
            toff,
            hstrt,
            hend,
            tpfd,
        }
    }

    pub fn with_tpfd(self, tpfd: Option<i32>) -> Chopper {
        Chopper { tpfd, ..self }
    }

    /// `fields()`: the registers as an object, without tpfd when it is None.
    pub fn fields(&self) -> Value {
        let mut out = Map::new();
        out.insert("tbl".into(), json!(self.tbl));
        out.insert("toff".into(), json!(self.toff));
        out.insert("hstrt".into(), json!(self.hstrt));
        out.insert("hend".into(), json!(self.hend));
        if let Some(t) = self.tpfd {
            out.insert("tpfd".into(), json!(t));
        }
        Value::Object(out)
    }

    /// The registers as the console shows them: 2/3/5/2/4 (tbl/toff/hstrt/hend/tpfd).
    pub fn compact(&self) -> String {
        let mut text = format!("{}/{}/{}/{}", self.tbl, self.toff, self.hstrt, self.hend);
        if let Some(t) = self.tpfd {
            text.push_str(&format!("/{t}"));
        }
        text
    }

    /// The registers of an object with whole-number fields; None when one of the four is missing or isn't one.
    pub fn from_json(value: &Value) -> Option<Chopper> {
        let field = |name: &str| -> Option<i32> {
            let v = value.get(name)?.as_i64()?;
            i32::try_from(v).ok()
        };
        let tpfd = match value.get("tpfd") {
            None | Some(Value::Null) => None,
            Some(v) => Some(i32::try_from(v.as_i64()?).ok()?),
        };
        Some(Chopper::new(
            field("tbl")?,
            field("toff")?,
            field("hstrt")?,
            field("hend")?,
            tpfd,
        ))
    }

    pub fn to_array(self) -> Value {
        json!([self.tbl, self.toff, self.hstrt, self.hend, self.tpfd])
    }

    pub fn from_array(value: &Value) -> Option<Chopper> {
        let a = value.as_array()?;
        let int = |i: usize| -> Option<i32> { i32::try_from(a.get(i)?.as_i64()?).ok() };
        let tpfd = match a.get(4) {
            None | Some(Value::Null) => None,
            Some(_) => Some(int(4)?),
        };
        Some(Chopper::new(int(0)?, int(1)?, int(2)?, int(3)?, tpfd))
    }
}

/// A TMC driver: its clock, whether it has TPFD, its blank times and Klipper's defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Driver {
    /// upstream's name, "2240"
    pub name: &'static str,
    pub fclk_hz: f64,
    pub has_tpfd: bool,
    pub blank_times: [u32; 4],
    pub default: Chopper,
    /// Klipper refuses the config above this raw hstrt + hend (tmc2660.py only)
    pub hysteresis_raw_max: i32,
    /// one slow decay lasts this + 32 * TOFF clocks
    pub slow_decay_clocks: u32,
}

/// the registers Klipper programs when the config carries no driver_* lines (tmc2208 / tmc2209)
pub const KLIPPER_DEFAULT: Chopper = Chopper::new(2, 3, 5, 0, None);
pub const KLIPPER_DEFAULT_2130: Chopper = Chopper::new(1, 4, 0, 7, None);
pub const KLIPPER_DEFAULT_2660: Chopper = Chopper::new(2, 4, 3, 3, None);
/// tmc2240 / tmc5160
pub const KLIPPER_DEFAULT_TPFD: Chopper = Chopper::new(2, 3, 5, 2, Some(4));

/// `DRIVERS`, by Klipper's section name (`tmc2240`).
pub fn driver(name: &str) -> Option<Driver> {
    let d = |name, fclk_hz, has_tpfd, blank_times, default, hysteresis_raw_max, slow_decay_clocks| Driver {
        name,
        fclk_hz,
        has_tpfd,
        blank_times,
        default,
        hysteresis_raw_max,
        slow_decay_clocks,
    };
    Some(match name {
        "tmc2130" => d("2130", 13.2e6, false, BLANK_TIME_CLOCKS, KLIPPER_DEFAULT_2130, 18, 24),
        "tmc2208" => d("2208", 12.0e6, false, BLANK_TIME_CLOCKS_220X, KLIPPER_DEFAULT, 18, 24),
        "tmc2209" => d("2209", 12.0e6, false, BLANK_TIME_CLOCKS_220X, KLIPPER_DEFAULT, 18, 24),
        "tmc2660" => d("2660", 15.0e6, false, BLANK_TIME_CLOCKS, KLIPPER_DEFAULT_2660, 15, 12),
        "tmc2240" => d("2240", 12.5e6, true, BLANK_TIME_CLOCKS, KLIPPER_DEFAULT_TPFD, 18, 24),
        "tmc5160" => d("5160", 12.0e6, true, BLANK_TIME_CLOCKS, KLIPPER_DEFAULT_TPFD, 18, 24),
        _ => return None,
    })
}

/// `validate`: why the registers aren't valid for the driver, or None.
pub fn validate(c: &Chopper, driver: Option<&Driver>) -> Option<String> {
    if !(0..=3).contains(&c.tbl) {
        return Some("tbl out of range 0..3".into());
    }
    if !(1..=15).contains(&c.toff) {
        return Some("toff out of range 1..15 (0 disables the driver)".into());
    }
    if !(0..=7).contains(&c.hstrt) {
        return Some("hstrt out of range 0..7".into());
    }
    if !(0..=15).contains(&c.hend) {
        return Some("hend out of range 0..15".into());
    }
    // datasheet limit is on effective values: (hstrt+1) + (hend-3) <= 16
    if c.hstrt + c.hend > 18 {
        return Some("effective hstrt + hend must be <= 16 (raw sum <= 18)".into());
    }
    if let Some(d) = driver {
        if c.hstrt + c.hend > d.hysteresis_raw_max {
            return Some(format!(
                "hstrt + hend must be <= {} on TMC{} (Klipper refuses the config otherwise)",
                d.hysteresis_raw_max, d.name
            ));
        }
    }
    if c.toff == 1 && c.tbl < 2 {
        return Some("toff=1 requires tbl >= 2 (datasheet blank time restriction)".into());
    }
    if let Some(t) = c.tpfd {
        if !TPFD_VALUES.values().contains(&t) {
            return Some("tpfd out of range 0..15".into());
        }
    }
    None
}

/// `chopper_freq_hz`: an upper bound of the spreadCycle frequency, a cycle of two slow decays with the on phase and the
/// fast decay at their shortest, one blank time each.
pub fn chopper_freq_hz(c: &Chopper, driver: &Driver) -> f64 {
    let clocks = 2 * (driver.blank_times[c.tbl as usize] + driver.slow_decay_clocks + 32 * c.toff as u32);
    driver.fclk_hz / clocks as f64
}

/// `Hearing` with its defaults: which chopper frequencies count as audible and what that costs a combo. Valve Oil
/// never skips audible combos.
#[derive(Debug, Clone, Copy)]
pub struct Hearing {
    pub limit_hz: f64,
    pub weight: f64,
}

impl Default for Hearing {
    fn default() -> Hearing {
        Hearing {
            limit_hz: AUDIBLE_LIMIT_HZ,
            weight: AUDIBLE_WEIGHT,
        }
    }
}

impl Hearing {
    pub fn audible(&self, c: &Chopper, driver: &Driver) -> bool {
        chopper_freq_hz(c, driver) < self.limit_hz
    }
}

/// Datasheet effective hysteresis (HSTRT+1) + (HEND-3).
pub fn effective_hysteresis(c: &Chopper) -> i32 {
    (c.hstrt + 1) + (c.hend - 3)
}

/// `Space`: the registers a search may try and recommend.
#[derive(Debug, Clone, Copy)]
pub struct Space {
    pub tbl: Range,
    pub toff: Range,
    pub hstrt: Range,
    pub hend: Range,
    pub tpfd: Option<Range>,
    pub max_hysteresis: i32,
}

/// `SEARCH_SPACE`: not TBL 0, not the datasheet's top hysteresis 16.
pub const SEARCH_SPACE: Space = Space {
    tbl: Range { lo: 1, hi: 3 },
    toff: Range { lo: 1, hi: 8 },
    hstrt: Range { lo: 0, hi: 7 },
    hend: Range { lo: 0, hi: 15 },
    tpfd: Some(TPFD_VALUES),
    max_hysteresis: 15,
};

impl Space {
    /// `Space.of(args, driver)` with the tune's defaults: SEARCH_SPACE, and no TPFD range for a driver without it.
    pub fn search(driver: &Driver) -> Space {
        Space {
            tpfd: if driver.has_tpfd { SEARCH_SPACE.tpfd } else { None },
            ..SEARCH_SPACE
        }
    }

    fn ranged(&self, c: &Chopper) -> [(&'static str, Option<Range>, Option<i32>); 5] {
        [
            ("tbl", Some(self.tbl), Some(c.tbl)),
            ("toff", Some(self.toff), Some(c.toff)),
            ("hstrt", Some(self.hstrt), Some(c.hstrt)),
            ("hend", Some(self.hend), Some(c.hend)),
            ("tpfd", self.tpfd, c.tpfd),
        ]
    }

    /// `outside`: why c isn't in the space, in the parameters that set it; None when it is.
    pub fn outside(&self, c: &Chopper) -> Option<String> {
        let mut reasons: Vec<String> = Vec::new();
        for (name, span, value) in self.ranged(c) {
            if let (Some(span), Some(value)) = (span, value) {
                if !(span.lo <= value && value <= span.hi) {
                    let upper = name.to_uppercase();
                    reasons.push(format!("{upper} {value} is outside {upper}={}", span.text()));
                }
            }
        }
        if effective_hysteresis(c) > self.max_hysteresis {
            reasons.push(format!(
                "hysteresis {} is above MAX_HYSTERESIS={}",
                effective_hysteresis(c),
                self.max_hysteresis
            ));
        }
        (!reasons.is_empty()).then(|| reasons.join(" and "))
    }

    /// `combos`: the combos of the space the driver takes, tpfd left alone, in product order.
    pub fn combos(&self, driver: &Driver) -> Vec<Chopper> {
        let mut out = Vec::new();
        for tbl in self.tbl.values() {
            for toff in self.toff.values() {
                for hstrt in self.hstrt.values() {
                    for hend in self.hend.values() {
                        let c = Chopper::new(tbl, toff, hstrt, hend, None);
                        if validate(&c, Some(driver)).is_none() && self.outside(&c).is_none() {
                            out.push(c);
                        }
                    }
                }
            }
        }
        out
    }

    /// `nearest`: the combo of the space nearest to c, counting the steps of every register, the first in product
    /// order of those as near; None when the driver takes no combo of the space.
    pub fn nearest(&self, c: &Chopper, driver: &Driver) -> Option<Chopper> {
        let steps = |k: &Chopper| {
            (k.tbl - c.tbl).abs() + (k.toff - c.toff).abs() + (k.hstrt - c.hstrt).abs() + (k.hend - c.hend).abs()
        };
        let mut best: Option<(i32, Chopper)> = None;
        for k in self.combos(driver) {
            let s = steps(&k);
            if best.is_none_or(|(b, _)| s < b) {
                best = Some((s, k));
            }
        }
        let (_, best) = best?;
        Some(match (c.tpfd, self.tpfd) {
            (Some(t), Some(span)) => best.with_tpfd(Some(t.max(span.lo).min(span.hi))),
            _ => best.with_tpfd(c.tpfd),
        })
    }
}

/// `edge_penalty`: a small preference for configs away from two edges, a chopper frequency close above the audible
/// band and a high hysteresis. Up to 10 %, a tie-breaker in the score.
pub fn edge_penalty(c: &Chopper, driver: &Driver, hearing: &Hearing) -> f64 {
    let freq = chopper_freq_hz(c, driver);
    let caution = hearing.limit_hz * CAUTION_RATIO;
    let mut penalty = 0.0;
    if hearing.limit_hz <= freq && freq < caution {
        penalty += FREQ_MARGIN_WEIGHT * (caution - freq) / (caution - hearing.limit_hz);
    }
    penalty += HYST_EDGE_WEIGHT * effective_hysteresis(c).max(0) as f64 / HYST_CAP as f64;
    penalty
}

/// `baseline_chopper`: the registers of an object, a missing field from `default`.
pub fn baseline_chopper(registers: &Value, default: Chopper) -> Chopper {
    let field = |name: &str, d: i32| -> i32 {
        registers
            .get(name)
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(d)
    };
    let tpfd = registers
        .get("tpfd")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .or(default.tpfd);
    Chopper::new(
        field("tbl", default.tbl),
        field("toff", default.toff),
        field("hstrt", default.hstrt),
        field("hend", default.hend),
        tpfd,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_tmc2240_chops_at_40_khz() {
        let d = driver("tmc2240").unwrap();
        let khz = chopper_freq_hz(&d.default, &d) / 1000.0;
        assert!((khz - 40.064).abs() < 0.001, "{khz}");
        assert!(!Hearing::default().audible(&d.default, &d));
    }

    #[test]
    fn toff_1_needs_a_long_blank_time() {
        let d = driver("tmc2209").unwrap();
        assert!(validate(&Chopper::new(1, 1, 3, 0, None), Some(&d)).is_some());
        assert!(validate(&Chopper::new(2, 1, 3, 0, None), Some(&d)).is_none());
        let n = SEARCH_SPACE.nearest(&Chopper::new(1, 1, 3, 0, None), &d).unwrap();
        assert_eq!(n, Chopper::new(1, 2, 3, 0, None));
    }
}
