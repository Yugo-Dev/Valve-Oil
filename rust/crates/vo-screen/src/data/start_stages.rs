//! The print start's stages as Valve Oil's `vo_start_stages` reports them and VO UI reads them
//! (`ui/src/state/start-stages.ts` and `components/printing/StartStages.tsx`): every stage of this start in order,
//! the current one, and a detail for some.

use super::printer::Printer;
use super::qbox;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageState {
    Done,
    Now,
    Next,
}

/// What a stage shows beside its name.
#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    /// A heater's target.
    Temp(i64),
    /// The Box slot it loads.
    Slot(usize),
    /// A saved mesh by name, or "" for a fresh adaptive mesh.
    Mesh(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub name: String,
    pub state: StageState,
    pub detail: Option<Detail>,
}

impl Stage {
    /// VO UI's name for the stage (`home.job.stage.*`), or its own name for one a newer Valve Oil reports.
    pub fn label(&self, language: crate::data::i18n::Language) -> String {
        label(&self.name, language)
    }

    /// The detail as VO UI words it: "60°" once done, "To 250°" before; the slot's label; the mesh or "Adaptive".
    pub fn detail_text(&self, language: crate::data::i18n::Language) -> Option<String> {
        match self.detail.as_ref()? {
            Detail::Temp(t) if self.state == StageState::Done => Some(format!("{t}°")),
            Detail::Temp(t) => Some(match language {
                crate::data::i18n::Language::Hungarian => format!("{t}°-ra"),
                crate::data::i18n::Language::Chinese => format!("至 {t}°"),
                crate::data::i18n::Language::Japanese => format!("{t}° へ"),
                crate::data::i18n::Language::English => format!("To {t}°"),
                crate::data::i18n::Language::Russian => format!("До {t}°"),
            }),
            Detail::Slot(slot) => Some(qbox::slot_label(*slot)),
            Detail::Mesh(profile) if profile.is_empty() => Some(crate::data::i18n::text(language, "Adaptive").into()),
            Detail::Mesh(profile) => Some(profile.clone()),
        }
    }
}

/// `stageName`.
pub fn label(name: &str, language: crate::data::i18n::Language) -> String {
    match name {
        "heat_bed" => crate::data::i18n::text(language, "Heating the bed").into(),
        "heat_chamber" => crate::data::i18n::text(language, "Heating the chamber").into(),
        "homing" => crate::data::i18n::text(language, "Homing").into(),
        "load" => crate::data::i18n::text(language, "Loading filament").into(),
        "clean_nozzle" => crate::data::i18n::text(language, "Cleaning the nozzle").into(),
        "level" => crate::data::i18n::text(language, "Leveling").into(),
        "home_z" => crate::data::i18n::text(language, "Homing Z").into(),
        "mesh" => crate::data::i18n::text(language, "Bed mesh").into(),
        "prime" => crate::data::i18n::text(language, "Heating and prime line").into(),
        other => other.replace('_', " "),
    }
}

fn detail(name: &str, value: &Value) -> Option<Detail> {
    let text = value.as_str()?;
    match name {
        "heat_bed" | "heat_chamber" | "prime" => {
            let temp: f64 = text.trim().parse().ok()?;
            (temp.is_finite() && temp > 0.0).then(|| Detail::Temp((temp + 0.5).floor() as i64))
        }
        "load" => qbox::slot_number(value).map(Detail::Slot),
        "mesh" => Some(Detail::Mesh(text.to_string())),
        _ => None,
    }
}

/// `startStages`: the start's stages while a print runs, or None when no start is under way.
pub fn read(p: &Printer) -> Option<Vec<Stage>> {
    if !matches!(p.text("print_stats", "state"), "printing" | "paused") {
        return None;
    }
    let status = p.status.get("vo_start_stages")?;
    let stages = status.get("stages")?.as_array().filter(|a| !a.is_empty())?;
    let at = status.get("current").and_then(Value::as_i64).unwrap_or(-1);
    let details = status.get("details");
    let list: Vec<Stage> = stages
        .iter()
        .filter_map(Value::as_str)
        .enumerate()
        .map(|(i, name)| {
            let i = i as i64;
            Stage {
                name: name.to_string(),
                state: if i < at {
                    StageState::Done
                } else if i == at {
                    StageState::Now
                } else {
                    StageState::Next
                },
                detail: details.and_then(|d| d.get(name)).and_then(|v| detail(name, v)),
            }
        })
        .collect();
    Some(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stages_while_starting() {
        let mut p = Printer::default();
        p.merge(&json!({"print_stats": {"state": "printing"}, "vo_start_stages": {
            "stages": ["heat_bed", "homing", "load", "clean_nozzle", "level", "mesh", "prime"],
            "current": 4,
            "details": {"heat_bed": "60", "load": "slot1", "mesh": "", "prime": "250", "level": "3/9"}
        }}));
        let stages = read(&p).unwrap();
        assert_eq!(stages.len(), 7);
        assert_eq!(stages[0].state, StageState::Done);
        assert_eq!(stages[0].detail_text(crate::data::i18n::Language::English).as_deref(), Some("60°"));
        assert_eq!(stages[2].detail_text(crate::data::i18n::Language::English).as_deref(), Some("1B"));
        assert_eq!(stages[4].state, StageState::Now);
        assert_eq!(stages[4].label(crate::data::i18n::Language::English), "Leveling");
        assert_eq!(stages[4].detail_text(crate::data::i18n::Language::English), None, "no point counts while leveling");
        assert_eq!(stages[5].detail_text(crate::data::i18n::Language::English).as_deref(), Some("Adaptive"));
        assert_eq!(stages[6].detail_text(crate::data::i18n::Language::English).as_deref(), Some("To 250°"));
        assert_eq!(stages[6].label(crate::data::i18n::Language::English), "Heating and prime line");
        assert_eq!(label("new_stage", crate::data::i18n::Language::English), "new stage");
        assert_eq!(label("Settings", crate::data::i18n::Language::Russian), "Settings");
        assert_eq!(stages[6].detail_text(crate::data::i18n::Language::Chinese).as_deref(), Some("至 250°"));
        assert_eq!(stages[0].detail_text(crate::data::i18n::Language::Chinese).as_deref(), Some("60°"));
    }

    #[test]
    fn none_outside_a_start() {
        let mut p = Printer::default();
        p.merge(&json!({"print_stats": {"state": "printing"}, "vo_start_stages": {"stages": [], "current": -1, "details": {}}}));
        assert!(read(&p).is_none());
        p.merge(
            &json!({"print_stats": {"state": "complete"}, "vo_start_stages": {"stages": ["homing"], "current": 0}}),
        );
        assert!(read(&p).is_none());
    }
}
