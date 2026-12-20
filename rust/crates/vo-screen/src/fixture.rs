//! States from JSON files, for drawing a screen without a printer (`vo-screen render`) and for tests. The file holds
//! what Moonraker would have said:
//!
//! ```json
//! {
//!   "now": 1796900000,
//!   "view": {"tab": "home", "dialog": null, "control": {"tab": "heat", "keypad": {"heater": "extruder", "entry": "2"}}},
//!   "objects": ["extruder", "heater_bed", "..."],
//!   "status": {"extruder": {"temperature": 41.2, "target": 0}, "webhooks": {"state": "ready"}},
//!   "temperature_store": {"extruder": {"temperatures": [], "targets": []}},
//!   "settings": {"extruder": {"filament_diameter": 1.75}},
//!   "identity": {"name": "", "model": "QIDI Max 4", "color": null, "icon": null},
//!   "confirm_estop": false,
//!   "twelve_hour": false,
//!   "presets": [{"name": "PLA", "values": {"extruder": {"value": 220, "type": "heater", "active": true}}}],
//!   "history": {"jobs": [{"filename": "a.gcode", "status": "completed", "end_time": 0, "metadata": {}}]},
//!   "recorded_layer": 32,
//!   "metadata": {"a.gcode": {"estimated_time": 9000, "thumbnails": []}},
//!   "thumbnails": {"a.gcode": "thumbs/a.png"},
//!   "spoolman": true,
//!   "timelapse": {"enabled": true, "mode": "layermacro", "camera": "", "blockedsettings": []},
//!   "webcams": [{"name": "Chamber", "uid": "1b2c", "enabled": true}],
//!   "spool": {"id": 1, "remaining_weight": 412, "initial_weight": 1000},
//!   "commands": ["VO_CUT_FILAMENT", "BOX_START_DRYING"],
//!   "filament_database": {"QIDI PLA Matte": {"filament_id": "QFA02", "type": "PLA", "filament_vendor": "QIDI"}},
//!   "console": ["!! Code:QDE_004_006; Message:Extruder loading failure."],
//!   "vo_status": {"schema": 1, "release": {"installed": "26.12.06.1"}},
//!   "wifi": {"adapter": true, "scan": {"state": "done", "networks": []}},
//!   "vo_screen": {"brightness": 85, "sleep_minutes": 10, "screensaver": "clock"},
//!   "versions": {"klipper": "v0.13.0", "moonraker": "v0.9.3", "hostname": "max4"},
//!   "time_zone": {"zone": "America/Chicago", "source": "lookup", "zones": ["America/Chicago", "Etc/UTC"]}
//! }
//! ```
//!
//! Dry goes in `view.dry` (see `screens::dry::from_fixture`), and its empty-bed question is `view.dialog` `dry_bed`.
//!
//! The Box tab's page goes in `view.box`: `{"selected": 1, "page": "edit", "slot": 1}`,
//! `{"page": "heater", "box": 1, "temp": 45, "hours": 4}`, or `{"page": "spool", "slot": 1}` (see
//! `screens::qbox::view_from_json`). Spoolman's spools go in `spoolman_spools`, as its API gives them, and Fluidd's
//! Spoolman settings in `spoolman_settings`.
//!
//! The probe Z offset notice shows from `status.vo_probe_offset_notice`, and `view.probe_notice` sets its
//! acknowledgement (`"sending"`, or `{"error": "..."}` for a refusal).
//!
//! `view` may also hold Settings' `pane` (`screen`, `updates`, `network`, `printer`, `about`), Printer's Timelapse page
//! (`timelapse`: `{"group": "parking", "top": 2}`), Settings → Screen's scroll position (`screen`: `{"scroll": 40}`),
//! a list open over Printer or Timelapse (`choose`: `tune`, `camera`, or `park_position`), About's Time zone page
//! (`time_zone`: `{"region": "America", "top": 32}`), an `edit` on the keyboard
//! (`{"what": "name"}` or `{"what": "password", "ssid": "..."}`, with `text`, `show`, and `message`), an `ask`
//! (`update_now`, `uninstall`, `usb_install`), and `standby`. As JSON, the fields above look like:
//!
//! ```json
//! {"view": {"tab": "settings", "pane": "network", "edit": {"what": "password", "ssid": "Guest", "text": "abc"}}}
//! ```
//!
//! Settings → Calibration → Bed screws goes in `view.bed_screws` (see `screens::bed_screws::from_fixture`), and its
//! questions are `view.dialog` `bed_screws_check` and `bed_screws_by_hand`.
//!
//! Thumbnail paths are relative to the file; an `.svg` thumbnail is drawn as a PNG one would be. The screensavers'
//! data goes in `saver` (see [`load_saver`]), and Settings' screensaver page opens with `view.picker`.

use crate::data::job::{FileMeta, PastJob};
use crate::data::state::{Spool, SpoolList, State, Thumb};
use crate::data::thumbs;
use crate::screens::files::{FilesView, Layout};
use crate::screens::print_flow::{Knob, Overlay, Page, PauseDraft, Pending, PrintView, SlipPage};
use crate::screens::print_setup::{self, Setup};
use crate::screens::{Dialog, Tab, View};
use crate::ui::toast::{Toast, Tone};
use serde_json::Value;
use std::path::Path;
use std::time::Instant;

pub fn load(path: &Path) -> Result<(State, View), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    Ok(from_value(&v, dir))
}

pub fn from_value(v: &Value, dir: &Path) -> (State, View) {
    let mut s = State {
        connected: v["connected"].as_bool().unwrap_or(true),
        now: v["now"].as_f64().unwrap_or_else(crate::data::format::now),
        ..State::default()
    };
    s.printer.set_objects(&serde_json::json!({ "objects": v["objects"] }));
    s.printer.merge(&v["status"]);
    if let Some(settings) = v["settings"].as_object() {
        s.printer.settings = settings.clone();
    }
    s.printer.load_temperature_store(&v["temperature_store"]);
    let id = &v["identity"];
    s.identity.name = id["name"].as_str().unwrap_or("").to_string();
    s.identity.model = id["model"].as_str().unwrap_or("").to_string();
    s.set_identity(id);
    s.confirm_estop = v["confirm_estop"].as_bool().unwrap_or(false);
    s.twelve_hour = v["twelve_hour"].as_bool().unwrap_or(false);
    s.presets = crate::data::control::Preset::list(&v["presets"]);
    s.last_job = PastJob::from_history(&v["history"]);
    // `recorded_layer`: QIDI's `print_state.current_layer` for the newest job, which offers its power-loss resume.
    if let (Some(job), Some(layer)) = (&s.last_job, v["recorded_layer"].as_i64()) {
        s.power_loss.layer = Some((job.job_id.clone(), Some(layer)));
    }
    if let Some(meta) = v["metadata"].as_object() {
        for (name, m) in meta {
            s.meta.insert(name.clone(), FileMeta::parse(name, m));
        }
    }
    if let Some(thumbs) = v["thumbnails"].as_object() {
        for (name, p) in thumbs {
            if let Some(decoded) = p.as_str().and_then(|p| thumbs::decode_file(&dir.join(p))) {
                s.thumbs.insert(name.clone(), Thumb::from(decoded));
            }
        }
    }
    load_saver(&mut s, &v["saver"], dir);
    s.spoolman = v["spoolman"].as_bool().unwrap_or(false);
    // moonraker-timelapse's settings, as `machine.timelapse.get_settings` answers, and `server.webcams.list`'s webcams.
    if v["timelapse"].is_object() {
        s.timelapse.present = true;
        s.timelapse.set(&v["timelapse"]);
    }
    s.timelapse.failed = v["timelapse_failed"].as_bool().unwrap_or(false);
    s.timelapse.set_cameras(&serde_json::json!({ "webcams": v["webcams"] }));
    s.spool = v["spool"].as_object().map(|o| Spool {
        id: o.get("id").and_then(Value::as_u64).unwrap_or(0),
        remaining_weight: o.get("remaining_weight").and_then(Value::as_f64),
        initial_weight: o.get("initial_weight").and_then(Value::as_f64),
        ..Spool::default()
    });
    // `spoolman_spools`: Spoolman's spools as its API gives them, for the slots `vo_spoolman` names and the spool page's
    // list; `spool_list` is `"loading"` or `{"error": "..."}` for a list that hasn't come.
    let spools: Vec<Spool> = v["spoolman_spools"].as_array().into_iter().flatten().filter_map(Spool::parse).collect();
    if let Some(ss) = crate::data::spoolman::slot_spools(&s.printer) {
        for sp in spools.iter().filter(|sp| ss.spools.values().any(|id| *id == sp.id)) {
            s.slot_spools.insert(sp.id, sp.clone());
        }
    }
    if v["view"]["box"]["page"] == "spool" {
        s.spool_list = match &v["spool_list"] {
            Value::String(l) if l == "loading" => SpoolList::Loading,
            Value::Object(o) => SpoolList::Failed(o.get("error").and_then(Value::as_str).unwrap_or("").to_string()),
            _ => SpoolList::Loaded(spools.iter().filter(|sp| !sp.archived).cloned().collect()),
        };
    }
    s.spool_sort = crate::data::spoolman::SortOrder::from_value(&v["spoolman_settings"]["selectionDialogSortOrder"]);
    s.spool_warn = crate::data::spoolman::Warn::from_value(&v["spoolman_settings"]);
    s.commands = v["commands"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_uppercase).collect())
        .unwrap_or_default();
    if !v["filament_database"].is_null() {
        s.set_filament_db(crate::data::filaments::parse_database(&v["filament_database"].to_string()));
    }
    s.console = v["console"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();
    let tab = match v["view"]["tab"].as_str().unwrap_or("home") {
        "files" => Tab::Files,
        "box" => Tab::Box,
        "control" => Tab::Control,
        "settings" => Tab::Settings,
        _ => Tab::Home,
    };
    let dialog = match v["view"]["dialog"].as_str() {
        Some("estop") => Some(Dialog::Estop),
        Some("cancel") => Some(Dialog::Cancel),
        Some("resume_print") => Some(Dialog::ResumePrint),
        Some("discard_print") => Some(Dialog::DiscardPrint),
        Some("dry_bed") => Some(Dialog::DryBed),
        Some("bed_screws_check") => Some(Dialog::BedScrews(crate::screens::bed_screws::Ask::Check)),
        _ => None,
    };
    let (files, setup) = files_fixture(&mut s, v, dir);
    let qbox = crate::screens::qbox::view_from_json(&v["view"]["box"], &s);
    let control = crate::screens::control::from_fixture(&v["view"]["control"]);
    s.system = crate::data::system::System::from_fixture(v);
    let mut settings = crate::screens::settings::Local::from_fixture(&v["view"]);
    // `view.calibration.reports`: console lines the running step has printed, which its drawing follows.
    if let Some(step) = settings.calibration.running() {
        if step == crate::screens::calibration::Step::Bed {
            settings.motion = crate::screens::calibration::Motion::bed(&s.printer);
        }
        let now = Instant::now();
        for line in v["view"]["calibration"]["reports"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            settings.motion.report(step, line, now);
        }
        settings.motion.tick(now, true);
    }
    let standby = v["view"]["standby"].as_bool().unwrap_or(false);
    // `view.toast`: `{"text": "...", "tone": "ok" | "error"}`.
    let toast = v["view"]["toast"]["text"].as_str().map(|text| {
        let tone = if v["view"]["toast"]["tone"] == "error" { Tone::Error } else { Tone::Ok };
        Toast::new(text, tone, Instant::now())
    });
    let print = print_view(&v["view"]["print"]);
    let preheat = crate::screens::preheat::from_fixture(&v["view"]["preheat"], &s);
    let dry = crate::screens::dry::from_fixture(&v["view"]["dry"], &s);
    let mut s = s;
    if settings.picker || (tab == Tab::Settings && settings.pane == crate::screens::settings::Pane::Screen) {
        let r = crate::ui::frame::Renderer::new();
        let look = crate::screens::Look::new(&s.identity);
        let previews = crate::screens::settings::saver::previews(&mut s, &look, &r.fonts, &r.icons);
        s.saver.previews = previews;
    }
    // `view.probe_notice`: `"sending"` or `{"error": "..."}`, the probe Z offset notice's acknowledgement.
    let probe_notice = match &v["view"]["probe_notice"] {
        Value::String(s) if s == "sending" => crate::screens::probe_notice::Ack::Sending,
        n => match n["error"].as_str() {
            Some(e) => crate::screens::probe_notice::Ack::Failed(e.to_string()),
            None => crate::screens::probe_notice::Ack::Idle,
        },
    };
    (s, View { tab, dialog, files, setup, print, qbox, control, preheat, dry, settings, standby, toast, probe_notice })
}

/// Files and the print setup: `files` holds the folder as `server.files.get_directory` answers (with its `path`)
/// and the bed mesh `profiles`; results come from `history`, metadata from `metadata`, and pictures from
/// `thumbnails`. `view.files` is `{path, layout: "grid" | "list", sort: "newest" | "name" | "time", scroll,
/// sorting}`, and `view.setup` is `{filename, from, mapping: {"0": 1}, mesh, polar_cooler, choosing_mesh, starting,
/// error, scroll}`; without a mapping the slots are matched as the print setup matches them.
fn files_fixture(s: &mut State, v: &Value, dir: &Path) -> (FilesView, Option<Setup>) {
    use crate::data::files::{self, Sort};
    let f = &v["files"];
    if f["listing"].is_object() {
        let path = f["listing"]["path"].as_str().unwrap_or("");
        s.files.listing = Some(files::parse_listing(path, &f["listing"]));
    }
    s.files.error = f["error"].as_str().filter(|e| !e.is_empty()).map(String::from);
    s.files.history =
        v["history"]["jobs"].as_array().into_iter().flatten().filter_map(files::PastPrint::parse).collect();
    if let Some(meta) = v["metadata"].as_object() {
        for (name, m) in meta {
            s.files.meta.insert(name.clone(), Some(FileMeta::parse(name, m)));
        }
    }
    s.files.profiles = f["profiles"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect());
    if let Some(thumbs) = v["thumbnails"].as_object() {
        for (name, p) in thumbs {
            for size in [crate::screens::files::GRID_THUMB, crate::screens::files::LIST_THUMB, print_setup::THUMB] {
                if let Some(img) = p.as_str().and_then(|p| files::decode_thumb(&dir.join(p), size)) {
                    s.files.thumbs.insert((name.clone(), size), std::rc::Rc::new(img));
                }
            }
        }
    }
    let fv = &v["view"]["files"];
    let view = FilesView {
        tab: match fv["tab"].as_str() {
            Some("folders") => crate::screens::files::FilesTab::Folders,
            Some("usb") => crate::screens::files::FilesTab::Usb,
            _ => crate::screens::files::FilesTab::Files,
        },
        path: fv["path"].as_str().unwrap_or("").to_string(),
        layout: if fv["layout"].as_str() == Some("list") { Layout::List } else { Layout::Grid },
        sort: match fv["sort"].as_str() {
            Some("name") => Sort::Name,
            Some("time") => Sort::Time,
            _ => Sort::Newest,
        },
        scroll: fv["scroll"].as_f64().unwrap_or(0.0) as f32,
        sorting: fv["sorting"].as_bool().unwrap_or(false),
    };
    s.files.sort(view.sort);
    let sv = &v["view"]["setup"];
    let setup = sv["filename"].as_str().map(|name| {
        let mut setup = Setup::new(name);
        setup.from = if sv["from"].as_str() == Some("home") { Tab::Home } else { Tab::Files };
        match sv["mapping"].as_object() {
            Some(m) => {
                for (tool, slot) in m {
                    if let (Ok(tool), Some(slot)) = (tool.parse(), slot.as_u64()) {
                        setup.mapping.insert(tool, slot as usize);
                    }
                }
            }
            None => {
                let b = crate::data::qbox::derive(&s.printer);
                if let Some(meta) = s.files.meta(name).filter(|_| b.box_count > 0) {
                    setup.mapping = files::match_slots(&files::file_tools(meta).0, &b.slots);
                }
            }
        }
        setup.matched = true;
        setup.mesh = sv["mesh"].as_str().map(String::from);
        setup.polar_cooler = sv["polar_cooler"].as_bool();
        setup.choosing_mesh = sv["choosing_mesh"].as_bool().unwrap_or(false);
        setup.starting = sv["starting"].as_bool().unwrap_or(false);
        setup.error = sv["error"].as_str().map(String::from);
        setup.scroll = sv["scroll"].as_f64().unwrap_or(0.0) as f32;
        setup
    });
    (view, setup)
}

/// The print screens' view: `{"page": "tune"|"objects", "overlay": "temps"|"leave_out NAME"|"keypad OBJECT ENTRY"|
/// "pause_at_layer", "z_step": 0, "pending": {"speed": 105}}` (pending knobs: `speed`, `flow`, `z_offset`, or a
/// heater or fan object).
fn print_view(v: &Value) -> PrintView {
    let page = match v["page"].as_str() {
        Some("tune") => Page::Tune,
        Some("objects") => Page::Objects,
        _ => Page::Main,
    };
    let overlay = v["overlay"].as_str().and_then(|o| {
        let (kind, rest) = o.split_once(' ').unwrap_or((o, ""));
        Some(match kind {
            "temps" => Overlay::Temps,
            "leave_out" => Overlay::LeaveOut(rest.to_string()),
            "keypad" => {
                let (heater, entry) = rest.rsplit_once(' ').unwrap_or((rest, ""));
                Overlay::Keypad { heater: heater.to_string(), entry: entry.to_string(), refused: false }
            }
            "pause_at_layer" => Overlay::PauseAtLayer(PauseDraft {
                next: false,
                next_call: "PAUSE".into(),
                at: true,
                at_call: "PAUSE".into(),
                layer: v["layer"].as_u64().unwrap_or(1) as u32,
            }),
            _ => return None,
        })
    });
    let pending = v["pending"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, value)| {
                    let knob = match k.as_str() {
                        "speed" => Knob::Speed,
                        "flow" => Knob::Flow,
                        "z_offset" => Knob::ZOffset,
                        "pressure_advance" => Knob::PressureAdvance,
                        o if o.starts_with("fan") => Knob::Fan(o.to_string()),
                        o => Knob::Heater(o.to_string()),
                    };
                    Some(Pending {
                        knob,
                        value: value.as_f64()?,
                        due: None,
                        sent: Some((value.as_f64()?, Instant::now())),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    // `slip`: `[slipped, "result" | "details" | "home"]`, the step-loss result's page for the report slipped then.
    let slip = v["slip"].as_array().and_then(|a| {
        let page = match a.get(1)?.as_str()? {
            "details" => SlipPage::Details,
            "home" => SlipPage::Home,
            _ => SlipPage::Result,
        };
        Some((a.first()?.as_f64()?, page))
    });
    PrintView {
        page,
        overlay,
        slip,
        z_step: v["z_step"].as_u64().unwrap_or(0) as usize,
        pending,
        list_top: v["list_top"].as_u64().unwrap_or(0) as usize,
        ..PrintView::default()
    }
}

/// The screensavers' data: `{"gallery": <server.history.list>, "pictures": {"a.gcode": "thumb.svg"}, "totals":
/// <server.history.totals>, "first": <server.history.list>, "week": <server.history.list>, "rain": {"file": "a.gcode",
/// "gcode": "G1 ..."}, "image": "picture.jpg"}`. A `.jpg` picture is read as a timelapse's last frame, anything else as
/// a thumbnail. `image` is the Image screensaver's picture, as VO UI saves it.
fn load_saver(s: &mut State, v: &Value, dir: &Path) {
    use crate::data::saver;
    if !v.is_object() {
        return;
    }
    let d = &mut s.saver;
    d.gallery = saver::gallery(&v["gallery"]);
    for (name, p) in v["pictures"].as_object().into_iter().flatten() {
        let Some(p) = p.as_str() else { continue };
        let path = dir.join(p);
        let img = if p.ends_with(".jpg") { saver::decode_photo(&path) } else { saver::decode_thumbnail(&path) };
        if let Some(img) = img {
            d.pictures.insert(name.clone(), std::rc::Rc::new(img));
        }
    }
    d.totals = saver::totals(&v["totals"]);
    d.since = saver::first_start(&v["first"]);
    if v["week"].is_object() {
        d.week = Some(saver::week(&v["week"], s.now));
    }
    if let (Some(file), Some(text)) = (v["rain"]["file"].as_str(), v["rain"]["gcode"].as_str()) {
        let lines = saver::rain_lines(&format!("\n{text}"));
        d.rain = Some(saver::Rain { file: file.to_string(), lines });
    }
    if let Some(stamp) = v["image"].as_str().and_then(|p| saver::stamp(&dir.join(p)).map(|s| (p, s))) {
        d.image_file = Some(stamp.1);
        d.image = Some((stamp.1, saver::decode_image(&dir.join(stamp.0)).map(std::rc::Rc::new)));
    }
}
