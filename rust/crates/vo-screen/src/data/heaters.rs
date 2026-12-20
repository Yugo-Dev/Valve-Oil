//! Heater targets as VO UI limits and steps them (`ui/src/components/control/heaters.ts` and `TargetStepper.tsx`):
//! QIDI's Klipper reports `target_min_temp` and `target_max_temp` for each heater, and a target stays within those
//! and the heater's `min_temp` and `max_temp`. The nozzle, bed, and chamber also stay within the temperatures QIDI
//! advertises for the printer, which sit below `max_temp` to leave room for overshoot. 0 is off and always allowed.

use super::gcode;
use serde_json::{Map, Value};

/// The targets a heater accepts besides 0 (off).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetRange {
    pub min: f64,
    pub max: f64,
    pub locked: bool,
}

/// `targetRange`: from the heater's configuration section, its advertised maximum or a Box heater's filament limit, and
/// its target.
pub fn target_range(config: Option<&Value>, limit: Option<f64>, target: f64) -> TargetRange {
    let field = |k: &str| config.and_then(|c| c.get(k)).and_then(Value::as_f64);
    let min_temp = field("min_temp").unwrap_or(0.0);
    let max_temp = field("max_temp").unwrap_or(500.0);
    let config_max = field("target_max_temp");
    let target_max = match limit {
        Some(limit) => Some(limit.min(config_max.unwrap_or(limit))),
        None => config_max,
    };
    let min = min_temp.max(field("target_min_temp").unwrap_or(min_temp));
    let max = max_temp.min(target_max.unwrap_or(max_temp));
    TargetRange { min, max, locked: target_max == Some(0.0) && target == 0.0 }
}

/// `advertisedMax`: the highest target QIDI advertises for a heater on this printer, from the printer profile's
/// variable, which Klipper's configfile reports as the text in the config. None when the profile doesn't say.
pub fn advertised_max(settings: &Map<String, Value>, object: &str) -> Option<f64> {
    let key = match object.to_lowercase().as_str() {
        "extruder" => "variable_advertised_nozzle_max_temp",
        "heater_bed" => "variable_advertised_bed_max_temp",
        "heater_generic chamber" => "variable_advertised_chamber_max_temp",
        _ => return None,
    };
    let v = settings.get("gcode_macro _vo_printer")?.get(key)?;
    let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))?;
    (n > 0.0).then_some(n)
}

/// `targetSteps`: where a heater's − and + go from `target`, or None when that button does nothing. They step through
/// off (0), the lowest target, every multiple of `step` between, and the highest target; a target between stops goes
/// to the next stop each way, and + from off goes to `start` kept within the range.
pub fn target_steps(target: f64, range: TargetRange, step: f64, start: f64) -> (Option<f64>, Option<f64>) {
    let cur = js_round(target);
    let s = js_round(step).max(1.0);
    let lo = range.min.ceil().max(0.0);
    let hi = range.max.floor();
    let open = !range.locked && hi > 0.0 && hi >= lo;
    let down = if cur <= 0.0 {
        None
    } else if !open || cur <= lo {
        Some(0.0)
    } else if cur > hi {
        Some(hi)
    } else {
        Some(lo.max(((cur / s).ceil() - 1.0) * s))
    };
    let up = if !open || cur >= hi {
        None
    } else if cur <= 0.0 {
        Some(hi.min(lo.max(1.0).max(js_round(start))))
    } else if cur < lo {
        Some(lo)
    } else {
        Some(hi.min(((cur / s).floor() + 1.0) * s))
    };
    (down, up)
}

/// `targetError`: why a target can't be set, or None when it can.
pub fn target_error(value: f64, range: TargetRange, language: super::i18n::Language) -> Option<String> {
    if !value.is_finite() {
        return Some(language.select("Enter a number.", "Введите число.").into());
    }
    if value == 0.0 {
        return None;
    }
    if range.locked || range.max <= 0.0 {
        return Some(
            language
                .select(
                    "This heater can’t be turned on with the filament loaded.",
                    "Этот нагреватель нельзя включить с загруженным филаментом.",
                )
                .into(),
        );
    }
    if value < range.min {
        return Some(match language {
            super::i18n::Language::Hungarian => {
                format!("Adj meg 0-t vagy legalább {} °C-ot.", gcode::number(range.min))
            }
            super::i18n::Language::English => format!("Enter 0 or at least {} °C.", gcode::number(range.min)),
            super::i18n::Language::Chinese => format!("请输入 0 或至少 {} °C。", gcode::number(range.min)),
            super::i18n::Language::Japanese => {
                format!("0 または {} °C 以上を入力してください。", gcode::number(range.min))
            }
            super::i18n::Language::Russian => format!("Введите 0 или не менее {} °C.", gcode::number(range.min)),
        });
    }
    if value > range.max {
        return Some(match language {
            super::i18n::Language::Hungarian => {
                format!("Adj meg 0-t vagy legfeljebb {} °C-ot.", gcode::number(range.max))
            }
            super::i18n::Language::English => format!("Enter 0 or at most {} °C.", gcode::number(range.max)),
            super::i18n::Language::Chinese => format!("请输入 0 或不超过 {} °C。", gcode::number(range.max)),
            super::i18n::Language::Japanese => {
                format!("0 または {} °C 以下を入力してください。", gcode::number(range.max))
            }
            super::i18n::Language::Russian => format!("Введите 0 или не более {} °C.", gcode::number(range.max)),
        });
    }
    None
}

/// Whether `value` can be set as the target: `targetError` finds nothing.
pub fn target_ok(value: f64, range: TargetRange) -> bool {
    target_error(value, range, super::i18n::Language::English).is_none()
}

/// The step − and + take until one is chosen (`TargetStepper`'s default).
pub const TARGET_STEP: f64 = 5.0;

/// `startTarget`: where + starts a heater that's off.
pub fn start_target(object: &str) -> f64 {
    match object {
        "extruder" => 200.0,
        "heater_bed" => 60.0,
        o if o.contains("heater_box") => 45.0,
        _ => 40.0,
    }
}

/// `heaterGcode`: sets a heater's target; 0 turns it off.
pub fn heater_gcode(object: &str, target: f64) -> String {
    let name = object.strip_prefix("heater_generic ").unwrap_or(object);
    format!("SET_HEATER_TEMPERATURE HEATER={} TARGET={}", gcode::param(name), gcode::number(target))
}

/// JavaScript's `Math.round`: halves go up, also below zero.
pub fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

#[cfg(test)]
mod tests {
    //! VO UI's `heaters.test.ts`, case for case, in its order and with its descriptions.
    use super::*;
    use serde_json::json;

    fn r(min: f64, max: f64, locked: bool) -> TargetRange {
        TargetRange { min, max, locked }
    }

    fn range_of(config: Value, box_limit: Option<f64>, target: f64) -> TargetRange {
        target_range(Some(&config), box_limit, target)
    }

    #[test]
    fn target_range_cases() {
        // Keeps the nozzle within max_temp when QIDI reports a looser target_max_temp.
        assert_eq!(
            range_of(json!({"min_temp": 0, "max_temp": 375, "target_min_temp": 0, "target_max_temp": 999}), None, 0.0),
            r(0.0, 375.0, false)
        );
        // Limits a Box heater to target_max_temp.
        assert_eq!(
            range_of(
                json!({"min_temp": -100, "max_temp": 100, "target_min_temp": 0, "target_max_temp": 65}),
                None,
                0.0
            )
            .max,
            65.0
        );
        // Narrows a Box heater to its loaded filament limit.
        assert_eq!(range_of(json!({"max_temp": 100, "target_max_temp": 65}), Some(50.0), 0.0).max, 50.0);
        // Locks a Box heater whose filament forbids heating, unless it is already heating.
        assert!(range_of(json!({"max_temp": 100, "target_max_temp": 65}), Some(0.0), 0.0).locked);
        assert!(!range_of(json!({"max_temp": 100, "target_max_temp": 65}), Some(0.0), 40.0).locked);
        // Raises the minimum to target_min_temp.
        assert_eq!(range_of(json!({"min_temp": 0, "max_temp": 300, "target_min_temp": 40}), None, 0.0).min, 40.0);
        // Keeps a heater within its advertised maximum, below max_temp.
        assert_eq!(range_of(json!({"min_temp": -100, "max_temp": 68}), Some(65.0), 0.0).max, 65.0);
        assert_eq!(range_of(json!({"min_temp": -100, "max_temp": 125}), Some(120.0), 0.0).max, 120.0);
    }

    #[test]
    fn advertised_max_cases() {
        // Klipper's configfile reports a macro's variables as the text in the config.
        let settings = json!({"gcode_macro _vo_printer": {
            "variable_advertised_nozzle_max_temp": "370",
            "variable_advertised_bed_max_temp": "120",
            "variable_advertised_chamber_max_temp": "65"
        }});
        let settings = settings.as_object().unwrap();
        assert_eq!(advertised_max(settings, "extruder"), Some(370.0));
        assert_eq!(advertised_max(settings, "heater_bed"), Some(120.0));
        assert_eq!(advertised_max(settings, "heater_generic chamber"), Some(65.0));
        // Other heaters, and a printer profile without the values, keep to their config.
        assert_eq!(advertised_max(settings, "heater_generic heater_box1"), None);
        assert_eq!(advertised_max(&Map::new(), "extruder"), None);
        let empty = json!({"gcode_macro _vo_printer": {}});
        assert_eq!(advertised_max(empty.as_object().unwrap(), "heater_bed"), None);
    }

    #[test]
    fn target_error_cases() {
        let range = r(40.0, 65.0, false);
        // Always allows 0 to turn the heater off.
        assert_eq!(target_error(0.0, range, crate::data::i18n::Language::English), None);
        assert_eq!(
            target_error(0.0, TargetRange { locked: true, ..range }, crate::data::i18n::Language::English),
            None
        );
        // Refuses targets outside the range.
        assert!(target_error(30.0, range, crate::data::i18n::Language::English).is_some());
        assert!(target_error(70.0, range, crate::data::i18n::Language::English).is_some());
        assert_eq!(target_error(50.0, range, crate::data::i18n::Language::English), None);
        // Refuses any target while locked.
        assert!(
            target_error(50.0, TargetRange { locked: true, ..range }, crate::data::i18n::Language::English).is_some()
        );
        assert!(target_ok(50.0, range) && !target_ok(30.0, range));
        assert_eq!(
            target_error(30.0, range, crate::data::i18n::Language::Chinese).as_deref(),
            Some("请输入 0 或至少 40 °C。")
        );
        assert_eq!(
            target_error(70.0, range, crate::data::i18n::Language::Chinese).as_deref(),
            Some("请输入 0 或不超过 65 °C。")
        );
    }

    #[test]
    fn target_steps_cases() {
        let chamber = r(30.0, 68.0, false);
        let nozzle = r(0.0, 350.0, false);
        let steps = |target: f64, range: TargetRange, step: f64, start: f64| target_steps(target, range, step, start);
        let s = |t: f64| steps(t, chamber, 5.0, 40.0);
        // Steps a chamber up to its highest target and back onto the grid.
        assert_eq!(s(65.0), (Some(60.0), Some(68.0)));
        assert_eq!(s(68.0), (Some(65.0), None));
        // Takes a target between stops to the next stop each way.
        assert_eq!(s(66.0), (Some(65.0), Some(68.0)));
        // Turns a heater at its lowest target off.
        assert_eq!(s(30.0), (Some(0.0), Some(35.0)));
        // Starts a heater that is off at its usual target, within the range.
        assert_eq!(s(0.0), (None, Some(40.0)));
        assert_eq!(steps(0.0, chamber, 5.0, 20.0).1, Some(30.0));
        assert_eq!(steps(0.0, chamber, 5.0, 90.0).1, Some(68.0));
        // Steps a nozzle whose lowest target is off.
        assert_eq!(steps(345.0, nozzle, 5.0, 200.0), (Some(340.0), Some(350.0)));
        assert_eq!(steps(5.0, nozzle, 5.0, 200.0), (Some(0.0), Some(10.0)));
        assert_eq!(steps(0.0, nozzle, 5.0, 200.0), (None, Some(200.0)));
        // Steps from a lowest target off the grid to the next multiple.
        assert_eq!(steps(33.0, r(33.0, 68.0, false), 5.0, 40.0), (Some(0.0), Some(35.0)));
        assert_eq!(steps(36.0, r(33.0, 68.0, false), 5.0, 40.0), (Some(35.0), Some(40.0)));
        // Steps by 1.
        assert_eq!(steps(65.0, chamber, 1.0, 40.0), (Some(64.0), Some(66.0)));
        assert_eq!(steps(67.0, chamber, 1.0, 40.0), (Some(66.0), Some(68.0)));
        assert_eq!(steps(31.0, chamber, 1.0, 40.0), (Some(30.0), Some(32.0)));
        // Does nothing with a locked heater that is off, and turns one already heating off.
        assert_eq!(steps(0.0, r(0.0, 0.0, true), 5.0, 40.0), (None, None));
        assert_eq!(steps(40.0, r(0.0, 0.0, false), 5.0, 40.0), (Some(0.0), None));
        // Brings a target above a Box filament limit down to the limit.
        let range = range_of(json!({"max_temp": 100, "target_max_temp": 65}), Some(50.0), 60.0);
        assert_eq!(steps(60.0, range, 5.0, 40.0), (Some(50.0), None));
        assert_eq!(steps(50.0, range, 5.0, 40.0), (Some(45.0), None));
        // Goes up to the lowest target from below it.
        assert_eq!(s(20.0), (Some(0.0), Some(30.0)));
    }

    #[test]
    fn heater_commands_match_vo_ui() {
        assert_eq!(heater_gcode("extruder", 250.0), "SET_HEATER_TEMPERATURE HEATER=extruder TARGET=250");
        assert_eq!(heater_gcode("heater_generic chamber", 0.0), "SET_HEATER_TEMPERATURE HEATER=chamber TARGET=0");
        assert_eq!(
            heater_gcode("heater_generic my heater", 40.0),
            "SET_HEATER_TEMPERATURE HEATER=\"my heater\" TARGET=40"
        );
        assert_eq!(start_target("extruder"), 200.0);
        assert_eq!(start_target("heater_bed"), 60.0);
        assert_eq!(start_target("heater_generic heater_box1"), 45.0);
        assert_eq!(start_target("heater_generic chamber"), 40.0);
        assert_eq!(target_range(None, None, 0.0), r(0.0, 500.0, false));
    }
}
