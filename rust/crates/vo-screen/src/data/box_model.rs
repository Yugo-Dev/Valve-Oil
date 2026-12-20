//! The Box as VO UI's Box card runs it (`ui/src/state/box-model.ts`, `qidi/qidi-box-task.ts`): whether the Box is
//! busy, each slot's actions, the running or failed flow, the heater's limits and timed heat, and the commands each
//! control sends.

use super::printer::{Klippy, Printer};
use super::qbox::{self, slot_label, slot_number, BoxState, Climate, Slot, EXTERNAL_SLOT};
use super::state::State;
use serde_json::Value;
use std::collections::HashMap;

/// Recent console lines kept for a failed Box step's error.
pub const CONSOLE_LINES: usize = 60;

/// A running Box flow (`multi_color_controller.task`).
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub step: Option<String>,
    pub paused: bool,
}

/// What a Box slot runout does (`vo_box_runout`), unless the slot has saved backups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunoutMode {
    /// The print pauses for the operator.
    Pause,
    /// The print continues from another loaded slot with the same filament type, in any color.
    Type,
    /// The print continues from another loaded slot with the same filament type and color, of any brand.
    TypeColor,
}

impl RunoutMode {
    pub const ALL: [RunoutMode; 3] = [RunoutMode::Pause, RunoutMode::Type, RunoutMode::TypeColor];

    /// The value saved in `vo_box_runout` and reported as `vo_box_runout_continue.mode`.
    pub fn id(self) -> &'static str {
        match self {
            RunoutMode::Pause => "pause",
            RunoutMode::Type => "type",
            RunoutMode::TypeColor => "type_color",
        }
    }

    fn parse(v: &Value) -> Option<RunoutMode> {
        let v = v.as_str()?.trim().to_lowercase();
        RunoutMode::ALL.into_iter().find(|m| m.id() == v)
    }
}

/// The runout setting Klipper reports in use (VO UI's `boxRunoutMode`), else same type and color, its default.
pub fn runout_mode_in_use(p: &Printer) -> RunoutMode {
    RunoutMode::parse(p.get("vo_box_runout_continue", "mode")).unwrap_or(RunoutMode::Pause)
}

/// The runout setting as VO UI's Settings → Printer reads it: the saved choice, else the one in use.
pub fn runout_mode(p: &Printer) -> RunoutMode {
    RunoutMode::parse(p.variable("vo_box_runout")).unwrap_or_else(|| runout_mode_in_use(p))
}

/// `BoxState` as VO UI derives it, with what Home's Box parts already read in `base`.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxModel {
    pub base: BoxState,
    pub ready: bool,
    pub has_controller: bool,
    /// Use QIDI Box (`enabled`). Off, the Box loads nothing, so a slot has no Load.
    pub enabled: bool,
    /// What a Box slot runout does without saved backups, as Klipper reports it in use.
    pub runout_mode: RunoutMode,
    /// Each loaded Box slot a runout would continue from another slot, with the slots it would take, in slot order.
    /// Empty for Pause.
    pub runout_groups: HashMap<usize, Vec<usize>>,
    /// Each source slot's saved backups in order (`vo_box_runout_continue`'s `backup_orders`).
    pub backup_orders: HashMap<usize, Vec<usize>>,
    /// The Box slots marked Tangled since QIDI's wrap detection found their spool wouldn't feed
    /// (`vo_box_runout_continue`'s `tangled`). Klipper refuses to load one until the mark is cleared.
    pub tangled: Vec<usize>,
    pub last_load_slot: Option<usize>,
    pub hub_sensor: Option<f64>,
    pub hub_slot: Option<usize>,
    pub toolhead_filament: Option<bool>,
    pub external_at_toolhead: bool,
    pub task: Option<Task>,
    pub task_text: Option<String>,
    /// While a running step heats the nozzle, its temperature and target as `187 / 240 °C`.
    pub nozzle_reading: Option<String>,
    pub warnings: Vec<String>,
    pub busy: bool,
    pub mapping_locked: bool,
    pub stranded_recovery: bool,
    pub stranded_slot: Option<usize>,
    pub print_state: String,
    pub can_cold: bool,
    /// Valve Oil's timed heat (`vo_box_heat`), which turns a Box heater off after a number of hours
    /// (`canTimeHeat`).
    pub can_time_heat: bool,
    pub can_cut: bool,
    /// `VO_BOX_RFID_WRITE` with QIDI's controller and its filament database (`canWriteTag`).
    pub can_write_tag: bool,
    pub from_tag: HashMap<usize, bool>,
    pub can_edit_filament: bool,
    pub filament_database_invalid: bool,
    pub flow_paused: bool,
    pub waiting_for_filament: bool,
    pub problems: Vec<String>,
    /// While printing, the Box slots with filament the print doesn't use or switch to (`vo_box_spare_slots`'
    /// `print_slots`), and that aren't loaded or at the hub (`spareSlots`). Their filament can be set, and Valve Oil's
    /// `VO_BOX_SLOT_EJECT` ejects them without holding the print. Empty without that module.
    pub spare_slots: Vec<usize>,
    /// The spare slots that eject now: not moving, with no Box step running and no tool change under way
    /// (`spareEject`).
    pub spare_eject: Vec<usize>,
}

impl BoxModel {
    pub fn slot(&self, index: usize) -> Option<&Slot> {
        self.base.slot(index)
    }

    pub fn climate(&self, number: usize) -> Option<&Climate> {
        self.base.climates.iter().find(|c| c.number == number)
    }

    pub fn in_print(&self) -> bool {
        matches!(self.print_state.as_str(), "printing" | "paused")
    }
}

/// `qidiBoxTask`: a finished flow resets its queue and step but never its flow ID, so activity is judged by those.
pub fn task(p: &Printer) -> Option<Task> {
    let t = p.get("multi_color_controller", "task");
    let queued = t.get("current_queue").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
    let step = t.get("current_step").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let paused = t.get("is_paused").and_then(Value::as_bool) == Some(true);
    let truthy_step = t.get("current_step").is_some_and(|v| match v {
        Value::String(s) => !s.is_empty(),
        Value::Null | Value::Bool(false) => false,
        Value::Number(n) => n.as_f64() != Some(0.0),
        _ => true,
    });
    (queued || truthy_step || paused).then_some(Task { step, paused })
}

/// `qidiBoxHubSensor`.
pub fn hub_sensor(p: &Printer) -> Option<f64> {
    p.num("box_extras", "b_endstop_state")
        .or_else(|| p.get("multi_color_controller", "box").get("b_endstop_state").and_then(Value::as_f64))
}

fn box_slot(v: &Value) -> Option<usize> {
    slot_number(v).filter(|s| *s != EXTERNAL_SLOT)
}

/// `qidiBoxHubSlot`.
fn hub_pick(p: &Printer, slots: &[Slot]) -> Option<usize> {
    let present: Vec<usize> = slots.iter().filter(|s| s.index != EXTERNAL_SLOT && s.present).map(|s| s.index).collect();
    let mut named: Vec<usize> = [box_slot(p.variable("vo_box_hub_slot")), box_slot(p.variable("last_load_slot"))]
        .into_iter()
        .flatten()
        .filter(|s| present.contains(s))
        .collect();
    named.dedup();
    if !named.is_empty() {
        return if named.len() == 1 { Some(named[0]) } else { None };
    }
    (present.len() == 1).then(|| present[0])
}

fn toolhead(p: &Printer) -> Option<bool> {
    p.get("filament_switch_sensor filament_switch_sensor", "filament_detected").as_bool()
}

fn out_of_print(p: &Printer) -> bool {
    !matches!(p.text("print_stats", "state"), "printing" | "paused")
}

/// What a step does and whose filament it moves.
fn step_info(step: &str) -> Option<(&'static str, Option<&'static str>)> {
    Some(match step {
        "BOX_HEAT" => ("heat", Some("active")),
        "BOX_CUT" => ("cut", None),
        "BOX_UNLOAD" => ("unload", Some("unloading")),
        "BOX_LOAD" => ("load", Some("active")),
        "BOX_WIPE" => ("wipe", None),
        "BOX_EJECT" => ("eject", Some("active")),
        "EXT_HEAT" => ("heat", Some("external")),
        "EXT_CUT" => ("cut", None),
        "EXT_UNLOAD" => ("unload", Some("external")),
        "EXT_BITE" => ("bite", None),
        "EXT_LOAD" => ("load", Some("external")),
        "EXT_WIPE" => ("wipe", None),
        _ => return None,
    })
}

/// `qidiBoxStepSlot`.
pub(crate) fn step_slot(p: &Printer, step: Option<&str>) -> Option<usize> {
    let controller = p.status.get("multi_color_controller");
    let field = |a: &str, b: &str| controller.and_then(|c| c.get(a)).and_then(|o| o.get(b)).unwrap_or(&Value::Null);
    match step.and_then(step_info).and_then(|(_, s)| s) {
        Some("external") => Some(EXTERNAL_SLOT),
        Some("unloading") => {
            let last = field("box", "last_load_slot");
            let last = if last.is_null() { p.variable("last_load_slot") } else { last };
            box_slot(last).or_else(|| box_slot(field("operation", "active_slot")))
        }
        Some("active") => box_slot(field("operation", "active_slot")),
        _ => None,
    }
}

/// A running heat step's nozzle temperature and target, as VO UI's Operation shows them beside the step's text.
pub fn nozzle_reading(p: &Printer, t: &Task) -> Option<String> {
    let heating = !t.paused && t.step.as_deref().and_then(step_info).is_some_and(|(a, _)| a == "heat");
    let temp = p.num("extruder", "temperature").filter(|_| heating)?;
    let now = super::heaters::js_round(temp);
    Some(match p.num("extruder", "target").filter(|v| *v > 0.0) {
        Some(target) => format!("{now} / {} °C", super::heaters::js_round(target)),
        None => format!("{now} °C"),
    })
}

/// The running or failed step's text in VO UI's English (`box.step.*`), naming its slot and, while heating, the
/// nozzle target.
pub fn task_text(p: &Printer, t: &Task, language: crate::data::i18n::Language) -> String {
    step_text(p, t, language, p.num("extruder", "target").filter(|v| *v > 0.0).map(|v| v.round()))
}

/// [`task_text`] naming `target` as the nozzle target while heating.
fn step_text(p: &Printer, t: &Task, language: crate::data::i18n::Language, target: Option<f64>) -> String {
    let slot = step_slot(p, t.step.as_deref()).map(slot_label);
    let action = t.step.as_deref().and_then(step_info).map(|(a, _)| a);
    let external = t.step.as_deref().is_some_and(|s| s.starts_with("EXT_"));
    let wiping = p.get("vo_box_flow_recovery", "wiping").as_bool();
    let running = match action {
        None => {
            return match (language, t.paused) {
                (crate::data::i18n::Language::Hungarian, true) => "A Box művelete sikertelen".into(),
                (crate::data::i18n::Language::English, true) => "Box step failed".into(),
                (crate::data::i18n::Language::Hungarian, false) => "Folyamatban…".into(),
                (crate::data::i18n::Language::English, false) => "Working…".into(),
                (crate::data::i18n::Language::Russian, true) => "Сбой операции Box".into(),
                (crate::data::i18n::Language::Russian, false) => "Выполняется…".into(),
                (crate::data::i18n::Language::Chinese, true) => "Box 步骤失败".into(),
                (crate::data::i18n::Language::Japanese, true) => "Box の手順に失敗しました".into(),
                (crate::data::i18n::Language::Chinese, false) => "正在执行…".into(),
                (crate::data::i18n::Language::Japanese, false) => "実行中…".into(),
            };
        }
        Some("wipe") if !t.paused && wiping == Some(false) => match language {
            crate::data::i18n::Language::Hungarian => "Öblítés".to_string(),
            crate::data::i18n::Language::English => "Purging".to_string(),
            crate::data::i18n::Language::Russian => "Продувка".to_string(),
            crate::data::i18n::Language::Chinese => "正在排料".to_string(),
            crate::data::i18n::Language::Japanese => "パージ中".to_string(),
        },
        Some("heat") => match language {
            crate::data::i18n::Language::Hungarian => {
                let mut text = "Fúvóka fűtése".to_string();
                if let Some(temp) = target {
                    text += &format!(" {temp} °C-ra");
                }
                if external {
                    text += " a külső tekercshez";
                } else if let Some(label) = &slot {
                    text += &format!(" · {label}");
                }
                text
            }
            crate::data::i18n::Language::English => {
                let mut text = "Heating nozzle".to_string();
                if let Some(temp) = target {
                    text += &format!(" to {temp} °C");
                }
                if external {
                    text += " for the external spool";
                } else if let Some(label) = &slot {
                    text += &format!(" for {label}");
                }
                text
            }
            crate::data::i18n::Language::Russian => {
                let mut text = "Нагрев сопла".to_string();
                if let Some(temp) = target {
                    text += &format!(" до {temp} °C");
                }
                if external {
                    text += " для внешней катушки";
                } else if let Some(label) = &slot {
                    text += &format!(" для {label}");
                }
                text
            }
            crate::data::i18n::Language::Chinese => {
                let body = match target {
                    Some(temp) => format!("将喷嘴加热到 {temp} °C"),
                    None => "加热喷嘴".to_string(),
                };
                if external {
                    format!("正在为外部料盘{body}")
                } else if let Some(label) = &slot {
                    format!("正在为 {label} {body}")
                } else {
                    format!("正在{body}")
                }
            }
            crate::data::i18n::Language::Japanese => {
                let body = match target {
                    Some(temp) => format!("ノズルを {temp} °C に加熱"),
                    None => "ノズルを加熱".to_string(),
                };
                if external {
                    format!("外部スプール用に{body}中")
                } else if let Some(label) = &slot {
                    format!("{label} 用に{body}中")
                } else {
                    format!("{body}中")
                }
            }
        },
        Some(a @ ("load" | "unload" | "eject")) => match language {
            crate::data::i18n::Language::Hungarian => {
                let (verb, noun) = match a {
                    "load" => ("Betöltés", "Szál betöltése"),
                    "unload" => ("Visszahúzás", "Szál visszahúzása"),
                    _ => ("Kiadás", "Szál kiadása"),
                };
                if external {
                    format!("{verb} · külső tekercs")
                } else if let Some(label) = &slot {
                    format!("{verb} · {label}")
                } else {
                    noun.to_string()
                }
            }
            crate::data::i18n::Language::English => {
                let (verb, noun) = match a {
                    "load" => ("Loading", "Loading filament"),
                    "unload" => ("Unloading", "Unloading filament"),
                    _ => ("Ejecting", "Ejecting filament"),
                };
                if external {
                    format!("{verb} the external spool")
                } else if let Some(label) = &slot {
                    format!("{verb} {label}")
                } else {
                    noun.to_string()
                }
            }
            crate::data::i18n::Language::Russian => {
                let (verb, noun) = match a {
                    "load" => ("Загрузка", "Загрузка филамента"),
                    "unload" => ("Выгрузка", "Выгрузка филамента"),
                    _ => ("Извлечение", "Извлечение филамента"),
                };
                if external {
                    format!("{verb} внешней катушки")
                } else if let Some(label) = &slot {
                    format!("{verb}: {label}")
                } else {
                    noun.to_string()
                }
            }
            crate::data::i18n::Language::Chinese => {
                let (verb, noun) = match a {
                    "load" => ("正在加载", "正在加载耗材"),
                    "unload" => ("正在卸载", "正在卸载耗材"),
                    _ => ("正在弹出", "正在弹出耗材"),
                };
                if external {
                    format!("{verb}外部料盘")
                } else if let Some(label) = &slot {
                    format!("{verb} {label}")
                } else {
                    noun.to_string()
                }
            }
            crate::data::i18n::Language::Japanese => {
                let (verb, noun) = match a {
                    "load" => ("ロード中", "フィラメントをロード中"),
                    "unload" => ("アンロード中", "フィラメントをアンロード中"),
                    _ => ("排出中", "フィラメントを排出中"),
                };
                if external {
                    format!("外部スプールを{verb}")
                } else if let Some(label) = &slot {
                    format!("{label} を{verb}")
                } else {
                    noun.to_string()
                }
            }
        },
        Some("cut") => crate::data::i18n::text(language, "Cutting filament").into(),
        Some("wipe") => crate::data::i18n::text(language, "Wiping nozzle").into(),
        Some("bite") => crate::data::i18n::text(language, "Gripping the external spool's filament").into(),
        Some(_) => crate::data::i18n::text(language, "Working…").into(),
    };
    if t.paused {
        match language {
            crate::data::i18n::Language::Hungarian => format!("Sikertelen · {running}"),
            crate::data::i18n::Language::English => format!("{running} failed"),
            crate::data::i18n::Language::Russian => format!("{running}: сбой"),
            crate::data::i18n::Language::Chinese => format!("失败 · {running}"),
            crate::data::i18n::Language::Japanese => format!("失敗 · {running}"),
        }
    } else {
        running
    }
}

/// A failed step's text for Printing's pause card: the Box card's text for a step it knows, else `Step <step>`.
pub fn failed_step_text(p: &Printer, step: &str, language: crate::data::i18n::Language) -> String {
    if step.is_empty() || step_info(step).is_some() {
        task_text(p, &Task { step: Some(step.to_string()).filter(|s| !s.is_empty()), paused: true }, language)
    } else {
        match language {
            crate::data::i18n::Language::Hungarian => format!("{step}. lépés"),
            crate::data::i18n::Language::English => format!("Step {step}"),
            crate::data::i18n::Language::Russian => format!("Шаг {step}"),
            crate::data::i18n::Language::Chinese => format!("步骤 {step}"),
            crate::data::i18n::Language::Japanese => format!("手順 {step}"),
        }
    }
}

/// [`last_error`] as the Box card shows it, with its code after the message.
pub fn last_error_text(messages: &[String]) -> Option<String> {
    last_error(messages).map(|(code, message)| match code {
        Some(c) => format!("{message} ({c})"),
        None => message,
    })
}

/// `Code:QDE_004_006; Message:Extruder loading failure.` as (code, message).
fn parse_error(line: &str) -> Option<(Option<String>, String)> {
    let line = line.replace("<br />", " ");
    let line = line.trim();
    let at = line.find("Code:")?;
    let rest = line[at + 5..].trim_start();
    let code_len = rest.find(|c: char| c != '_' && !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let code = &rest[..code_len];
    let valid = code.starts_with("QDE_") && {
        let parts: Vec<&str> = code[4..].split('_').collect();
        parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    if !valid {
        return None;
    }
    let after = rest[code_len..].trim_start().strip_prefix(';')?.trim_start().strip_prefix("Message:")?;
    Some((Some(code.to_string()), after.trim().to_string()))
}

fn failed_step(line: &str) -> bool {
    line.split("Step ").skip(1).any(|rest| {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        end > 0 && rest[end..].trim_start().starts_with("failed. Pausing flow")
    })
}

fn parse_raised(line: Option<&String>) -> Option<(Option<String>, String)> {
    let line = line?;
    let rest = line.strip_prefix("!!")?;
    let message = rest.trim_start().replace("<br />", " ").trim().to_string();
    (!message.is_empty() && parse_error(&message).is_none()).then_some((None, message))
}

/// `qidiBoxLastError`: the latest Box error since the flow before this one failed, else what Klipper raised right
/// after the failure.
pub fn last_error(messages: &[String]) -> Option<(Option<String>, String)> {
    let mut failures = 0;
    let mut raised = None;
    for i in (0..messages.len()).rev() {
        let raw = &messages[i];
        let line = raw.strip_prefix("!!").or_else(|| raw.strip_prefix("//")).map(str::trim_start).unwrap_or(raw);
        if failed_step(line) {
            failures += 1;
            if failures > 1 {
                return raised;
            }
            raised = parse_raised(messages.get(i + 1));
        }
        if let Some(e) = parse_error(line) {
            return Some(e);
        }
    }
    raised
}

/// `qidiBoxWarnings`.
pub fn warnings(v: &Value) -> Vec<String> {
    let Some(list) = v.as_array() else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for w in list {
        let text = match w {
            Value::Null => continue,
            Value::String(s) if s.is_empty() => continue,
            Value::String(s) => match parse_error(s) {
                Some((Some(code), message)) => format!("{message} ({code})"),
                _ => s.clone(),
            },
            Value::Object(o) => match o.get("message").filter(|v| !v.is_null()).or_else(|| o.get("msg")) {
                Some(text) if !text.is_null() => {
                    let t = text.as_str().map(String::from).unwrap_or_else(|| text.to_string());
                    match o.get("code").filter(|c| !c.is_null()) {
                        Some(code) => format!("{t} ({})", code.as_str().map(String::from).unwrap_or(code.to_string())),
                        None => t,
                    }
                }
                _ => w.to_string(),
            },
            other => other.to_string(),
        };
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

/// A filament type as Klipper's `same_type` compares it: case and spacing ignored, None when there is none.
fn filament_type(kind: Option<&str>) -> Option<String> {
    let kind = kind?.split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase();
    (!kind.is_empty()).then_some(kind)
}

/// Loaded Box slots a runout continues between under `mode`: the same filament type, and for
/// [`RunoutMode::TypeColor`] the same color.
fn runout_groups(slots: &[Slot], mode: RunoutMode) -> HashMap<usize, Vec<usize>> {
    if mode == RunoutMode::Pause {
        return HashMap::new();
    }
    let mut keys: Vec<((String, Option<crate::gfx::color::Color>), Vec<usize>)> = Vec::new();
    for s in slots.iter().filter(|s| s.index != EXTERNAL_SLOT && s.present) {
        let Some(kind) = filament_type(s.kind.as_deref()) else { continue };
        let color = match mode {
            RunoutMode::TypeColor => match s.color {
                Some(c) => Some(c),
                None => continue,
            },
            _ => None,
        };
        let key = (kind, color);
        match keys.iter_mut().find(|(k, _)| *k == key) {
            Some((_, m)) => m.push(s.index),
            None => keys.push((key, vec![s.index])),
        }
    }
    let mut groups = HashMap::new();
    for (_, members) in keys.into_iter().filter(|(_, m)| m.len() > 1) {
        for m in &members {
            groups.insert(*m, members.clone());
        }
    }
    groups
}

/// The Box as the screens show it. A slot's filament can be edited once the filament library was read and lists
/// filaments.
pub fn derive(s: &State) -> BoxModel {
    let p = &s.printer;
    let base = qbox::derive(p);
    // Commands wait until Klipper has answered this connection; what shows follows Moonraker's word that it's ready,
    // so the Box doesn't change shape after a reconnect.
    let ready = p.ready();
    let shown = p.klippy == Klippy::Ready;
    let has_controller = p.status.contains_key("multi_color_controller") || p.has("multi_color_controller");
    let print_state = match p.text("print_stats", "state") {
        "" => "standby".to_string(),
        other => other.to_string(),
    };
    let t = task(p);
    let button = p.get("box_extras", "box_button_state");
    let button_busy = match button {
        Value::Null | Value::Bool(false) => false,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    };
    let busy = !ready || print_state == "printing" || button_busy || t.is_some();
    let toolhead_filament = toolhead(p);
    let hub = hub_sensor(p);
    let pick = hub_pick(p, &base.slots);
    let hub_slot = if hub != Some(0.0) {
        None
    } else {
        match base.loaded {
            Some(l) if l != EXTERNAL_SLOT => Some(l),
            _ => pick,
        }
    };
    let stranded = toolhead_filament == Some(false) && hub == Some(0.0) && out_of_print(p);
    let stranded_recovery = shown
        && has_controller
        && base.box_count > 0
        && !button_busy
        && t.as_ref().is_none_or(|t| t.paused)
        && stranded;
    let external_at_toolhead = toolhead_filament == Some(true) && hub.is_some_and(|h| h != 0.0) && out_of_print(p);
    let flow_paused = t.as_ref().is_some_and(|t| t.paused);
    let last = if flow_paused { last_error_text(&s.console) } else { None };
    let warns = warnings(p.get("multi_color_controller", "box_warning_info"));
    let mut problems: Vec<String> = last.into_iter().collect();
    for w in &warns {
        if !problems.contains(w) {
            problems.push(w.clone());
        }
    }
    let mut from_tag = HashMap::new();
    for sl in base.slots.iter().filter(|s| s.present) {
        let info = qbox::resolved(p, sl.index);
        let rfid = info.map(|i| i.get("info_from_rfid")).and_then(|v| {
            v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).or_else(|| v.as_bool().map(f64::from))
        });
        if rfid == Some(1.0) {
            from_tag.insert(sl.index, true);
        }
    }
    let has = |c: &str| s.commands.iter().any(|k| k == c);
    let nozzle_reading = t.as_ref().and_then(|t| nozzle_reading(p, t));
    // The reading beside a heat step's text gives the target, so the text leaves it out.
    let task_text = t.as_ref().map(|t| match nozzle_reading {
        Some(_) => step_text(p, t, s.language(), None),
        None => task_text(p, t, s.language()),
    });
    let waiting = t.as_ref().is_some_and(|t| matches!(t.step.as_deref(), Some("EXT_BITE" | "EXT_LOAD")))
        && toolhead_filament == Some(false);
    let database_ok = s.filament_db.as_ref().is_some_and(|d| !d.is_empty());
    let numbers = |field: &str| -> Option<Vec<usize>> {
        let list = p.get("vo_box_spare_slots", field).as_array()?;
        Some(list.iter().filter_map(Value::as_u64).map(|n| n as usize).collect())
    };
    let in_print = numbers("print_slots").filter(|_| shown && print_state == "printing" && has("VO_BOX_SLOT_EJECT"));
    let spare = |sl: &&Slot| {
        let i = sl.index;
        i != EXTERNAL_SLOT && sl.present && base.loaded != Some(i) && hub_slot != Some(i)
    };
    let spare_slots: Vec<usize> = match in_print {
        Some(used) => base.slots.iter().filter(spare).map(|sl| sl.index).filter(|i| !used.contains(i)).collect(),
        None => Vec::new(),
    };
    let tool_change = match p.get("box_extras", "is_tool_change") {
        Value::Null => p.get("multi_color_controller", "box").get("is_tool_change").unwrap_or(&Value::Null),
        v => v,
    };
    let tool_change = match tool_change {
        Value::Null | Value::Bool(false) => false,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    };
    let moving = numbers("moving").unwrap_or_default();
    let spare_eject = if t.is_some() || tool_change {
        Vec::new()
    } else {
        spare_slots.iter().copied().filter(|i| !moving.contains(i)).collect()
    };
    BoxModel {
        ready,
        has_controller,
        enabled: qbox::box_enabled(p),
        runout_mode: runout_mode_in_use(p),
        runout_groups: runout_groups(&base.slots, runout_mode_in_use(p)),
        backup_orders: backup_orders(p),
        tangled: tangled(p),
        last_load_slot: slot_number(p.variable("last_load_slot")),
        hub_sensor: hub,
        hub_slot,
        toolhead_filament,
        external_at_toolhead,
        task: t,
        task_text,
        nozzle_reading,
        warnings: warns,
        busy,
        mapping_locked: busy || print_state == "paused",
        stranded_recovery,
        stranded_slot: if stranded_recovery { pick } else { None },
        can_cold: has("VO_CUT_FILAMENT"),
        can_time_heat: p.has("vo_box_heat") && has("BOX_START_DRYING"),
        can_cut: has("VO_CUT_FILAMENT"),
        can_write_tag: has("VO_BOX_RFID_WRITE") && has_controller && database_ok,
        from_tag,
        can_edit_filament: has_controller && database_ok,
        filament_database_invalid: has_controller && s.filament_db_error,
        flow_paused,
        waiting_for_filament: waiting,
        problems,
        spare_slots,
        spare_eject,
        print_state,
        base,
    }
}

/// With no Box, the external spool loads and unloads through QIDI's controller.
pub fn external_spool_loads(b: &BoxModel) -> bool {
    b.base.box_count == 0 && b.has_controller
}

/// With a Box, the external spool unloads filament at the toolhead while the hub is clear.
pub fn external_spool_unloads_with_box(b: &BoxModel) -> bool {
    b.base.box_count > 0 && b.has_controller
}

/// `externalSpoolLoadsWithBox`: with a Box, the external spool loads into an empty toolhead while the Box hub is
/// clear. QIDI then runs its external-spool load whatever slot it last loaded: it heats, waits for the filament to be
/// pushed into the toolhead, and purges it at the chute.
pub fn external_spool_loads_with_box(b: &BoxModel) -> bool {
    b.base.box_count > 0
        && b.has_controller
        && b.toolhead_filament == Some(false)
        && b.hub_sensor.is_some_and(|h| h != 0.0)
}

/// `externalIdle`: the external spool's filament isn't at the toolhead, as far as the printer can tell. No sensor sees
/// a spool on the external holder, so its saved filament is only what it will be once loaded, and it's shown as not
/// loaded: an empty spool with the filament dimmed.
pub fn external_idle(b: &BoxModel, slot: &Slot) -> bool {
    slot.index == EXTERNAL_SLOT && b.base.loaded != Some(slot.index) && b.toolhead_filament.is_some()
}

/// Which actions the slot allows now (`slotActions`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SlotActions {
    pub load: bool,
    pub unload: bool,
    pub eject: bool,
    pub rfid: bool,
    pub rfid_needs_unload: bool,
    pub edit: bool,
    pub write_tag: bool,
    pub cut: bool,
    /// The slot is marked Tangled, and `VO_BOX_TANGLE_CLEAR` clears the mark.
    pub clear_tangled: bool,
    pub hint: Option<String>,
}

/// The slot's filament can be set now: with the Box free, or for a spare slot while printing, since saving it moves
/// nothing.
pub fn edit_free(b: &BoxModel, slot: &Slot) -> bool {
    !b.busy || b.spare_slots.contains(&slot.index)
}

pub fn slot_actions(b: &BoxModel, slot: &Slot) -> SlotActions {
    let is_box = slot.index != EXTERNAL_SLOT;
    let base = !b.busy && is_box && slot.present;
    let tangled = is_box && b.tangled.contains(&slot.index);
    // READ_RFID needs a clear Box hub (QDE_004_011). The external spool bypasses it.
    let rfid_needs_unload =
        base && b.has_controller && (b.base.loaded.is_some_and(|i| i < EXTERNAL_SLOT) || b.hub_sensor == Some(0.0));
    let at_hub_loaded = b.hub_sensor == Some(0.0) && b.last_load_slot == Some(slot.index);
    let external = !is_box && !b.busy && external_spool_loads(b);
    let external_with_box =
        !is_box && !b.mapping_locked && external_spool_unloads_with_box(b) && b.external_at_toolhead;
    let external_load_with_box = !is_box && !b.mapping_locked && external_spool_loads_with_box(b);
    let mut unload = (base && at_hub_loaded) || (external && b.toolhead_filament == Some(true)) || external_with_box;
    let mut eject = base;
    // Filament stranded between the hub and the toolhead can be unloaded or ejected even while a failed flow is
    // paused, from the slot at the hub when that's known.
    if b.stranded_recovery && is_box && slot.present {
        let ok = b.stranded_slot.is_none_or(|s| s == slot.index);
        unload = ok;
        eject = ok;
    }
    // While printing, a spare slot ejects through Valve Oil.
    if b.spare_eject.contains(&slot.index) {
        eject = true;
    }
    SlotActions {
        // Klipper refuses to load a Tangled slot.
        load: (base && b.enabled && !at_hub_loaded && !tangled)
            || (external && b.toolhead_filament == Some(false))
            || external_load_with_box,
        unload,
        eject,
        rfid: base && !rfid_needs_unload,
        rfid_needs_unload,
        edit: edit_free(b, slot) && slot.present && b.can_edit_filament,
        // A spool on an empty slot's rollers can be tagged before its filament is fed.
        write_tag: b.can_write_tag && is_box && !b.busy,
        cut: b.can_cut && !b.mapping_locked,
        clear_tangled: tangled && b.ready,
        hint: b.stranded_recovery.then(|| stranded_hint(b, slot, crate::data::i18n::Language::English)),
    }
}

pub fn rfid_hint(b: &BoxModel, language: crate::data::i18n::Language) -> String {
    use crate::data::i18n::Language::{Chinese, English, Hungarian, Japanese, Russian};
    let loaded = b.base.loaded.filter(|&i| i < EXTERNAL_SLOT).or(b.hub_slot).map(slot_label);
    match (language, loaded) {
        (Hungarian, Some(slot)) => format!("Címkeolvasás előtt húzd vissza a szálat ({slot})."),
        (Hungarian, None) => "Címkeolvasás előtt húzd vissza a szálat.".into(),
        (English, Some(slot)) => format!("Unload {slot} to read the tag."),
        (English, None) => "Unload filament to read the tag.".into(),
        (Russian, Some(slot)) => format!("Чтобы считать метку, выгрузите филамент из {slot}."),
        (Russian, None) => "Чтобы считать метку, выгрузите филамент.".into(),
        (Chinese, Some(slot)) => format!("卸载 {slot} 以读取标签。"),
        (Chinese, None) => "卸载耗材以读取标签。".into(),
        (Japanese, Some(slot)) => format!("タグを読み取るには {slot} をアンロードしてください。"),
        (Japanese, None) => "タグを読み取るにはフィラメントをアンロードしてください。".into(),
    }
}

pub fn stranded_hint(b: &BoxModel, slot: &Slot, language: crate::data::i18n::Language) -> String {
    match (language, b.stranded_slot) {
        (crate::data::i18n::Language::Hungarian, None) => "A szál az elosztó és a fej között áll. Visszahúzáskor a Boxba kerül, kiadáskor elhagyja a Boxot.".into(),
        (crate::data::i18n::Language::English, None) => "Filament is stopped between the hub and the toolhead. Unload pulls it back into the Box; Eject removes it from the Box.".into(),
        (crate::data::i18n::Language::Hungarian, Some(at)) if at == slot.index => format!("A(z) {} szála az elosztó és a fej között áll. Visszahúzáskor a Boxba kerül, kiadáskor elhagyja a Boxot.", slot_label(at)),
        (crate::data::i18n::Language::English, Some(at)) if at == slot.index => format!("{}'s filament is stopped between the hub and the toolhead. Unload pulls it back into the Box; Eject removes it from the Box.", slot_label(at)),
        (crate::data::i18n::Language::Hungarian, Some(at)) => {
            let label = slot_label(at);
            format!("A(z) {label} szála az elosztó és a fej között áll. Előbb húzd vissza vagy add ki a(z) {label} szálát.")
        }
        (crate::data::i18n::Language::English, Some(at)) => {
            let label = slot_label(at);
            format!("{label}'s filament is stopped between the hub and the toolhead. Unload or eject {label} first.")
        }
        (crate::data::i18n::Language::Russian, None) => "Филамент остановился между разветвителем и печатающей головкой. «Выгрузить» втянет его в Box, а «Извлечь» удалит из Box.".into(),
        (crate::data::i18n::Language::Russian, Some(at)) if at == slot.index => format!("Филамент из {} остановился между разветвителем и печатающей головкой. «Выгрузить» втянет его в Box, а «Извлечь» удалит из Box.", slot_label(at)),
        (crate::data::i18n::Language::Russian, Some(at)) => {
            let label = slot_label(at);
            format!("Филамент из {label} остановился между разветвителем и печатающей головкой. Сначала выгрузите или извлеките {label}.")
        }
        (crate::data::i18n::Language::Chinese, None) => "耗材停在集线器与工具头之间。卸载会将其拉回 Box，弹出会将其从 Box 移除。".into(),
        (crate::data::i18n::Language::Japanese, None) => "フィラメントがハブとツールヘッドの間で止まっています。「アンロード」で Box に引き戻し、「排出」で Box から取り出します。".into(),
        (crate::data::i18n::Language::Chinese, Some(at)) if at == slot.index => format!("{} 的耗材停在集线器与工具头之间。卸载会将其拉回 Box，弹出会将其从 Box 移除。", slot_label(at)),
        (crate::data::i18n::Language::Japanese, Some(at)) if at == slot.index => format!("{} のフィラメントがハブとツールヘッドの間で止まっています。「アンロード」で Box に引き戻し、「排出」で Box から取り出します。", slot_label(at)),
        (crate::data::i18n::Language::Chinese, Some(at)) => {
            let label = slot_label(at);
            format!("{label} 的耗材停在集线器与工具头之间。请先卸载或弹出 {label}。")
        }
        (crate::data::i18n::Language::Japanese, Some(at)) => {
            let label = slot_label(at);
            format!("{label} のフィラメントがハブとツールヘッドの間で止まっています。先に {label} をアンロードするか排出してください。")
        }
    }
}

/// Which of Load, Unload, Eject, and Cut a slot shows (`shownButtons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Shown {
    pub load: bool,
    pub unload: bool,
    pub eject: bool,
    pub cut: bool,
}

/// The buttons that fit where the slot's filament is, as VO UI's `shownButtons`: Unload and Eject once it's at the
/// toolhead, Load and Eject while it's at its slot, and Cut only for the filament at the toolhead. An empty slot has
/// none of them. With no Box, the external spool shows Load or Unload as the toolhead sensor says, and both when it
/// says nothing.
pub fn shown_buttons(b: &BoxModel, slot: &Slot) -> Shown {
    let a = slot_actions(b, slot);
    if slot.index == EXTERNAL_SLOT {
        let loaded = b.base.loaded == Some(slot.index);
        if external_spool_loads(b) {
            let (load, unload) = match b.toolhead_filament {
                Some(true) => (false, true),
                Some(false) => (true, false),
                None => (true, true),
            };
            return Shown { load, unload, eject: false, cut: b.can_cut && loaded };
        }
        return Shown {
            load: external_spool_loads_with_box(b),
            unload: b.toolhead_filament != Some(false) && external_spool_unloads_with_box(b),
            eject: false,
            cut: b.can_cut && loaded,
        };
    }
    if !slot.present {
        return Shown::default();
    }
    // At the toolhead: QIDI's hub sensor has it from this slot, stranded filament from it, or QIDI's loaded slot.
    let at_toolhead = a.unload || (!a.load && b.base.loaded == Some(slot.index));
    // With Use QIDI Box off the Box loads nothing, so Load is hidden. Unload and Eject stay, for a slot loaded before
    // the switch was turned off. A Tangled slot doesn't load until its mark is cleared.
    let tangled = b.tangled.contains(&slot.index);
    Shown {
        load: !at_toolhead && b.enabled && !tangled,
        unload: at_toolhead,
        eject: true,
        cut: b.can_cut && at_toolhead,
    }
}

/// `slotOverline`: the slot, its tools, and whether it's loaded.
pub fn overline(b: &BoxModel, slot: &Slot, language: crate::data::i18n::Language) -> String {
    if b.base.box_count == 0 {
        return match (language, b.base.loaded == Some(slot.index)) {
            (crate::data::i18n::Language::Hungarian, true) => "Fejbe töltve".into(),
            (crate::data::i18n::Language::English, true) => "Loaded to the toolhead".into(),
            (crate::data::i18n::Language::Hungarian, false) => "Nincs betöltve".into(),
            (crate::data::i18n::Language::English, false) => "Not loaded".into(),
            (crate::data::i18n::Language::Russian, true) => "Загружено в печатающую головку".into(),
            (crate::data::i18n::Language::Russian, false) => "Не загружено".into(),
            (crate::data::i18n::Language::Chinese, true) => "已加载到工具头".into(),
            (crate::data::i18n::Language::Japanese, true) => "ツールヘッドにロード済み".into(),
            (crate::data::i18n::Language::Chinese, false) => "未加载".into(),
            (crate::data::i18n::Language::Japanese, false) => "未ロード".into(),
        };
    }
    let mut parts: Vec<String> = if slot.index == EXTERNAL_SLOT {
        vec![crate::data::i18n::text(language, "External spool").into()]
    } else {
        vec![format!("Box {}", slot.index / 4 + 1), slot.label.clone()]
    };
    parts.extend(b.base.tools.get(&slot.index).cloned().unwrap_or_default());
    if b.base.loaded == Some(slot.index) {
        parts.push(crate::data::i18n::text(language, "loaded").into());
    } else if external_idle(b, slot) {
        parts.push(crate::data::i18n::text(language, "not loaded").into());
    }
    parts.join(" · ")
}

/// The saved backup orders (`backupSource`), read whether or not they can be edited now. A list with a slot that
/// isn't a Box slot of another source is dropped.
fn backup_orders(p: &Printer) -> HashMap<usize, Vec<usize>> {
    let Some(Value::Object(orders)) = p.status.get("vo_box_runout_continue").and_then(|r| r.get("backup_orders"))
    else {
        return HashMap::new();
    };
    orders
        .iter()
        .filter_map(|(source, list)| {
            let source = source.parse::<usize>().ok()?;
            let order = list
                .as_array()?
                .iter()
                .map(|n| n.as_u64().map(|n| n as usize).filter(|n| *n != source && *n < EXTERNAL_SLOT))
                .collect::<Option<Vec<_>>>()?;
            (!order.is_empty()).then_some((source, order))
        })
        .collect()
}

/// The Box slots `vo_box_runout_continue` reports marked Tangled.
fn tangled(p: &Printer) -> Vec<usize> {
    p.get("vo_box_runout_continue", "tangled").as_array().map_or_else(Vec::new, |list| {
        list.iter().filter_map(Value::as_u64).map(|n| n as usize).filter(|n| *n < EXTERNAL_SLOT).collect()
    })
}

/// What a slot's runout does (VO UI's `runoutText`): its saved backups, else the slots the runout setting continues
/// from. None for Pause.
pub fn runout_text(b: &BoxModel, slot: &Slot, language: crate::data::i18n::Language) -> Option<String> {
    if let Some(order) = b.backup_orders.get(&slot.index) {
        let slots: Vec<String> = order.iter().map(|n| slot_label(*n)).collect();
        return Some(format!("{} · {}", crate::data::i18n::text(language, "Backups"), slots.join(" → ")));
    }
    if b.runout_mode == RunoutMode::Pause {
        return None;
    }
    Some(match b.runout_groups.get(&slot.index) {
        None => crate::data::i18n::text(language, "No backup slot").into(),
        Some(members) => {
            let others: Vec<String> = members.iter().filter(|m| **m != slot.index).map(|m| slot_label(*m)).collect();
            match language {
                crate::data::i18n::Language::Hungarian => format!("Folytatás innen · {}", others.join(", ")),
                crate::data::i18n::Language::English => format!("Continues from {}", others.join(", ")),
                crate::data::i18n::Language::Russian => format!("Продолжит с {}", others.join(", ")),
                crate::data::i18n::Language::Chinese => format!("从 {} 继续", others.join("、")),
                crate::data::i18n::Language::Japanese => format!("{} から続行", others.join("、")),
            }
        }
    })
}

/// A slot tile's state (`slotStatus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotStatus {
    Reading,
    Tangled,
    Loaded,
    Hub,
    Ready,
    Empty,
}

pub fn slot_status(b: &BoxModel, slot: &Slot) -> SlotStatus {
    if slot.reading {
        SlotStatus::Reading
    } else if b.tangled.contains(&slot.index) {
        SlotStatus::Tangled
    } else if b.base.loaded == Some(slot.index) {
        SlotStatus::Loaded
    } else if b.hub_sensor == Some(0.0) && b.hub_slot == Some(slot.index) {
        SlotStatus::Hub
    } else if slot.present {
        SlotStatus::Ready
    } else {
        SlotStatus::Empty
    }
}

/// The filament as one name (SlotPanel): the vendor, then its name, unless the name already starts with it.
pub fn filament_name(slot: &Slot, language: crate::data::i18n::Language) -> Option<String> {
    if !slot.present {
        return Some(crate::data::i18n::text(language, "Empty").into());
    }
    let name = slot.name.as_ref().or(slot.kind.as_ref())?;
    Some(match &slot.vendor {
        Some(v) if !name.to_lowercase().starts_with(&v.to_lowercase()) => format!("{v} {name}"),
        _ => name.clone(),
    })
}

/// Slot details under its name: nozzle range, Box heating limit, tag reading or read, and what its runout does.
pub fn details(b: &BoxModel, slot: &Slot, language: crate::data::i18n::Language) -> Vec<String> {
    let mut out = Vec::new();
    if let (true, Some(min), Some(max)) = (slot.present, slot.min_temp, slot.max_temp) {
        out.push(match language {
            crate::data::i18n::Language::Hungarian => format!("Fúvóka {min}–{max} °C"),
            crate::data::i18n::Language::English => format!("Nozzle {min}–{max} °C"),
            crate::data::i18n::Language::Russian => format!("Сопло {min}–{max} °C"),
            crate::data::i18n::Language::Chinese => format!("喷嘴 {min}–{max} °C"),
            crate::data::i18n::Language::Japanese => format!("ノズル {min}–{max} °C"),
        });
    }
    if let (true, Some(t)) = (slot.present, slot.box_max_temp.filter(|t| *t > 0.0)) {
        out.push(match language {
            crate::data::i18n::Language::Hungarian => format!("Fűtés {t} °C-ra"),
            crate::data::i18n::Language::English => format!("Heat up to {t} °C"),
            crate::data::i18n::Language::Russian => format!("Нагрев до {t} °C"),
            crate::data::i18n::Language::Chinese => format!("加热到 {t} °C"),
            crate::data::i18n::Language::Japanese => format!("最大 {t} °C まで加熱"),
        });
    }
    if slot.reading {
        out.push(crate::data::i18n::text(language, "Reading RFID…").into());
    } else if b.from_tag.contains_key(&slot.index) {
        out.push(crate::data::i18n::text(language, "Set from the spool’s tag").into());
    }
    if slot.present && slot.index != EXTERNAL_SLOT {
        out.extend(runout_text(b, slot, language));
    }
    out
}

/// The slots of Box `number` (1-based).
fn in_box(number: usize) -> std::ops::Range<usize> {
    (number - 1) * 4..number * 4
}

/// "1A", "1A and 1B", "1A, 1B, and 1C", as `Intl.ListFormat` in English.
pub fn list_and(items: &[String], language: crate::data::i18n::Language) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => match language {
            crate::data::i18n::Language::Hungarian => format!("{a} és {b}"),
            crate::data::i18n::Language::English => format!("{a} and {b}"),
            crate::data::i18n::Language::Russian => format!("{a} и {b}"),
            crate::data::i18n::Language::Chinese => format!("{a} 和 {b}"),
            crate::data::i18n::Language::Japanese => format!("{a} と {b}"),
        },
        [rest @ .., last] => match language {
            crate::data::i18n::Language::Hungarian => format!("{} és {last}", rest.join(", ")),
            crate::data::i18n::Language::English => format!("{}, and {last}", rest.join(", ")),
            crate::data::i18n::Language::Russian => format!("{} и {last}", rest.join(", ")),
            crate::data::i18n::Language::Chinese => format!("{} 和 {last}", rest.join("、")),
            crate::data::i18n::Language::Japanese => format!("{}、{last}", rest.join("、")),
        },
    }
}

/// The heater's configured limit: `target_max_temp`, else `max_temp`, else 65.
pub fn heater_config_max(p: &Printer, heater: Option<&str>) -> f64 {
    let Some(h) = heater else { return 65.0 };
    let section = p.settings.get(&h.to_lowercase());
    let read = |k: &str| section.and_then(|s| s.get(k)).and_then(Value::as_f64);
    read("target_max_temp").or_else(|| read("max_temp")).unwrap_or(65.0)
}

fn limited(b: &BoxModel, number: usize) -> impl Iterator<Item = &Slot> {
    let range = in_box(number);
    b.base.slots.iter().filter(move |s| range.contains(&s.index) && s.present && s.box_max_temp.is_some())
}

/// `boxHeaterMax`: the lowest Box limit among the Box's loaded filaments, capped by the heater's configuration.
pub fn heater_max(b: &BoxModel, number: usize, config_max: f64) -> f64 {
    let limit = limited(b, number)
        .filter_map(|s| s.box_max_temp)
        .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.min(v))));
    limit.map_or(config_max, |l| l.min(config_max))
}

/// `boxHeatLimiters`: the slots with the lowest Box limit.
pub fn heat_limiters(b: &BoxModel, number: usize) -> Vec<&Slot> {
    let low = limited(b, number).filter_map(|s| s.box_max_temp).fold(f64::INFINITY, f64::min);
    limited(b, number).filter(|s| s.box_max_temp == Some(low)).collect()
}

/// `heatLeft`: seconds left in a Box's timed heat, or None while it holds until turned off. It counts down from the
/// end the printer reports, up to the whole minute like a kitchen timer, so a heat for 8 hours shows 8 hours the
/// moment it starts.
pub fn heat_left(c: Option<&Climate>, now: f64) -> Option<f64> {
    let c = c?;
    let end = c.ends_at.filter(|_| c.target.is_some_and(|t| t != 0.0))?;
    Some((((end - now) / 60.0).ceil() * 60.0).max(0.0))
}

/// QIDI's Box humidity guide: below 40 %RH normal, below 60 slightly high, high above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Humidity {
    Normal,
    SlightlyHigh,
    High,
}

pub fn humidity_level(h: f64) -> Humidity {
    if h < 40.0 {
        Humidity::Normal
    } else if h < 60.0 {
        Humidity::SlightlyHigh
    } else {
        Humidity::High
    }
}

/// A number as VO UI's `gcode` template writes it.
pub fn gnum(v: f64) -> String {
    let r = (v * 1e6).round() / 1e6;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// What a spool tag write puts on the tag: QIDI's block, or an OpenSpool record (`state/box-model.ts` `TagFormat`). The
/// last one written is kept in Moonraker's database as `box.tag_format` in `valve_oil_ui`, which VO UI shares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TagFormat {
    #[default]
    Qidi,
    OpenSpool,
}

impl TagFormat {
    /// A stored format: anything but `"openspool"` reads as QIDI.
    pub fn from_value(v: &Value) -> TagFormat {
        match v.as_str() {
            Some("openspool") => TagFormat::OpenSpool,
            _ => TagFormat::Qidi,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            TagFormat::Qidi => "qidi",
            TagFormat::OpenSpool => "openspool",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TagFormat::Qidi => "QIDI",
            TagFormat::OpenSpool => "OpenSpool",
        }
    }
}

/// The Box card's commands (`boxCommands`).
pub mod cmd {
    use super::*;

    fn cold(b: &BoxModel) -> &'static str {
        if b.can_cold && b.print_state != "paused" {
            " COLD=1"
        } else {
            ""
        }
    }

    pub fn load(b: &BoxModel, slot: usize) -> String {
        if b.has_controller {
            format!("LOAD_FILAMENT_CONTROL SLOT={slot}")
        } else {
            format!("E_LOAD slot={slot}")
        }
    }

    pub fn unload(b: &BoxModel, slot: usize) -> String {
        if b.has_controller {
            format!("UNLOAD_FILAMENT_CONTROL SLOT={slot}{}", cold(b))
        } else {
            format!("E_UNLOAD slot={slot}")
        }
    }

    /// Valve Oil's eject for a spare slot while printing, else QIDI's.
    pub fn eject(b: &BoxModel, slot: usize) -> String {
        if b.spare_slots.contains(&slot) {
            format!("VO_BOX_SLOT_EJECT SLOT={slot}")
        } else if b.has_controller {
            format!("EJECT_FILAMENT_CONTROL SLOT={slot}{}", cold(b))
        } else {
            format!("E_BOX slot={slot}")
        }
    }

    /// `writeTag`: the database filament and up to four colors, as `RRGGBB` without the `#`, and `FORMAT=OPENSPOOL`
    /// for an OpenSpool tag.
    pub fn write_tag(slot: usize, filament: &str, colors: &[crate::gfx::color::Color], format: TagFormat) -> String {
        let colors: Vec<String> = colors.iter().map(|c| format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)).collect();
        let format = if format == TagFormat::OpenSpool { " FORMAT=OPENSPOOL" } else { "" };
        format!("VO_BOX_RFID_WRITE SLOT={slot} FILAMENT={filament} COLORS={}{format}", colors.join(","))
    }

    pub fn rfid(b: &BoxModel, slot: usize) -> String {
        if b.has_controller {
            format!("READ_RFID SLOT={slot}")
        } else {
            format!("RFID_READ SLOT=slot{slot}")
        }
    }

    pub fn cut() -> String {
        "VO_CUT_FILAMENT".into()
    }

    pub fn retry() -> String {
        "FLOW_RETRY".into()
    }

    pub fn stop() -> String {
        "FLOW_STOP".into()
    }

    /// Clears a slot's Tangled mark.
    pub fn clear_tangled(slot: usize) -> String {
        format!("VO_BOX_TANGLE_CLEAR SLOT={slot}")
    }

    pub fn heater(heater: &str, target: f64) -> String {
        let name = heater.strip_prefix("heater_generic ").unwrap_or(heater);
        format!("SET_HEATER_TEMPERATURE HEATER={name} TARGET={}", gnum(target))
    }

    /// `heatFor`: Valve Oil's timed heat takes over QIDI's drying commands. TIME is whole hours, and starting again
    /// on a Box that already heats replaces its target and its end.
    pub fn heat_for(number: usize, temp: f64, hours: u32) -> String {
        format!("BOX_START_DRYING BOX={number} TEMP={} TIME={hours}", gnum(temp))
    }

    /// `clearTime`: ending the timer turns the heater off, so the target goes straight back on in the same script.
    pub fn clear_time(number: usize, heater: &str, target: f64) -> String {
        format!("BOX_STOP_DRYING BOX={number}\n{}", self::heater(heater, target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(status: Value, commands: &[&str]) -> State {
        let mut s = State { connected: true, ..State::default() };
        let objects: Vec<String> = status.as_object().unwrap().keys().cloned().collect();
        s.printer.set_objects(&json!({ "objects": objects }));
        s.printer.merge(&status);
        s.commands = commands.iter().map(|c| c.to_string()).collect();
        s
    }

    fn loaded(index: usize, kind: Option<&str>, color: Option<crate::gfx::color::Color>) -> Slot {
        Slot { index, present: true, kind: kind.map(String::from), color, ..Slot::default() }
    }

    #[test]
    fn runout_groups_follow_the_runout_setting() {
        use crate::gfx::color::Color;
        let (red, blue) = (Some(Color::rgb(255, 0, 0)), Some(Color::rgb(0, 0, 255)));
        let slots = [
            loaded(0, Some("PLA"), red),
            loaded(1, Some(" pla "), blue),
            loaded(2, Some("PLA"), red),
            loaded(3, Some("PETG"), red),
            Slot { index: 4, kind: Some("PLA".into()), color: red, ..Slot::default() },
            loaded(5, None, red),
            loaded(6, Some("PLA"), None),
            loaded(EXTERNAL_SLOT, Some("PLA"), red),
        ];
        assert!(runout_groups(&slots, RunoutMode::Pause).is_empty());
        let by_type = runout_groups(&slots, RunoutMode::Type);
        assert_eq!(by_type.get(&1), Some(&vec![0, 1, 2, 6]), "any color, case and spacing ignored");
        assert_eq!(by_type.get(&3), None, "no other PETG");
        assert_eq!(by_type.get(&5), None, "no type");
        let by_color = runout_groups(&slots, RunoutMode::TypeColor);
        assert_eq!(by_color.get(&0), Some(&vec![0, 2]));
        assert_eq!(by_color.get(&1), None, "no other blue PLA");
        assert_eq!(by_color.get(&6), None, "no color");
    }

    #[test]
    fn a_slot_says_what_its_runout_does() {
        use crate::data::i18n::Language;
        let s = state(one_box(json!({})), &[]);
        let mut b = derive(&s);
        assert_eq!(b.runout_mode, RunoutMode::Pause, "nothing saved or reported");
        b.runout_mode = RunoutMode::TypeColor;
        let slot = loaded(0, Some("PLA"), None);
        b.runout_groups = HashMap::from([(0, vec![0, 2, 3]), (2, vec![0, 2, 3]), (3, vec![0, 2, 3])]);
        assert_eq!(runout_text(&b, &slot, Language::English).as_deref(), Some("Continues from 1C, 1D"));
        assert_eq!(runout_text(&b, &slot, Language::Russian).as_deref(), Some("Продолжит с 1C, 1D"));
        assert_eq!(runout_text(&b, &slot, Language::Chinese).as_deref(), Some("从 1C、1D 继续"));
        b.runout_groups.clear();
        assert_eq!(runout_text(&b, &slot, Language::English).as_deref(), Some("No backup slot"));
        b.runout_mode = RunoutMode::Pause;
        assert_eq!(runout_text(&b, &slot, Language::English), None, "no line for Pause");
        b.backup_orders.insert(0, vec![3, 1]);
        assert_eq!(runout_text(&b, &slot, Language::English).as_deref(), Some("Backups · 1D → 1B"), "backups override");
    }

    #[test]
    fn the_model_reads_the_runout_mode_in_use() {
        let s = state(one_box(json!({"vo_box_runout_continue": {"mode": "pause"}})), &[]);
        let b = derive(&s);
        assert_eq!(b.runout_mode, RunoutMode::Pause);
        assert!(b.runout_groups.is_empty());
        let s = state(one_box(json!({"vo_box_runout_continue": {"mode": "type"}})), &[]);
        assert_eq!(derive(&s).runout_mode, RunoutMode::Type);
    }

    fn one_box(extra: Value) -> Value {
        let mut v = json!({
            "webhooks": {"state": "ready"},
            "print_stats": {"state": "standby"},
            "multi_color_controller": {"task": {"current_queue": [], "current_step": "", "is_paused": false}},
            "save_variables": {"variables": {"box_count": 1, "enable_box": 1, "slot_sync": "slot1", "last_load_slot": "slot1", "value_t0": "slot0", "value_t1": "slot1"}},
            "box_extras": {"b_endstop_state": 0, "box_button_state": 0},
            "filament_switch_sensor filament_switch_sensor": {"filament_detected": true},
            "box_stepper slot0": {"runout_button": 0},
            "box_stepper slot1": {"runout_button": 0},
            "box_stepper slot2": {"runout_button": 1},
            "box_stepper slot3": {"runout_button": 1},
            "heater_generic heater_box1": {"temperature": 26.0, "target": 0},
            "extruder": {"target": 0}
        });
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        v
    }

    /// `multi_color_controller.box`'s keys for `box_extras.boxes`' filament, as QIDI's controller flattens them.
    fn flattened(boxes: &Value) -> Value {
        let mut flat = serde_json::Map::new();
        for (b, bx) in boxes.as_array().unwrap().iter().enumerate() {
            for (i, info) in bx["filament_info"].as_array().unwrap().iter().enumerate() {
                for (k, v) in info.as_object().unwrap() {
                    flat.insert(format!("box{b}_filament_info_{i}_{k}"), v.clone());
                }
            }
        }
        Value::Object(flat)
    }

    #[test]
    fn slot_filament_from_the_controller_matches_box_extras() {
        // Listed out of order, as `index` allows.
        let boxes = json!([{"filament_info": [
            {"index": 1, "filament_id": "QFG02", "info_from_rfid": 1, "vendor_str": "QIDI", "filament_str": "PETG Rapido", "filament_type": "PETG", "color_rgb_str": ["#F28636"], "min_temp": 240, "max_temp": 275, "box_max_temp": 45},
            {"index": 0, "filament_id": "QFL23", "info_from_rfid": 0, "vendor_str": "Polymaker", "filament_str": "ASA", "filament_type": "ASA", "color_rgb_str": ["#228332"], "min_temp": 240, "max_temp": 280, "box_max_temp": 45},
            {"index": 2, "filament_id": "QFA00", "info_from_rfid": "1", "filament_str": "PLA Basic", "color_rgb_str": "FAFAFA"},
            {"index": 3, "filament_id": 7}
        ]}]);
        let mut whole = one_box(json!({"box_stepper slot2": {"runout_button": 0}}));
        whole["box_extras"]["boxes"] = boxes.clone();
        let mut flat = one_box(json!({"box_stepper slot2": {"runout_button": 0}}));
        flat["multi_color_controller"] = json!({"box": flattened(&boxes)});
        let (a, b) = (derive(&state(whole, &[])), derive(&state(flat, &[])));
        assert_eq!(a.base.slots, b.base.slots);
        assert_eq!(a.from_tag, b.from_tag);
        assert_eq!(b.slot(1).unwrap().name.as_deref(), Some("PETG Rapido"));
        assert_eq!(b.slot(0).unwrap().max_temp, Some(280.0));
        assert_eq!(b.from_tag.keys().copied().collect::<std::collections::BTreeSet<_>>(), [1, 2].into());
    }

    #[test]
    fn actions_follow_vo_ui() {
        let s = state(one_box(json!({})), &["VO_CUT_FILAMENT"]);
        let b = derive(&s);
        assert!(!b.busy);
        let loaded = b.slot(1).unwrap();
        let a = slot_actions(&b, loaded);
        assert!(!a.load && a.unload && !a.rfid && a.cut);
        let other = slot_actions(&b, b.slot(0).unwrap());
        assert!(other.load && !other.unload && !other.rfid);
        let empty = slot_actions(&b, b.slot(2).unwrap());
        assert!(!empty.load && !empty.unload && !empty.rfid);
        assert_eq!(overline(&b, loaded, crate::data::i18n::Language::English), "Box 1 · 1B · T1 · loaded");
        assert_eq!(cmd::unload(&b, 1), "UNLOAD_FILAMENT_CONTROL SLOT=1 COLD=1");
        assert_eq!(cmd::load(&b, 0), "LOAD_FILAMENT_CONTROL SLOT=0");
        assert_eq!(cmd::rfid(&b, 0), "READ_RFID SLOT=0");
        assert_eq!(slot_status(&b, loaded), SlotStatus::Loaded);
        assert_eq!(cmd::eject(&b, 0), "EJECT_FILAMENT_CONTROL SLOT=0 COLD=1");
        // Only the buttons that fit where the filament is: Unload, Eject, and Cut at the toolhead; Load and Eject at
        // the slot; none for an empty slot.
        assert_eq!(shown_buttons(&b, loaded), Shown { load: false, unload: true, eject: true, cut: true });
        assert_eq!(shown_buttons(&b, b.slot(0).unwrap()), Shown { load: true, unload: false, eject: true, cut: false });
        assert!(slot_actions(&b, b.slot(0).unwrap()).eject);
        assert_eq!(shown_buttons(&b, b.slot(2).unwrap()), Shown::default());
        // The external spool with a Box: no Load, Unload only for filament at the toolhead with the hub clear.
        let ext = b.slot(EXTERNAL_SLOT).unwrap();
        assert_eq!(shown_buttons(&b, ext), Shown { load: false, unload: true, eject: false, cut: false });
        assert!(!slot_actions(&b, ext).unload);

        // During a print nothing loads, and Klipper not ready disables everything.
        let printing = derive(&state(one_box(json!({"print_stats": {"state": "printing"}})), &["VO_CUT_FILAMENT"]));
        assert!(printing.busy && !slot_actions(&printing, printing.slot(0).unwrap()).load);
        // Busy, each slot still shows the button for where its filament is, disabled.
        let shown = shown_buttons(&printing, printing.slot(1).unwrap());
        assert!(shown.unload && !shown.load);
        assert!(shown_buttons(&printing, printing.slot(0).unwrap()).load);
        let mut down = state(one_box(json!({})), &["VO_CUT_FILAMENT"]);
        down.printer.klippy = Klippy::Shutdown;
        let down = derive(&down);
        let a = slot_actions(&down, down.slot(1).unwrap());
        assert!(!a.load && !a.unload && !a.rfid && !a.cut && !a.edit);
    }

    /// One Box with 1A to 1D full and 1B loaded and at the hub, a print in `state` using `print_slots`, Valve Oil's
    /// spare slots with `moving`, and the firmware's filament database.
    fn spare(print: &str, print_slots: Value, moving: Value, extra: Value, commands: &[&str]) -> BoxModel {
        let mut v = one_box(json!({
            "print_stats": {"state": print},
            "box_stepper slot2": {"runout_button": 0},
            "box_stepper slot3": {"runout_button": 0},
            "vo_box_spare_slots": {"print_slots": print_slots, "moving": moving, "queued": []}
        }));
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        let mut s = state(v, commands);
        s.filament_db = Some(vec![crate::data::filaments::Filament {
            id: "QFA01".into(),
            name: "PLA Basic".into(),
            kind: "PLA".into(),
            vendor: "QIDI".into(),
            nozzle_max: Some(230),
            bed_dry: None,
            bed_dry_hours: None,
        }]);
        derive(&s)
    }

    const SPARE: &[&str] = &["VO_CUT_FILAMENT", "VO_BOX_SLOT_EJECT"];

    #[test]
    fn a_slot_the_print_doesnt_use_ejects_and_edits_while_printing() {
        let b = spare("printing", json!([0, 1]), json!([]), json!({}), SPARE);
        assert_eq!(b.spare_slots, vec![2, 3]);
        let unused = b.slot(2).unwrap();
        let a = slot_actions(&b, unused);
        assert!(a.eject && a.edit, "{a:?}");
        assert!(!a.load && !a.unload && !a.rfid && !a.write_tag && !a.cut, "everything else keeps its lock: {a:?}");
        assert_eq!(cmd::eject(&b, 2), "VO_BOX_SLOT_EJECT SLOT=2");
        assert_eq!(shown_buttons(&b, unused), Shown { load: true, unload: false, eject: true, cut: false });
        // A slot in the print stays locked, and so do the loaded slot and the external spool.
        let in_print = slot_actions(&b, b.slot(0).unwrap());
        assert!(!in_print.eject && !in_print.edit);
        assert_eq!(cmd::eject(&b, 0), "EJECT_FILAMENT_CONTROL SLOT=0 COLD=1");
        let unlisted = spare("printing", json!([]), json!([]), json!({}), SPARE);
        assert_eq!(unlisted.spare_slots, vec![0, 2, 3], "not the loaded slot at the hub, nor the external spool");
        assert!(!slot_actions(&unlisted, unlisted.slot(1).unwrap()).eject);
        assert!(!slot_actions(&unlisted, unlisted.slot(EXTERNAL_SLOT).unwrap()).edit);
        // An empty slot has nothing to eject.
        let empty = json!({"box_stepper slot3": {"runout_button": 1}});
        let one = spare("printing", json!([0, 1]), json!([]), empty, SPARE);
        assert_eq!(one.spare_slots, vec![2]);
        assert!(!slot_actions(&one, one.slot(3).unwrap()).eject);
    }

    #[test]
    fn eject_waits_while_the_slot_moves_a_box_step_runs_or_a_tool_changes() {
        let moving = spare("printing", json!([0, 1]), json!([2]), json!({}), SPARE);
        assert!(!slot_actions(&moving, moving.slot(2).unwrap()).eject);
        assert!(slot_actions(&moving, moving.slot(2).unwrap()).edit, "setting its filament moves nothing");
        assert!(slot_actions(&moving, moving.slot(3).unwrap()).eject);
        let task = json!({"task": {"current_queue": ["BOX_LOAD"], "current_step": "BOX_LOAD", "is_paused": false}});
        let stepping = spare("printing", json!([0, 1]), json!([]), json!({"multi_color_controller": task}), SPARE);
        assert!(!slot_actions(&stepping, stepping.slot(2).unwrap()).eject);
        let changing = json!({"box_extras": {"b_endstop_state": 0, "box_button_state": 0, "is_tool_change": true}});
        let changing = spare("printing", json!([0, 1]), json!([]), changing, SPARE);
        assert!(!slot_actions(&changing, changing.slot(2).unwrap()).eject);
        // The controller's copy, for a printer whose box_extras doesn't say.
        let mcc = json!({"multi_color_controller": {"box": {"is_tool_change": 1}}});
        let changing = spare("printing", json!([0, 1]), json!([]), mcc, SPARE);
        assert!(!slot_actions(&changing, changing.slot(2).unwrap()).eject);
    }

    #[test]
    fn paused_and_between_prints_keep_qidis_eject() {
        // Paused, every slot with filament ejects and edits as today, through QIDI's eject.
        let paused = spare("paused", json!([0, 1]), json!([]), json!({}), SPARE);
        assert!(paused.spare_slots.is_empty());
        let a = slot_actions(&paused, paused.slot(2).unwrap());
        assert!(a.eject && a.edit);
        assert_eq!(cmd::eject(&paused, 2), "EJECT_FILAMENT_CONTROL SLOT=2");
        let idle = spare("standby", Value::Null, json!([]), json!({}), SPARE);
        assert!(idle.spare_slots.is_empty());
        assert!(slot_actions(&idle, idle.slot(2).unwrap()).eject);
        assert_eq!(cmd::eject(&idle, 2), "EJECT_FILAMENT_CONTROL SLOT=2 COLD=1");
    }

    #[test]
    fn without_valve_oils_spare_slots_a_print_locks_every_slot() {
        // No command, no print_slots, no object, or Klipper not ready: today's locks.
        let mut cases = vec![
            spare("printing", json!([0, 1]), json!([]), json!({}), &["VO_CUT_FILAMENT"]),
            spare("printing", Value::Null, json!([]), json!({}), SPARE),
        ];
        let v = one_box(json!({"print_stats": {"state": "printing"}, "box_stepper slot2": {"runout_button": 0}}));
        cases.push(derive(&state(v, SPARE)));
        let printing = json!({
            "print_stats": {"state": "printing"},
            "box_stepper slot2": {"runout_button": 0},
            "vo_box_spare_slots": {"print_slots": [0, 1], "moving": []}
        });
        let mut down = state(one_box(printing), SPARE);
        down.printer.klippy = Klippy::Shutdown;
        cases.push(derive(&down));
        for b in cases {
            assert!(b.spare_slots.is_empty());
            let a = slot_actions(&b, b.slot(2).unwrap());
            assert!(!a.eject && !a.edit, "{a:?}");
            assert_eq!(cmd::eject(&b, 2), "EJECT_FILAMENT_CONTROL SLOT=2 COLD=1");
        }
    }

    #[test]
    fn use_qidi_box_off_hides_load_and_keeps_unload_and_eject() {
        // A Box slot's Load drives the Box whatever Use QIDI Box says, and with its tube off for the external spool
        // the Box fed the slot's filament out of the hub (2026-12-09). Off, slots have no Load, and a slot loaded
        // before the switch went off still unloads and ejects.
        let mut v = one_box(json!({}));
        v["save_variables"]["variables"]["enable_box"] = json!(0);
        let b = derive(&state(v, &["VO_CUT_FILAMENT"]));
        assert!(!b.enabled);
        let waiting = b.slot(0).unwrap();
        assert!(!slot_actions(&b, waiting).load && slot_actions(&b, waiting).eject);
        assert_eq!(shown_buttons(&b, waiting), Shown { load: false, unload: false, eject: true, cut: false });
        let loaded = b.slot(1).unwrap();
        let a = slot_actions(&b, loaded);
        assert!(a.unload && a.eject && a.cut);
        assert_eq!(shown_buttons(&b, loaded), Shown { load: false, unload: true, eject: true, cut: true });
    }

    #[test]
    fn external_spool_loads_into_an_empty_toolhead_with_the_hub_clear() {
        // QIDI runs its external-spool load for slot 16 into an empty toolhead whatever last_load_slot says, here 1B.
        for enable_box in [1, 0] {
            let mut v = one_box(json!({
                "filament_switch_sensor filament_switch_sensor": {"filament_detected": false},
                "box_extras": {"b_endstop_state": 1, "box_button_state": 0}
            }));
            v["save_variables"]["variables"]["enable_box"] = json!(enable_box);
            let b = derive(&state(v, &["VO_CUT_FILAMENT"]));
            let ext = b.slot(EXTERNAL_SLOT).unwrap();
            assert!(slot_actions(&b, ext).load);
            assert_eq!(shown_buttons(&b, ext), Shown { load: true, unload: false, eject: false, cut: false });
            assert_eq!(cmd::load(&b, EXTERNAL_SLOT), "LOAD_FILAMENT_CONTROL SLOT=16");
        }
        // Filament at the toolhead, through the hub, or a print: no Load.
        for extra in [
            json!({"box_extras": {"b_endstop_state": 1, "box_button_state": 0}}),
            json!({"filament_switch_sensor filament_switch_sensor": {"filament_detected": false}}),
            json!({"filament_switch_sensor filament_switch_sensor": {"filament_detected": false},
                   "box_extras": {"b_endstop_state": 1, "box_button_state": 0}, "print_stats": {"state": "paused"}}),
        ] {
            let b = derive(&state(one_box(extra), &[]));
            let ext = b.slot(EXTERNAL_SLOT).unwrap();
            assert!(!slot_actions(&b, ext).load);
        }
    }

    #[test]
    fn external_spool_reads_not_loaded_unless_its_filament_is_at_the_toolhead() {
        // Slot 1B feeds the toolhead, so the external spool's saved filament is only what it will be once loaded.
        let b = derive(&state(one_box(json!({})), &[]));
        let ext = b.slot(EXTERNAL_SLOT).unwrap();
        assert!(external_idle(&b, ext));
        assert_eq!(overline(&b, ext, crate::data::i18n::Language::English), "External spool · not loaded");
        let mut v = one_box(json!({}));
        v["save_variables"]["variables"]["slot_sync"] = json!("slot16");
        let b = derive(&state(v, &[]));
        let ext = b.slot(EXTERNAL_SLOT).unwrap();
        assert!(!external_idle(&b, ext));
        assert_eq!(overline(&b, ext, crate::data::i18n::Language::English), "External spool · loaded");
        // Without a toolhead sensor reading it's shown as it was.
        let mut v = one_box(json!({}));
        v.as_object_mut().unwrap().remove("filament_switch_sensor filament_switch_sensor");
        v["save_variables"]["variables"]["slot_sync"] = json!("slot-1");
        let b = derive(&state(v, &[]));
        assert!(!external_idle(&b, b.slot(EXTERNAL_SLOT).unwrap()));
    }

    #[test]
    fn usb_box_and_no_box() {
        let mut v = one_box(json!({}));
        v.as_object_mut().unwrap().remove("multi_color_controller");
        let b = derive(&state(v, &[]));
        assert_eq!(cmd::load(&b, 2), "E_LOAD slot=2");
        assert_eq!(cmd::unload(&b, 2), "E_UNLOAD slot=2");
        assert_eq!(cmd::rfid(&b, 2), "RFID_READ SLOT=slot2");

        let none = json!({
            "webhooks": {"state": "ready"}, "print_stats": {"state": "standby"},
            "multi_color_controller": {}, "save_variables": {"variables": {"box_count": 0}},
            "filament_switch_sensor filament_switch_sensor": {"filament_detected": false}
        });
        let b = derive(&state(none, &[]));
        let ext = b.slot(EXTERNAL_SLOT).unwrap();
        // No Box: the toolhead sensor sees nothing, so Load only.
        assert_eq!(shown_buttons(&b, ext), Shown { load: true, unload: false, eject: false, cut: false });
        let a = slot_actions(&b, ext);
        assert!(a.load && !a.unload);
        assert_eq!(overline(&b, ext, crate::data::i18n::Language::English), "Not loaded");
        assert_eq!(cmd::unload(&b, EXTERNAL_SLOT), "UNLOAD_FILAMENT_CONTROL SLOT=16");
    }

    #[test]
    fn failed_flow_shows_the_error() {
        let mut s = state(
            one_box(
                json!({"multi_color_controller": {"task": {"current_queue": ["BOX_LOAD"], "current_step": "BOX_LOAD", "is_paused": true}, "operation": {"active_slot": "slot0"}}}),
            ),
            &[],
        );
        s.console = vec![
            "!! Code:QDE_004_001; Message:Old failure.".into(),
            "// Step BOX_LOAD failed. Pausing flow.".into(),
            "!! Code:QDE_004_006; Message:Extruder loading failure.".into(),
            "// Step BOX_LOAD failed. Pausing flow.".into(),
        ];
        let b = derive(&s);
        assert!(b.flow_paused && b.busy);
        assert_eq!(b.task_text.as_deref(), Some("Loading 1A failed"));
        assert_eq!(b.problems, vec!["Extruder loading failure. (QDE_004_006)".to_string()]);
        let raised =
            vec!["// Step BOX_LOAD failed. Pausing flow.".to_string(), "!! Communication timeout during homing".into()];
        assert_eq!(last_error(&raised), Some((None, "Communication timeout during homing".into())));
    }

    #[test]
    fn step_texts() {
        let p = state(
            one_box(
                json!({"extruder": {"target": 250.4}, "multi_color_controller": {"task": {"current_step": "BOX_HEAT"}, "operation": {"active_slot": "slot2"}}}),
            ),
            &[],
        );
        let t = task(&p.printer).unwrap();
        assert_eq!(task_text(&p.printer, &t, crate::data::i18n::Language::English), "Heating nozzle to 250 °C for 1C");
        assert_eq!(task_text(&p.printer, &t, crate::data::i18n::Language::Chinese), "正在为 1C 将喷嘴加热到 250 °C");
        let t = Task { step: Some("EXT_LOAD".into()), paused: false };
        assert_eq!(task_text(&p.printer, &t, crate::data::i18n::Language::English), "Loading the external spool");
        let t = Task { step: Some("WHATEVER".into()), paused: true };
        assert_eq!(task_text(&p.printer, &t, crate::data::i18n::Language::English), "Box step failed");
        assert_eq!(
            failed_step_text(&p.printer, "EXT_CUT", crate::data::i18n::Language::English),
            "Cutting filament failed"
        );
        assert_eq!(failed_step_text(&p.printer, "WHATEVER", crate::data::i18n::Language::English), "Step WHATEVER");
        assert_eq!(failed_step_text(&p.printer, "WHATEVER", crate::data::i18n::Language::Chinese), "步骤 WHATEVER");
        assert_eq!(failed_step_text(&p.printer, "", crate::data::i18n::Language::English), "Box step failed");
    }

    #[test]
    fn nozzle_reading_while_heating() {
        let heating = |extruder: Value, step: &str, paused: bool| {
            let task = json!({"current_step": step, "is_paused": paused});
            let status = json!({"extruder": extruder, "multi_color_controller": {"task": task}});
            derive(&state(one_box(status), &[])).nozzle_reading
        };
        let warm = json!({"temperature": 187.5, "target": 240.0});
        assert_eq!(heating(warm.clone(), "BOX_HEAT", false).as_deref(), Some("188 / 240 °C"));
        // The reading gives the target, so the step's text leaves it out.
        let task = json!({"current_step": "BOX_HEAT"});
        let status = json!({"extruder": warm.clone(), "multi_color_controller": {"task": task, "operation": {"active_slot": "slot2"}}});
        assert_eq!(derive(&state(one_box(status), &[])).task_text.as_deref(), Some("Heating nozzle for 1C"));
        assert_eq!(heating(warm.clone(), "EXT_HEAT", false).as_deref(), Some("188 / 240 °C"));
        assert_eq!(heating(json!({"temperature": 41.2, "target": 0.0}), "BOX_HEAT", false).as_deref(), Some("41 °C"));
        // Only a running heat step: other steps and a failed heat step show the step's text alone.
        assert_eq!(heating(warm.clone(), "BOX_LOAD", false), None);
        assert_eq!(heating(warm, "BOX_HEAT", true), None);
        assert_eq!(heating(json!({"target": 240.0}), "BOX_HEAT", false), None);
    }

    #[test]
    fn heat_commands_match_vo_ui() {
        // Timed heat needs Valve Oil's module and the command it takes over.
        assert!(!derive(&state(one_box(json!({})), &["BOX_START_DRYING"])).can_time_heat);
        let timed = one_box(json!({"vo_box_heat": {"end_times": [null]}}));
        assert!(!derive(&state(timed.clone(), &[])).can_time_heat);
        assert!(derive(&state(timed, &["BOX_START_DRYING"])).can_time_heat);
        assert_eq!(cmd::heat_for(1, 45.0, 4), "BOX_START_DRYING BOX=1 TEMP=45 TIME=4");
        assert_eq!(
            cmd::clear_time(2, "heater_generic heater_box2", 50.0),
            "BOX_STOP_DRYING BOX=2\nSET_HEATER_TEMPERATURE HEATER=heater_box2 TARGET=50"
        );
        assert_eq!(
            cmd::heater("heater_generic heater_box1", 50.0),
            "SET_HEATER_TEMPERATURE HEATER=heater_box1 TARGET=50"
        );
        assert_eq!(
            cmd::heater("heater_generic heater_box1", 0.0),
            "SET_HEATER_TEMPERATURE HEATER=heater_box1 TARGET=0"
        );
        assert_eq!(
            list_and(&["1A".into(), "1B".into(), "1C".into()], crate::data::i18n::Language::English),
            "1A, 1B, and 1C"
        );
        assert_eq!(
            list_and(&["1A".into(), "1B".into(), "1C".into()], crate::data::i18n::Language::Chinese),
            "1A、1B 和 1C"
        );
    }

    #[test]
    fn time_left_counts_up_to_the_minute() {
        let end = 1000.0 + 8.0 * 3600.0;
        let c = Climate {
            number: 1,
            humidity: None,
            temperature: Some(54.0),
            target: Some(55.0),
            heater: None,
            ends_at: Some(end),
        };
        assert_eq!(heat_left(Some(&c), 1000.0), Some(8.0 * 3600.0));
        assert_eq!(heat_left(Some(&c), 1000.0 + 30.0), Some(8.0 * 3600.0));
        assert_eq!(heat_left(Some(&c), 1000.0 + 61.0), Some(8.0 * 3600.0 - 60.0));
        assert_eq!(heat_left(Some(&c), end + 400.0), Some(0.0), "Ending until the printer says it ended");
        assert_eq!(heat_left(Some(&Climate { ends_at: None, ..c.clone() }), 1000.0), None, "holds until turned off");
        assert_eq!(heat_left(Some(&Climate { target: Some(0.0), ..c }), 1000.0), None, "off");
        assert_eq!(heat_left(None, 1000.0), None);
    }

    #[test]
    fn heater_limits() {
        let mut s = state(one_box(json!({})), &[]);
        s.printer.settings.insert("heater_generic heater_box1".into(), json!({"max_temp": 60.0}));
        let mut b = derive(&s);
        assert_eq!(heater_config_max(&s.printer, Some("heater_generic heater_box1")), 60.0);
        assert_eq!(heater_max(&b, 1, 60.0), 60.0);
        b.base.slots[0].box_max_temp = Some(45.0);
        b.base.slots[1].box_max_temp = Some(50.0);
        assert_eq!(heater_max(&b, 1, 60.0), 45.0);
        assert_eq!(heat_limiters(&b, 1).iter().map(|s| s.index).collect::<Vec<_>>(), vec![0]);
        assert_eq!(humidity_level(39.0), Humidity::Normal);
        assert_eq!(humidity_level(59.0), Humidity::SlightlyHigh);
        assert_eq!(humidity_level(60.0), Humidity::High);
    }
}
