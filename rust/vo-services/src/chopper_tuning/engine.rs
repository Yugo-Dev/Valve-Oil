// This file is part of Valve Oil and a port of parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// Ported from `chopper_autotune/find_speed.py` (`scan`, `run_sweep`, `build_curve`), `collect.py` (`run_descent`,
// `validate_top`, `block_rivals`, `back_to_back`, `report_winner`, `planned_moves`), `search.seed_start`,
// `review.py` (`comparison`, `autosave_reason`), `tune.py` (`collect_args`, `autosave_review`) and `verify.py`
// (`_plan`, `_measure`). Klipper makes each run this asks for, a session replays every scored run to reach the next
// one, each motor's save follows its own gate, and its checkpoints are verified in the same session.
// This file may be distributed under the terms of the GNU GPLv3 license.

//! The session's decisions: which run comes next, from the setup and every run scored so far.
//!
//! `Engine::run` walks the whole session from the start. Each measurement takes the next recorded run, and when the
//! records run out it stops with the run it needs. Every decision depends only on the setup and the records, so each
//! invocation reaches the same point.

use super::metrics::mean;
use super::peaks::{self, Point};
use super::plan::{self, Geometry};
use super::search::{self, Move};
use super::setup::{Mode, Setup};
use super::tmc::{self, Chopper, Driver, Hearing, Space};
use super::verify::{self, Readings, Summary, CANDIDATE_FIRST};
use crate::phase_correction::num::pyround;

/// seconds the measurement at rest captures, the session's noise floor
pub const REST_DWELL: f64 = 1.25;
/// `collect`'s defaults for a tune: one iteration per candidate, the top 3 rechecked with 2 more
pub const ITERATIONS: u32 = 1;
pub const VALIDATE: usize = 3;
pub const VALIDATE_EXTRA_ITERATIONS: u32 = 2;
pub const MAX_VALIDATE_ROUNDS: usize = 4;
pub const BACK_TO_BACK_ROUNDS: usize = 4;
/// a measurement is tried this often before the session stops, and once in a verification
pub const ATTEMPTS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Rest,
    Scan,
    Search,
    Validate,
    Final,
    Verify,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Rest => "rest",
            Stage::Scan => "scan",
            Stage::Search => "search",
            Stage::Validate => "validate",
            Stage::Final => "final",
            Stage::Verify => "verify",
        }
    }

    pub fn parse(name: &str) -> Option<Stage> {
        [
            Stage::Rest,
            Stage::Scan,
            Stage::Search,
            Stage::Validate,
            Stage::Final,
            Stage::Verify,
        ]
        .into_iter()
        .find(|s| s.name() == name)
    }
}

/// A run the session needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub motor: Option<usize>,
    pub stage: Stage,
    /// motor mm/s, None at rest
    pub speed: Option<i64>,
    /// 1 or -1, 0 at rest
    pub dir: i32,
    pub registers: Option<Chopper>,
    /// the cruise the steady window is cut from, or the dwell at rest
    pub cruise: f64,
    /// motor mm of the stroke, and the motor's acceleration
    pub travel: f64,
    pub accel: f64,
    pub attempts: u32,
    /// which attempt this is, from 1
    pub attempt: u32,
}

impl Request {
    /// About how long the run takes, travel to its start included.
    pub fn seconds(&self) -> f64 {
        let settle: f64 = plan::SETTLE.iter().sum();
        match self.speed {
            None => self.cruise + settle + 0.5,
            Some(v) => self.cruise + 2.0 * v as f64 / self.accel + plan::OVERHEAD_STREAM_SEC + settle + 0.5,
        }
    }
}

/// What a run measured: the median and the 95th percentile of the vector magnitude, and the clicks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    pub median: f64,
    pub p95: f64,
    pub clicks: u64,
}

/// A run made: what was asked and what it measured, or why it failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub stage: Stage,
    pub motor: Option<usize>,
    pub speed: Option<i64>,
    pub dir: i32,
    pub registers: Option<Chopper>,
    pub result: Result<Measured, String>,
}

impl Record {
    pub fn of(request: &Request, result: Result<Measured, String>) -> Record {
        Record {
            stage: request.stage,
            motor: request.motor,
            speed: request.speed,
            dir: request.dir,
            registers: request.registers,
            result,
        }
    }

    fn matches(&self, r: &Request) -> bool {
        self.stage == r.stage
            && self.motor == r.motor
            && self.speed == r.speed
            && self.dir == r.dir
            && self.registers == r.registers
    }
}

/// Where a replay stopped.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    Need(Request),
    Fail(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// the tuned registers passed the gate
    Saved,
    /// no better candidate, or a failed gate
    Kept,
    /// no resonance peak in the scan
    NoPeak,
    /// the tuning speed's cruise doesn't fit the box
    NoRoom,
    /// a verification finished
    Verified,
}

/// The speed scan of one motor.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    /// every scan run: speed, direction, median
    pub runs: Vec<(i64, i32, f64)>,
    pub curve: Vec<(i64, f64)>,
    pub forward: Vec<f64>,
    pub reverse: Vec<f64>,
    pub smoothed: Vec<f64>,
    pub peaks: Vec<i64>,
    pub peak: Option<i64>,
    pub loudest: Option<i64>,
    pub extended: Vec<[i64; 2]>,
    pub checkpoints: Vec<Point>,
    /// the checkpoints couldn't be worked out
    pub incomplete: bool,
    pub skipped: Vec<(i64, String)>,
    pub done: bool,
}

impl Scan {
    /// `build_curve`: per speed the median of its runs, and the forward and reverse medians.
    fn update(&mut self) {
        let mut speeds: Vec<i64> = self.runs.iter().map(|r| r.0).collect();
        speeds.sort();
        speeds.dedup();
        let of = |speed: i64, dir: Option<i32>| -> Vec<f64> {
            self.runs
                .iter()
                .filter(|r| r.0 == speed && dir.is_none_or(|d| r.1 == d))
                .map(|r| r.2)
                .collect()
        };
        let median = crate::phase_correction::num::median;
        self.curve = speeds.iter().map(|&s| (s, median(&of(s, None)))).collect();
        self.forward = speeds.iter().map(|&s| median(&of(s, Some(1)))).collect();
        self.reverse = speeds.iter().map(|&s| median(&of(s, Some(-1)))).collect();
        let magnitudes: Vec<f64> = self.curve.iter().map(|c| c.1).collect();
        self.smoothed = peaks::smooth(&magnitudes);
        self.peaks = peaks::find_peaks(&self.smoothed)
            .into_iter()
            .map(|i| self.curve[i].0)
            .collect();
    }

    fn found(&self) -> Vec<usize> {
        peaks::find_peaks(&self.smoothed)
    }
}

/// A candidate of the register search, in measurement order.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub registers: Chopper,
    pub magnitudes: Vec<f64>,
    pub clicks: u64,
    pub score: f64,
    /// the descent start it was measured from
    pub start: usize,
}

/// A candidate after a validation round.
#[derive(Debug, Clone)]
pub struct Validation {
    pub round: usize,
    pub registers: Chopper,
    pub mean: f64,
    pub score: f64,
}

/// One back-to-back round of one register set.
#[derive(Debug, Clone)]
pub struct Round {
    #[cfg_attr(not(test), allow(dead_code))]
    pub iteration: u32,
    /// forward and reverse at each speed
    pub magnitudes: Vec<f64>,
    pub magnitude: f64,
    pub clicks: u64,
    pub score: f64,
}

/// `review.comparison`: the back-to-back magnitudes of the motor's registers, the stock ones and the chosen ones.
#[derive(Debug, Clone, Default)]
pub struct Comparison {
    pub current: Option<Chopper>,
    pub yours: Vec<f64>,
    pub defaults: Vec<f64>,
    pub selected: Vec<f64>,
    pub directions: Option<[f64; 2]>,
    pub lower_by_direction: Option<[usize; 2]>,
    pub skipped: Option<String>,
}

/// One motor's verification.
#[derive(Debug, Clone)]
pub struct Verification {
    pub speeds: Vec<i64>,
    pub cruise: Option<f64>,
    pub accel: f64,
    pub original: Chopper,
    pub candidate: Chopper,
    pub summary: Summary,
}

/// Everything a session found about one motor, so far.
#[derive(Debug, Clone)]
pub struct MotorResult {
    pub name: String,
    pub geometry: Geometry,
    pub driver: Driver,
    pub current: Chopper,
    pub stock: Chopper,
    /// runs this motor took, failed attempts included
    pub used: usize,
    pub outcome: Option<Outcome>,
    pub why: String,
    pub scan: Scan,
    pub scan_plan: usize,
    pub measure_time: Option<f64>,
    pub travel: Option<f64>,
    pub budget: usize,
    pub rivals: usize,
    pub candidates: Vec<Candidate>,
    pub descent_best: Option<Chopper>,
    pub validation: Vec<Validation>,
    pub validated: Vec<Chopper>,
    pub winner: Option<Chopper>,
    pub rounds: Vec<(Chopper, Vec<Round>)>,
    pub chosen: Option<Chopper>,
    pub kept: bool,
    pub comparison: Option<Comparison>,
    pub left_out: String,
    /// `autosave_reason`, or why the scan's checkpoints fail the save
    pub reason: String,
    pub verify: Option<Verification>,
    pub verify_planned: usize,
    pub moves: Vec<Move>,
}

impl MotorResult {
    pub fn rounds_of(&self, c: &Chopper) -> Option<&Vec<Round>> {
        self.rounds.iter().find(|r| r.0 == *c).map(|r| &r.1)
    }

    /// The registers the motor ends the session with.
    pub fn after(&self) -> Chopper {
        match (self.outcome, self.chosen) {
            (Some(Outcome::Saved), Some(c)) => c,
            _ => self.current,
        }
    }

    /// The best candidate so far, the first of equal scores.
    pub fn best(&self) -> Option<&Candidate> {
        let mut best: Option<&Candidate> = None;
        for c in &self.candidates {
            if best.is_none_or(|b| c.score < b.score) {
                best = Some(c);
            }
        }
        best
    }
}

/// `block_rivals`: the stock and current registers the winner is measured against, and why the current registers are
/// left out, if they are.
fn block_rivals(driver: &Driver, space: &Space, stock: Chopper, current: Chopper) -> (Vec<Chopper>, String) {
    let why = |c: &Chopper| -> Option<String> {
        if tmc::validate(c, Some(driver)).is_some() {
            Some(format!("past the tmc{} limits", driver.name))
        } else {
            space.outside(c)
        }
    };
    let mut rivals = Vec::new();
    for c in [stock, current] {
        if why(&c).is_none() && !rivals.contains(&c) {
            rivals.push(c);
        }
    }
    (rivals, why(&current).unwrap_or_default())
}

/// `planned_moves` for one speed: the descent's estimate, the rechecks and the back-to-back rounds.
fn planned_moves(candidates: usize, rivals: usize) -> usize {
    let mut iterations = candidates * ITERATIONS as usize;
    let rechecks = candidates.min(MAX_VALIDATE_ROUNDS * VALIDATE);
    iterations += rechecks * VALIDATE_EXTRA_ITERATIONS as usize;
    let finalists = candidates.min(1 + rivals);
    if finalists > 1 {
        iterations += finalists * BACK_TO_BACK_ROUNDS;
    }
    iterations * 2
}

/// Speeds and their cruise, or speeds and why they are left out.
pub type SpeedPlan = Vec<(i64, f64)>;
pub type Skipped = Vec<(i64, String)>;

/// The scan's speeds from `low` to `high`, those that fit the box and the toolhead's speed, and those left out.
pub fn scan_plan(low: i64, high: i64, g: &Geometry) -> (SpeedPlan, Skipped) {
    let (mut plan, mut skipped) = (Vec::new(), Vec::new());
    let mut speed = low;
    while speed <= high {
        let cruise = plan::cruise_for(speed as f64, g.accel, g.limit, plan::SCAN_MEASURE_TIME);
        if speed > g.cap {
            skipped.push((speed, "faster than the toolhead's max_velocity allows".to_string()));
        } else if cruise < plan::MIN_CRUISE_SEC {
            skipped.push((speed, "too long a stroke for the calibration area".to_string()));
        } else {
            plan.push((speed, cruise));
        }
        speed += plan::SCAN_STEP;
    }
    (plan, skipped)
}

/// `review.vibration_ratio`
fn vibration_ratio(selected: &[f64], reference: &[f64]) -> f64 {
    let ratio = mean(reference) / mean(selected);
    if pyround(ratio, 2) == 1.0 {
        1.0
    } else {
        ratio
    }
}

/// `review.autosave_reason`: why a changed motor isn't saved, or "".
pub fn autosave_reason(c: &Comparison) -> String {
    let n = BACK_TO_BACK_ROUNDS;
    let Some([forward, reverse]) = c.lower_by_direction else {
        return "missing final comparisons".into();
    };
    if forward > n || reverse > n || c.selected.len() != n || c.yours.len() != n {
        return "missing final comparisons".into();
    }
    if forward < n || reverse < n {
        return format!("rounds with lower vibration vs yours (forward {forward}/{n}, reverse {reverse}/{n})");
    }
    if vibration_ratio(&c.selected, &c.yours) <= 1.0 {
        return "no clear change in vibration vs yours".into();
    }
    String::new()
}

fn speeds_text(speeds: &[i64]) -> String {
    let texts: Vec<String> = speeds.iter().map(|s| s.to_string()).collect();
    texts.join(", ")
}

pub struct Engine<'a> {
    pub setup: &'a Setup,
    records: &'a [Record],
    /// the records consumed so far
    pub pos: usize,
    /// console lines, each with the number of records consumed when it was written
    pub messages: Vec<(usize, String)>,
    pub warnings: Vec<String>,
    pub rest: Option<Measured>,
    pub motors: Vec<MotorResult>,
    pub hearing: Hearing,
    /// every run consumed, as it was asked
    #[cfg(test)]
    pub asked: Vec<Request>,
}

impl<'a> Engine<'a> {
    pub fn new(setup: &'a Setup, records: &'a [Record]) -> Engine<'a> {
        let motors = setup
            .motors
            .iter()
            .map(|m| {
                let geometry = setup.geometry(m);
                let space = Space::search(&m.driver);
                let (rivals, _) = block_rivals(&m.driver, &space, m.stock, m.registers);
                let (plan, _) = scan_plan(plan::SCAN_MIN_SPEED, plan::SCAN_MAX_SPEED, &geometry);
                MotorResult {
                    name: m.name.clone(),
                    geometry,
                    driver: m.driver.clone(),
                    current: m.registers,
                    stock: m.stock,
                    used: 0,
                    outcome: None,
                    why: String::new(),
                    scan: Scan::default(),
                    scan_plan: plan.len(),
                    measure_time: None,
                    travel: None,
                    budget: search::descent_budget(&m.driver, &space),
                    rivals: rivals.len(),
                    candidates: Vec::new(),
                    descent_best: None,
                    validation: Vec::new(),
                    validated: Vec::new(),
                    winner: None,
                    rounds: Vec::new(),
                    chosen: None,
                    kept: false,
                    comparison: None,
                    left_out: String::new(),
                    reason: String::new(),
                    verify: None,
                    verify_planned: m.speeds.as_ref().map_or(0, |s| s.len() * verify::ROUNDS * 4),
                    moves: Vec::new(),
                }
            })
            .collect();
        Engine {
            setup,
            records,
            pos: 0,
            messages: Vec::new(),
            warnings: Vec::new(),
            rest: None,
            motors,
            hearing: Hearing::default(),
            #[cfg(test)]
            asked: Vec::new(),
        }
    }

    /// Why the session can't start, checked before any run: a motor none of whose scan speeds fits.
    pub fn check(setup: &Setup) -> Result<(), String> {
        if setup.mode == Mode::Tune {
            for m in &setup.motors {
                let g = setup.geometry(m);
                if scan_plan(plan::SCAN_MIN_SPEED, plan::SCAN_MAX_SPEED, &g).0.is_empty() {
                    return Err(format!(
                        "No scan speed of {} fits the calibration area ({:.0} mm of motor travel through the centre).",
                        m.name, g.limit
                    ));
                }
            }
        }
        Ok(())
    }

    fn say(&mut self, text: String) {
        self.messages.push((self.pos, text));
    }

    fn warn(&mut self, text: String) {
        self.say(format!("Warning. {text}"));
        self.warnings.push(text);
    }

    /// The runs a motor is expected to take in all.
    pub fn estimate(&self, i: usize) -> usize {
        let m = &self.motors[i];
        if m.outcome.is_some() {
            return m.used;
        }
        let planned = match self.setup.mode {
            Mode::Verify => m.verify_planned,
            Mode::Tune => {
                let scan = if m.scan.done {
                    m.scan.runs.len()
                } else {
                    m.scan_plan * 2
                };
                let tune = if m.scan.done && m.scan.peak.is_none() {
                    0
                } else {
                    // upstream's estimate of a search's candidates, until a motor of this session has had one
                    let searched = if m.descent_best.is_some() {
                        m.candidates.len()
                    } else {
                        let earlier = self.motors[..i].iter().rev().find(|o| o.descent_best.is_some());
                        earlier.map_or(m.budget, |o| o.candidates.len()).max(m.candidates.len())
                    };
                    planned_moves(searched, m.rivals)
                };
                scan + tune + m.verify_planned
            }
        };
        planned.max(m.used + 1)
    }

    /// The runs the whole session is expected to take, the rest included.
    pub fn total(&self) -> usize {
        1 + (0..self.motors.len()).map(|i| self.estimate(i)).sum::<usize>()
    }

    /// The next recorded run, or a stop for the run still to make. A failed attempt is tried again up to
    /// `attempts`, and the last failure comes back as `Err`.
    fn measure(&mut self, mut req: Request) -> Result<Result<Measured, String>, Stop> {
        req.attempt = 1;
        loop {
            let Some(record) = self.records.get(self.pos) else {
                return Err(Stop::Need(req));
            };
            if !record.matches(&req) {
                return Err(Stop::Fail(
                    "The session's runs don't match its plan. Start the chopper tuning again.".into(),
                ));
            }
            self.pos += 1;
            #[cfg(test)]
            self.asked.push(req.clone());
            if let Some(m) = req.motor {
                self.motors[m].used += 1;
            }
            match &record.result {
                Ok(measured) => return Ok(Ok(*measured)),
                Err(why) => {
                    if req.attempt >= req.attempts {
                        return Ok(Err(why.clone()));
                    }
                    let why = why.clone();
                    self.say(format!("Run {} failed ({why}), so it runs again.", self.pos));
                    req.attempt += 1;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke(
        &self,
        i: usize,
        stage: Stage,
        registers: Chopper,
        speed: i64,
        dir: i32,
        cruise: f64,
        travel: f64,
        accel: f64,
    ) -> Request {
        Request {
            motor: Some(i),
            stage,
            speed: Some(speed),
            dir,
            registers: Some(registers),
            cruise,
            travel,
            accel,
            attempts: if stage == Stage::Verify { 1 } else { ATTEMPTS },
            attempt: 1,
        }
    }

    /// A tuning run that must succeed. Its failure ends the session.
    #[allow(clippy::too_many_arguments)]
    fn tune_move(
        &mut self,
        i: usize,
        stage: Stage,
        combo: Chopper,
        speed: i64,
        dir: i32,
        iteration: u32,
        cruise: f64,
        travel: f64,
        accel: f64,
    ) -> Result<Measured, Stop> {
        let req = self.stroke(i, stage, combo, speed, dir, cruise, travel, accel);
        match self.measure(req)? {
            Ok(measured) => {
                if stage != Stage::Scan {
                    self.motors[i].moves.push(Move {
                        combo,
                        speed,
                        iteration,
                        dir,
                        median: measured.median,
                        clicks: measured.clicks,
                    });
                }
                Ok(measured)
            }
            Err(why) => Err(Stop::Fail(format!(
                "{} failed twice at {speed} mm/s {} on {} ({why}).",
                self.motors[i].name,
                if dir == 1 { "forward" } else { "reverse" },
                combo.compact()
            ))),
        }
    }

    pub fn run(&mut self) -> Result<(), Stop> {
        let names: Vec<String> = self.motors.iter().map(|m| m.name.clone()).collect();
        let total = self.total();
        self.say(format!(
            "Chopper {} of {}, about {total} runs.",
            if self.setup.mode == Mode::Tune {
                "tuning"
            } else {
                "verification"
            },
            names.join(" and ")
        ));
        let rest = Request {
            motor: None,
            stage: Stage::Rest,
            speed: None,
            dir: 0,
            registers: None,
            cruise: REST_DWELL,
            travel: 0.0,
            accel: 0.0,
            attempts: 1,
            attempt: 1,
        };
        match self.measure(rest)? {
            Ok(measured) => self.rest = Some(measured),
            Err(why) => return Err(Stop::Fail(format!("The measurement at rest failed ({why})."))),
        }
        match self.setup.mode {
            Mode::Tune => {
                let mut seed: Option<usize> = None;
                for i in 0..self.motors.len() {
                    if self.tune_motor(i, seed)? {
                        seed = Some(i);
                    }
                }
            }
            Mode::Verify => {
                for i in 0..self.motors.len() {
                    self.verify_motor(i)?;
                }
            }
        }
        if self.pos != self.records.len() {
            return Err(Stop::Fail("The session has more runs than its plan.".into()));
        }
        Ok(())
    }

    fn sweep(&mut self, i: usize, plan: &[(i64, f64)]) -> Result<(), Stop> {
        let stock = self.motors[i].stock;
        let accel = self.motors[i].geometry.accel;
        for &(speed, cruise) in plan {
            let travel = plan::travel_for(speed as f64, accel, cruise);
            for dir in [1, -1] {
                let measured = self.tune_move(i, Stage::Scan, stock, speed, dir, 0, cruise, travel, accel)?;
                self.motors[i].scan.runs.push((speed, dir, measured.median));
            }
            self.motors[i].scan.update();
        }
        Ok(())
    }

    /// `find_speed.scan` on the stock registers, extended while the curve still rises at its top.
    fn scan(&mut self, i: usize) -> Result<(), Stop> {
        let g = self.motors[i].geometry.clone();
        let step = plan::SCAN_STEP;
        let (plan, skipped) = scan_plan(plan::SCAN_MIN_SPEED, plan::SCAN_MAX_SPEED, &g);
        self.motors[i].scan.skipped = skipped;
        let first = plan.first().map_or(0, |p| p.0);
        let last = plan.last().map_or(0, |p| p.0);
        let stock = self.motors[i].stock;
        self.say(format!(
            "{} speed scan, {first} to {last} mm/s on the stock registers {}.",
            self.motors[i].name,
            stock.compact()
        ));
        self.sweep(i, &plan)?;
        let ceiling = plan::fit_max_speed(g.accel, g.limit, plan::SCAN_MEASURE_TIME, step).min(g.cap);
        let mut max_speed = plan::SCAN_MAX_SPEED;
        loop {
            let scan = &self.motors[i].scan;
            if scan.curve.is_empty()
                || !scan.found().is_empty()
                || !plan::rising_at_edge(&scan.curve, max_speed, step)
                || max_speed + step > ceiling
            {
                break;
            }
            let new_max = ceiling.min(max_speed + (4 * step).max(40));
            let low = max_speed + step;
            let (extension, _) = scan_plan(low, new_max, &g);
            if extension.is_empty() {
                break;
            }
            self.say(format!(
                "{} vibrates more and more up to {max_speed} mm/s, so the scan extends to {new_max} mm/s.",
                self.motors[i].name
            ));
            max_speed = new_max;
            self.motors[i].scan.extended.push([low, new_max]);
            self.sweep(i, &extension)?;
        }
        let scan = &mut self.motors[i].scan;
        let found = scan.found();
        scan.peak = peaks::recommend(&scan.curve, &found);
        let mut loudest: Option<(i64, f64)> = None;
        for &point in &scan.curve {
            if loudest.is_none_or(|l| point.1 > l.1) {
                loudest = Some(point);
            }
        }
        scan.loudest = loudest.map(|l| l.0);
        match peaks::checkpoints(&scan.curve, &scan.forward, &scan.reverse, scan.peak, &[]) {
            Ok(points) => scan.checkpoints = points,
            Err(_) => {
                scan.checkpoints = Vec::new();
                scan.incomplete = true;
            }
        }
        scan.done = true;
        Ok(())
    }

    /// Tunes motor `i`: the scan, then at its resonance the descent, the validation, the back-to-back rounds, the
    /// gate and the verification at the scan's other peaks. True when the register search ran, so the next motor
    /// starts from its best.
    fn tune_motor(&mut self, i: usize, seed: Option<usize>) -> Result<bool, Stop> {
        let setup = self.setup;
        let motor = &setup.motors[i];
        let driver = &motor.driver;
        let name = motor.name.clone();
        self.scan(i)?;
        let g = self.motors[i].geometry.clone();
        let (accel, limit) = (g.accel, g.limit);
        let scan = self.motors[i].scan.clone();
        let current = motor.registers;
        let Some(speed) = scan.peak else {
            let m = &mut self.motors[i];
            m.outcome = Some(Outcome::NoPeak);
            let (lo, hi) = (
                scan.curve.first().map_or(0, |c| c.0),
                scan.curve.last().map_or(0, |c| c.0),
            );
            m.why = format!(
                "No clear resonance peak between {lo} and {hi} mm/s, the most vibration at {} mm/s.",
                scan.loudest.unwrap_or(0)
            );
            let why = m.why.clone();
            self.say(format!("{name} keeps {}. {why}", current.compact()));
            return Ok(false);
        };
        self.say(format!("{name} resonates at {speed} mm/s."));
        for p in scan.checkpoints.iter().filter(|p| p.speed != speed) {
            self.say(format!("{name} also has a peak at {} mm/s ({}).", p.speed, p.reason));
        }
        let measure_time = match plan::fit_measure_time(&[speed], accel, limit, plan::MEASURE_TIME, false) {
            Ok(t) => t,
            Err(_) => {
                let m = &mut self.motors[i];
                m.outcome = Some(Outcome::NoRoom);
                m.why = format!(
                    "A {:.2} s cruise at {speed} mm/s doesn't fit the calibration area ({limit:.0} mm of travel).",
                    plan::MIN_MEASURE_TIME
                );
                let why = m.why.clone();
                self.say(format!("{name} keeps {}. {why}", current.compact()));
                return Ok(false);
            }
        };
        let travel = plan::travel_for(speed as f64, accel, measure_time);
        self.motors[i].measure_time = Some(measure_time);
        self.motors[i].travel = Some(travel);
        let space = Space::search(driver);
        let hearing = self.hearing;
        let stock = motor.stock;

        // run_descent
        let start = match seed.map(|s| search::history(&self.motors[s].moves, driver)) {
            Some(history) if !history.is_empty() => {
                let mut best: Option<(Chopper, f64)> = None;
                for (c, measured) in &history {
                    let score = measured.score(c, driver, &hearing);
                    if best.is_none_or(|b| score < b.1) {
                        best = Some((*c, score));
                    }
                }
                let c = best.map(|b| b.0).unwrap_or(current);
                if driver.has_tpfd {
                    c
                } else {
                    c.with_tpfd(None)
                }
            }
            _ => current,
        };
        let start = start.with_tpfd(if stock.tpfd.is_none() {
            None
        } else {
            start.tpfd.or(stock.tpfd)
        });
        let start = space.nearest(&start, driver).unwrap_or(start);
        self.say(format!(
            "{name} register search at {speed} mm/s from {}, about {} candidates.",
            start.compact(),
            self.motors[i].budget
        ));
        let mut cache: Vec<(Chopper, f64)> = Vec::new();
        let best = search::multi_start_descent(driver, &space, start, &mut |index, combo| {
            if let Some(&(_, score)) = cache.iter().find(|c| c.0 == combo) {
                return Ok(score);
            }
            let mut magnitudes = Vec::new();
            let mut clicks = 0;
            for dir in [1, -1] {
                let m = self.tune_move(i, Stage::Search, combo, speed, dir, 0, measure_time, travel, accel)?;
                magnitudes.push(m.median);
                clicks += m.clicks;
            }
            let measured = search::Measurements {
                magnitudes: magnitudes.clone(),
                clicks,
            };
            let score = measured.score(&combo, driver, &hearing);
            self.motors[i].candidates.push(Candidate {
                registers: combo,
                magnitudes,
                clicks,
                score,
                start: index,
            });
            cache.push((combo, score));
            Ok::<f64, Stop>(score)
        })?;
        self.motors[i].descent_best = Some(best);

        // validate_top
        let done: Vec<(Chopper, u32, i32)> = self.motors[i]
            .moves
            .iter()
            .map(|m| (m.combo, m.iteration, m.dir))
            .collect();
        let mut validated: Vec<Chopper> = Vec::new();
        for round in 0..MAX_VALIDATE_ROUNDS {
            let ranked = search::rank(&self.motors[i].moves, driver, &hearing, &space);
            let pending: Vec<Chopper> = ranked
                .iter()
                .take(VALIDATE)
                .map(|r| r.chopper)
                .filter(|c| !validated.contains(c))
                .collect();
            if pending.is_empty() {
                break;
            }
            let labels: Vec<String> = pending.iter().map(|c| c.compact()).collect();
            self.say(format!("{name} rechecks {}.", labels.join(", ")));
            for &combo in &pending {
                for iteration in 0..ITERATIONS + VALIDATE_EXTRA_ITERATIONS {
                    for dir in [1, -1] {
                        if done.contains(&(combo, iteration, dir)) {
                            continue;
                        }
                        self.tune_move(
                            i,
                            Stage::Validate,
                            combo,
                            speed,
                            dir,
                            iteration,
                            measure_time,
                            travel,
                            accel,
                        )?;
                    }
                }
                validated.push(combo);
            }
            let ranked = search::rank(&self.motors[i].moves, driver, &hearing, &space);
            for combo in pending {
                if let Some(r) = ranked.iter().find(|r| r.chopper == combo) {
                    self.motors[i].validation.push(Validation {
                        round,
                        registers: combo,
                        mean: r.magnitude,
                        score: r.score,
                    });
                }
            }
        }
        self.motors[i].validated = validated.clone();
        let ranked = search::rank(&self.motors[i].moves, driver, &hearing, &space);
        let Some(winner) = ranked
            .iter()
            .find(|r| validated.contains(&r.chopper))
            .map(|r| r.chopper)
        else {
            return Err(Stop::Fail(format!("{name}'s register search found no candidate.")));
        };
        self.motors[i].winner = Some(winner);
        let (rivals, left_out) = block_rivals(driver, &space, stock, current);
        self.motors[i].left_out = left_out.clone();
        if !left_out.is_empty() && current != winner {
            self.warn(format!(
                "{name}'s registers {} aren't measured back to back ({left_out}).",
                current.compact()
            ));
        }
        let mut combos = vec![winner];
        for r in rivals {
            if !combos.contains(&r) {
                combos.push(r);
            }
        }

        // back_to_back
        if combos.len() > 1 {
            let labels: Vec<String> = combos.iter().map(|c| c.compact()).collect();
            self.say(format!(
                "{name} compares {} back to back, {BACK_TO_BACK_ROUNDS} rounds.",
                labels.join(", ")
            ));
            let taken = self.motors[i]
                .moves
                .iter()
                .filter(|m| combos.contains(&m.combo))
                .map(|m| m.iteration + 1)
                .max()
                .unwrap_or(0);
            let first = (ITERATIONS + VALIDATE_EXTRA_ITERATIONS).max(taken);
            for index in 0..BACK_TO_BACK_ROUNDS {
                for combo in verify::round_order(&combos, index) {
                    for dir in [1, -1] {
                        self.tune_move(
                            i,
                            Stage::Final,
                            combo,
                            speed,
                            dir,
                            first + index as u32,
                            measure_time,
                            travel,
                            accel,
                        )?;
                    }
                }
            }
            let mut rounds = Vec::new();
            for &combo in &combos {
                let mut rows = Vec::new();
                for index in 0..BACK_TO_BACK_ROUNDS {
                    let iteration = first + index as u32;
                    let moves: Vec<&Move> = [1, -1]
                        .iter()
                        .filter_map(|&dir| {
                            self.motors[i].moves.iter().rev().find(|m| {
                                m.combo == combo && m.speed == speed && m.iteration == iteration && m.dir == dir
                            })
                        })
                        .collect();
                    let magnitudes: Vec<f64> = moves.iter().map(|m| m.median).collect();
                    let clicks: u64 = moves.iter().map(|m| m.clicks).sum();
                    let score = search::heard_score(
                        &combo,
                        &magnitudes,
                        driver,
                        &hearing,
                        clicks as f64 / moves.len() as f64,
                    );
                    rows.push(Round {
                        iteration,
                        magnitude: mean(&magnitudes),
                        magnitudes,
                        clicks,
                        score,
                    });
                }
                rounds.push((combo, rows));
            }
            self.motors[i].rounds = rounds;
        }

        // report_winner
        let ranked = search::rank(&self.motors[i].moves, driver, &hearing, &space);
        let best = ranked
            .iter()
            .find(|r| r.chopper == winner)
            .or(ranked.first())
            .map_or(winner, |r| r.chopper);
        let m = &self.motors[i];
        let quieter = |a: &Chopper, b: &Chopper, by_score: bool| -> bool {
            match (m.rounds_of(a), m.rounds_of(b)) {
                (Some(x), Some(y)) => x.iter().zip(y).all(|(p, q)| {
                    if by_score {
                        p.score < q.score
                    } else {
                        p.magnitude < q.magnitude
                    }
                }),
                _ => false,
            }
        };
        let in_rounds = |c: &Chopper| m.rounds_of(c).is_some();
        let mut chosen = if in_rounds(&current) { current } else { best };
        let mut beaten: Option<Chopper> = None;
        for rival in [best, stock] {
            if !in_rounds(&rival) || rival == chosen || Some(rival) == beaten {
                continue;
            }
            if quieter(&rival, &chosen, true) {
                beaten = Some(chosen);
                chosen = rival;
            }
        }
        let kept = chosen == current && current != best;
        let magnitudes = |c: &Chopper| -> Vec<f64> {
            m.rounds_of(c)
                .map(|r| r.iter().map(|x| x.magnitude).collect())
                .unwrap_or_default()
        };
        let mut comparison = Comparison {
            current: if current == chosen || in_rounds(&current) {
                Some(current)
            } else {
                None
            },
            yours: magnitudes(&current),
            defaults: magnitudes(&stock),
            selected: magnitudes(&chosen),
            ..Comparison::default()
        };
        if let (true, Some(sel), Some(cur)) = (chosen != current, m.rounds_of(&chosen), m.rounds_of(&current)) {
            let side = |rows: &Vec<Round>, k: usize| -> Vec<f64> { rows.iter().map(|r| r.magnitudes[k]).collect() };
            comparison.directions = Some([
                verify::change_percent(mean(&side(sel, 0)), mean(&side(cur, 0))),
                verify::change_percent(mean(&side(sel, 1)), mean(&side(cur, 1))),
            ]);
            let lower = |k: usize| {
                sel.iter()
                    .zip(cur)
                    .filter(|(a, b)| a.magnitudes[k] < b.magnitudes[k])
                    .count()
            };
            comparison.lower_by_direction = Some([lower(0), lower(1)]);
        }
        if comparison.current.is_none() {
            comparison.skipped = Some(if left_out.is_empty() {
                "no other registers to compare".into()
            } else {
                left_out.clone()
            });
        }
        let best_mean = magnitudes(&best);
        let current_mean = magnitudes(&current);

        // the gate
        let compared = comparison.current.is_some();
        let changed = compared && chosen != current;
        let mut reason = if changed {
            autosave_reason(&comparison)
        } else {
            String::new()
        };
        if changed && reason.is_empty() && scan.incomplete {
            reason = "could not confirm the scan results".into();
        }
        {
            let m = &mut self.motors[i];
            m.chosen = Some(chosen);
            m.kept = kept;
            m.comparison = Some(comparison.clone());
            m.reason = reason.clone();
        }
        let mut save = changed && reason.is_empty();
        let mut why = if !compared {
            format!(
                "Its registers {} weren't measured back to back ({}).",
                current.compact(),
                comparison.skipped.clone().unwrap_or_default()
            )
        } else if chosen == current {
            if best != current && !best_mean.is_empty() && !current_mean.is_empty() {
                format!(
                    "The best found, {}, wasn't quieter in each of the {BACK_TO_BACK_ROUNDS} rounds ({:.0} against {:.0} mm/s²).",
                    best.compact(),
                    mean(&best_mean),
                    mean(&current_mean)
                )
            } else {
                "No candidate was quieter than its registers.".into()
            }
        } else if reason.is_empty() {
            String::new()
        } else if let (true, Some([forward, reverse])) = (reason.starts_with("rounds"), comparison.lower_by_direction) {
            format!(
                "{} was lower in {forward}/{BACK_TO_BACK_ROUNDS} forward and {reverse}/{BACK_TO_BACK_ROUNDS} reverse \
                 rounds, and saving needs all of them.",
                chosen.compact()
            )
        } else if reason.starts_with("no clear") {
            format!("{} changed the vibration by less than 0.5%.", chosen.compact())
        } else if reason.starts_with("could not confirm") {
            "The scan's peaks couldn't be confirmed. Run the tuning again.".into()
        } else {
            format!(
                "{} wasn't compared with its registers in all {BACK_TO_BACK_ROUNDS} back-to-back rounds.",
                chosen.compact()
            )
        };
        let extra: Vec<i64> = scan
            .checkpoints
            .iter()
            .map(|p| p.speed)
            .filter(|s| *s != speed)
            .collect();
        if save && !extra.is_empty() {
            let points = peaks::add_speeds(&scan.checkpoints, Some(speed), &[]);
            let speeds: Vec<i64> = points.iter().map(|p| p.speed).collect();
            self.motors[i].verify_planned = speeds.len() * verify::ROUNDS * 4;
            self.say(format!(
                "{name} verifies {} against {} at {} mm/s.",
                chosen.compact(),
                current.compact(),
                speeds_text(&speeds)
            ));
            let v = self.verification(i, current, chosen, &speeds, accel, limit, measure_time)?;
            save = v.summary.outcome == "lower";
            if !save {
                why = format!(
                    "At the other peaks the verification wasn't lower. {}",
                    v.summary.verdict
                );
            }
            self.motors[i].verify = Some(v);
        }
        let m = &mut self.motors[i];
        m.outcome = Some(if save { Outcome::Saved } else { Outcome::Kept });
        m.why = if save { String::new() } else { why.clone() };
        if save {
            let ratio = mean(&comparison.yours) / mean(&comparison.selected);
            self.say(format!(
                "{name} saves {} in place of {}, {:.0}% less vibration back to back.",
                chosen.compact(),
                current.compact(),
                (1.0 - 1.0 / ratio) * 100.0
            ));
        } else {
            self.say(format!("{name} keeps {}. {why}", current.compact()));
        }
        Ok(true)
    }

    /// `verify._plan` and `_measure`: `candidate` against `original` at `speeds`, in four rounds of fresh paired moves,
    /// and `verification_report.summarize`.
    #[allow(clippy::too_many_arguments)]
    fn verification(
        &mut self,
        i: usize,
        original: Chopper,
        candidate: Chopper,
        speeds: &[i64],
        accel: f64,
        limit: f64,
        measure_time: f64,
    ) -> Result<Verification, Stop> {
        let accel = pyround(accel, 0);
        let mut v = Verification {
            speeds: speeds.to_vec(),
            cruise: None,
            accel,
            original,
            candidate,
            summary: Summary::insufficient(""),
        };
        let cap = self.motors[i].geometry.cap;
        if let Some(fast) = speeds.iter().find(|s| **s > cap) {
            v.summary = Summary::insufficient(&format!(
                "{fast} mm/s is faster than the toolhead's max_velocity allows ({cap} mm/s)"
            ));
            return Ok(v);
        }
        let cruise = match plan::fit_measure_time(speeds, accel, limit, measure_time, true) {
            Ok(c) => c,
            Err(_) => {
                v.summary = Summary::insufficient(&format!(
                    "A {:.2} s cruise at {} mm/s doesn't fit the calibration area ({limit:.0} mm of travel)",
                    plan::MIN_MEASURE_TIME,
                    speeds.iter().max().copied().unwrap_or(0)
                ));
                return Ok(v);
            }
        };
        v.cruise = Some(cruise);
        let mut readings = Readings::new(speeds);
        'rounds: for (round, &candidate_first) in CANDIDATE_FIRST.iter().enumerate() {
            let order = if candidate_first {
                [candidate, original]
            } else {
                [original, candidate]
            };
            for speed in verify::round_order(speeds, round) {
                let travel = plan::travel_for(speed as f64, accel, cruise);
                for combo in order {
                    for dir in [1, -1] {
                        let req = self.stroke(i, Stage::Verify, combo, speed, dir, cruise, travel, accel);
                        match self.measure(req)? {
                            Ok(m) => readings.set(combo == candidate, speed, dir, round, (m.median, m.clicks)),
                            Err(why) => {
                                let place = Readings::place(speed, dir, round, combo == candidate);
                                self.warn(format!(
                                    "{}'s verification stopped. The run at {place} failed ({why}).",
                                    self.motors[i].name
                                ));
                                readings.failed = Some(place);
                                break 'rounds;
                            }
                        }
                    }
                }
            }
        }
        v.summary = verify::summarize(self.rest.map(|r| (r.median, r.p95)), &readings);
        Ok(v)
    }

    fn verify_motor(&mut self, i: usize) -> Result<(), Stop> {
        let motor = &self.setup.motors[i];
        let (Some(previous), Some(speeds)) = (motor.previous, motor.speeds.clone()) else {
            return Err(Stop::Fail(format!("{} has nothing to verify.", motor.name)));
        };
        let name = motor.name.clone();
        let current = motor.registers;
        let g = self.motors[i].geometry.clone();
        self.say(format!(
            "{name} verifies {} against {} at {} mm/s.",
            current.compact(),
            previous.compact(),
            speeds_text(&speeds)
        ));
        let v = self.verification(i, previous, current, &speeds, g.accel, g.limit, plan::MEASURE_TIME)?;
        let m = &mut self.motors[i];
        m.why = v.summary.verdict.clone();
        m.outcome = Some(Outcome::Verified);
        let line = format!(
            "{name} ({} against {}). {}",
            current.compact(),
            previous.compact(),
            v.summary.verdict
        );
        m.verify = Some(v);
        self.say(line);
        Ok(())
    }
}

/// Replays the session: the engine where it stopped, and why, or None at the session's end.
pub fn replay<'a>(setup: &'a Setup, records: &'a [Record]) -> (Engine<'a>, Option<Stop>) {
    let mut engine = Engine::new(setup, records);
    let stop = engine.run().err();
    (engine, stop)
}
