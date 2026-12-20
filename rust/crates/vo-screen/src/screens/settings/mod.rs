//! Settings (mockups `SettingsScreen`, `SettingsUpdates`, `SettingsNetwork`, `NameEdit`, and `WifiJoin`, approved
//! 2026-12-06): tabs in the top bar for the screen and the printer's identity, Valve Oil's updates and uninstall, the
//! network, Valve Oil's printer settings, and the time zone and versions, with the on-screen keyboard for the printer's name and a Wi-Fi password. Each does what VO
//! UI's Settings, Updates, and Network do, through the same Moonraker calls and status-service actions.

pub mod about;
pub mod edit;
pub mod network;
pub mod printer;
pub mod saver;
pub mod screen;
pub mod time_zone;
pub mod timelapse;
pub mod updates;

use super::Action;
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::keyboard::{Key, Keys};
use crate::ui::segments::{self, Segment};
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};

/// Settings' tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Pane {
    #[default]
    Screen,
    Updates,
    Network,
    Printer,
    Calibration,
    About,
}

/// What the keyboard is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Editing {
    /// The printer's name (Fluidd's `general.instanceName`).
    Name,
    /// A password for a Wi-Fi network.
    Password { ssid: String },
}

/// The keyboard's screen: what it edits, what's typed, whether a password shows, and the printer's answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub what: Editing,
    pub keys: Keys,
    pub show: bool,
    pub message: String,
}

/// A question Settings asks before acting, as VO UI asks it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    UpdateNow,
    Uninstall,
    /// Open the USB installer from the drive's package with this name in its QD_Update folder.
    UsbInstall(String),
}

/// About's Time zone page: the region shown, the first place shown, and that row when a drag began.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TimeZonePage {
    pub region: String,
    pub top: usize,
    pub drag_from: Option<usize>,
}

/// Printer's Timelapse page: its tab, the first row shown, and that row when a drag began.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TimelapsePage {
    pub group: crate::data::timelapse::Group,
    pub top: usize,
    pub drag_from: Option<usize>,
}

/// A list of choices open over Printer or its Timelapse page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    /// The load alert's tune.
    Tune,
    /// The timelapse's camera.
    Camera,
    /// The timelapse's park position.
    ParkPosition,
    /// Quiet hours' start (0) or end (1) hour.
    QuietHour(usize),
}

/// The keypad open over Printer for one of the bed mesh's values: which, the axis (0 for X, 1 for Y), what's typed,
/// and whether that is still the value it opened with, which the first digit replaces.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshKeypad {
    pub field: crate::data::mesh_grid::Field,
    pub axis: usize,
    pub entry: String,
    pub fresh: bool,
}

/// What Settings shows: its tab, the keyboard, the Time zone page, a question, and the page of networks.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Local {
    pub pane: Pane,
    /// Full calibration's progress, kept while the operator moves between pages.
    pub calibration: super::calibration::CalibrationView,
    pub motion: super::calibration::Motion,
    /// Calibration's Bed screws page and the check it started, kept while the operator moves between pages.
    pub bed_screws: super::bed_screws::BedScrewsView,
    pub edit: Option<Edit>,
    pub time_zone: Option<TimeZonePage>,
    pub ask: Option<Ask>,
    /// Uninstall's "Also undo the OS optimizations", on until unticked.
    pub undo_os: bool,
    pub page: usize,
    /// The screensaver page is open, over Screen.
    pub picker: bool,
    /// How far Settings → Screen's or Printer's rows are scrolled in pixels.
    pub pane_scroll: f32,
    /// Scroll position when a drag on Settings → Screen or Printer began.
    pub pane_drag_from: Option<f32>,
    /// Printer's Timelapse page is open.
    pub timelapse: Option<TimelapsePage>,
    /// A list of choices is open.
    pub choose: Option<Choose>,
    /// The keypad for a bed mesh value is open over Printer.
    pub mesh_keypad: Option<MeshKeypad>,
    /// Quiet hours' start and end picked equal, kept unsaved until one changes, as VO UI keeps them.
    pub quiet_hours: Option<[u32; 2]>,
}

impl Local {
    /// Settings → Screen's or Printer's rows show, which scroll when they overflow.
    pub fn scrolling_rows_visible(&self) -> bool {
        matches!(self.pane, Pane::Screen | Pane::Printer)
            && self.edit.is_none()
            && self.time_zone.is_none()
            && self.timelapse.is_none()
            && !self.picker
    }

    /// From a state file's `view` (`vo-screen render`; see [`crate::fixture`]).
    pub fn from_fixture(v: &serde_json::Value) -> Local {
        let pane = match v["pane"].as_str() {
            Some("updates") => Pane::Updates,
            Some("network") => Pane::Network,
            Some("printer") => Pane::Printer,
            Some("calibration") => Pane::Calibration,
            Some("about") => Pane::About,
            _ => Pane::Screen,
        };
        let e = &v["edit"];
        let edit = e["what"].as_str().map(|what| {
            let what = match what {
                "password" => Editing::Password { ssid: e["ssid"].as_str().unwrap_or("").to_string() },
                _ => Editing::Name,
            };
            Edit {
                what,
                keys: Keys::new(e["text"].as_str().unwrap_or(""), crate::data::wifi::MAX_PASSWORD),
                show: e["show"].as_bool().unwrap_or(false),
                message: e["message"].as_str().unwrap_or("").to_string(),
            }
        });
        let ask = match v["ask"].as_str() {
            Some("update_now") => Some(Ask::UpdateNow),
            Some("uninstall") => Some(Ask::Uninstall),
            Some("usb_install") => Some(Ask::UsbInstall(String::new())),
            _ => None,
        };
        // `time_zone`: `{"region": "America", "top": 20}`.
        let t = &v["time_zone"];
        let time_zone = t["region"].as_str().map(|region| TimeZonePage {
            region: region.to_string(),
            top: t["top"].as_u64().unwrap_or(0) as usize,
            drag_from: None,
        });
        // `timelapse`: `{"group": "parking", "top": 2}`; `choose`: `tune`, `camera`, `park_position`, `quiet_start`, or
        // `quiet_end`.
        let tl = &v["timelapse"];
        let timelapse = tl.is_object().then(|| TimelapsePage {
            group: match tl["group"].as_str() {
                Some("parking") => crate::data::timelapse::Group::Parking,
                Some("render") => crate::data::timelapse::Group::Render,
                _ => crate::data::timelapse::Group::Capture,
            },
            top: tl["top"].as_u64().unwrap_or(0) as usize,
            drag_from: None,
        });
        let choose = match v["choose"].as_str() {
            Some("tune") => Some(Choose::Tune),
            Some("camera") => Some(Choose::Camera),
            Some("park_position") => Some(Choose::ParkPosition),
            Some("quiet_start") => Some(Choose::QuietHour(0)),
            Some("quiet_end") => Some(Choose::QuietHour(1)),
            _ => None,
        };
        // `mesh_keypad`: `{"field": "max", "axis": 0, "entry": "290"}`, opened with that value.
        let k = &v["mesh_keypad"];
        let mesh_keypad = k["entry"].as_str().map(|entry| MeshKeypad {
            field: match k["field"].as_str() {
                Some("min") => crate::data::mesh_grid::Field::Min,
                Some("max") => crate::data::mesh_grid::Field::Max,
                _ => crate::data::mesh_grid::Field::Count,
            },
            axis: k["axis"].as_u64().unwrap_or(0).min(1) as usize,
            entry: entry.to_string(),
            fresh: true,
        });
        Local {
            pane,
            calibration: super::calibration::from_fixture(&v["calibration"]),
            motion: Default::default(),
            bed_screws: super::bed_screws::from_fixture(&v["bed_screws"]),
            edit,
            time_zone,
            ask,
            undo_os: true,
            page: 0,
            picker: v["picker"].as_bool().unwrap_or(false),
            pane_scroll: v["screen"]["scroll"].as_f64().unwrap_or(0.0) as f32,
            pane_drag_from: None,
            timelapse,
            choose,
            mesh_keypad,
            // `quiet_hours`: `[8, 8]`, the start and end picked equal and not saved.
            quiet_hours: v["quiet_hours"].as_array().and_then(|a| match a.as_slice() {
                [start, end] => Some([start.as_u64()? as u32, end.as_u64()? as u32]),
                _ => None,
            }),
        }
    }
}

/// What a touch in Settings asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Pane(Pane),
    /// The brightness slider; the app reads where along it from the touch.
    Brightness,
    Language(crate::data::i18n::Language),
    Sleep(u32),
    SleepDuringPrint(bool),
    CaselightSleep(bool),
    RgbSleep(bool),
    /// Motors off when idle, in minutes; 0 for never.
    MotorsOff(u32),
    /// The auxiliary fan's speed in % while print start waits for the chamber; 0 for off.
    ChamberAuxFan(u32),
    /// Save the load alert's tune.
    Tune(String),
    /// Play the load alert's tune.
    PlayTune,
    /// The load alert's RGB light.
    AlertLight(bool),
    /// The RGB light breathing when a print finishes.
    FinishLight(bool),
    /// Polar cooler attached.
    PolarCoolerAttached(bool),
    /// What a Box slot runout does.
    BoxRunout(crate::data::box_model::RunoutMode),
    /// Turn one of Quiet hours' switches on or off: `vo_quiet_hours`, its lights, or its beeper.
    QuietSwitch(&'static str, bool),
    /// − or + on Quiet hours' print speed or exhaust fan limit.
    QuietStep(printer::QuietNumber, bool),
    /// Pick Quiet hours' start (0) or end (1) hour.
    QuietHour(usize, u32),
    /// Open the keypad for the X (0) or Y (1) of a bed mesh value.
    MeshOpen(crate::data::mesh_grid::Field, usize),
    /// A key on the bed mesh keypad.
    MeshKey(crate::ui::keypad::Key),
    /// Go back to printer.cfg's bed mesh value.
    MeshReset(crate::data::mesh_grid::Field),
    /// Open a list of choices, or close it.
    Choose(Option<Choose>),
    /// Open Printer's Timelapse page (Back closes it).
    Timelapse,
    /// Show a tab of the Timelapse page.
    TimelapseGroup(crate::data::timelapse::Group),
    /// Turn a timelapse switch on or off.
    TimelapseSwitch(&'static str, bool),
    /// − or + on a timelapse number.
    TimelapseStep(&'static str, bool),
    /// Save a timelapse choice: the mode, camera, or park position.
    TimelapseChoice(&'static str, String),
    /// Open or close the screensaver page.
    SaverPicker(bool),
    /// Choose the screensaver.
    Saver(crate::data::system::Saver),
    EditName,
    /// One of VO UI's palette colors, by its place in [`screen::PALETTE`].
    Accent(usize),
    CheckNow,
    UpdateNow,
    AutoUpdate(bool),
    Experimental(bool),
    Uninstall,
    UndoOs,
    /// Ask to open the USB installer from the drive.
    UsbInstall,
    /// Close a failed start of the USB installer.
    CloseUsb,
    /// Close an update's result.
    DismissResult(String),
    /// Close a stopped uninstall.
    CloseUninstall,
    Scan,
    /// Join a network: the keyboard for a password, or at once for an open one.
    Join(String),
    /// Show another page of networks.
    Page(usize),
    /// Close the last join's outcome.
    DismissJoin,
    /// Turn Wi-Fi on (true) or off (false).
    WifiPower(bool),
    Key(Key),
    /// Show or hide the password.
    Eye,
    /// Save the name, or join with the password.
    Done,
    /// Open About's Time zone page.
    TimeZone,
    /// Show a region's places on the Time zone page.
    Region(String),
    /// Set the printer's zone.
    Zone(String),
    /// Pick the printer's clock: `zone`, `12`, or `24`.
    Clock(String),
    /// Leave the keyboard or the Time zone page.
    Back,
    /// The question's answer.
    Confirm,
    Cancel,
    /// A touch on a question's card, away from its buttons: nothing.
    Stay,
}

/// The tabs in the top bar, as the mockup's `Segments`.
const PANES: [(Pane, &str); 6] = [
    (Pane::Screen, "Screen"),
    (Pane::Updates, "Updates"),
    (Pane::Network, "Network"),
    (Pane::Printer, "Printer"),
    (Pane::Calibration, "Calibration"),
    (Pane::About, "About"),
];

pub fn draw(ui: &mut Ui<Action>, s: &State, local: &Local, title: Rect) {
    if let Some(edit) = &local.edit {
        edit::title(ui, title, edit);
        edit::draw(ui, s, edit);
        return;
    }
    if local.picker {
        saver::title(ui, title);
        saver::draw(ui, s);
        return;
    }
    if let Some(page) = &local.time_zone {
        time_zone::title(ui, title, &s.system.time_zone);
        time_zone::draw(ui, s, page);
        return;
    }
    if let Some(page) = &local.timelapse {
        timelapse::title(ui, s, title, page);
        timelapse::draw(ui, s, page);
        timelapse::choices(ui, s, local.choose);
        return;
    }
    if local.pane == Pane::Calibration && local.bed_screws.open {
        super::bed_screws::title(ui, title);
        super::bed_screws::draw(ui, s, &local.bed_screws);
        return;
    }
    let tabs = PANES
        .iter()
        .map(|(pane, name)| Segment {
            label: Label::new(ui.tr(name), 15.0),
            on: local.pane == *pane,
            action: Action::Settings(Act::Pane(*pane)),
            enabled: true,
        })
        .collect::<Vec<_>>();
    // Leave room for both the clock and Stop while a print is running.
    let spare = title.w - segments::width(ui, &tabs, 0.0);
    let pad = (spare / (2 * tabs.len()) as f32).min(16.0);
    segments::segments(ui, title.x, title.center_y() - 22.0, 38.0, pad, tabs);
    match local.pane {
        // The scrolling rows are drawn before the frame; titles, lists and dialogs stay above it.
        Pane::Screen => {}
        Pane::Updates => updates::draw(ui, s),
        Pane::Network => network::draw(ui, s, local),
        Pane::Printer => {
            printer::choices(ui, s, local.choose, local.quiet_hours);
            printer::mesh_keypad(ui, s, local.mesh_keypad.as_ref());
        }
        Pane::Calibration => super::calibration::draw(ui, s, &local.calibration, &local.motion),
        Pane::About => about::draw(ui, s),
    }
    if let Some(ask) = &local.ask {
        dialog(ui, s, local, ask);
    }
}

/// A row in a card (the mockups' `Row`): 16 px across, its name in 16 px semibold and an optional 13 px line under it,
/// with a line above it unless it's the first. Returns the row's inner box, for its control at the right.
pub fn row(ui: &mut Ui<Action>, r: Rect, name: &'static str, sub: Option<&str>, first: bool) -> Rect {
    let t = ui.theme;
    let (line, ink, ink_3) = (t.line, t.ink, t.ink_3);
    if !first {
        ui.push(Step::Box { r: Rect::new(r.x, r.y, r.w, 1.0), radius: 0.0, fill: line, ring: None });
    }
    let body = Rect::new(r.x, r.y + if first { 0.0 } else { 1.0 }, r.w, r.h - if first { 0.0 } else { 1.0 });
    let inner = body.inset_xy(16.0, 6.0);
    let subs: Vec<String> =
        sub.map(|s| widgets::wrap(ui, s, &TextStyle::new(13.0, 400), inner.w * 0.62, 2)).unwrap_or_default();
    let h = lh(16.0) + subs.len() as f32 * lh(13.0);
    let mut y = body.center_y() - h / 2.0;
    widgets::text(ui, inner.x, y, lh(16.0), ui.tr(name), TextStyle::new(16.0, SEMIBOLD), ink);
    y += lh(16.0);
    for l in &subs {
        widgets::text(ui, inner.x, y, lh(13.0), l, TextStyle::new(13.0, 400), ink_3);
        y += lh(13.0);
    }
    inner
}

/// A button that opens a page or a list (VO UI's `<select>`), its right edge at `right`: what's chosen and a chevron,
/// on the inset color. Returns its box.
pub fn open_button(ui: &mut Ui<Action>, right: f32, cy: f32, text: &str, action: Action, enabled: bool) -> Rect {
    let style = TextStyle::new(16.0, widgets::CONTROL);
    let text = ui.fit(text, &style, 220.0);
    let w = 16.0 + ui.measure(&text, &style) + 10.0 + 18.0 + 12.0;
    let b = Rect::new(right - w, cy - 22.0, w, 44.0);
    let t = ui.theme;
    let fill = if enabled && ui.is_pressed(&action) { t.hover_2 } else { t.inset };
    let fade = |c: crate::gfx::color::Color| if enabled { c } else { c.with_alpha(c.a as f32 / 255.0 * 0.45) };
    let (ring, ink, ink_3) = (fade(t.line_strong), fade(t.ink), fade(t.ink_3));
    ui.push(Step::Box { r: b, radius: 10.0, fill, ring: Some(crate::ui::step::Ring::outset(ring, 1.0)) });
    widgets::text(ui, b.x + 16.0, b.center_y() - lh(16.0) / 2.0, lh(16.0), &text, style, ink);
    ui.push(Step::Icon {
        icon: Icon::ChevronRight,
        x: b.right() - 12.0 - 18.0,
        y: b.center_y() - 9.0,
        size: 18.0,
        color: ink_3,
    });
    if enabled {
        ui.hit(b, action);
    }
    b
}

/// VO UI's `Stepper` at a row's right edge: −, the value on the inset color, and +, each enabled on its own.
pub fn stepper(ui: &mut Ui<Action>, right: f32, cy: f32, value: &str, down: Option<Action>, up: Option<Action>) {
    let (bw, fw, gap) = (48.0, 104.0, 6.0);
    let plus = Rect::new(right - bw, cy - 22.0, bw, 44.0);
    let field = Rect::new(plus.x - gap - fw, cy - 22.0, fw, 44.0);
    let minus = Rect::new(field.x - gap - bw, cy - 22.0, bw, 44.0);
    let none = Action::Settings(Act::Stay);
    let (down_ok, up_ok) = (down.is_some(), up.is_some());
    let icon = |i| Label::new("", 20.0).icon(i, 20.0);
    widgets::button(ui, minus, ButtonKind::Plain, icon(Icon::Minus), down.unwrap_or(none.clone()), down_ok);
    let t = ui.theme;
    let (inset, ink) = (t.inset, t.ink);
    ui.push(Step::Box { r: field, radius: 10.0, fill: inset, ring: None });
    let style = TextStyle::new(16.0, BOLD);
    let text = ui.fit(value, &style, fw - 12.0);
    let w = ui.measure(&text, &style);
    widgets::text(ui, field.center_x() - w / 2.0, cy - lh(16.0) / 2.0, lh(16.0), &text, style, ink);
    widgets::button(ui, plus, ButtonKind::Plain, icon(Icon::Plus), up.unwrap_or(none), up_ok);
}

/// The height a row with `sub` needs: at least `min`, more when its sub takes two lines.
pub fn row_height(ui: &Ui<Action>, r_w: f32, sub: Option<&str>, min: f32) -> f32 {
    let lines =
        sub.map(|s| widgets::wrap(ui, s, &TextStyle::new(13.0, 400), (r_w - 32.0) * 0.62, 2).len()).unwrap_or(0);
    min.max(12.0 + lh(16.0) + lines as f32 * lh(13.0))
}

/// Text wrapped to `w` at `x`, from `y`, at most `max` lines. Returns the height drawn.
pub fn para(
    ui: &mut Ui<Action>,
    x: f32,
    y: f32,
    w: f32,
    s: &str,
    style: TextStyle,
    color: crate::gfx::color::Color,
    max: usize,
) -> f32 {
    let line = lh(style.size);
    let lines = widgets::wrap(ui, s, &style, w, max);
    for (i, l) in lines.iter().enumerate() {
        widgets::text(ui, x, y + i as f32 * line, line, l, style, color);
    }
    lines.len() as f32 * line
}

/// A question as VO UI's dialogs ask it: a title, what it does (in a warning tint when it's a strong one), for
/// uninstall the OS optimizations choice, and Cancel beside the action.
fn dialog(ui: &mut Ui<Action>, s: &State, local: &Local, ask: &Ask) {
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    let u = &s.system.updates;
    let mut act = Label::new(ui.tr(""), 16.0);
    let mut cancel_label = "Cancel";
    let mut w = 600.0;
    let (title, body, strong, act_label, kind): (String, String, bool, &str, ButtonKind) = match ask {
        Ask::UpdateNow => {
            let none;
            let st = match &u.status {
                Some(st) => st,
                None => {
                    none = crate::data::vo_status::Status::default();
                    &none
                }
            };
            let (text, strong) = st.confirm_text(s.language());
            let label = if st.update_now_view().action == crate::data::vo_status::UpdateAction::Continue {
                "Continue the update"
            } else {
                "Update now"
            };
            (ui.tr(label).into(), text, strong, label, ButtonKind::Primary)
        }
        Ask::Uninstall => {
            w = 680.0;
            (
                ui.tr("Uninstall Valve Oil").into(),
                s.language().select(UNINSTALL_CONFIRM, UNINSTALL_CONFIRM_RU).into(),
                true,
                "Uninstall",
                ButtonKind::Danger,
            )
        }
        Ask::UsbInstall(_) => {
            // The approved mockup's sheet (`usb-confirm`): narrower, Back, and the drive's icon on the action.
            let release = u.status.as_ref().and_then(|st| st.usb_drive.as_ref()).map(|d| d.release.clone());
            let release = release.unwrap_or_default();
            let body = match s.language() {
                crate::data::i18n::Language::Hungarian => {
                    format!("Valve Oil {release} a meghajtóról. A Telepítés megérintéséig semmi nem változik.")
                }
                crate::data::i18n::Language::English => {
                    format!("Valve Oil {release} from the drive. Nothing changes until you tap Install.")
                }
                crate::data::i18n::Language::Russian => {
                    format!("На накопителе находится Valve Oil {release}. Ничего не изменится, пока вы не нажмёте «Установить».")
                }
                crate::data::i18n::Language::Chinese => {
                    format!("驱动器上有 Valve Oil {release}。在你点击安装前，不会有任何改动。")
                }
                crate::data::i18n::Language::Japanese => {
                    format!("ドライブに Valve Oil {release} があります。「インストール」を押すまで何も変更されません。")
                }
            };
            act = act.icon(Icon::HardDrive, 20.0);
            cancel_label = "Back";
            w = 620.0;
            (ui.tr("Open the USB installer?").into(), body, false, "Open installer", ButtonKind::Primary)
        }
    };
    let act = Label { text: ui.tr(act_label), ..act };
    widgets::dim(ui, screen);
    ui.hit(screen, Action::Settings(Act::Cancel));
    let t = ui.theme;
    let (ink, ink_3, warn, warn_tint) = (t.ink, t.ink_3, t.warn, t.warn_tint);
    let inner_w = w - 40.0;
    let body_style = TextStyle::new(15.0, 400);
    let body_w = if strong { inner_w - 24.0 - 26.0 } else { inner_w };
    let body_lines = widgets::wrap(ui, &body, &body_style, body_w, 12);
    let body_h = body_lines.len() as f32 * lh(15.0) + if strong { 20.0 } else { 0.0 };
    let undo = matches!(ask, Ask::Uninstall);
    let undo_sub = ui.tr("Puts back QIDI's settings for swap, the CPU, storage, package sources, and the services Valve Oil turned off. If that needs a restart, the printer restarts when the uninstall finishes.");
    let undo_lines =
        if undo { widgets::wrap(ui, undo_sub, &TextStyle::new(13.0, 400), inner_w - 34.0, 3) } else { Vec::new() };
    let undo_h = if undo { 12.0 + lh(15.0) + undo_lines.len() as f32 * lh(13.0) } else { 0.0 };
    let h = 20.0 + lh(20.0) + 12.0 + body_h + undo_h + 16.0 + 56.0 + 20.0;
    let r = screen.center(w, h.min(470.0));
    widgets::card(ui, r);
    ui.hit(r, Action::Settings(Act::Stay));
    let inner = r.inset(20.0);
    widgets::text_fit(ui, inner.x, inner.y, lh(20.0), &title, TextStyle::new(20.0, BOLD), ink, inner.w);
    let mut y = inner.y + lh(20.0) + 12.0;
    if strong {
        let tint = Rect::new(inner.x, y, inner.w, body_h);
        ui.push(Step::Box { r: tint, radius: 8.0, fill: warn_tint, ring: None });
        ui.push(Step::Icon { icon: Icon::TriangleAlert, x: inner.x + 12.0, y: y + 12.0, size: 16.0, color: warn });
        for (i, l) in body_lines.iter().enumerate() {
            widgets::text(ui, inner.x + 38.0, y + 10.0 + i as f32 * lh(15.0), lh(15.0), l, body_style, ink);
        }
    } else {
        for (i, l) in body_lines.iter().enumerate() {
            widgets::text(ui, inner.x, y + i as f32 * lh(15.0), lh(15.0), l, body_style, ink);
        }
    }
    y += body_h;
    if undo {
        y += 12.0;
        let line = Rect::new(inner.x, y, inner.w, undo_h - 12.0);
        let icon = if local.undo_os { Icon::SquareCheck } else { Icon::Square };
        let color = if local.undo_os { t.accent } else { ink_3 };
        ui.push(Step::Icon { icon, x: inner.x, y: y + 1.0, size: 22.0, color });
        widgets::text(
            ui,
            inner.x + 34.0,
            y,
            lh(15.0),
            ui.tr("Also undo the OS optimizations"),
            TextStyle::new(15.0, SEMIBOLD),
            ink,
        );
        for (i, l) in undo_lines.iter().enumerate() {
            let ly = y + lh(15.0) + i as f32 * lh(13.0);
            widgets::text(ui, inner.x + 34.0, ly, lh(13.0), l, TextStyle::new(13.0, 400), ink_3);
        }
        ui.hit(line, Action::Settings(Act::UndoOs));
    }
    let buttons = Rect::new(inner.x, r.bottom() - 20.0 - 56.0, inner.w, 56.0);
    let half = (buttons.w - 12.0) / 2.0;
    widgets::button(
        ui,
        Rect::new(buttons.x, buttons.y, half, buttons.h),
        ButtonKind::Plain,
        Label::new(ui.tr(cancel_label), 16.0),
        Action::Settings(Act::Cancel),
        true,
    );
    widgets::button(
        ui,
        Rect::new(buttons.x + half + 12.0, buttons.y, half, buttons.h),
        kind,
        act,
        Action::Settings(Act::Confirm),
        true,
    );
}

const UNINSTALL_CONFIRM: &str = "Uninstall Valve Oil from this printer? It puts back everything Valve Oil changed in QIDI's files: QIDI's Fluidd, Klipper and Moonraker files, and QIDI's touchscreen app, which offers QIDI's firmware updates again. It removes Valve Oil UI and this screen, and turns automatic updates off. It also puts QIDI's firmware back on the toolhead board (THR), the mainboard, and the USB Boxes that run Valve Oil's. The QIDI firmware version stays as it is. Klipper and Moonraker restart several times while it runs, so the printer can't be used for up to ten minutes. Keep it powered on until it finishes.";
const UNINSTALL_CONFIRM_RU: &str = "Удалить Valve Oil с этого принтера? Будут восстановлены все изменённые Valve Oil файлы QIDI: Fluidd, файлы Klipper и Moonraker, а также сенсорное приложение QIDI, которое снова предложит обновления прошивки QIDI. Valve Oil UI и этот экран будут удалены, автоматические обновления отключены. На плату печатающей головки (THR), основную плату и USB Box с прошивкой Valve Oil вернётся прошивка QIDI. Версия прошивки QIDI не изменится. Во время удаления Klipper и Moonraker несколько раз перезапустятся, поэтому принтер будет недоступен до десяти минут. Не выключайте принтер до завершения.";
