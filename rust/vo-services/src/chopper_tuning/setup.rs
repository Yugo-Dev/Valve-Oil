//! `setup.json`, which Klipper writes into the session folder (fields in `README.md`).

use serde_json::Value;

use super::plan::Geometry;
use super::tmc::{self, baseline_chopper, Chopper, Driver};

pub const FORMAT: &str = "vo-chopper-tuning-setup";
pub const VERSION: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Tune,
    Verify,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Tune => "tune",
            Mode::Verify => "verify",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Motor {
    pub name: String,
    pub u: [f64; 3],
    pub driver: Driver,
    /// Klipper's name of the driver, `tmc2240`
    pub driver_name: String,
    /// the live registers, in the run's spelling (no tpfd on a driver without it)
    pub registers: Chopper,
    pub stock: Chopper,
    pub previous: Option<Chopper>,
    pub speeds: Option<Vec<i64>>,
    pub fingerprint: Value,
}

#[derive(Debug, Clone)]
pub struct Setup {
    pub mode: Mode,
    pub session: String,
    pub results_dir: String,
    pub motors: Vec<Motor>,
    pub max_velocity: f64,
    pub max_accel: f64,
    pub accel_chip: String,
    pub accel_rate: f64,
    pub center: [f64; 2],
    pub lo: [f64; 2],
    pub hi: [f64; 2],
    pub meta: Value,
}

fn number(v: &Value, key: &str) -> Result<f64, String> {
    v.get(key)
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("The setup's {key} isn't a number."))
}

fn positive(v: &Value, key: &str) -> Result<f64, String> {
    let x = number(v, key)?;
    if x > 0.0 {
        Ok(x)
    } else {
        Err(format!("The setup's {key} isn't above 0."))
    }
}

fn pair(v: &Value, key: &str) -> Result<[f64; 2], String> {
    let a = v.get(key).and_then(Value::as_array).filter(|a| a.len() >= 2);
    let a = a.ok_or_else(|| format!("The setup's {key} isn't an [x, y] pair."))?;
    match (
        a[0].as_f64().filter(|x| x.is_finite()),
        a[1].as_f64().filter(|x| x.is_finite()),
    ) {
        (Some(x), Some(y)) => Ok([x, y]),
        _ => Err(format!("The setup's {key} isn't an [x, y] pair.")),
    }
}

/// A motor's registers from the setup, checked against the driver, in the run's spelling.
fn registers(m: &Value, key: &str, name: &str, driver: &Driver, default: Chopper) -> Result<Chopper, String> {
    let value = m.get(key).filter(|v| v.is_object());
    let value = value.ok_or_else(|| format!("The setup's {key} of {name} aren't registers."))?;
    for field in tmc::FIELDS {
        if let Some(v) = value.get(field) {
            if !v.is_null() && v.as_i64().is_none() {
                return Err(format!("The setup's {key} {field} of {name} isn't a whole number."));
            }
        }
    }
    let mut c = baseline_chopper(value, default);
    if !driver.has_tpfd {
        c = c.with_tpfd(None);
    }
    if let Some(why) = tmc::validate(&c, Some(driver)) {
        return Err(format!("The setup's {key} of {name} aren't valid ({why})."));
    }
    Ok(c)
}

impl Setup {
    pub fn parse(v: &Value) -> Result<Setup, String> {
        if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err("The file isn't a chopper tuning setup.".into());
        }
        if v.get("version").and_then(Value::as_u64) != Some(VERSION) {
            return Err("The setup's version isn't one this program reads.".into());
        }
        let mode = match v.get("mode").and_then(Value::as_str) {
            Some("tune") => Mode::Tune,
            Some("verify") => Mode::Verify,
            _ => return Err("The setup's mode isn't tune or verify.".into()),
        };
        let text = |key: &str| -> Result<String, String> {
            v.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("The setup has no {key}."))
        };
        let session = text("session")?;
        if !session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err("The setup's session isn't a plain stamp.".into());
        }
        let results_dir = text("results_dir")?;
        if !results_dir.starts_with('/') {
            return Err("The setup's results_dir isn't an absolute path.".into());
        }
        let mut motors: Vec<Motor> = Vec::new();
        for m in v.get("motors").and_then(Value::as_array).into_iter().flatten() {
            let name = m
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or("A motor of the setup has no name.")?
                .to_string();
            if motors.iter().any(|x| x.name == name) {
                return Err(format!("{name} is in the setup twice."));
            }
            let u: Vec<f64> = m
                .get("u")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 3)
                .map(|a| a.iter().filter_map(Value::as_f64).filter(|x| x.is_finite()).collect())
                .unwrap_or_default();
            if u.len() != 3 || (u[0] == 0.0 && u[1] == 0.0) {
                return Err(format!("The setup's u of {name} isn't a direction in the XY plane."));
            }
            if u[2].abs() > 1e-6 {
                return Err(format!("{name} moves Z, and only X and Y motors can be tuned."));
            }
            let driver_name = m.get("driver").and_then(Value::as_str).unwrap_or("").to_string();
            let driver = tmc::driver(&driver_name).ok_or_else(|| {
                format!("The setup's driver {driver_name:?} of {name} isn't a TMC driver with chopper registers.")
            })?;
            let stock = registers(m, "stock", &name, &driver, driver.default)?;
            let current = registers(m, "registers", &name, &driver, stock)?;
            let (previous, speeds) = match mode {
                Mode::Tune => (None, None),
                Mode::Verify => {
                    let previous = registers(m, "previous", &name, &driver, stock)?;
                    if previous == current {
                        return Err(format!("The registers of {name} to verify are the previous ones."));
                    }
                    let list = m.get("speeds").and_then(Value::as_array);
                    let list = list.ok_or_else(|| format!("The setup's speeds of {name} aren't a list."))?;
                    let mut speeds = Vec::new();
                    for s in list {
                        match s.as_f64() {
                            Some(x) if (1.0..=9999.0).contains(&x) && x.fract() == 0.0 => speeds.push(x as i64),
                            _ => {
                                return Err(format!(
                                    "The setup's speeds of {name} must be whole mm/s from 1 to 9999."
                                ))
                            }
                        }
                    }
                    speeds.sort();
                    speeds.dedup();
                    if speeds.is_empty() {
                        return Err(format!("The setup gives no speeds to verify {name} at."));
                    }
                    (Some(previous), Some(speeds))
                }
            };
            motors.push(Motor {
                name,
                u: [u[0], u[1], u[2]],
                driver,
                driver_name,
                registers: current,
                stock,
                previous,
                speeds,
                fingerprint: m.get("fingerprint").cloned().unwrap_or(Value::Null),
            });
        }
        if motors.is_empty() {
            return Err("The setup names no motor.".into());
        }
        let axis_min = pair(v, "axis_minimum")?;
        let axis_max = pair(v, "axis_maximum")?;
        let margin = number(v, "margin")?.max(0.0);
        let mut lo = [axis_min[0] + margin, axis_min[1] + margin];
        let mut hi = [axis_max[0] - margin, axis_max[1] - margin];
        match v.get("area") {
            None | Some(Value::Null) => {}
            Some(area) => {
                let (amin, amax) = (pair(area, "min")?, pair(area, "max")?);
                for i in 0..2 {
                    lo[i] = lo[i].max(amin[i]);
                    hi[i] = hi[i].min(amax[i]);
                }
            }
        }
        let center = pair(v, "center")?;
        for (i, axis) in ["X", "Y"].iter().enumerate() {
            if !(lo[i] <= center[i] && center[i] <= hi[i]) {
                return Err(format!(
                    "The calibration centre {axis}={:.1} is outside {:.1}..{:.1} (the calibration area).",
                    center[i], lo[i], hi[i]
                ));
            }
        }
        Ok(Setup {
            mode,
            session,
            results_dir,
            motors,
            max_velocity: positive(v, "max_velocity")?,
            max_accel: positive(v, "max_accel")?,
            accel_chip: v
                .get("accel_chip")
                .and_then(Value::as_str)
                .unwrap_or("accelerometer")
                .to_string(),
            accel_rate: positive(v, "accel_rate")?,
            center,
            lo,
            hi,
            meta: v.get("meta").cloned().unwrap_or(Value::Null),
        })
    }

    pub fn geometry(&self, m: &Motor) -> Geometry {
        Geometry::new(m.u, self.center, self.lo, self.hi, self.max_velocity, self.max_accel)
    }
}
