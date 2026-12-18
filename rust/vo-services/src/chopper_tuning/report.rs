//! The end of a session: the tune and verification reports, the closing lines, and `progress.json` as the session
//! runs (fields in `README.md`).

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use vo_common::paths;

use super::engine::{Comparison, Engine, MotorResult, Outcome, Request, Verification};
use super::metrics::mean;
use super::search;
use super::setup::{Mode, Setup};
use super::tmc::chopper_freq_hz;
use super::write_atomic;
use crate::phase_correction::num::{pyround, significant};

pub const TUNE_FORMAT: &str = "vo-chopper-tuning-tune";
pub const VERIFY_FORMAT: &str = "vo-chopper-tuning-verify";
pub const PROGRESS_FORMAT: &str = "vo-chopper-tuning-progress";
/// Reports of each kind kept in the results folder.
pub const KEEP_REPORTS: usize = 10;
const SIGNIFICANT: usize = 7;

/// Floats at 7 significant digits, and non-numbers as null.
pub fn rounded(value: &Value) -> Value {
    match value {
        Value::Number(n) if n.is_f64() => match n.as_f64() {
            Some(x) if x.is_finite() => json!(significant(x, SIGNIFICANT)),
            _ => Value::Null,
        },
        Value::Array(a) => Value::Array(a.iter().map(rounded).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), rounded(v))).collect()),
        other => other.clone(),
    }
}

fn number(x: f64) -> Value {
    if x.is_finite() {
        json!(x)
    } else {
        Value::Null
    }
}

pub fn results_path(setup: &Setup, name: &str) -> PathBuf {
    paths::host(&format!("{}/{name}", setup.results_dir.trim_end_matches('/')))
}

pub fn printer_path(setup: &Setup, name: &str) -> String {
    format!("{}/{name}", setup.results_dir.trim_end_matches('/'))
}

/// Keeps the newest `KEEP_REPORTS` reports of a kind.
fn prune(dir: &Path, prefix: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with(prefix) && n.ends_with(".json"))
        .collect();
    names.sort();
    let extra = names.len().saturating_sub(KEEP_REPORTS);
    for name in &names[..extra] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

fn speeds_value(speeds: &[i64]) -> Value {
    Value::Array(speeds.iter().map(|s| json!(*s as f64)).collect())
}

fn outcome_name(o: Option<Outcome>) -> &'static str {
    match o {
        Some(Outcome::Saved) => "saved",
        Some(Outcome::NoPeak) => "no_peak",
        Some(Outcome::Verified) => "verified",
        _ => "kept",
    }
}

fn final_json(m: &MotorResult) -> Value {
    let Some(chosen) = m.chosen else { return Value::Null };
    let tuned = if chosen != m.current {
        Some(chosen)
    } else {
        m.winner.filter(|w| *w != m.current)
    };
    let (Some(tuned), Some(current)) = (
        tuned.and_then(|t| m.rounds_of(&t).map(|r| (t, r))),
        m.rounds_of(&m.current),
    ) else {
        return Value::Null;
    };
    let (tuned, tuned_rounds) = tuned;
    let side = |r: &super::engine::Round| json!({"fwd": r.magnitudes[0], "rev": r.magnitudes[1]});
    let rounds: Vec<Value> = tuned_rounds
        .iter()
        .zip(current)
        .enumerate()
        .map(|(i, (t, c))| {
            let mut row = json!({"round": i + 1, "current": side(c), "tuned": side(t),
                                 "clicks": {"current": c.clicks, "tuned": t.clicks}});
            if let Some(stock) = m
                .rounds_of(&m.stock)
                .filter(|_| m.stock != m.current && m.stock != tuned)
            {
                row["stock"] = side(&stock[i]);
            }
            row
        })
        .collect();
    let lower = |k: usize| {
        tuned_rounds
            .iter()
            .zip(current)
            .filter(|(t, c)| t.magnitudes[k] < c.magnitudes[k])
            .count()
    };
    let means = |rows: &Vec<super::engine::Round>| -> Vec<f64> { rows.iter().map(|r| r.magnitude).collect() };
    json!({
        "rounds": rounds,
        "lower": {"fwd": lower(0), "rev": lower(1)},
        "ratio": pyround(mean(&means(current)) / mean(&means(tuned_rounds)), 2),
        "tuned": tuned.fields(),
        "chosen": chosen.fields(),
    })
}

fn comparison_json(c: &Comparison) -> Value {
    json!({
        "current": c.current.map(|x| x.fields()),
        "yours": c.yours, "defaults": c.defaults, "selected": c.selected,
        "directions": c.directions, "lower_by_direction": c.lower_by_direction, "skipped": c.skipped,
    })
}

/// The per-motor part of a verification report.
fn verify_json(v: &Verification) -> Value {
    let s = &v.summary;
    let points: Vec<Value> = s
        .points
        .iter()
        .map(|p| {
            json!({"speed": p.speed as f64, "dir": p.dir, "previous": p.original, "registers": p.candidate,
                   "change_pct": p.change_pct, "rounds": p.round_pct, "trend": p.trend,
                   "clicks": {"previous": p.clicks_reference, "registers": p.clicks_selected}})
        })
        .collect();
    json!({
        "registers": v.candidate.fields(), "previous": v.original.fields(), "verdict": s.verdict_name(),
        "text": s.verdict, "issues": s.issues, "lines": s.lines, "points": points,
        "speeds": speeds_value(&v.speeds), "cruise": v.cruise, "accel": v.accel,
        "noise_floor_p95": s.noise_floor_p95,
    })
}

fn motor_json(engine: &Engine, i: usize) -> Value {
    let m = &engine.motors[i];
    let setup_motor = &engine.setup.motors[i];
    let driver = &m.driver;
    let scan = &m.scan;
    let skipped: Vec<Value> = scan
        .skipped
        .iter()
        .map(|(s, why)| json!({"speed": *s as f64, "reason": why}))
        .collect();
    let candidates: Vec<Value> = m
        .candidates
        .iter()
        .map(|c| {
            let clicks_per_move = c.clicks as f64 / c.magnitudes.len().max(1) as f64;
            json!({
                "registers": c.registers.fields(), "mean": mean(&c.magnitudes),
                "heard": search::heard_score(&c.registers, &c.magnitudes, driver, &engine.hearing, clicks_per_move),
                "score": c.score, "clicks": c.clicks,
                "chop_khz": pyround(chopper_freq_hz(&c.registers, driver) / 1000.0, 1),
                "audible": engine.hearing.audible(&c.registers, driver), "start": c.start,
            })
        })
        .collect();
    let validation: Vec<Value> = m
        .validation
        .iter()
        .map(|v| json!({"round": v.round + 1, "registers": v.registers.fields(), "mean": v.mean, "score": v.score}))
        .collect();
    json!({
        "driver": setup_motor.driver_name,
        "fingerprint": setup_motor.fingerprint,
        "before": m.current.fields(),
        "after": m.after().fields(),
        "outcome": outcome_name(m.outcome),
        "why": if m.why.is_empty() { Value::Null } else { json!(m.why) },
        "scan": {
            "speeds": speeds_value(&scan.curve.iter().map(|c| c.0).collect::<Vec<_>>()),
            "magnitude": scan.curve.iter().map(|c| number(c.1)).collect::<Vec<_>>(),
            "forward": scan.forward, "reverse": scan.reverse,
            "smoothed": scan.smoothed,
            "peaks": speeds_value(&scan.peaks),
            "peak": scan.peak.map(|p| p as f64),
            "checkpoints": scan.checkpoints.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
            "loudest": scan.loudest.map(|p| p as f64),
            "extended": scan.extended,
            "skipped": skipped,
        },
        "speed": scan.peak.map(|p| p as f64),
        "measure_time": m.measure_time, "travel": m.travel,
        "candidates": candidates,
        "validation": validation,
        "winner": m.winner.map(|w| w.fields()),
        "final": final_json(m),
        "comparison": m.comparison.as_ref().map(comparison_json),
        "reason": if m.reason.is_empty() { Value::Null } else { json!(m.reason) },
        "verify": m.verify.as_ref().map(verify_json),
    })
}

/// One closing line per motor.
pub fn summary(engine: &Engine) -> Vec<String> {
    engine
        .motors
        .iter()
        .map(|m| match m.outcome {
            Some(Outcome::Saved) => {
                let chosen = m.after();
                let pct = m
                    .comparison
                    .as_ref()
                    .map(|c| (1.0 - mean(&c.selected) / mean(&c.yours)) * 100.0)
                    .unwrap_or(0.0);
                format!(
                    "{} saved {} in place of {}, {pct:.0}% less vibration.",
                    m.name,
                    chosen.compact(),
                    m.current.compact()
                )
            }
            Some(Outcome::Verified) => {
                let v = m.verify.as_ref();
                format!(
                    "{} ({} against {}). {}",
                    m.name,
                    m.current.compact(),
                    v.map(|v| v.original.compact()).unwrap_or_default(),
                    m.why
                )
            }
            _ => format!("{} kept {}. {}", m.name, m.current.compact(), m.why),
        })
        .collect()
}

pub struct Finished {
    pub report: String,
    pub save: Value,
    pub kept: Vec<String>,
    pub summary: Vec<String>,
}

/// Writes the session's report and prunes the old ones.
pub fn finish(engine: &Engine) -> Result<Finished, String> {
    let setup = engine.setup;
    let (prefix, format) = match setup.mode {
        Mode::Tune => ("tune", TUNE_FORMAT),
        Mode::Verify => ("verify", VERIFY_FORMAT),
    };
    let mut motors = Map::new();
    for (i, m) in engine.motors.iter().enumerate() {
        let value = match setup.mode {
            Mode::Tune => motor_json(engine, i),
            Mode::Verify => m.verify.as_ref().map(verify_json).unwrap_or(Value::Null),
        };
        motors.insert(m.name.clone(), value);
    }
    let summary = summary(engine);
    let report = json!({
        "format": format, "version": 1, "session": setup.session, "finished": vo_common::jobs::now_utc(),
        "summary": summary, "warnings": engine.warnings, "meta": setup.meta,
        "rest": engine.rest.map(|r| json!({"median": r.median, "p95": r.p95})),
        "accelerometer": {"chip": setup.accel_chip, "rate": setup.accel_rate},
        "motors": motors,
    });
    let name = format!("{prefix}-{}.json", setup.session);
    let text = serde_json::to_string(&rounded(&report)).map_err(|e| e.to_string())?;
    write_atomic(&results_path(setup, &name), &text).map_err(|e| format!("Can't write the report: {e}"))?;
    prune(&results_path(setup, ""), &format!("{prefix}-"));
    let mut save = Map::new();
    let mut kept = Vec::new();
    for m in &engine.motors {
        match (setup.mode, m.outcome) {
            (Mode::Tune, Some(Outcome::Saved)) => {
                save.insert(m.name.clone(), m.after().fields());
            }
            _ => kept.push(m.name.clone()),
        }
    }
    Ok(Finished {
        report: printer_path(setup, &name),
        save: if save.is_empty() {
            Value::Null
        } else {
            Value::Object(save)
        },
        kept,
        summary,
    })
}

/// `progress.json` for Valve Oil UI and the VO screen.
pub fn progress(engine: &Engine, done: usize, request: Option<&Request>, ended: Option<&str>) -> Value {
    let setup = engine.setup;
    let total = if ended.is_some() {
        done
    } else {
        engine.total().max(done + 1)
    };
    let eta = request.map_or(0.0, |r| (total - done) as f64 * r.seconds());
    let current = request.map(|r| {
        json!({"motor": r.motor.map(|i| engine.motors[i].name.clone()), "stage": r.stage.name(),
               "speed": r.speed.map(|s| s as f64), "dir": if r.dir == 0 { Value::Null } else { json!(r.dir) },
               "registers": r.registers.map(|c| c.fields())})
    });
    let (mut scan, mut candidates, mut best) = (Map::new(), Map::new(), Map::new());
    for m in &engine.motors {
        if !m.scan.curve.is_empty() {
            let others: Vec<i64> = m
                .scan
                .checkpoints
                .iter()
                .map(|p| p.speed)
                .filter(|s| Some(*s) != m.scan.peak)
                .collect();
            scan.insert(
                m.name.clone(),
                json!({"speeds": speeds_value(&m.scan.curve.iter().map(|c| c.0).collect::<Vec<_>>()),
                       "magnitude": m.scan.curve.iter().map(|c| number(c.1)).collect::<Vec<_>>(),
                       "peak": m.scan.peak.map(|p| p as f64),
                       "checkpoints": if m.scan.done { speeds_value(&others) } else { json!([]) }}),
            );
        }
        if !m.candidates.is_empty() {
            let list: Vec<Value> = m
                .candidates
                .iter()
                .map(|c| json!({"registers": c.registers.fields(), "score": c.score, "mean": mean(&c.magnitudes)}))
                .collect();
            candidates.insert(m.name.clone(), Value::Array(list));
        }
        if let Some(b) = m.best() {
            best.insert(
                m.name.clone(),
                json!({"registers": b.registers.fields(), "score": b.score}),
            );
        }
    }
    rounded(&json!({
        "format": PROGRESS_FORMAT, "version": 1, "session": setup.session, "mode": setup.mode.name(),
        "done": done, "total": total, "eta_s": eta.round() as u64, "ended": ended,
        "current": current, "scan": scan, "candidates": candidates, "best": best,
    }))
}
