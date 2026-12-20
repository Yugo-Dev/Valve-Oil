//! The Moonraker calls and Klipper commands the VO screen sends, each as VO UI sends it (the source is named on
//! each), so both UIs act the same.

use super::files::PrintChoice;
pub mod print;

use super::printer::Printer;
use serde_json::{json, Value};

/// A Moonraker method and its params.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub method: &'static str,
    pub params: Value,
}

impl Call {
    fn new(method: &'static str, params: Value) -> Call {
        Call { method, params }
    }

    /// `printer.gcode.script` with `script`, as VO UI's `runGcode`.
    pub fn gcode(script: String) -> Call {
        Call::new("printer.gcode.script", json!({ "script": script }))
    }
}

/// The top bar's Stop (`App.tsx`): `printer.emergency_stop`.
pub fn emergency_stop() -> Call {
    Call::new("printer.emergency_stop", Value::Null)
}

/// Pause, Resume, and Cancel (`screens/Home.tsx`): `client.print(action)`.
pub fn print(action: &'static str) -> Call {
    let method = match action {
        "pause" => "printer.print.pause",
        "resume" => "printer.print.resume",
        _ => "printer.print.cancel",
    };
    Call::new(method, Value::Null)
}

/// The power-loss resume's recorded layer (`state/power-loss.ts` `usePowerLossOffer`): QIDI's Moonraker's settings
/// table, `server.database.config.select`.
pub fn recorded_layer() -> Call {
    use super::power_loss::{RECORDED_LAYER_KEY, RECORDED_LAYER_SECTION};
    Call::new("server.database.config.select", json!({"section": RECORDED_LAYER_SECTION, "key": RECORDED_LAYER_KEY}))
}

/// The power-loss resume's Resume (`state/power-loss.ts` `resumePowerLoss`): `client.print('power_off_print')`.
pub fn power_off_print() -> Call {
    Call::new("printer.print.power_off_print", Value::Null)
}

/// The power-loss resume's Discard (`state/power-loss.ts` `discardPowerLoss`): the job marked cancelled.
pub fn discard_job(job_id: &str) -> Call {
    Call::new(
        "server.history.update.one_job_id",
        json!({"job_id": job_id, "update_fields": "status", "update_value": "cancelled"}),
    )
}

/// The probe Z offset notice's "I understand": Valve Oil's `VO_PROBE_OFFSET_ACKNOWLEDGE`, as VO UI and Fluidd send it.
pub fn probe_offset_acknowledge() -> Call {
    Call::gcode(crate::screens::probe_notice::ACKNOWLEDGE.into())
}

/// A Box slot's unload (`state/box-model.ts` `boxCommands.unload`): QIDI's controller unloads with
/// `UNLOAD_FILAMENT_CONTROL`, cold when Valve Oil can cut without heating and the print isn't paused, the external
/// spool's too; a USB Box with `E_UNLOAD`.
pub fn unload(p: &Printer, commands: &[String], slot: usize) -> Call {
    let controller = p.status.contains_key("multi_color_controller") || p.has("multi_color_controller");
    if !controller {
        return Call::gcode(format!("E_UNLOAD slot={slot}"));
    }
    let can_cold = commands.iter().any(|c| c == "VO_CUT_FILAMENT");
    let paused = p.text("print_stats", "state") == "paused";
    let cold = if can_cold && !paused { " COLD=1" } else { "" };
    Call::gcode(format!("UNLOAD_FILAMENT_CONTROL SLOT={slot}{cold}"))
}

/// A tool's source for the print (`state/box-model.ts` `boxCommands.mapTool`): a Box slot, or the external spool's
/// slot 16, which Valve Oil's print start prints from for that print with the Box off until it ends.
pub fn map_tool(tool: u32, slot: usize) -> String {
    format!("SAVE_VARIABLE VARIABLE=value_t{tool} VALUE=\"'slot{slot}'\"")
}

/// The Box tab's Use QIDI Box (`boxCommands.setting('enable_box', on)`), saved at once, for every later print.
pub fn use_box(on: bool) -> Call {
    Call::gcode(format!("SAVE_VARIABLE VARIABLE=enable_box VALUE={}", on as u8))
}

/// A slot's Spoolman spool (`components/spoolman/store.ts` `setSlotSpool`): Valve Oil's `VO_SPOOLMAN_SLOT`, with 0 for
/// none, then any lines that set the slot's filament from the spool.
pub fn slot_spool(slot: usize, spool: Option<u64>, filament: Option<&str>) -> Call {
    let give = format!("VO_SPOOLMAN_SLOT SLOT={slot} SPOOL={}", spool.unwrap_or(0));
    Call::gcode(match filament {
        Some(lines) => format!("{give}\n{lines}"),
        None => give,
    })
}

/// Moonraker's active spool (`store.ts` `setActiveSpool`): `server.spoolman.post_spool_id`, with no ID for none.
pub fn active_spool(spool: Option<u64>) -> Call {
    let params = match spool {
        Some(id) => json!({ "spool_id": id }),
        None => json!({}),
    };
    Call::new("server.spoolman.post_spool_id", params)
}

/// The filament left on a spool (`store.ts` `setSpoolWeight`): Spoolman's `PATCH /v1/spool/<id>` through Moonraker's
/// proxy.
pub fn spool_weight(id: u64, grams: u32) -> Call {
    let body = json!({ "remaining_weight": grams });
    Call::new("server.spoolman.proxy", super::spoolman::proxy("PATCH", &format!("/v1/spool/{id}"), Some(body)))
}

/// Fluidd's sort order for the spool list, which VO UI's Spool selection saves too (`useDbItem`).
pub fn spool_sort(order: &super::spoolman::SortOrder) -> Call {
    Call::new(
        "server.database.post_item",
        json!({"namespace": "fluidd", "key": "uiSettings.spoolman.selectionDialogSortOrder", "value": order.to_value()}),
    )
}

/// Dry's Start: Valve Oil's `VO_BED_DRY`, which prepares the printer and heats, and answers once heating has started.
pub fn bed_dry(temp: f64, hours: f64) -> Call {
    Call::gcode(format!("VO_BED_DRY TEMP={temp:.0} HOURS={}", super::bed_dry::hours_text(hours)))
}

/// Stop on Home while the bed dries: `VO_BED_DRY_STOP`.
pub fn bed_dry_stop() -> Call {
    Call::gcode("VO_BED_DRY_STOP".into())
}

/// Always quoted, so Klipper reads a name such as 1e5 or one with spaces as the text it is (`print-choice.ts`).
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `printChoiceCommand`: VO_PRINT_CHOICE for what `chosen` changes from `defaults`, or None when nothing changed.
pub fn print_choice(filename: &str, chosen: &PrintChoice, defaults: &PrintChoice) -> Option<String> {
    let mut words = Vec::new();
    if chosen.mesh != defaults.mesh {
        words.push(format!("MESH_PROFILE={}", quoted(&chosen.mesh)));
    }
    if let Some(on) = chosen.polar_cooler.filter(|on| Some(*on) != defaults.polar_cooler) {
        words.push(format!("POLAR_COOLER={}", on as u8));
    }
    (!words.is_empty()).then(|| format!("VO_PRINT_CHOICE FILE={} {}", quoted(filename), words.join(" ")))
}

/// `PRINT_CHOICE_CLEAR`: drops a choice whose print didn't start.
pub const PRINT_CHOICE_CLEAR: &str = "VO_PRINT_CHOICE CLEAR=1";

/// Start print (`PrintDialog`): `client.print('start', { filename })`.
pub fn print_start(filename: &str) -> Call {
    Call::new("printer.print.start", json!({ "filename": filename }))
}

/// Klipper stopped's restarts (`App.tsx` `KlippyStrip`): `printer.firmware_restart` and `printer.restart`.
pub fn firmware_restart() -> Call {
    Call::new("printer.firmware_restart", Value::Null)
}

pub fn restart_klipper() -> Call {
    Call::new("printer.restart", Value::Null)
}

/// A value saved to Moonraker's database, as VO UI's `postItem` saves it.
pub fn post_item(namespace: &str, key: &str, value: Value) -> Call {
    Call::new("server.database.post_item", json!({ "namespace": namespace, "key": key, "value": value }))
}

/// The printer's name (`components/settings/General.tsx`): Fluidd's `general.instanceName`, trimmed.
pub fn printer_name(name: &str) -> Call {
    post_item("fluidd", "uiSettings.general.instanceName", json!(name.trim()))
}

/// The accent (`state/identity.ts` `useAccentColor`): `identity.color` in `valve_oil_ui`, as `#rrggbb`.
pub fn accent(rgb: u32) -> Call {
    post_item("valve_oil_ui", "identity.color", json!(format!("#{rgb:06x}")))
}

/// The VO screen's brightness and sleep (`state/vo-screen-settings.ts`): whole percent from 50 to 100, and minutes.
pub fn screen_brightness(percent: f64) -> Call {
    post_item("valve_oil_ui", "vo_screen.brightness", json!(percent.round().clamp(50.0, 100.0) as u32))
}

pub fn screen_language(language: crate::data::i18n::Language) -> Call {
    post_item("valve_oil_ui", "vo_screen.language", json!(language.id()))
}

/// The spool tag format last written (`state/box.ts` `useTagFormat`), which the next write starts on.
pub fn tag_format(format: crate::data::box_model::TagFormat) -> Call {
    post_item("valve_oil_ui", "box.tag_format", json!(format.id()))
}

pub fn screen_sleep(minutes: u32) -> Call {
    post_item("valve_oil_ui", "vo_screen.sleep_minutes", json!(minutes))
}

pub fn screen_sleep_during_print(enabled: bool) -> Call {
    post_item("valve_oil_ui", "vo_screen.sleep_during_print", json!(enabled))
}

/// Settings → Printer's Motors off when idle (`state/vo-settings.ts` `voSettingCommand`), in minutes, 0 for never.
pub fn motors_off_minutes(minutes: u32) -> Call {
    Call::gcode(format!("SAVE_VARIABLE VARIABLE=vo_motors_off_minutes VALUE={minutes}"))
}

/// Settings → Printer's auxiliary fan speed while the chamber heats (`voSettingCommand`), in %, 0 for off.
pub fn chamber_heat_aux_fan(speed: u32) -> Call {
    Call::gcode(format!("SAVE_VARIABLE VARIABLE=vo_chamber_heat_aux_fan VALUE={speed}"))
}

/// A switch in Settings → Printer (`voSettingCommand`): 1 or 0.
pub fn vo_switch(name: &str, on: bool) -> Call {
    Call::gcode(format!("SAVE_VARIABLE VARIABLE={name} VALUE={}", u8::from(on)))
}

/// A number in Settings → Printer (`voSettingCommand`), written as VO UI's `gcodeNumber` writes it.
pub fn vo_number(name: &str, value: f64) -> Call {
    Call::gcode(format!("SAVE_VARIABLE VARIABLE={name} VALUE={}", super::gcode::number(value)))
}

/// Quiet hours' start and end hours, saved together (`voWindowCommand`).
pub fn quiet_hours_window([start, end]: [u32; 2]) -> Call {
    Call::gcode(format!(
        "SAVE_VARIABLE VARIABLE=vo_quiet_hours_start VALUE={start}\nSAVE_VARIABLE VARIABLE=vo_quiet_hours_end VALUE={end}"
    ))
}

/// A choice in Settings → Printer (`voSettingCommand`), saved quoted.
pub fn vo_choice(name: &str, value: &str) -> Call {
    let value = value.replace('\\', "\\\\").replace('"', "\\\"");
    Call::gcode(format!("SAVE_VARIABLE VARIABLE={name} VALUE='\"{value}\"'"))
}

/// Settings → Printer's bed mesh area or probe points (`meshGridCommand`): an X and a Y, or None to go back to
/// printer.cfg's.
pub fn mesh_grid(field: crate::data::mesh_grid::Field, value: Option<[f64; 2]>) -> Call {
    let name = field.variable();
    Call::gcode(match value {
        Some([x, y]) => {
            format!(
                "SAVE_VARIABLE VARIABLE={name} VALUE=[{},{}]",
                crate::data::gcode::number(x),
                crate::data::gcode::number(y)
            )
        }
        None => format!("SAVE_VARIABLE VARIABLE={name} VALUE=None"),
    })
}

/// What a Box slot runout does (`vo_box_runout`, a choice in VO UI's Settings → Printer).
pub fn box_runout(mode: crate::data::box_model::RunoutMode) -> Call {
    vo_choice("vo_box_runout", mode.id())
}

/// The load alert's Play (`PrinterSettings.tsx` `Choice`): the tune chosen, once.
pub fn load_alert_test(tune: &str) -> Call {
    Call::gcode(format!("VO_LOAD_ALERT_TEST TUNE={tune}"))
}

/// One timelapse setting (`components/settings/Timelapse.tsx` `save`).
pub fn timelapse_setting(key: &str, value: Value) -> Call {
    let mut params = serde_json::Map::new();
    params.insert(key.to_string(), value);
    Call::new("machine.timelapse.post_settings", Value::Object(params))
}

/// The webcams for the timelapse's camera (`components/settings/Cameras.tsx` `useWebcams`).
pub fn webcams() -> Call {
    Call::new("server.webcams.list", Value::Null)
}

pub fn screensaver(saver: crate::data::system::Saver) -> Call {
    post_item("valve_oil_ui", "vo_screen.screensaver", json!(saver.id()))
}

pub fn caselight_sleep(enabled: bool) -> Call {
    post_item("valve_oil_ui", "vo_screen.caselight_sleep", json!(enabled))
}

/// Persists whether standby turned the case light off so restarts and reconnects still restore it.
pub fn caselight_slept(slept: bool) -> Call {
    post_item("valve_oil_ui", "vo_screen_caselight_slept", json!(slept))
}

pub fn rgb_sleep(enabled: bool) -> Call {
    post_item("valve_oil_ui", "vo_screen.rgb_sleep", json!(enabled))
}

/// Persists whether standby turned the RGB light off, as [`caselight_slept`] does for the case light.
pub fn rgb_slept(slept: bool) -> Call {
    post_item("valve_oil_ui", "vo_screen_rgb_slept", json!(slept))
}

pub fn set_pin(pin: &str, value: f64) -> Call {
    Call::gcode(format!("SET_PIN PIN={pin} VALUE={value}"))
}

#[cfg(test)]
mod tests {
    use super::super::qbox::EXTERNAL_SLOT;
    use super::*;

    #[test]
    fn print_setup_matches_vo_ui() {
        assert_eq!(map_tool(1, 2), "SAVE_VARIABLE VARIABLE=value_t1 VALUE=\"'slot2'\"");
        assert_eq!(map_tool(0, EXTERNAL_SLOT), "SAVE_VARIABLE VARIABLE=value_t0 VALUE=\"'slot16'\"");
        assert_eq!(use_box(true), Call::gcode("SAVE_VARIABLE VARIABLE=enable_box VALUE=1".into()));
        assert_eq!(use_box(false), Call::gcode("SAVE_VARIABLE VARIABLE=enable_box VALUE=0".into()));
        let defaults = PrintChoice { mesh: String::new(), polar_cooler: Some(true) };
        assert_eq!(print_choice("a.gcode", &defaults, &defaults), None, "nothing changed sends nothing");
        let chosen = PrintChoice { mesh: "default".into(), polar_cooler: Some(false) };
        assert_eq!(
            print_choice(r#"sub/my "part".gcode"#, &chosen, &defaults).as_deref(),
            Some(r#"VO_PRINT_CHOICE FILE="sub/my \"part\".gcode" MESH_PROFILE="default" POLAR_COOLER=0"#)
        );
        let fresh = PrintChoice { mesh: String::new(), polar_cooler: None };
        let saved = PrintChoice { mesh: "1e5".into(), polar_cooler: None };
        assert_eq!(
            print_choice("a.gcode", &fresh, &saved).as_deref(),
            Some(r#"VO_PRINT_CHOICE FILE="a.gcode" MESH_PROFILE="""#)
        );
        assert_eq!(print_start("a.gcode").params, json!({"filename": "a.gcode"}));
        assert_eq!(print_start("a.gcode").method, "printer.print.start");
    }

    #[test]
    fn bed_dry_commands() {
        assert_eq!(bed_dry(70.0, 12.0), Call::gcode("VO_BED_DRY TEMP=70 HOURS=12".into()));
        assert_eq!(bed_dry(85.0, 8.5), Call::gcode("VO_BED_DRY TEMP=85 HOURS=8.5".into()));
        assert_eq!(bed_dry_stop(), Call::gcode("VO_BED_DRY_STOP".into()));
    }

    #[test]
    fn power_loss_resume_matches_vo_ui() {
        assert_eq!(
            recorded_layer(),
            Call::new("server.database.config.select", json!({"section": "print_state", "key": "current_layer"}))
        );
        assert_eq!(power_off_print(), Call::new("printer.print.power_off_print", Value::Null));
        assert_eq!(
            discard_job("0000A3"),
            Call::new(
                "server.history.update.one_job_id",
                json!({"job_id": "0000A3", "update_fields": "status", "update_value": "cancelled"})
            )
        );
    }

    #[test]
    fn settings_match_vo_ui() {
        assert_eq!(
            printer_name(" Garage Max "),
            Call::new(
                "server.database.post_item",
                json!({"namespace": "fluidd", "key": "uiSettings.general.instanceName", "value": "Garage Max"})
            )
        );
        assert_eq!(accent(0x30a6a6).params["value"], json!("#30a6a6"));
        assert_eq!(accent(0x30a6a6).params["key"], json!("identity.color"));
        assert_eq!(screen_brightness(20.0).params["value"], json!(50));
        assert_eq!(
            screen_language(crate::data::i18n::Language::Russian).params,
            json!({"namespace": "valve_oil_ui", "key": "vo_screen.language", "value": "ru"})
        );
        assert_eq!(
            screen_language(crate::data::i18n::Language::English).params,
            json!({"namespace": "valve_oil_ui", "key": "vo_screen.language", "value": "en"})
        );
        assert_eq!(
            screen_sleep(30).params,
            json!({"namespace": "valve_oil_ui", "key": "vo_screen.sleep_minutes", "value": 30})
        );
        assert_eq!(motors_off_minutes(30), Call::gcode("SAVE_VARIABLE VARIABLE=vo_motors_off_minutes VALUE=30".into()));
        assert_eq!(motors_off_minutes(0), Call::gcode("SAVE_VARIABLE VARIABLE=vo_motors_off_minutes VALUE=0".into()));
        assert_eq!(
            chamber_heat_aux_fan(75),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_chamber_heat_aux_fan VALUE=75".into())
        );
        assert_eq!(
            vo_switch("vo_load_alert_light", false),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_load_alert_light VALUE=0".into())
        );
        assert_eq!(
            vo_choice("vo_load_alert_tune", "robot"),
            Call::gcode(r#"SAVE_VARIABLE VARIABLE=vo_load_alert_tune VALUE='"robot"'"#.into())
        );
        assert_eq!(vo_choice("x", r#"a"b\"#), Call::gcode(r#"SAVE_VARIABLE VARIABLE=x VALUE='"a\"b\\"'"#.into()));
        // Quiet hours (`voSettingCommand` and `voWindowCommand`).
        assert_eq!(
            vo_switch("vo_quiet_hours", true),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_quiet_hours VALUE=1".into())
        );
        assert_eq!(
            vo_number("vo_quiet_hours_speed", 80.0),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_quiet_hours_speed VALUE=80".into())
        );
        assert_eq!(
            vo_number("vo_quiet_hours_exhaust", 0.0),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_quiet_hours_exhaust VALUE=0".into())
        );
        assert_eq!(
            quiet_hours_window([23, 6]),
            Call::gcode(
                "SAVE_VARIABLE VARIABLE=vo_quiet_hours_start VALUE=23\nSAVE_VARIABLE VARIABLE=vo_quiet_hours_end VALUE=6"
                    .into()
            )
        );
        for (mode, saved) in [
            (crate::data::box_model::RunoutMode::Pause, r#"SAVE_VARIABLE VARIABLE=vo_box_runout VALUE='"pause"'"#),
            (crate::data::box_model::RunoutMode::Type, r#"SAVE_VARIABLE VARIABLE=vo_box_runout VALUE='"type"'"#),
            (
                crate::data::box_model::RunoutMode::TypeColor,
                r#"SAVE_VARIABLE VARIABLE=vo_box_runout VALUE='"type_color"'"#,
            ),
        ] {
            assert_eq!(box_runout(mode), Call::gcode(saved.into()), "{mode:?}");
        }
        use crate::data::mesh_grid::Field;
        assert_eq!(
            mesh_grid(Field::Min, Some([30.0, 20.5])),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_bed_mesh_min VALUE=[30,20.5]".into())
        );
        assert_eq!(
            mesh_grid(Field::Count, Some([11.0, 9.0])),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_bed_mesh_probe_count VALUE=[11,9]".into())
        );
        assert_eq!(
            mesh_grid(Field::Max, None),
            Call::gcode("SAVE_VARIABLE VARIABLE=vo_bed_mesh_max VALUE=None".into())
        );
        assert_eq!(load_alert_test("chime"), Call::gcode("VO_LOAD_ALERT_TEST TUNE=chime".into()));
        assert_eq!(
            timelapse_setting("park_time", json!(0.5)),
            Call::new("machine.timelapse.post_settings", json!({"park_time": 0.5}))
        );
        assert_eq!(webcams().method, "server.webcams.list");
        assert_eq!(firmware_restart().method, "printer.firmware_restart");
        assert_eq!(restart_klipper().method, "printer.restart");
    }

    #[test]
    fn screen_language_round_trips_through_the_saved_value() {
        for language in [
            crate::data::i18n::Language::Hungarian,
            crate::data::i18n::Language::Russian,
            crate::data::i18n::Language::Chinese,
            crate::data::i18n::Language::English,
        ] {
            let call = screen_language(language);
            assert_eq!(call.method, "server.database.post_item");
            assert_eq!(call.params["namespace"], "valve_oil_ui");
            assert_eq!(call.params["key"], "vo_screen.language");
            let prefs =
                crate::data::system::ScreenPrefs::from_value(&json!({"language": call.params["value"].clone()}));
            assert_eq!(prefs.language, language);
        }
    }

    #[test]
    fn unload_matches_vo_ui() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["multi_color_controller", "print_stats"]}));
        let cut = vec!["VO_CUT_FILAMENT".to_string()];
        assert_eq!(unload(&p, &cut, 1), Call::gcode("UNLOAD_FILAMENT_CONTROL SLOT=1 COLD=1".into()));
        assert_eq!(unload(&p, &cut, EXTERNAL_SLOT), Call::gcode("UNLOAD_FILAMENT_CONTROL SLOT=16 COLD=1".into()));
        assert_eq!(unload(&p, &[], 1), Call::gcode("UNLOAD_FILAMENT_CONTROL SLOT=1".into()));
        p.merge(&json!({"print_stats": {"state": "paused"}}));
        assert_eq!(unload(&p, &cut, 1), Call::gcode("UNLOAD_FILAMENT_CONTROL SLOT=1".into()));
        let usb = Printer::default();
        assert_eq!(unload(&usb, &cut, 2), Call::gcode("E_UNLOAD slot=2".into()));
    }

    #[test]
    fn spoolman_matches_vo_ui() {
        assert_eq!(slot_spool(1, Some(3), None), Call::gcode("VO_SPOOLMAN_SLOT SLOT=1 SPOOL=3".into()));
        assert_eq!(slot_spool(16, None, None), Call::gcode("VO_SPOOLMAN_SLOT SLOT=16 SPOOL=0".into()));
        assert_eq!(
            slot_spool(1, Some(3), Some("SAVE_VARIABLE VARIABLE=color_slot1 VALUE=\"['1E88E5']\"")),
            Call::gcode(
                "VO_SPOOLMAN_SLOT SLOT=1 SPOOL=3\nSAVE_VARIABLE VARIABLE=color_slot1 VALUE=\"['1E88E5']\"".into()
            )
        );
        assert_eq!(active_spool(Some(3)), Call::new("server.spoolman.post_spool_id", json!({"spool_id": 3})));
        assert_eq!(active_spool(None), Call::new("server.spoolman.post_spool_id", json!({})));
        assert_eq!(
            spool_weight(3, 380),
            Call::new(
                "server.spoolman.proxy",
                json!({"request_method": "PATCH", "path": "/v1/spool/3", "use_v2_response": true,
                       "body": {"remaining_weight": 380}})
            )
        );
        let order = super::super::spoolman::SortOrder { key: "id".into(), desc: true };
        assert_eq!(spool_sort(&order).params["value"], json!({"key": "id", "desc": true}));
    }

    #[test]
    fn print_controls() {
        assert_eq!(print("pause").method, "printer.print.pause");
        assert_eq!(print("resume").method, "printer.print.resume");
        assert_eq!(print("cancel").method, "printer.print.cancel");
        assert_eq!(emergency_stop().method, "printer.emergency_stop");
    }
}
