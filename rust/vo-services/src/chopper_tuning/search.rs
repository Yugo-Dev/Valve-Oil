// This file is part of Valve Oil and a port of parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// Ported from `chopper_autotune/search.py` (the descent, its seeds and budget, the scores) and `analyze.py`
// (`aggregate`, `rank`). The descent's evaluation can stop it, for a measurement still to make.
// This file may be distributed under the terms of the GNU GPLv3 license.

//! `search.py`: multi-start coordinate descent over the registers, and the scores it and the ranking use.

use super::metrics::mean;
use super::tmc::{edge_penalty, validate, Chopper, Driver, Hearing, Range, Space};

pub const DESCENT_ROUNDS: usize = 2;
/// One audible click per move costs as much as doubling the vibration.
pub const CLICK_WEIGHT: f64 = 1.0;

/// `coordinate_descent`: greedy descent in AN-001's tuning order, TBL and TOFF jointly, then HSTRT, HEND, and TPFD
/// last. `evaluate` is expected to cache.
pub fn coordinate_descent<E>(
    driver: &Driver,
    space: &Space,
    start: Chopper,
    evaluate: &mut dyn FnMut(Chopper) -> Result<f64, E>,
    rounds: usize,
) -> Result<Chopper, E> {
    let mut best = start;
    let mut best_score = evaluate(best)?;
    let mut consider = |candidate: Chopper, best: &mut Chopper, best_score: &mut f64| -> Result<(), E> {
        if validate(&candidate, Some(driver)).is_some() || space.outside(&candidate).is_some() {
            return Ok(());
        }
        let score = evaluate(candidate)?;
        if score < *best_score {
            *best = candidate;
            *best_score = score;
        }
        Ok(())
    };
    for _ in 0..rounds {
        let previous = best;
        for t in space.tbl.values() {
            for o in space.toff.values() {
                let c = Chopper {
                    tbl: t,
                    toff: o,
                    ..best
                };
                consider(c, &mut best, &mut best_score)?;
            }
        }
        for value in space.hstrt.values() {
            let c = Chopper { hstrt: value, ..best };
            consider(c, &mut best, &mut best_score)?;
        }
        for value in space.hend.values() {
            let c = Chopper { hend: value, ..best };
            consider(c, &mut best, &mut best_score)?;
        }
        if best == previous {
            break;
        }
    }
    if let (true, Some(tpfd)) = (driver.has_tpfd, space.tpfd) {
        for value in tpfd.values() {
            let c = best.with_tpfd(Some(value));
            consider(c, &mut best, &mut best_score)?;
        }
    }
    Ok(best)
}

/// `_levels`: the low end, the middle and the high end of a range.
pub fn levels(r: Range) -> Vec<i32> {
    let mut v = vec![r.lo, (r.lo + r.hi).div_euclid(2), r.hi];
    v.sort();
    v.dedup();
    v
}

/// `_spanning_starts`: seeds spread across the (toff, hend) plane, each at the nearest combo the space and the driver
/// take, without repeats.
pub fn spanning_starts(space: &Space, driver: &Driver) -> Vec<Chopper> {
    let (tbl0, hstrt0) = (space.tbl.lo, (space.hstrt.lo + space.hstrt.hi).div_euclid(2));
    let mut out: Vec<Chopper> = Vec::new();
    for o in levels(space.toff) {
        for e in levels(space.hend) {
            if let Some(c) = space.nearest(&Chopper::new(tbl0, o, hstrt0, e, None), driver) {
                if !out.contains(&c) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// `multi_start_descent`'s starts: the baseline, then the seeds in its tpfd spelling.
pub fn descent_starts(space: &Space, driver: &Driver, baseline: Chopper) -> Vec<Chopper> {
    let mut starts = vec![baseline];
    for c in spanning_starts(space, driver) {
        let c = c.with_tpfd(baseline.tpfd);
        if c != baseline {
            starts.push(c);
        }
    }
    starts
}

/// `multi_start_descent`: coordinate descent from each start, the best result winning. `evaluate` gets the start's
/// index too.
pub fn multi_start_descent<E>(
    driver: &Driver,
    space: &Space,
    baseline: Chopper,
    evaluate: &mut dyn FnMut(usize, Chopper) -> Result<f64, E>,
) -> Result<Chopper, E> {
    let mut best: Option<(Chopper, f64)> = None;
    for (i, start) in descent_starts(space, driver, baseline).into_iter().enumerate() {
        let candidate = coordinate_descent(driver, space, start, &mut |c| evaluate(i, c), DESCENT_ROUNDS)?;
        let score = evaluate(i, candidate)?;
        if best.is_none_or(|(_, b)| score < b) {
            best = Some((candidate, score));
        }
    }
    Ok(best.map(|b| b.0).unwrap_or(baseline))
}

/// `descent_budget`: an estimate of the distinct candidates a fresh search measures.
pub fn descent_budget(driver: &Driver, space: &Space) -> usize {
    let allowed = space.combos(driver);
    if allowed.is_empty() {
        return 0;
    }
    let mut pairs: Vec<(i32, i32)> = allowed.iter().map(|c| (c.tbl, c.toff)).collect();
    pairs.sort();
    pairs.dedup();
    let per_round = (pairs.len() - 1) + (space.hstrt.values().count() - 1) + (space.hend.values().count() - 1);
    let paths = 1 + levels(space.hend).len();
    let mut candidates = allowed.len().min(paths * (1 + DESCENT_ROUNDS * per_round));
    if let (true, Some(tpfd)) = (driver.has_tpfd, space.tpfd) {
        candidates += candidates.min(paths) * (tpfd.values().count() - 1);
    }
    candidates
}

/// `heard_score`: the mean vibration with the penalties for what the ear catches, an audible chopper and clicks.
pub fn heard_score(c: &Chopper, magnitudes: &[f64], driver: &Driver, hearing: &Hearing, clicks_per_move: f64) -> f64 {
    let mut magnitude = mean(magnitudes);
    if hearing.audible(c, driver) {
        magnitude *= 1.0 + hearing.weight;
    }
    magnitude * (1.0 + CLICK_WEIGHT * clicks_per_move)
}

/// `penalized_score`: the search's and the ranking's score, `heard_score` with the tie-breaker toward safe configs.
pub fn penalized_score(
    c: &Chopper,
    magnitudes: &[f64],
    driver: &Driver,
    hearing: &Hearing,
    clicks_per_move: f64,
) -> f64 {
    heard_score(c, magnitudes, driver, hearing, clicks_per_move) * (1.0 + edge_penalty(c, driver, hearing))
}

/// One measured move of a register search.
#[derive(Debug, Clone, Copy)]
pub struct Move {
    pub combo: Chopper,
    pub speed: i64,
    pub iteration: u32,
    pub dir: i32,
    pub median: f64,
    pub clicks: u64,
}

/// `Measurements`: magnitudes and clicks from the moves of one combination.
#[derive(Debug, Clone, Default)]
pub struct Measurements {
    pub magnitudes: Vec<f64>,
    pub clicks: u64,
}

impl Measurements {
    pub fn score(&self, c: &Chopper, driver: &Driver, hearing: &Hearing) -> f64 {
        if self.magnitudes.is_empty() {
            return f64::INFINITY;
        }
        penalized_score(
            c,
            &self.magnitudes,
            driver,
            hearing,
            self.clicks as f64 / self.magnitudes.len() as f64,
        )
    }
}

/// `dataset_history`: the moves of each combination the driver takes, in the order first measured.
pub fn history(moves: &[Move], driver: &Driver) -> Vec<(Chopper, Measurements)> {
    let mut out: Vec<(Chopper, Measurements)> = Vec::new();
    for m in moves {
        if validate(&m.combo, Some(driver)).is_some() {
            continue;
        }
        let i = match out.iter().position(|(c, _)| *c == m.combo) {
            Some(i) => i,
            None => {
                out.push((m.combo, Measurements::default()));
                out.len() - 1
            }
        };
        out[i].1.magnitudes.push(m.median);
        out[i].1.clicks += m.clicks;
    }
    out
}

/// A ranked combination (`analyze.rank`).
#[derive(Debug, Clone)]
pub struct Ranked {
    pub chopper: Chopper,
    pub magnitude: f64,
    pub score: f64,
}

/// `rank(aggregate(moves))`: best first, the mean magnitude of each combination penalized, leaving out combinations
/// the driver can't hold or outside the space. Equal scores keep the order first measured.
pub fn rank(moves: &[Move], driver: &Driver, hearing: &Hearing, space: &Space) -> Vec<Ranked> {
    let mut groups: Vec<(Chopper, Vec<f64>, u64)> = Vec::new();
    for m in moves {
        match groups.iter_mut().find(|g| g.0 == m.combo) {
            Some(g) => {
                g.1.push(m.median);
                g.2 += m.clicks;
            }
            None => groups.push((m.combo, vec![m.median], m.clicks)),
        }
    }
    let mut ranked: Vec<Ranked> = groups
        .into_iter()
        .filter(|(c, _, _)| validate(c, Some(driver)).is_none() && space.outside(c).is_none())
        .map(|(c, values, clicks)| {
            let magnitude = mean(&values);
            let n = values.len();
            Ranked {
                chopper: c,
                magnitude,
                score: penalized_score(&c, &[magnitude], driver, hearing, clicks as f64 / n as f64),
            }
        })
        .collect();
    ranked.sort_by(|a, b| a.score.total_cmp(&b.score));
    ranked
}
