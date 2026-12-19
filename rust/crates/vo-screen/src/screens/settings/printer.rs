//! Settings → Printer: Valve Oil's printer settings VO UI shows in its Settings → Printer, saved on the printer with
//! `SAVE_VARIABLE` as VO UI saves them, and a way to the timelapse's settings (VO UI's Settings → Timelapse). Motors off
//! when idle, and the auxiliary fan's speed while the chamber heats, are rows of choices, drawn as Screen's Sleep when
//! idle, as is what a Box slot runout does, with a Box. The load alert's tune opens a list, as VO UI's `<select>`, with
//! Play beside it, and its light is a switch, as is the light when a print finishes. The bed mesh's area and probe
//! points (`vo_bed_mesh_grid`) are a card of their own, each X and Y a value that opens the number keypad. Polar cooler
//! attached is a switch on printers with the cooler's pin. Quiet hours are a card of their own: the switch, the start
//! and end hours each opening a grid of the day's hours, the print speed and exhaust fan limit as − value +, and the
//! lights and beeper switches, the rows under the switch dimmed while it's off, as VO UI dims them.

use super::{open_button, row, row_height, stepper, Act, Choose, MeshKeypad};
use crate::data::box_model::{runout_mode, RunoutMode};
use crate::data::files;
use crate::data::gcode;
use crate::data::i18n::Language;
use crate::data::lights::CASELIGHT_PIN;
use crate::data::mesh_grid::{self, Field, Grid};
use crate::data::printer::Printer;
use crate::data::qbox;
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::screens::frame::{CONTENT, RAIL};
use crate::screens::scroll;
use crate::screens::Action;
use crate::ui::frame::Ui;
use crate::ui::keypad::{self, KeypadLook};
use crate::ui::picker::{self, Choice};
use crate::ui::step::Step;
use crate::ui::toggle;
use crate::ui::widgets::{self, lh, ButtonKind, Label, CONTROL, SEMIBOLD};

/// `vo_motors_off_minutes`' choices (`MOTORS_OFF_MINUTES` in VO UI's `state/vo-settings.ts`); 0 is never.
pub const MOTORS_OFF_CHOICES: [u32; 5] = [0, 5, 10, 30, 60];
const MOTORS_OFF_DEFAULT: u32 = 5;

/// The saved minutes as VO UI reads them: one of the choices, or the default for anything else.
pub fn motors_off_minutes(p: &Printer) -> u32 {
    let v = p.variable("vo_motors_off_minutes");
    let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
    MOTORS_OFF_CHOICES.into_iter().find(|m| n == Some(*m as f64)).unwrap_or(MOTORS_OFF_DEFAULT)
}

/// `vo_chamber_heat_aux_fan`'s speeds in % (`CHAMBER_HEAT_AUX_FAN` in VO UI's `state/vo-settings.ts`); 0 is off.
pub const CHAMBER_AUX_FAN_CHOICES: [u32; 5] = [0, 25, 50, 75, 100];
const CHAMBER_AUX_FAN_DEFAULT: u32 = 50;

/// The saved speed as VO UI reads it: one of the choices, or the default for anything else.
pub fn chamber_aux_fan(p: &Printer) -> u32 {
    let v = p.variable("vo_chamber_heat_aux_fan");
    let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
    CHAMBER_AUX_FAN_CHOICES.into_iter().find(|m| n == Some(*m as f64)).unwrap_or(CHAMBER_AUX_FAN_DEFAULT)
}

/// The chamber's auxiliary fan row shows with a chamber heater and an auxiliary fan (VO UI's `when`).
fn chamber_aux_fan_row(p: &Printer) -> bool {
    p.has("heater_generic chamber") && p.has("fan_generic auxiliary_cooling_fan")
}

/// `vo_load_alert_tune`'s choices (`LOAD_ALERT_TUNES` in VO UI's `state/vo-settings.ts`) with VO UI's names.
pub const TUNES: [(&str, &str); 7] = [
    ("fanfare", "Fanfare"),
    ("chime", "Chime"),
    ("cuckoo", "Cuckoo"),
    ("arcade", "Arcade"),
    ("robot", "Robot"),
    ("waltz", "Waltz"),
    ("off", "Off"),
];
const TUNE_DEFAULT: &str = "fanfare";

/// The saved tune as VO UI reads it: one of the choices, or the default for anything else.
pub fn tune(p: &Printer) -> &'static str {
    let v = p.variable("vo_load_alert_tune");
    let saved = v.as_str().map(|s| s.trim().to_lowercase());
    TUNES.iter().map(|(id, _)| *id).find(|id| saved.as_deref() == Some(*id)).unwrap_or(TUNE_DEFAULT)
}

/// A saved switch as VO UI reads one: `default` while unsaved.
fn switch(p: &Printer, name: &str, default: bool) -> bool {
    match p.variable(name) {
        serde_json::Value::Null => default,
        serde_json::Value::String(s) => {
            ["1", "true", "yes", "on", "enable", "enabled"].contains(&s.trim().to_lowercase().as_str())
        }
        serde_json::Value::Bool(b) => *b,
        v => v.as_f64().is_some_and(|n| n != 0.0),
    }
}

/// Whether the load alert lights the RGB light: on unless saved off.
pub fn alert_light(p: &Printer) -> bool {
    switch(p, "vo_load_alert_light", true)
}

/// Whether the RGB light breathes when a print finishes: on unless saved off.
pub fn finish_light(p: &Printer) -> bool {
    switch(p, "vo_finish_light", true)
}

/// The finished print light's row shows with `vo_finish_light` and the RGB light (VO UI's `when`).
fn finish_light_row(p: &Printer) -> bool {
    p.has("vo_finish_light") && p.has("neopixel RGB")
}

const FINISH_LIGHT_TITLE: &str = "Breathe the RGB light when a print finishes";

/// Valve Oil's quiet hours module, whose card shows only with it.
pub const QUIET_HOURS: &str = "vo_quiet_hours";
/// `vo_quiet_hours_start` and `vo_quiet_hours_end` while unsaved.
const QUIET_HOURS_DEFAULT: [u32; 2] = [22, 8];
const QUIET_LIGHTS: &str = "vo_quiet_hours_lights";
const QUIET_BEEPER: &str = "vo_quiet_hours_beeper";

/// Whether quiet hours are on: off unless saved on.
pub fn quiet_hours_on(p: &Printer) -> bool {
    switch(p, QUIET_HOURS, false)
}

/// A saved hour as VO UI's `voWindowValue` reads it: a whole number from 0 to 23, else `default`.
fn hour(v: &serde_json::Value, default: u32) -> u32 {
    let n = match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) if !s.trim().is_empty() => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    n.filter(|n| n.fract() == 0.0 && (0.0..=23.0).contains(n)).map_or(default, |n| n as u32)
}

/// Quiet hours' saved start and end hours.
pub fn quiet_window(p: &Printer) -> [u32; 2] {
    let [start, end] = QUIET_HOURS_DEFAULT;
    [hour(p.variable("vo_quiet_hours_start"), start), hour(p.variable("vo_quiet_hours_end"), end)]
}

/// Quiet hours' numbers, each a percentage stepped with − and +.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuietNumber {
    /// `vo_quiet_hours_speed`: the share of a print's speed and acceleration.
    Speed,
    /// `vo_quiet_hours_exhaust`: the most the exhaust fan runs.
    Exhaust,
}

impl QuietNumber {
    pub fn variable(self) -> &'static str {
        match self {
            QuietNumber::Speed => "vo_quiet_hours_speed",
            QuietNumber::Exhaust => "vo_quiet_hours_exhaust",
        }
    }

    /// The least, the most, the step, and the default, as VO UI's `VO_SETTINGS` has them.
    fn range(self) -> (f64, f64, f64, f64) {
        match self {
            QuietNumber::Speed => (50.0, 100.0, 5.0, 75.0),
            QuietNumber::Exhaust => (0.0, 100.0, 10.0, 50.0),
        }
    }

    /// The saved number as VO UI reads it: kept in the range, or the default when it isn't a number.
    pub fn read(self, p: &Printer) -> f64 {
        let (min, max, _, default) = self.range();
        let v = p.variable(self.variable());
        let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()));
        n.filter(|n| n.is_finite()).map_or(default, |n| n.clamp(min, max))
    }

    /// The number − or + gives from `value`, as VO UI's `Stepper` steps it, or None at the end of the range.
    pub fn step(self, value: f64, up: bool) -> Option<f64> {
        let (min, max, step, _) = self.range();
        if (up && value >= max) || (!up && value <= min) {
            return None;
        }
        Some((value + if up { step } else { -step }).clamp(min, max))
    }
}

/// Quiet hours' rows, top to bottom, on this printer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuietRow {
    Switch,
    Hours,
    Speed,
    Exhaust,
    Lights,
    Beeper,
}

/// The rows Quiet hours shows (VO UI's `when`): none without the module, the exhaust fan's with it, the lights' with
/// the chamber light or the RGB light, and the beeper's with `vo_beeper`.
fn quiet_rows(p: &Printer) -> Vec<QuietRow> {
    if !p.has(QUIET_HOURS) {
        return Vec::new();
    }
    let mut rows = vec![QuietRow::Switch, QuietRow::Hours, QuietRow::Speed];
    if p.has("fan_generic chamber_circulation_fan") {
        rows.push(QuietRow::Exhaust);
    }
    if p.has(CASELIGHT_PIN) || p.has("neopixel RGB") {
        rows.push(QuietRow::Lights);
    }
    if p.has("vo_beeper") {
        rows.push(QuietRow::Beeper);
    }
    rows
}

const QUIET_HOURS_TITLE: &str = "Quiet hours";
const QUIET_INVALID: &str = "Pick a different start and end hour.";

/// A row's title and the line under it.
fn quiet_title(row: QuietRow) -> (&'static str, Option<&'static str>) {
    match row {
        QuietRow::Switch => (QUIET_HOURS_TITLE, None),
        QuietRow::Hours => ("Hours", None),
        QuietRow::Speed => ("Print speed", Some("Prints run at this share of their speed and acceleration.")),
        QuietRow::Exhaust => ("Exhaust fan limit", None),
        QuietRow::Lights => ("Lights off", Some("Not during a print with timelapse on.")),
        QuietRow::Beeper => ("Beeper off", None),
    }
}

/// The hours shown: the unsaved pair picked equal, or the saved ones.
fn quiet_hours_shown(s: &State, draft: Option<[u32; 2]>) -> [u32; 2] {
    draft.unwrap_or_else(|| quiet_window(&s.printer))
}

/// The Hours row's title, which VO UI words apart from a length of time in Hungarian.
fn hours_title(ui: &Ui<Action>) -> &'static str {
    match ui.locale() {
        Language::Hungarian => "Időszak",
        Language::Chinese => "时段",
        Language::Japanese => "時間帯",
        _ => ui.tr("Hours"),
    }
}

/// The word between the start and end hours, VO UI's `window_to`.
fn hours_to(language: Language) -> &'static str {
    match language {
        Language::English => "to",
        Language::Hungarian => "–",
        Language::Russian => "до",
        Language::Chinese => "至",
        Language::Japanese => "〜",
    }
}

/// An hour on the printer's clock (`docs/settings.md#clock`), as VO UI's `fmtHour` shows it.
pub fn hour_label(s: &State, hour: u32) -> String {
    crate::data::format::hour(hour, s.twelve_hour, s.language())
}

/// The width of an hour's button, as [`open_button`] draws it.
fn hour_button_w(ui: &Ui<Action>, s: &State, hour: u32) -> f32 {
    16.0 + ui.measure(&hour_label(s, hour), &TextStyle::new(16.0, CONTROL)) + 10.0 + 18.0 + 12.0
}

/// The width of the start and end hours with the word between them.
fn hours_controls_w(ui: &Ui<Action>, s: &State, [start, end]: [u32; 2]) -> f32 {
    let to = ui.measure(hours_to(ui.locale()), &TextStyle::new(16.0, 400));
    hour_button_w(ui, s, start) + 10.0 + to + 10.0 + hour_button_w(ui, s, end)
}

/// The Hours row's line under its title: why the hours aren't saved, wrapped beside the hours.
fn hours_error(ui: &Ui<Action>, s: &State, hours: [u32; 2]) -> Vec<String> {
    if hours[0] != hours[1] {
        return Vec::new();
    }
    let width = viewport().w - 32.0 - hours_controls_w(ui, s, hours) - GAP;
    widgets::wrap(ui, ui.tr(QUIET_INVALID), &TextStyle::new(13.0, 400), width, 2)
}

fn quiet_row_height(ui: &Ui<Action>, s: &State, row: QuietRow, hours: [u32; 2]) -> f32 {
    match row {
        QuietRow::Hours => ROW.max(12.0 + lh(16.0) + hours_error(ui, s, hours).len() as f32 * lh(13.0)),
        _ => row_height(ui, viewport().w, quiet_title(row).1.map(|sub| ui.tr(sub)), ROW),
    }
}

fn quiet_card_height(ui: &Ui<Action>, s: &State, draft: Option<[u32; 2]>) -> f32 {
    let hours = quiet_hours_shown(s, draft);
    quiet_rows(&s.printer).into_iter().map(|row| quiet_row_height(ui, s, row, hours)).sum()
}

/// The Quiet hours card at `y`. Returns its bottom.
fn quiet_card(ui: &mut Ui<Action>, s: &State, draft: Option<[u32; 2]>, y: f32) -> f32 {
    let c = viewport();
    let p = &s.printer;
    let ready = p.ready();
    let on = quiet_hours_on(p);
    let hours = quiet_hours_shown(s, draft);
    let card = Rect::new(c.x, y, c.w, quiet_card_height(ui, s, draft));
    widgets::card(ui, card);
    let mut top = y;
    let mut dim_from = None;
    for (i, kind) in quiet_rows(p).into_iter().enumerate() {
        let at = Rect::new(c.x, top, c.w, quiet_row_height(ui, s, kind, hours));
        let (title, sub) = quiet_title(kind);
        let sub = sub.map(|sub| ui.tr(sub));
        let switch_row = |ui: &mut Ui<Action>, name: &'static str, on: bool| {
            let r = row(ui, at, title, sub, i == 0);
            let (tx, ty) = (r.right() - toggle::WIDTH, r.center_y() - toggle::HEIGHT / 2.0);
            toggle::toggle(ui, tx, ty, on, at, Action::Settings(Act::QuietSwitch(name, !on)), ready);
        };
        match kind {
            QuietRow::Switch => switch_row(ui, QUIET_HOURS, on),
            QuietRow::Hours => hours_row(ui, s, at, hours, ready),
            QuietRow::Speed | QuietRow::Exhaust => {
                let n = if kind == QuietRow::Speed { QuietNumber::Speed } else { QuietNumber::Exhaust };
                let r = row(ui, at, title, sub, i == 0);
                let value = n.read(p);
                let act = |up| n.step(value, up).filter(|_| ready).map(|_| Action::Settings(Act::QuietStep(n, up)));
                let shown = format!("{}%", gcode::number(value));
                stepper(ui, r.right(), r.center_y(), &shown, act(false), act(true));
            }
            QuietRow::Lights => switch_row(ui, QUIET_LIGHTS, switch(p, QUIET_LIGHTS, true)),
            QuietRow::Beeper => switch_row(ui, QUIET_BEEPER, switch(p, QUIET_BEEPER, true)),
        }
        if kind == QuietRow::Switch {
            dim_from = Some(at.bottom());
        }
        top = at.bottom();
    }
    if let Some(from) = dim_from.filter(|_| !on) {
        dim_rows(ui, card, from);
    }
    card.bottom()
}

/// The Hours row: its title, why the hours aren't saved when they're equal, and the start and end hours, each opening
/// the day's hours.
fn hours_row(ui: &mut Ui<Action>, s: &State, at: Rect, hours: [u32; 2], ready: bool) {
    let t = ui.theme;
    let (line, ink, ink_2, bad) = (t.line, t.ink, t.ink_2, t.bad);
    ui.push(Step::Box { r: Rect::new(at.x, at.y, at.w, 1.0), radius: 0.0, fill: line, ring: None });
    let inner = Rect::new(at.x, at.y + 1.0, at.w, at.h - 1.0).inset_xy(16.0, 6.0);
    let error = hours_error(ui, s, hours);
    let mut y = inner.center_y() - (lh(16.0) + error.len() as f32 * lh(13.0)) / 2.0;
    widgets::text(ui, inner.x, y, lh(16.0), hours_title(ui), TextStyle::new(16.0, SEMIBOLD), ink);
    y += lh(16.0);
    for l in &error {
        widgets::text(ui, inner.x, y, lh(13.0), l, TextStyle::new(13.0, 400), bad);
        y += lh(13.0);
    }
    let cy = inner.center_y();
    let pick = |end| Action::Settings(Act::Choose(Some(Choose::QuietHour(end))));
    let end = open_button(ui, inner.right(), cy, &hour_label(s, hours[1]), pick(1), ready);
    let to = hours_to(ui.locale());
    let style = TextStyle::new(16.0, 400);
    let to_x = end.x - 10.0 - ui.measure(to, &style);
    widgets::text(ui, to_x, cy - lh(16.0) / 2.0, lh(16.0), to, style, ink_2);
    open_button(ui, to_x - 10.0, cy, &hour_label(s, hours[0]), pick(0), ready);
}

/// Rows from `from` to the card's bottom shown at VO UI's `opacity-55`: the card's color over them at 45%, kept inside
/// the card's rounded bottom corners. They stay tappable, as in VO UI.
fn dim_rows(ui: &mut Ui<Action>, card: Rect, from: f32) {
    const RADIUS: f32 = 14.0;
    let fill = ui.theme.surface.with_alpha(0.45);
    let upper = Rect::new(card.x, from, card.w, card.bottom() - RADIUS - from);
    ui.push(Step::Box { r: upper, radius: 0.0, fill, ring: None });
    let lower = Rect::new(card.x + RADIUS, card.bottom() - RADIUS, card.w - 2.0 * RADIUS, RADIUS);
    ui.push(Step::Box { r: lower, radius: 0.0, fill, ring: None });
}

/// Polar cooler attached shows on printers with the cooler's pin (VO UI's `when`).
fn polar_cooler_row(p: &Printer) -> bool {
    p.has(crate::data::control::POLAR_COOLER)
}

const POLAR_COOLER_TITLE: &str = "Polar cooler attached";

/// The runout row shows with `vo_box_runout_continue` and a Box (VO UI's `when`).
fn runout_row(p: &Printer) -> bool {
    p.has("vo_box_runout_continue") && qbox::box_count(p) > 0
}

const RUNOUT_TITLE: &str = "When a spool runs out";

/// The load alert's rows show (VO UI's `when`): the tune with `vo_load_alert`, the light also with the RGB light.
fn alert_rows(p: &Printer) -> (bool, bool) {
    let tune = p.has("vo_load_alert");
    (tune, tune && p.has("neopixel RGB"))
}

const ROW: f32 = 61.0;
const GAP: f32 = 12.0;

/// The bed mesh card's rows, by [`Field`].
const MESH_TITLES: [&str; 3] = ["Bed mesh minimum", "Bed mesh maximum", "Bed mesh probe points"];
const MESH_RESTART: &str = "Takes effect when Klipper next restarts.";
/// A value button's width, the X or Y before it and its gap, and the room under a row for its Reset.
const MESH_VALUE_W: f32 = 104.0;
const MESH_AXIS_GAP: f32 = 8.0;
const MESH_RESET_H: f32 = 48.0;

fn mesh_title(f: Field) -> &'static str {
    MESH_TITLES[f as usize]
}

/// A value as the card shows it: "15 mm", or a count, "7".
fn mesh_value(f: Field, v: f64) -> String {
    match f {
        Field::Count => gcode::number(v),
        _ => format!("{} mm", gcode::number(v)),
    }
}

/// Reset's label: printer.cfg's value, "15, 15 mm" or "7 × 7".
fn mesh_reset_label(language: Language, f: Field, [x, y]: [f64; 2]) -> String {
    let value = match f {
        Field::Count => format!("{} × {}", gcode::number(x), gcode::number(y)),
        _ => format!("{}, {} mm", gcode::number(x), gcode::number(y)),
    };
    match language {
        Language::Hungarian => format!("Vissza: {value}"),
        Language::English => format!("Reset to {value}"),
        Language::Russian => format!("Сбросить: {value}"),
        Language::Chinese => format!("重置为 {value}"),
        Language::Japanese => format!("{value} にリセット"),
    }
}

/// The keypad's entry as the value Set saves: a whole number in the range.
pub fn mesh_entry(grid: &Grid, k: &MeshKeypad) -> Option<f64> {
    let (low, high) = grid.range(k.field, k.axis);
    k.entry.parse::<u32>().ok().map(f64::from).filter(|v| (low..=high).contains(v))
}

/// The width of a row's X and Y values, with their letters and the gap between them.
fn mesh_controls_w(ui: &Ui<Action>) -> f32 {
    let letter = |l| ui.measure(l, &TextStyle::new(15.0, SEMIBOLD));
    letter("X") + letter("Y") + 2.0 * (MESH_AXIS_GAP + MESH_VALUE_W) + GAP
}

/// A field's row height: room under it for Reset while its value isn't printer.cfg's.
fn mesh_row_height(ui: &Ui<Action>, grid: &Grid, f: Field) -> f32 {
    control_row_height(ui, viewport().w, mesh_title(f), mesh_controls_w(ui))
        + if grid.differs(f) { MESH_RESET_H } else { 0.0 }
}

fn mesh_note_height() -> f32 {
    lh(13.0) + 24.0
}

fn mesh_card_height(ui: &Ui<Action>, grid: &Grid) -> f32 {
    Field::ALL.iter().map(|f| mesh_row_height(ui, grid, *f)).sum::<f32>() + mesh_note_height()
}

/// The bed mesh card at `y`, its rows' values opening the keypad and Reset where a value isn't printer.cfg's, then
/// when the values take effect. Returns its bottom.
fn mesh_card(ui: &mut Ui<Action>, grid: &Grid, y: f32, enabled: bool) -> f32 {
    let c = viewport();
    let card = Rect::new(c.x, y, c.w, mesh_card_height(ui, grid));
    widgets::card(ui, card);
    let t = ui.theme;
    let (ink_3, line) = (t.ink_3, t.line);
    let letter_style = TextStyle::new(15.0, SEMIBOLD);
    let mut top = y;
    for (i, f) in Field::ALL.into_iter().enumerate() {
        let h = mesh_row_height(ui, grid, f);
        let reset = grid.differs(f);
        let upper = Rect::new(c.x, top, c.w, h - if reset { MESH_RESET_H } else { 0.0 });
        let r = control_row(ui, upper, mesh_title(f));
        if i > 0 {
            ui.push(Step::Box { r: Rect::new(c.x, top, c.w, 1.0), radius: 0.0, fill: line, ring: None });
        }
        let mut x = r.right() - mesh_controls_w(ui);
        for (axis, letter) in ["X", "Y"].into_iter().enumerate() {
            let lw = ui.measure(letter, &letter_style);
            widgets::text(ui, x, r.center_y() - lh(15.0) / 2.0, lh(15.0), letter, letter_style, ink_3);
            x += lw + MESH_AXIS_GAP;
            let value = mesh_value(f, grid.value(f)[axis]);
            let b = Rect::new(x, r.center_y() - 22.0, MESH_VALUE_W, 44.0);
            let action = Action::Settings(Act::MeshOpen(f, axis));
            widgets::button(ui, b, ButtonKind::Plain, Label::new(&value, 16.0), action, enabled);
            x += MESH_VALUE_W + GAP;
        }
        if reset {
            let label = mesh_reset_label(ui.locale(), f, grid.configured(f));
            let label = Label::new(&label, 15.0).icon(Icon::RotateCcw, 16.0);
            let w = label.width(ui) + 32.0;
            let b = Rect::new(c.x + 16.0, upper.bottom() - 2.0, w, 40.0);
            widgets::button(ui, b, ButtonKind::Plain, label, Action::Settings(Act::MeshReset(f)), enabled);
        }
        top += h;
    }
    ui.push(Step::Box { r: Rect::new(c.x, top, c.w, 1.0), radius: 0.0, fill: line, ring: None });
    let note = ui.tr(MESH_RESTART);
    widgets::text_fit(ui, c.x + 16.0, top + 12.0, lh(13.0), note, TextStyle::new(13.0, 400), ink_3, c.w - 32.0);
    card.bottom()
}

/// The bed mesh keypad, over the pane.
pub fn mesh_keypad(ui: &mut Ui<Action>, s: &State, k: Option<&MeshKeypad>) {
    let (Some(k), Some(grid)) = (k, mesh_grid::read(&s.printer)) else { return };
    let (low, high) = grid.range(k.field, k.axis);
    let unit = if k.field == Field::Count { "" } else { " mm" };
    let range = match s.language() {
        Language::Hungarian => format!("{low}–{high}{unit}"),
        Language::English => format!("{low} to {high}{unit}"),
        Language::Russian => format!("{low}–{high}{unit}"),
        Language::Chinese => format!("{low} 至 {high}{unit}"),
        Language::Japanese => format!("{low}〜{high}{unit}"),
    };
    let title = format!("{} {}", ui.tr(mesh_title(k.field)), ["X", "Y"][k.axis]);
    let value = k.entry.parse::<u32>().ok();
    let look = KeypadLook {
        title: &title,
        range: &range,
        entry: &k.entry,
        selected: k.fresh,
        error: !k.fresh && value.is_some() && mesh_entry(&grid, k).is_none(),
        can_set: mesh_entry(&grid, k).is_some(),
        off: false,
    };
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    keypad::keypad(ui, screen, &look, |key| Action::Settings(Act::MeshKey(key)));
}

fn control_row_height(ui: &Ui<Action>, width: f32, title: &'static str, controls: f32) -> f32 {
    let needed = ui.measure(ui.tr(title), &TextStyle::new(16.0, SEMIBOLD)) + controls + GAP;
    ROW + if needed > width - 32.0 { lh(16.0) + 6.0 } else { 0.0 }
}

fn control_row(ui: &mut Ui<Action>, card: Rect, title: &'static str) -> Rect {
    if card.h > ROW {
        row(ui, Rect::new(card.x, card.y, card.w, card.h - ROW + 12.0), title, None, true);
        Rect::new(card.x + 16.0, card.bottom() - ROW + 6.0, card.w - 32.0, ROW - 12.0)
    } else {
        row(ui, card, title, None, true)
    }
}

/// Each choice's value and label, and the width of its button.
fn choice_widths<T>(ui: &Ui<Action>, choices: &[(T, String)]) -> (Vec<f32>, f32) {
    let widths: Vec<f32> = choices.iter().map(|(_, l)| 32.0 + ui.measure(l, &TextStyle::new(16.0, CONTROL))).collect();
    let total = widths.iter().sum::<f32>() + 6.0 * (widths.len() - 1) as f32;
    (widths, total)
}

fn choice_row_height<T>(ui: &Ui<Action>, title: &'static str, choices: &[(T, String)]) -> f32 {
    control_row_height(ui, viewport().w, title, choice_widths(ui, choices).1)
}

/// A card titled `title` with a button for each choice at its right, the chosen one on. Returns the card's bottom.
fn choice_row<T: Copy + PartialEq>(
    ui: &mut Ui<Action>,
    y: f32,
    title: &'static str,
    choices: &[(T, String)],
    chosen: T,
    act: fn(T) -> Act,
    enabled: bool,
) -> f32 {
    let c = viewport();
    let (widths, controls_w) = choice_widths(ui, choices);
    let card = Rect::new(c.x, y, c.w, control_row_height(ui, c.w, title, controls_w));
    widgets::card(ui, card);
    let r = control_row(ui, card, title);
    let mut x = r.right() - controls_w;
    for ((value, label), w) in choices.iter().zip(&widths) {
        let kind = if *value == chosen { ButtonKind::On } else { ButtonKind::Plain };
        let b = Rect::new(x, r.center_y() - 22.0, *w, 44.0);
        widgets::button(ui, b, kind, Label::new(label, 16.0), Action::Settings(act(*value)), enabled);
        x += w + 6.0;
    }
    card.bottom()
}

const MOTORS_OFF_TITLE: &str = "Motors off when idle";
const CHAMBER_AUX_FAN_TITLE: &str = "Auxiliary fan while the chamber heats";
const TUNE_TITLE: &str = "External spool load tune";

fn motors_off_choices(ui: &Ui<Action>, s: &State) -> Vec<(u32, String)> {
    MOTORS_OFF_CHOICES
        .iter()
        .map(|m| {
            let label = match (s.language(), *m) {
                (_, 0) => ui.tr("Never").to_string(),
                (crate::data::i18n::Language::Hungarian, _) => format!("{m} p"),
                (crate::data::i18n::Language::English, _) => format!("{m} m"),
                (crate::data::i18n::Language::Russian, _) => format!("{m} мин"),
                (crate::data::i18n::Language::Chinese, _) => format!("{m} 分钟"),
                (crate::data::i18n::Language::Japanese, _) => format!("{m} 分"),
            };
            (*m, label)
        })
        .collect()
}

fn runout_choices(ui: &Ui<Action>) -> Vec<(RunoutMode, String)> {
    RunoutMode::ALL
        .into_iter()
        .map(|m| {
            let label = match m {
                RunoutMode::Pause => "Pause",
                RunoutMode::Type => "Same type",
                RunoutMode::TypeColor => "Same type and color",
            };
            (m, ui.tr(label).to_string())
        })
        .collect()
}

fn chamber_aux_fan_choices(ui: &Ui<Action>) -> Vec<(u32, String)> {
    CHAMBER_AUX_FAN_CHOICES
        .iter()
        .map(|p| (*p, if *p == 0 { ui.tr("Off").to_string() } else { format!("{p}%") }))
        .collect()
}

/// The load alert's tune: its name, and the widths of Play and of the tune's button.
fn tune_widths(ui: &Ui<Action>, s: &State) -> (&'static str, f32, f32) {
    let chosen = tune(&s.printer);
    let name = TUNES.iter().find(|(id, _)| *id == chosen).map_or("", |(_, n)| *n);
    let play_w = 32.0 + 16.0 + 8.0 + ui.measure(ui.tr("Play"), &TextStyle::new(16.0, CONTROL));
    let tune_w = 56.0 + ui.measure(ui.tr(name), &TextStyle::new(16.0, CONTROL));
    (name, play_w, tune_w)
}

fn tune_row_height(ui: &Ui<Action>, s: &State) -> f32 {
    let (_, play_w, tune_w) = tune_widths(ui, s);
    control_row_height(ui, viewport().w, TUNE_TITLE, play_w + 8.0 + tune_w)
}

/// The cards' heights, top to bottom, for the rows this printer shows. `quiet` is Quiet hours' unsaved pair.
fn card_heights(ui: &Ui<Action>, s: &State, quiet: Option<[u32; 2]>) -> Vec<f32> {
    let mut cards = vec![choice_row_height(ui, MOTORS_OFF_TITLE, &motors_off_choices(ui, s))];
    if chamber_aux_fan_row(&s.printer) {
        cards.push(choice_row_height(ui, CHAMBER_AUX_FAN_TITLE, &chamber_aux_fan_choices(ui)));
    }
    if let Some(grid) = mesh_grid::read(&s.printer) {
        cards.push(mesh_card_height(ui, &grid));
    }
    if polar_cooler_row(&s.printer) {
        cards.push(ROW);
    }
    if runout_row(&s.printer) {
        cards.push(choice_row_height(ui, RUNOUT_TITLE, &runout_choices(ui)));
    }
    let (has_tune, has_light) = alert_rows(&s.printer);
    if has_tune {
        cards.push(tune_row_height(ui, s) + if has_light { ROW } else { 0.0 });
    }
    if finish_light_row(&s.printer) {
        cards.push(ROW);
    }
    if s.printer.has(QUIET_HOURS) {
        cards.push(quiet_card_height(ui, s, quiet));
    }
    if s.timelapse.present {
        cards.push(ROW);
    }
    cards
}

/// The part of Settings → Printer that scrolls.
pub fn viewport() -> Rect {
    CONTENT
}

/// How far Settings → Printer's rows overflow its viewport.
pub fn max_scroll(ui: &Ui<Action>, s: &State, quiet: Option<[u32; 2]>) -> f32 {
    let cards = card_heights(ui, s, quiet);
    let content = cards.iter().sum::<f32>() + GAP * (cards.len() - 1) as f32;
    scroll::overflow(content, viewport().h)
}

/// Draw Settings → Printer scrolled by `scroll` and clipped to its viewport, so off-screen controls cannot be tapped.
/// `quiet` is Quiet hours' start and end picked equal and not saved.
pub fn draw(ui: &mut Ui<Action>, s: &State, scroll: f32, quiet: Option<[u32; 2]>) {
    let scroll = scroll.clamp(0.0, max_scroll(ui, s, quiet));
    let hits = ui.hit_count();
    draw_rows(ui, s, viewport().y - scroll, quiet);
    scroll::clip(ui, viewport(), hits, RAIL);
}

fn draw_rows(ui: &mut Ui<Action>, s: &State, top: f32, quiet: Option<[u32; 2]>) {
    let c = viewport();
    let ready = s.printer.ready();
    let minutes = motors_off_choices(ui, s);
    let chosen = motors_off_minutes(&s.printer);
    let enabled = ready && s.printer.has("vo_motors_off");
    let mut y = choice_row(ui, top, MOTORS_OFF_TITLE, &minutes, chosen, Act::MotorsOff, enabled) + GAP;

    if chamber_aux_fan_row(&s.printer) {
        let speeds = chamber_aux_fan_choices(ui);
        let chosen = chamber_aux_fan(&s.printer);
        y = choice_row(ui, y, CHAMBER_AUX_FAN_TITLE, &speeds, chosen, Act::ChamberAuxFan, ready) + GAP;
    }

    if let Some(grid) = mesh_grid::read(&s.printer) {
        y = mesh_card(ui, &grid, y, ready) + GAP;
    }

    if polar_cooler_row(&s.printer) {
        let card = Rect::new(c.x, y, c.w, ROW);
        widgets::card(ui, card);
        let r = row(ui, card, POLAR_COOLER_TITLE, None, true);
        let on = files::polar_cooler_attached(&s.printer);
        let (tx, ty) = (r.right() - toggle::WIDTH, r.center_y() - toggle::HEIGHT / 2.0);
        toggle::toggle(ui, tx, ty, on, card, Action::Settings(Act::PolarCoolerAttached(!on)), ready);
        y = card.bottom() + GAP;
    }

    if runout_row(&s.printer) {
        let modes = runout_choices(ui);
        y = choice_row(ui, y, RUNOUT_TITLE, &modes, runout_mode(&s.printer), Act::BoxRunout, ready) + GAP;
    }

    let (has_tune, has_light) = alert_rows(&s.printer);
    if has_tune {
        let chosen = tune(&s.printer);
        let (name, play_w, _) = tune_widths(ui, s);
        let play_label = Label::new(ui.tr("Play"), 16.0).icon(Icon::Play, 16.0);
        let height = tune_row_height(ui, s);
        let card = Rect::new(c.x, y, c.w, height + if has_light { ROW } else { 0.0 });
        widgets::card(ui, card);
        let r = control_row(ui, Rect::new(c.x, y, c.w, height), TUNE_TITLE);
        let play = Rect::new(r.right() - play_w, r.center_y() - 22.0, play_w, 44.0);
        let can_play = ready && chosen != "off";
        widgets::button(ui, play, ButtonKind::Plain, play_label, Action::Settings(Act::PlayTune), can_play);
        open_button(
            ui,
            play.x - 8.0,
            r.center_y(),
            ui.tr(name),
            Action::Settings(Act::Choose(Some(Choose::Tune))),
            ready,
        );
        if has_light {
            let at = Rect::new(c.x, y + height, c.w, ROW);
            let r = row(ui, at, "Light the RGB light while a load waits", None, false);
            let on = alert_light(&s.printer);
            let (tx, ty) = (r.right() - toggle::WIDTH, r.center_y() - toggle::HEIGHT / 2.0);
            toggle::toggle(ui, tx, ty, on, at, Action::Settings(Act::AlertLight(!on)), ready);
        }
        y = card.bottom() + GAP;
    }

    if finish_light_row(&s.printer) {
        let card = Rect::new(c.x, y, c.w, ROW);
        widgets::card(ui, card);
        let r = row(ui, card, FINISH_LIGHT_TITLE, None, true);
        let on = finish_light(&s.printer);
        let (tx, ty) = (r.right() - toggle::WIDTH, r.center_y() - toggle::HEIGHT / 2.0);
        toggle::toggle(ui, tx, ty, on, card, Action::Settings(Act::FinishLight(!on)), ready);
        y = card.bottom() + GAP;
    }

    if s.printer.has(QUIET_HOURS) {
        y = quiet_card(ui, s, quiet, y) + GAP;
    }

    if s.timelapse.present {
        let card = Rect::new(c.x, y, c.w, ROW);
        widgets::card(ui, card);
        let r = row(ui, card, "Timelapse", None, true);
        let shown = match &s.timelapse.settings {
            Some(_) if s.timelapse.enabled() => ui.tr("On"),
            Some(_) => ui.tr("Off"),
            None => ui.tr("Settings"),
        };
        open_button(ui, r.right(), r.center_y(), shown, Action::Settings(Act::Timelapse), s.connected);
    }
}

/// The tune's list, or the day's hours for Quiet hours' start or end, over the pane.
pub fn choices(ui: &mut Ui<Action>, s: &State, choose: Option<Choose>, quiet: Option<[u32; 2]>) {
    if let Some(Choose::QuietHour(end)) = choose {
        quiet_hour_picker(ui, s, end.min(1), quiet);
        return;
    }
    if choose != Some(Choose::Tune) {
        return;
    }
    let chosen = tune(&s.printer);
    let list: Vec<Choice<Action>> = TUNES
        .iter()
        .map(|(id, name)| Choice {
            label: ui.tr(name),
            action: Action::Settings(Act::Tune(id.to_string())),
            chosen: *id == chosen,
        })
        .collect();
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    picker::picker(ui, screen, ui.tr("External spool load tune"), &list, Action::Settings(Act::Choose(None)));
}

/// The day's hours for Quiet hours' start (0) or end (1), six to a row, the one shown now chosen.
fn quiet_hour_picker(ui: &mut Ui<Action>, s: &State, end: usize, quiet: Option<[u32; 2]>) {
    let shown = quiet_hours_shown(s, quiet)[end];
    let labels: Vec<String> = (0..24).map(|h| hour_label(s, h)).collect();
    let list: Vec<Choice<Action>> = labels
        .iter()
        .zip(0u32..)
        .map(|(label, h)| Choice { label, action: Action::Settings(Act::QuietHour(end, h)), chosen: h == shown })
        .collect();
    let title = ui.tr(if end == 0 { "Start hour" } else { "End hour" });
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    picker::grid(ui, screen, title, &list, 6, Action::Settings(Act::Choose(None)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_saved_minutes_as_vo_ui_does() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["save_variables"]}));
        assert_eq!(motors_off_minutes(&p), 5, "unsaved");
        for (saved, shown) in [(json!(30), 30), (json!(0), 0), (json!(60.0), 60), (json!(15), 5), (json!("soon"), 5)] {
            p.merge(&json!({"save_variables": {"variables": {"vo_motors_off_minutes": saved}}}));
            assert_eq!(motors_off_minutes(&p), shown, "{saved}");
        }
    }

    fn frame(language: crate::data::i18n::Language, scroll: f32) -> crate::ui::frame::Frame<Action> {
        frame_of("settings-printer.json", language, scroll)
    }

    fn frame_of(name: &str, language: Language, scroll: f32) -> crate::ui::frame::Frame<Action> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        let (mut s, v) = crate::fixture::load(&path).unwrap();
        s.system.prefs.language = language;
        let look = crate::screens::Look::new(&s.identity);
        let fonts = crate::gfx::text::Fonts::new();
        let mut ui = Ui::new(&fonts, &look.theme, None).language(language);
        draw(&mut ui, &s, scroll, v.settings.quiet_hours);
        ui.finish()
    }

    #[test]
    fn reads_quiet_hours_as_vo_ui_does() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["save_variables", QUIET_HOURS]}));
        assert!(!quiet_hours_on(&p), "unsaved");
        assert_eq!(quiet_window(&p), [22, 8], "unsaved");
        assert_eq!((QuietNumber::Speed.read(&p), QuietNumber::Exhaust.read(&p)), (75.0, 50.0), "unsaved");
        assert_eq!((switch(&p, QUIET_LIGHTS, true), switch(&p, QUIET_BEEPER, true)), (true, true), "unsaved");
        for (saved, shown) in [
            (json!(0), 0),
            (json!(23), 23),
            (json!(6.0), 6),
            (json!(" 7 "), 7),
            (json!(6.5), 22),
            (json!(24), 22),
            (json!(-1), 22),
            (json!(""), 22),
            (json!(true), 22),
            (json!("late"), 22),
        ] {
            p.merge(&json!({"save_variables": {"variables": {"vo_quiet_hours_start": saved}}}));
            assert_eq!(quiet_window(&p)[0], shown, "{saved}");
        }
        for (saved, speed, exhaust) in
            [(json!(80), 80.0, 80.0), (json!(20), 50.0, 20.0), (json!(150), 100.0, 100.0), (json!("x"), 75.0, 50.0)]
        {
            p.merge(&json!({"save_variables": {"variables": {
                "vo_quiet_hours_speed": saved, "vo_quiet_hours_exhaust": saved}}}));
            assert_eq!((QuietNumber::Speed.read(&p), QuietNumber::Exhaust.read(&p)), (speed, exhaust), "{saved}");
        }
        p.merge(&json!({"save_variables": {"variables": {"vo_quiet_hours": 1}}}));
        assert!(quiet_hours_on(&p));
        assert_eq!(QuietNumber::Speed.step(100.0, true), None);
        assert_eq!(QuietNumber::Speed.step(100.0, false), Some(95.0));
        assert_eq!(QuietNumber::Speed.step(52.0, false), Some(50.0));
        assert_eq!(QuietNumber::Speed.step(50.0, false), None);
        assert_eq!(QuietNumber::Exhaust.step(0.0, true), Some(10.0));
        assert_eq!(QuietNumber::Exhaust.step(0.0, false), None);
    }

    #[test]
    fn quiet_hours_rows_follow_the_printers_hardware() {
        use QuietRow::*;
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["save_variables", "fan_generic chamber_circulation_fan", "vo_beeper"]}));
        assert!(quiet_rows(&p).is_empty(), "no module");
        p.set_objects(&json!({"objects": [QUIET_HOURS]}));
        assert_eq!(quiet_rows(&p), [Switch, Hours, Speed]);
        p.set_objects(&json!({"objects": [QUIET_HOURS, "neopixel RGB", "vo_beeper"]}));
        assert_eq!(quiet_rows(&p), [Switch, Hours, Speed, Lights, Beeper]);
        p.set_objects(
            &json!({"objects": [QUIET_HOURS, "output_pin caselight", "fan_generic chamber_circulation_fan"]}),
        );
        assert_eq!(quiet_rows(&p), [Switch, Hours, Speed, Exhaust, Lights]);
    }

    #[test]
    fn quiet_hours_controls_are_reachable_and_stay_tappable_while_off() {
        for name in ["settings-printer-quiet-hours.json", "settings-printer-quiet-hours-off-12-hour.json"] {
            for language in
                [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
            {
                let (top, bottom) = (frame_of(name, language, 0.0), frame_of(name, language, f32::MAX));
                let hits: Vec<&Action> = top.hits.iter().chain(&bottom.hits).map(|(_, a)| a).collect();
                let on = name == "settings-printer-quiet-hours.json";
                for action in [
                    Act::QuietSwitch(QUIET_HOURS, !on),
                    Act::Choose(Some(Choose::QuietHour(0))),
                    Act::Choose(Some(Choose::QuietHour(1))),
                    Act::QuietStep(QuietNumber::Speed, false),
                    Act::QuietStep(QuietNumber::Speed, true),
                    Act::QuietStep(QuietNumber::Exhaust, true),
                    Act::QuietSwitch(QUIET_LIGHTS, on),
                    Act::QuietSwitch(QUIET_BEEPER, false),
                ] {
                    let action = Action::Settings(action);
                    assert!(hits.contains(&&action), "{name} {language:?}: {action:?} is unreachable");
                }
            }
        }
    }

    #[test]
    fn hours_show_on_the_printers_clock_and_equal_hours_say_why() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/settings-printer-quiet-hours.json");
        let (mut s, _) = crate::fixture::load(&path).unwrap();
        assert_eq!((hour_label(&s, 23), hour_label(&s, 7)), ("23:00".into(), "07:00".into()));
        s.twelve_hour = true;
        assert_eq!((hour_label(&s, 23), hour_label(&s, 7)), ("11 PM".into(), "7 AM".into()));
        let look = crate::screens::Look::new(&s.identity);
        let fonts = crate::gfx::text::Fonts::new();
        let ui = Ui::new(&fonts, &look.theme, None);
        assert!(hours_error(&ui, &s, [23, 7]).is_empty());
        assert_eq!(hours_error(&ui, &s, [7, 7]), [QUIET_INVALID]);
        assert_eq!(quiet_hours_shown(&s, Some([7, 7])), [7, 7]);
        assert_eq!(quiet_hours_shown(&s, None), [23, 7]);
    }

    #[test]
    fn printer_scroll_keeps_every_control_reachable_and_clipped() {
        use crate::data::i18n::Language;
        for language in
            [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
        {
            let (top, bottom) = (frame(language, 0.0), frame(language, f32::MAX));
            let mut expected: Vec<Action> =
                MOTORS_OFF_CHOICES.iter().map(|m| Action::Settings(Act::MotorsOff(*m))).collect();
            expected.extend(CHAMBER_AUX_FAN_CHOICES.iter().map(|p| Action::Settings(Act::ChamberAuxFan(*p))));
            for f in Field::ALL {
                expected.extend([0, 1].map(|axis| Action::Settings(Act::MeshOpen(f, axis))));
            }
            expected.push(Action::Settings(Act::MeshReset(Field::Count)));
            expected.push(Action::Settings(Act::PolarCoolerAttached(false)));
            expected.extend(RunoutMode::ALL.map(|m| Action::Settings(Act::BoxRunout(m))));
            expected.extend([
                Action::Settings(Act::PlayTune),
                Action::Settings(Act::Choose(Some(Choose::Tune))),
                Action::Settings(Act::AlertLight(false)),
                Action::Settings(Act::FinishLight(false)),
                Action::Settings(Act::Timelapse),
            ]);
            for action in expected {
                assert!(
                    [top.hits.as_slice(), bottom.hits.as_slice()].into_iter().flatten().any(|(_, a)| *a == action),
                    "{language:?}: {action:?} is unreachable"
                );
            }
            for frame in [&top, &bottom] {
                assert!(frame.hits.iter().all(|(r, _)| {
                    r.x >= viewport().x
                        && r.right() <= viewport().right()
                        && r.y >= viewport().y
                        && r.bottom() <= viewport().bottom()
                }));
            }
        }
    }

    #[test]
    fn the_bed_mesh_offers_reset_only_where_a_value_isnt_printer_cfgs() {
        for language in [crate::data::i18n::Language::English, crate::data::i18n::Language::Russian] {
            let (top, bottom) = (frame(language, 0.0), frame(language, f32::MAX));
            let hits: Vec<_> = top.hits.iter().chain(&bottom.hits).collect();
            let resets: Vec<_> = Field::ALL
                .into_iter()
                .filter(|f| hits.iter().any(|(_, a)| *a == Action::Settings(Act::MeshReset(*f))))
                .collect();
            assert_eq!(resets, [Field::Count], "{language:?}");
        }
        assert_eq!(mesh_reset_label(Language::English, Field::Count, [9.0, 9.0]), "Reset to 9 × 9");
        assert_eq!(mesh_reset_label(Language::English, Field::Min, [15.0, 15.5]), "Reset to 15, 15.5 mm");
        assert_eq!(mesh_reset_label(Language::Russian, Field::Max, [375.0, 375.0]), "Сбросить: 375, 375 mm");
    }

    #[test]
    fn the_bed_mesh_keypad_takes_whole_numbers_in_range() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["save_variables", mesh_grid::OBJECT]}));
        p.merge(&json!({mesh_grid::OBJECT: {"mesh_min": [15, 15], "mesh_max": [375, 375], "probe_count": [9, 9],
                                            "probe_count_limits": [4, 11], "min_span": 20.0}}));
        let grid = mesh_grid::read(&p).unwrap();
        let k = |field, entry: &str| MeshKeypad { field, axis: 0, entry: entry.into(), fresh: false };
        assert_eq!(mesh_entry(&grid, &k(Field::Min, "355")), Some(355.0));
        assert_eq!(mesh_entry(&grid, &k(Field::Min, "356")), None, "under 20 mm from the maximum");
        assert_eq!(mesh_entry(&grid, &k(Field::Min, "14")), None, "off printer.cfg's area");
        assert_eq!(mesh_entry(&grid, &k(Field::Count, "11")), Some(11.0));
        assert_eq!(mesh_entry(&grid, &k(Field::Count, "3")), None);
        assert_eq!(mesh_entry(&grid, &k(Field::Count, "")), None);
    }

    #[test]
    fn reads_the_chamber_aux_fan_speed_as_vo_ui_does() {
        let mut p = Printer::default();
        p.set_objects(
            &json!({"objects": ["save_variables", "heater_generic chamber", "fan_generic auxiliary_cooling_fan"]}),
        );
        assert_eq!(chamber_aux_fan(&p), 50, "unsaved");
        assert!(chamber_aux_fan_row(&p));
        for (saved, shown) in
            [(json!(0), 0), (json!(100.0), 100), (json!("25"), 25), (json!(40), 50), (json!("fast"), 50)]
        {
            p.merge(&json!({"save_variables": {"variables": {"vo_chamber_heat_aux_fan": saved}}}));
            assert_eq!(chamber_aux_fan(&p), shown, "{saved}");
        }
        p.set_objects(&json!({"objects": ["save_variables", "fan_generic auxiliary_cooling_fan"]}));
        assert!(!chamber_aux_fan_row(&p), "no chamber heater");
    }

    #[test]
    fn reads_the_load_alert_as_vo_ui_does() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["save_variables", "vo_load_alert"]}));
        assert_eq!((tune(&p), alert_light(&p)), ("fanfare", true), "unsaved");
        assert_eq!(alert_rows(&p), (true, false), "no RGB light");
        for (saved, shown) in
            [(json!("Robot "), "robot"), (json!("off"), "off"), (json!("loud"), "fanfare"), (json!(3), "fanfare")]
        {
            p.merge(&json!({"save_variables": {"variables": {"vo_load_alert_tune": saved}}}));
            assert_eq!(tune(&p), shown, "{saved}");
        }
        for (saved, on) in [(json!(0), false), (json!(1), true), (json!("off"), false), (json!("yes"), true)] {
            p.merge(&json!({"save_variables": {"variables": {"vo_load_alert_light": saved}}}));
            assert_eq!(alert_light(&p), on, "{saved}");
        }
        p.set_objects(&json!({"objects": ["vo_load_alert", "neopixel RGB"]}));
        assert_eq!(alert_rows(&p), (true, true));
        p.set_objects(&json!({"objects": ["neopixel RGB"]}));
        assert_eq!(alert_rows(&p), (false, false));
    }

    #[test]
    fn reads_the_finish_light_as_vo_ui_does() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["save_variables", "vo_finish_light"]}));
        assert!(finish_light(&p), "unsaved");
        assert!(!finish_light_row(&p), "no RGB light");
        for (saved, on) in [(json!(0), false), (json!(1), true), (json!("off"), false), (json!("yes"), true)] {
            p.merge(&json!({"save_variables": {"variables": {"vo_finish_light": saved}}}));
            assert_eq!(finish_light(&p), on, "{saved}");
        }
        p.set_objects(&json!({"objects": ["vo_finish_light", "neopixel RGB"]}));
        assert!(finish_light_row(&p));
        p.set_objects(&json!({"objects": ["neopixel RGB"]}));
        assert!(!finish_light_row(&p), "no module");
    }

    #[test]
    fn reads_the_runout_setting_as_vo_ui_does() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["save_variables", "vo_box_runout_continue"]}));
        assert_eq!(runout_mode(&p), RunoutMode::Pause, "nothing saved or reported");
        assert!(!runout_row(&p), "no Box");
        p.merge(&json!({"vo_box_runout_continue": {"mode": "type"}}));
        assert_eq!(runout_mode(&p), RunoutMode::Type, "in use while unsaved");
        for (saved, shown) in [
            (json!(" Type_Color "), RunoutMode::TypeColor),
            (json!("pause"), RunoutMode::Pause),
            (json!("type"), RunoutMode::Type),
            (json!("later"), RunoutMode::Type),
            (json!(1), RunoutMode::Type),
        ] {
            p.merge(&json!({"save_variables": {"variables": {"vo_box_runout": saved, "box_count": 1}}}));
            assert_eq!(runout_mode(&p), shown, "{saved}");
        }
        assert!(runout_row(&p));
        p.set_objects(&json!({"objects": ["save_variables"]}));
        assert!(!runout_row(&p), "no vo_box_runout_continue");
    }
}
