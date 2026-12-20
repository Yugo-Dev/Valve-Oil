//! A session: `start` and `next`, the private `state.json`, the captures, and the actions (fields in `README.md`).

use std::fs::File;
use std::path::Path;

use serde_json::{json, Value};

use super::engine::{self, Engine, Measured, Record, Request, Stage, Stop};
use super::metrics::{self, Row, MIN_STEADY_SAMPLES};
use super::plan::{self, TRIM};
use super::report;
use super::setup::Setup;
use super::tmc::Chopper;
use super::write_atomic;
use crate::shaketune::capture::Capture;

pub const CAPTURE_FORMAT: &str = "vo-chopper-tuning-capture";
pub const STATE_FORMAT: &str = "vo-chopper-tuning-state";
const MAX_SETUP: u64 = 4 << 20;
const MAX_STATE: u64 = 64 << 20;
/// `collect.THERMAL_FLAGS`: the driver flags that stop a run
pub const THERMAL_FLAGS: [&str; 6] = ["otpw", "ot", "t120", "t143", "t150", "t157"];
/// `collect.THERMAL_LIMIT_C`: a TMC2240's die temperature that stops a run, and the readings it can have at all
pub const THERMAL_LIMIT_C: f64 = 100.0;
pub const PLAUSIBLE_DIE_C: (f64, f64) = (-40.0, 165.0);

/// The session's private state: every run made so far.
#[derive(Debug, Default)]
pub struct State {
    /// the last run handed out
    pub run: u64,
    /// "done" or "fail" once the session has ended
    pub ended: Option<String>,
    pub records: Vec<Record>,
}

fn bits(x: f64) -> Value {
    json!(x.to_bits())
}

fn from_bits(v: &Value) -> Option<f64> {
    v.as_u64().map(f64::from_bits)
}

impl State {
    fn to_json(&self) -> Value {
        let records: Vec<Value> = self
            .records
            .iter()
            .map(|r| {
                let (median, p95, clicks, why) = match &r.result {
                    Ok(m) => (bits(m.median), bits(m.p95), json!(m.clicks), Value::Null),
                    Err(why) => (Value::Null, Value::Null, json!(0), json!(why)),
                };
                json!([
                    r.stage.name(),
                    r.motor,
                    r.speed,
                    r.dir,
                    r.registers.map(|c| c.to_array()),
                    median,
                    p95,
                    clicks,
                    why
                ])
            })
            .collect();
        json!({"format": STATE_FORMAT, "version": 1, "run": self.run, "ended": self.ended, "records": records})
    }

    fn from_json(v: &Value) -> Option<State> {
        if v.get("format")?.as_str()? != STATE_FORMAT || v.get("version")?.as_u64()? != 1 {
            return None;
        }
        let mut records = Vec::new();
        for r in v.get("records")?.as_array()? {
            let a = r.as_array()?;
            if a.len() != 9 {
                return None;
            }
            let result = match a[8].as_str() {
                Some(why) => Err(why.to_string()),
                None => Ok(Measured {
                    median: from_bits(&a[5])?,
                    p95: from_bits(&a[6])?,
                    clicks: a[7].as_u64()?,
                }),
            };
            records.push(Record {
                stage: Stage::parse(a[0].as_str()?)?,
                motor: if a[1].is_null() {
                    None
                } else {
                    Some(a[1].as_u64()? as usize)
                },
                speed: if a[2].is_null() { None } else { Some(a[2].as_i64()?) },
                dir: a[3].as_i64()? as i32,
                registers: if a[4].is_null() {
                    None
                } else {
                    Some(Chopper::from_array(&a[4])?)
                },
                result,
            });
        }
        Some(State {
            run: v.get("run")?.as_u64()?,
            ended: v.get("ended").and_then(Value::as_str).map(str::to_string),
            records,
        })
    }
}

fn read_json(path: &Path, limit: u64, what: &str) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Can't read {what} {}: {e}", path.display()))?;
    if meta.len() > limit {
        return Err(format!("{what} {} is too large.", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Can't read {what} {}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|_| format!("{what} {} isn't JSON.", path.display()))
}

pub enum Outcome {
    Action(Value),
    /// something went wrong outside the measurement (exit 1)
    Fatal(String),
}

fn load_setup(dir: &Path) -> Result<Setup, String> {
    let value = read_json(&dir.join("setup.json"), MAX_SETUP, "The setup")?;
    Setup::parse(&value)
}

/// A failure before the session's state exists. It writes an ended state, so `next` refuses too.
fn fail_without_session(dir: &Path, message: &str) -> Outcome {
    let state = State {
        ended: Some("fail".into()),
        ..State::default()
    };
    let text = serde_json::to_string(&state.to_json()).unwrap_or_default();
    if let Err(e) = write_atomic(&dir.join("state.json"), &text) {
        return Outcome::Fatal(e);
    }
    Outcome::Action(json!({"action": "fail", "message": message, "messages": []}))
}

struct Session {
    dir: std::path::PathBuf,
    setup: Setup,
    state: State,
}

/// `start <session-dir>`
pub fn start(dir: &Path) -> Outcome {
    let setup = match load_setup(dir) {
        Ok(s) => s,
        Err(message) => return fail_without_session(dir, &message),
    };
    if let Err(message) = Engine::check(&setup) {
        return fail_without_session(dir, &message);
    }
    if let Err(e) = std::fs::create_dir_all(report::results_path(&setup, "")) {
        return Outcome::Fatal(format!("Can't create {}: {e}", setup.results_dir));
    }
    let mut session = Session {
        dir: dir.to_path_buf(),
        setup,
        state: State::default(),
    };
    session.advance()
}

/// `next <session-dir> <capture>`
pub fn next(dir: &Path, capture: &Path) -> Outcome {
    let state = match read_json(&dir.join("state.json"), MAX_STATE, "The session's state") {
        Ok(v) => v,
        Err(e) => return Outcome::Fatal(e),
    };
    let Some(state) = State::from_json(&state) else {
        return Outcome::Fatal("The session's state isn't readable.".into());
    };
    if state.ended.is_some() {
        return Outcome::Action(json!({"action": "fail", "message": "The session has ended.", "messages": []}));
    }
    let setup = match load_setup(dir) {
        Ok(s) => s,
        Err(message) => return fail_without_session(dir, &message),
    };
    let mut session = Session {
        dir: dir.to_path_buf(),
        setup,
        state,
    };
    let (_, stop) = engine::replay(&session.setup, &session.state.records);
    let analysed = match stop {
        Some(Stop::Need(request)) => session.analyse(capture, &request),
        Some(Stop::Fail(message)) => Err(message),
        None => Err("The session expects no capture.".into()),
    };
    let _ = std::fs::remove_file(capture);
    match analysed {
        Ok(record) => {
            session.state.records.push(record);
            session.advance()
        }
        Err(message) => session.fail(&message, Vec::new()),
    }
}

/// Why a driver's status stops the session, or None.
fn overheating(driver: &Value) -> Option<String> {
    let flags: Vec<&str> = driver
        .get("flags")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|f| THERMAL_FLAGS.contains(f))
                .collect()
        })
        .unwrap_or_default();
    if let Some(flag) = flags.first() {
        return Some((*flag).to_string());
    }
    let t = driver.get("temperature").and_then(Value::as_f64)?;
    (PLAUSIBLE_DIE_C.0..=PLAUSIBLE_DIE_C.1)
        .contains(&t)
        .then_some(t)
        .filter(|t| *t >= THERMAL_LIMIT_C)
        .map(|t| format!("{t:.0} °C"))
}

impl Session {
    fn save_state(&self) -> Result<(), String> {
        let text = serde_json::to_string(&self.state.to_json()).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join("state.json"), &text)
    }

    fn write_progress(&self, engine: &Engine, request: Option<&Request>, ended: Option<&str>) -> Result<(), String> {
        let value = report::progress(engine, self.state.records.len(), request, ended);
        let text = serde_json::to_string(&value).map_err(|e| e.to_string())?;
        write_atomic(&report::results_path(&self.setup, "progress.json"), &text)
    }

    fn fail(&mut self, message: &str, messages: Vec<String>) -> Outcome {
        self.state.ended = Some("fail".into());
        if let Err(e) = self.save_state() {
            return Outcome::Fatal(e);
        }
        let (engine, _) = engine::replay(&self.setup, &self.state.records);
        let _ = self.write_progress(&engine, None, Some("fail"));
        Outcome::Action(json!({"action": "fail", "message": message, "messages": messages}))
    }

    /// Replays the session and answers with its next action.
    fn advance(&mut self) -> Outcome {
        let n = self.state.records.len();
        let (engine, stop) = engine::replay(&self.setup, &self.state.records);
        let messages: Vec<String> = engine
            .messages
            .iter()
            .filter(|m| m.0 == n)
            .map(|m| m.1.clone())
            .collect();
        match stop {
            Some(Stop::Need(request)) => {
                self.state.run = n as u64 + 1;
                if let Err(e) = self.save_state() {
                    return Outcome::Fatal(e);
                }
                if let Err(e) = self.write_progress(&engine, Some(&request), None) {
                    return Outcome::Fatal(e);
                }
                let progress = report::progress(&engine, n, Some(&request), None);
                Outcome::Action(self.action(&engine, &request, &progress, messages))
            }
            Some(Stop::Fail(message)) => {
                drop(engine);
                self.fail(&message, messages)
            }
            None => {
                let finished = match report::finish(&engine) {
                    Ok(f) => f,
                    Err(e) => return Outcome::Fatal(e),
                };
                self.state.ended = Some("done".into());
                if let Err(e) = self.save_state() {
                    return Outcome::Fatal(e);
                }
                if let Err(e) = self.write_progress(&engine, None, Some("done")) {
                    return Outcome::Fatal(e);
                }
                let mut messages = messages;
                messages.extend(finished.summary.iter().cloned());
                Outcome::Action(json!({
                    "action": "done", "report": finished.report, "save": finished.save, "kept": finished.kept,
                    "summary": finished.summary, "messages": messages,
                    "progress": {"done": n, "total": n, "eta_s": 0},
                }))
            }
        }
    }

    fn action(&self, engine: &Engine, r: &Request, progress: &Value, messages: Vec<String>) -> Value {
        let settle = plan::SETTLE;
        let progress = json!({"done": progress["done"], "total": progress["total"], "eta_s": progress["eta_s"]});
        match (r.motor, r.speed) {
            (Some(i), Some(speed)) => {
                let g = &engine.motors[i].geometry;
                let (start, end) = g.stroke(r.dir, r.travel);
                json!({
                    "action": "run", "run": self.state.run, "motor": engine.motors[i].name, "stage": r.stage.name(),
                    "kind": "stroke", "speed": speed as f64, "dir": r.dir,
                    "registers": r.registers.map(|c| c.fields()),
                    "start": start, "end": end, "toolhead_speed": speed as f64 * g.un, "accel": r.accel * g.un,
                    "dwell": null, "settle": settle, "progress": progress, "messages": messages,
                })
            }
            _ => json!({
                "action": "run", "run": self.state.run, "motor": null, "stage": r.stage.name(), "kind": "rest",
                "speed": null, "dir": null, "registers": null, "start": self.setup.center, "end": self.setup.center,
                "toolhead_speed": null, "accel": null, "dwell": r.cruise, "settle": settle, "progress": progress,
                "messages": messages,
            }),
        }
    }

    /// Reads a capture, checks it is the run asked for, and scores it. A measurement that can't be scored comes back
    /// as a failed attempt, and a capture of another run, or a driver too hot, ends the session.
    fn analyse(&self, path: &Path, r: &Request) -> Result<Record, String> {
        let file = File::open(path).map_err(|e| format!("Can't read the capture {}: {e}", path.display()))?;
        let mut capture = Capture::open_as(Box::new(file), CAPTURE_FORMAT, "a chopper tuning capture")?;
        let p = capture.params.clone();
        let motor = r.motor.map(|i| self.setup.motors[i].name.clone());
        let speed_ok = match r.speed {
            None => p.get("speed").is_none_or(Value::is_null),
            Some(v) => p
                .get("speed")
                .and_then(Value::as_f64)
                .is_some_and(|s| (s - v as f64).abs() <= 1e-9 * (v as f64).max(1.0)),
        };
        let dir_ok = match r.dir {
            0 => p.get("dir").is_none_or(Value::is_null),
            d => p.get("dir").and_then(Value::as_i64) == Some(d as i64),
        };
        if p.get("run").and_then(Value::as_u64) != Some(self.state.run)
            || p.get("motor").and_then(Value::as_str).map(str::to_string) != motor
            || p.get("stage").and_then(Value::as_str) != Some(r.stage.name())
            || p.get("kind").and_then(Value::as_str) != Some(if r.speed.is_some() { "stroke" } else { "rest" })
            || !speed_ok
            || !dir_ok
        {
            return Err(format!(
                "The capture isn't run {} ({}, {}).",
                self.state.run,
                motor.as_deref().unwrap_or("at rest"),
                r.stage.name()
            ));
        }
        if let Some(why) = p.get("driver").and_then(overheating) {
            let who = motor
                .as_ref()
                .map_or("A driver".to_string(), |m| format!("The driver of {m}"));
            return Err(format!(
                "{who} is overheating ({why}). Let the drivers cool before tuning again."
            ));
        }
        let (t0, t1) = p
            .get("move")
            .and_then(Value::as_array)
            .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
            .filter(|w| w.0.is_finite() && w.1.is_finite() && w.1 > w.0)
            .ok_or("The capture's move isn't [start, end].")?;
        let failed = |why: String| Ok(Record::of(r, Err(why)));
        if let Some(asked) = r.registers {
            let read = p.get("registers").and_then(Chopper::from_json);
            let matches = read.is_some_and(|c| {
                c.tbl == asked.tbl
                    && c.toff == asked.toff
                    && c.hstrt == asked.hstrt
                    && c.hend == asked.hend
                    && (asked.tpfd.is_none() || c.tpfd == asked.tpfd)
            });
            if !matches {
                return failed(format!(
                    "the driver read back {} for {}",
                    read.map_or("no registers".into(), |c| c.compact()),
                    asked.compact()
                ));
            }
        }
        let names = capture.names();
        let samples = match names.first() {
            Some(name) => capture.load(name)?,
            None => Default::default(),
        };
        let rows: Vec<Row> = (0..samples.len())
            .map(|i| [samples.t[i], samples.x[i], samples.y[i], samples.z[i]])
            .collect();
        let measured = match r.speed {
            None => {
                let rest = metrics::window(&rows, t0, t1);
                if rest.len() < MIN_STEADY_SAMPLES {
                    return failed(format!("only {} samples at rest", rest.len()));
                }
                let score = metrics::vibration_score(&rest);
                Measured {
                    median: score.median,
                    p95: score.p95,
                    clicks: 0,
                }
            }
            Some(v) => {
                let (a, b) = metrics::steady_window(t1, v as f64, r.accel, r.cruise, TRIM);
                let steady = metrics::window(&rows, a, b);
                if steady.len() < MIN_STEADY_SAMPLES {
                    return failed(format!("only {} samples in the steady window", steady.len()));
                }
                let score = metrics::vibration_score(&steady);
                let (clicks, _) = metrics::transients(&metrics::window(&rows, t0, t1));
                Measured {
                    median: score.median,
                    p95: score.p95,
                    clicks,
                }
            }
        };
        if !(measured.median.is_finite() && measured.median > 0.0 && measured.median <= 1e9)
            || !measured.p95.is_finite()
        {
            return failed("an invalid vibration reading".into());
        }
        Ok(Record::of(r, Ok(measured)))
    }
}
