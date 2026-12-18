//! Bed screws (mockups `bed-screws-*` in `ui/dev/vo-screen/bed-screws.tsx`, approved 2026-12-16): Settings →
//! Calibration → Bed screws. Its check homes, runs Z tilt where the printer has it, then Klipper's
//! `SCREWS_TILT_CALCULATE`, and shows how far and which way to turn each screw. Level by hand runs Klipper's
//! `BED_SCREWS_ADJUST`, and the page opens by itself when that helper starts from anywhere. Valve Oil UI's Tune → Bed
//! → Bed leveling sends the same commands in the same order and shows the same states.

use super::frame::CONTENT;
use super::settings::Act as SettingsAct;
use super::Action;
use crate::data::commands::Call;
use crate::data::i18n::Language;
use crate::data::printer::Klippy;
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, ButtonKind, Label, Tone, BOLD, CONTROL, SEMIBOLD};
use serde_json::Value;
use std::rc::Rc;

pub const CHECK: &str = "SCREWS_TILT_CALCULATE";
pub const BY_HAND: &str = "BED_SCREWS_ADJUST";
/// Klipper's objects and configuration sections for the check and the by-hand helper.
pub const TILT: &str = "screws_tilt_adjust";
pub const HELPER: &str = "bed_screws";
/// A screw within this many minutes of a turn needs no turning, as Valve Oil UI marks it.
const LEVEL_MINUTES: u32 = 6;

/// Where the check is: Klipper runs one command at a time, and each answer starts the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Homing,
    ZTilt,
    Probing,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Ready,
    /// The check this page started; `full` when it homes and runs Z tilt first, not "Again without homing".
    Running { stage: Stage, full: bool },
    /// Level by hand's own G28 (`homing`), then `BED_SCREWS_ADJUST` moving to the first screw.
    StartingByHand { homing: bool },
    /// Klipper refused a command: its message.
    Failed(String),
    /// The connection went while a command ran, so the screen can't say how it ended.
    Interrupted,
}

/// The page, whether it shows, and the check it started. Klipper keeps the results and the by-hand helper's state.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BedScrewsView {
    pub open: bool,
    pub phase: Phase,
    /// The screw the latest `probe at` line was nearest while the check probes.
    pub probed: Option<usize>,
    /// Local command generation, so an old reply can't move a later run on.
    pub command_id: u64,
    /// Klipper's by-hand helper as last seen, so the page opens once when it starts.
    pub helper_seen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Open the page from Calibration.
    Open,
    /// Ask before the check moves the printer.
    Check,
    /// The question answered: start the check.
    ConfirmCheck,
    /// Check again without homing or Z tilt.
    Again,
    /// Ask before Level by hand moves the printer.
    ByHand,
    ConfirmByHand,
    Accept,
    Adjusted,
    Abort,
}

/// What a confirmation asks before the printer moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Check,
    ByHand,
}

/// A screw from the printer's configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct Screw {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

/// A screw's line in Klipper's results.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub base: bool,
    pub clockwise: bool,
    /// Minutes of a full turn, as a clock face: 75 is one full turn and a quarter.
    pub minutes: u32,
    /// Height against the base screw.
    pub dz: f64,
}

impl Turn {
    pub fn level(&self) -> bool {
        self.base || self.minutes < LEVEL_MINUTES
    }
}

fn has_command(s: &State, command: &str) -> bool {
    s.commands.iter().any(|c| c == command)
}

/// A configuration section's screws, `screw1`… with their names, or "Screw N".
pub fn screws(s: &State, section: &str) -> Vec<Screw> {
    let Some(cfg) = s.printer.settings.get(section) else { return Vec::new() };
    let mut out = Vec::new();
    for i in 1.. {
        let Some(xy) = cfg.get(format!("screw{i}")).and_then(Value::as_array) else { break };
        let (Some(x), Some(y)) = (xy.first().and_then(Value::as_f64), xy.get(1).and_then(Value::as_f64)) else { break };
        // Klipper names a screw without one "screw at X,Y".
        let name = cfg
            .get(format!("screw{i}_name"))
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty() && !n.starts_with("screw at "));
        let name = name.map(str::to_string).unwrap_or_else(|| screw_n(s.language(), i));
        out.push(Screw { name, x, y });
    }
    out
}

fn screw_n(language: Language, n: usize) -> String {
    format!("{} {n}", language.select("Screw", "Винт"))
}

/// The printer has the check: Klipper's `[screws_tilt_adjust]` and its command.
pub fn has_check(s: &State) -> bool {
    has_command(s, CHECK) && !screws(s, TILT).is_empty()
}

/// The printer has Klipper's by-hand helper.
pub fn has_by_hand(s: &State) -> bool {
    has_command(s, BY_HAND) && !screws(s, HELPER).is_empty()
}

/// Calibration offers Bed screws where the printer has either tool.
pub fn available(s: &State) -> bool {
    has_check(s) || has_by_hand(s)
}

/// Klipper's by-hand helper waits at a screw.
pub fn helper_active(s: &State) -> bool {
    s.printer.get(HELPER, "is_active").as_bool() == Some(true)
}

/// Klipper's results, in screw order, with each screw's height against the base screw.
pub fn results(s: &State, count: usize) -> Vec<Turn> {
    let r = s.printer.get(TILT, "results");
    let mut raw = Vec::new();
    for i in 1..=count {
        let e = &r[format!("screw{i}")];
        let Some(z) = e["z"].as_f64() else { return Vec::new() };
        let minutes = e["adjust"]
            .as_str()
            .and_then(|a| a.split_once(':'))
            .and_then(|(h, m)| Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?))
            .unwrap_or(0);
        raw.push((z, e["is_base"].as_bool() == Some(true), e["sign"].as_str() != Some("CCW"), minutes));
    }
    let base = raw.iter().find(|(_, base, _, _)| *base).map_or(0.0, |(z, ..)| *z);
    raw.into_iter()
        .map(|(z, base_screw, clockwise, minutes)| Turn { base: base_screw, clockwise, minutes, dz: z - base })
        .collect()
}

/// The largest height difference from the base screw. Klipper's own `max_deviation` is only its MAX_DEVIATION
/// parameter.
pub fn max_deviation(turns: &[Turn]) -> f64 {
    turns.iter().map(|t| t.dz.abs()).fold(0.0, f64::max)
}

/// The screw a `probe at X,Y is z=` console line probed: the nearest one.
pub fn probed_screw(line: &str, screws: &[Screw]) -> Option<usize> {
    let rest = line.trim_start_matches("//").trim().strip_prefix("probe at ")?;
    let (xy, _) = rest.split_once(" is z=")?;
    let (x, y) = xy.split_once(',')?;
    let (x, y) = (x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?);
    screws
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (a.x - x).powi(2) + (a.y - y).powi(2);
            let db = (b.x - x).powi(2) + (b.y - y).powi(2);
            da.total_cmp(&db)
        })
        .map(|(i, _)| i)
}

/// The screws the by-hand helper has accepted: the `accepted` ones just before `current`, wrapping round, since it
/// starts over at the first screw and keeps its count.
pub fn accepted(current: usize, accepted: i64, count: usize) -> Vec<bool> {
    let mut out = vec![false; count];
    if count == 0 {
        return out;
    }
    let n = (accepted.max(0) as usize).min(count);
    for k in 1..=n {
        out[(current + count * 2 - k) % count] = true;
    }
    out
}

/// Why nothing can start now. The app checks again before it sends anything.
pub fn blocked(s: &State) -> Option<&'static str> {
    if !s.connected {
        return Some("Moonraker is offline.");
    }
    if !s.printer.ready() {
        return Some("Wait for Klipper to be ready.");
    }
    if s.printer.job_active() {
        return Some("Finish or cancel the print before calibration.");
    }
    if s.printer.text("idle_timeout", "state").eq_ignore_ascii_case("printing") || helper_active(s) {
        return Some("Wait for the current printer operation to finish.");
    }
    None
}

impl BedScrewsView {
    /// A command this page sent is running. The screen stays awake until it ends.
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Running { .. } | Phase::StartingByHand { .. })
    }

    /// The check probes, so console lines say which screw.
    pub fn probing(&self) -> bool {
        matches!(self.phase, Phase::Running { stage: Stage::Probing, .. })
    }
}

fn homed(s: &State) -> bool {
    s.printer.text("toolhead", "homed_axes") == "xyz"
}

fn stage_call(stage: Stage) -> Call {
    Call::gcode(
        match stage {
            Stage::Homing => "G28",
            Stage::ZTilt => "Z_TILT_ADJUST",
            Stage::Probing => CHECK,
        }
        .into(),
    )
}

/// Starts the check: from its home when `full`, else Klipper's probing alone.
pub fn check(s: &State, view: &mut BedScrewsView, full: bool) -> Option<Call> {
    if view.busy() || blocked(s).is_some() || !has_check(s) || (!full && !homed(s)) {
        return None;
    }
    view.command_id = view.command_id.wrapping_add(1);
    view.probed = None;
    let stage = if full { Stage::Homing } else { Stage::Probing };
    view.phase = Phase::Running { stage, full };
    Some(stage_call(stage))
}

/// Starts Level by hand: its home where the printer isn't homed, else the helper.
pub fn by_hand(s: &State, view: &mut BedScrewsView) -> Option<Call> {
    if view.busy() || blocked(s).is_some() || !has_by_hand(s) {
        return None;
    }
    view.command_id = view.command_id.wrapping_add(1);
    let homing = !homed(s);
    view.phase = Phase::StartingByHand { homing };
    Some(Call::gcode(if homing { "G28" } else { BY_HAND }.into()))
}

/// The running command answered: the next command to send, if any.
pub fn completed(s: &State, view: &mut BedScrewsView) -> Option<Call> {
    match view.phase {
        Phase::Running { stage: Stage::Homing, full } => {
            let stage = if s.printer.has("z_tilt") { Stage::ZTilt } else { Stage::Probing };
            view.phase = Phase::Running { stage, full };
            Some(stage_call(stage))
        }
        Phase::Running { stage: Stage::ZTilt, full } => {
            view.phase = Phase::Running { stage: Stage::Probing, full };
            Some(stage_call(Stage::Probing))
        }
        Phase::StartingByHand { homing: true } => {
            view.phase = Phase::StartingByHand { homing: false };
            Some(Call::gcode(BY_HAND.into()))
        }
        Phase::Running { stage: Stage::Probing, .. } | Phase::StartingByHand { homing: false } => {
            view.phase = Phase::Ready;
            None
        }
        _ => None,
    }
}

pub fn failed(view: &mut BedScrewsView, message: impl Into<String>) {
    if view.busy() {
        view.phase = Phase::Failed(message.into());
    }
}

pub fn interrupted(view: &mut BedScrewsView) {
    if view.busy() {
        view.phase = Phase::Interrupted;
    }
}

/// A console line while the check probes.
pub fn report(s: &State, view: &mut BedScrewsView, line: &str) -> bool {
    if !view.probing() {
        return false;
    }
    let Some(i) = probed_screw(line, &screws(s, TILT)) else { return false };
    let changed = view.probed != Some(i);
    view.probed = Some(i);
    changed
}

/// The confirmation each start asks: question and what happens.
pub fn question(s: &State, ask: Ask) -> (&'static str, &'static str) {
    match ask {
        Ask::Check if s.printer.has("z_tilt") => (
            "Check bed screws?",
            "The printer homes, levels the bed with Z tilt, then probes beside each screw. Clear the bed first.",
        ),
        Ask::Check => ("Check bed screws?", "The printer homes, then probes beside each screw. Clear the bed first."),
        Ask::ByHand => {
            ("Level by hand?", "The printer homes, then lowers the nozzle to each screw in turn. Clear the bed first.")
        }
    }
}

fn action(a: Act) -> Action {
    Action::BedScrews(a)
}

// ---- drawing ---------------------------------------------------------------------------------------------------------

/// The map's width; the summary and buttons take the rest.
const SIDE: f32 = 272.0;
const DIAL: f32 = 64.0;

/// The top bar: Back and the page's name.
pub fn title(ui: &mut Ui<Action>, r: Rect) {
    let ink = ui.theme.ink;
    let back = Rect::new(r.x, r.center_y() - 19.0, 44.0, 38.0);
    let label = Label::new("", 15.0).icon(Icon::ArrowLeft, 20.0);
    widgets::button(ui, back, ButtonKind::Plain, label, Action::Settings(SettingsAct::Back), true);
    let x = back.right() + 8.0;
    widgets::text(ui, x, r.center_y() - lh(18.0) / 2.0, lh(18.0), ui.tr("Bed screws"), TextStyle::new(18.0, BOLD), ink);
}

/// What a screw's corner shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cell<'t> {
    Idle,
    Waiting,
    Probing,
    Probed,
    Result(&'t Turn),
    Here,
    Accepted,
}

pub fn draw(ui: &mut Ui<Action>, s: &State, view: &BedScrewsView) {
    let area = CONTENT;
    let map = Rect::new(area.x, area.y, area.w - SIDE - 12.0, area.h);
    let side = Rect::new(map.right() + 12.0, area.y, SIDE, area.h);
    if helper_active(s) {
        let list = screws(s, HELPER);
        let current = s.printer.num(HELPER, "current_screw").unwrap_or(0.0).max(0.0) as usize;
        let count = s.printer.num(HELPER, "accepted_screws").unwrap_or(0.0) as i64;
        let done = accepted(current, count, list.len());
        let cells: Vec<Cell> = (0..list.len())
            .map(|i| {
                if i == current {
                    Cell::Here
                } else if done[i] {
                    Cell::Accepted
                } else {
                    Cell::Idle
                }
            })
            .collect();
        bed_map(ui, map, &list, &cells);
        by_hand_side(ui, s, side, &list, current, count.max(0) as usize);
        return;
    }
    let list = if has_check(s) { screws(s, TILT) } else { screws(s, HELPER) };
    let turns = if has_check(s) { results(s, list.len()) } else { Vec::new() };
    match &view.phase {
        Phase::Running { stage, full } => {
            let probing = if *stage == Stage::Probing { Some(view.probed.unwrap_or(0)) } else { None };
            let cells: Vec<Cell> = (0..list.len())
                .map(|i| match probing {
                    Some(p) if i < p => Cell::Probed,
                    Some(p) if i == p => Cell::Probing,
                    Some(_) => Cell::Waiting,
                    None => Cell::Waiting,
                })
                .collect();
            bed_map(ui, map, &list, &cells);
            running_side(ui, s, side, *stage, *full, probing.unwrap_or(0), list.len());
        }
        Phase::StartingByHand { homing } => {
            let list = screws(s, HELPER);
            bed_map(ui, map, &list, &vec![Cell::Idle; list.len()]);
            card_text(ui, side, "Level by hand", if *homing { "Homing…" } else { "Moving to the first screw…" });
        }
        Phase::Failed(_) | Phase::Interrupted => {
            bed_map(ui, map, &list, &vec![Cell::Idle; list.len()]);
            failed_side(ui, s, side, &view.phase);
        }
        Phase::Ready if !turns.is_empty() => {
            let cells: Vec<Cell> = turns.iter().map(Cell::Result).collect();
            bed_map(ui, map, &list, &cells);
            results_side(ui, s, side, &turns);
        }
        Phase::Ready => {
            bed_map(ui, map, &list, &vec![Cell::Idle; list.len()]);
            ready_side(ui, s, side);
        }
    }
}

/// The bed from above, front at the bottom, each screw's cell in the corner of its quadrant.
fn bed_map(ui: &mut Ui<Action>, area: Rect, screws: &[Screw], cells: &[Cell]) {
    let t = ui.theme;
    let label_h = 20.0;
    let bed = Rect::new(area.x, area.y, area.w, area.h - label_h);
    let (inset, line, line_strong, ink_3) = (t.inset, t.line, t.line_strong, t.ink_3);
    ui.push(Step::Box {
        r: bed,
        radius: 12.0,
        fill: inset,
        ring: Some(crate::ui::step::Ring::inset(line_strong, 1.0)),
    });
    // A faint grid, as a bed plate, inside the rounded corners.
    let grid = line.with_alpha(0.4);
    let mut x = bed.x + 40.0;
    while x < bed.right() - 4.0 {
        ui.push(Step::Box { r: Rect::new(x, bed.y + 1.0, 1.0, bed.h - 2.0), radius: 0.0, fill: grid, ring: None });
        x += 40.0;
    }
    let mut y = bed.y + 40.0;
    while y < bed.bottom() - 4.0 {
        ui.push(Step::Box { r: Rect::new(bed.x + 1.0, y, bed.w - 2.0, 1.0), radius: 0.0, fill: grid, ring: None });
        y += 40.0;
    }
    let front = ui.tr("Front").to_uppercase();
    let style = widgets::SECTION_LABEL;
    let w = ui.measure(&front, &style);
    widgets::text(ui, bed.center_x() - w / 2.0, bed.bottom() + 4.0, lh(11.0), &front, style, ink_3);
    if screws.is_empty() {
        return;
    }
    let (x0, x1) = screws.iter().fold((f64::MAX, f64::MIN), |(a, b), s| (a.min(s.x), b.max(s.x)));
    let (y0, y1) = screws.iter().fold((f64::MAX, f64::MIN), |(a, b), s| (a.min(s.y), b.max(s.y)));
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let inner = bed.inset(16.0);
    for (screw, cell) in screws.iter().zip(cells) {
        let right = screw.x > cx;
        let rear = screw.y > cy;
        screw_cell(ui, inner, &screw.name, *cell, right, rear);
    }
}

/// A screw's dial and lines, in its corner of `inner`: the dial toward the outside edge, the text toward the middle.
fn screw_cell(ui: &mut Ui<Action>, inner: Rect, name: &str, cell: Cell, right: bool, rear: bool) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, good, accent_ink) = (t.ink, t.ink_2, t.ink_3, t.good, t.accent_ink);
    // The text's lines: (text, size, weight, color, line height).
    let mut lines: Vec<(String, f32, u16, Color, f32)> = vec![(name.to_string(), 14.0, SEMIBOLD, ink_2, 14.0 * 1.25)];
    let small = |s: &str, c: Color| (s.to_string(), 13.0, 400u16, c, 13.0 * 1.25);
    match cell {
        Cell::Idle => {}
        Cell::Waiting => lines.push(small(ui.tr("Waiting"), ink_3)),
        Cell::Probing => lines.push((ui.tr("Probing…").into(), 13.0, SEMIBOLD, accent_ink, 13.0 * 1.25)),
        Cell::Probed => lines.push(small(ui.tr("Probed"), ink_3)),
        Cell::Here => lines.push((ui.tr("Nozzle here").into(), 13.0, SEMIBOLD, accent_ink, 13.0 * 1.25)),
        Cell::Accepted => lines.push((ui.tr("Accepted").into(), 13.0, SEMIBOLD, good, 13.0 * 1.25)),
        Cell::Result(turn) if turn.base => {
            lines.push((ui.tr("Base").into(), 20.0, BOLD, ink_2, 20.0 * 1.25));
            lines.push(small(ui.tr("Don't turn"), ink_3));
        }
        Cell::Result(turn) => {
            let level = turn.level();
            lines.push((clock(turn.minutes), 26.0, BOLD, if level { good } else { ink }, 26.0 * 1.25));
            let way = if level {
                ui.tr("Level")
            } else if turn.clockwise {
                ui.tr("Clockwise")
            } else {
                ui.tr("Counterclockwise")
            };
            lines.push(small(way, ink_2));
            lines.push(small(&signed_mm(turn.dz), ink_3));
        }
    }
    let text_h: f32 = lines.iter().map(|l| l.4).sum();
    let h = DIAL.max(text_h);
    let top = if rear { inner.y } else { inner.bottom() - h };
    let dial_x = if right { inner.right() - DIAL } else { inner.x };
    let dial_cy = top + h / 2.0;
    dial(ui, dial_x + DIAL / 2.0, dial_cy, cell);
    // Up to a few pixels past the middle: the cell across the bed is as narrow.
    let width = inner.w / 2.0 - DIAL - 4.0;
    let mut y = dial_cy - text_h / 2.0;
    for (text, size, weight, color, line_h) in lines {
        let style = TextStyle::new(size, weight);
        let fitted = ui.fit(&text, &style, width);
        if right {
            widgets::text_right(ui, dial_x - 12.0, y, line_h, &fitted, style, color);
        } else {
            widgets::text(ui, dial_x + DIAL + 12.0, y, line_h, &fitted, style, color);
        }
        y += line_h;
    }
}

/// 75 minutes as Klipper's "01:15".
fn clock(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// "+0.175 mm" or "−0.875 mm", with a true minus sign.
fn signed_mm(dz: f64) -> String {
    let sign = if dz < -0.0005 { "−" } else { "+" };
    format!("{sign}{:.3} mm", dz.abs())
}

/// A screw head from above: the arc runs from 12 o'clock as far as the screw turns, its arrowhead the way it turns.
fn dial(ui: &mut Ui<Action>, cx: f32, cy: f32, cell: Cell) {
    let t = ui.theme;
    let (surface, line_strong, ink_2, ink_3, good, warn, accent, accent_tint, accent_ink) =
        (t.surface, t.line_strong, t.ink_2, t.ink_3, t.good, t.warn, t.accent, t.accent_tint, t.accent_ink);
    let r = DIAL / 2.0 - 6.0;
    if matches!(cell, Cell::Probing | Cell::Here) {
        ui.push(Step::Circle { cx, cy, r: DIAL / 2.0 + 6.0, fill: None, stroke: Some((accent_tint, 6.0, None)) });
        ui.push(Step::Circle { cx, cy, r: DIAL / 2.0 + 1.5, fill: None, stroke: Some((accent, 3.0, None)) });
    }
    let turn = match cell {
        Cell::Result(turn) if !turn.level() => Some(turn),
        _ => None,
    };
    let track = match turn {
        Some(turn) if turn.minutes >= 60 => warn.with_alpha(0.45),
        _ => line_strong,
    };
    ui.push(Step::Circle { cx, cy, r, fill: Some(surface), stroke: Some((track, 6.0, None)) });
    for q in 0..4 {
        let a = q as f32 * std::f32::consts::FRAC_PI_2;
        let (dx, dy) = (a.sin(), -a.cos());
        let points: Rc<[(f32, f32)]> =
            Rc::from(vec![(cx + dx * (r - 3.0), cy + dy * (r - 3.0)), (cx + dx * (r + 3.0), cy + dy * (r + 3.0))]);
        ui.push(Step::Polyline { points, color: ink_3, width: 1.5, dash: None });
    }
    if let Some(turn) = turn {
        let f = (turn.minutes % 60) as f32 / 60.0;
        if f > 0.0 {
            let dir = if turn.clockwise { 1.0 } else { -1.0 };
            // Angles from 12 o'clock, clockwise on the screen.
            let steps = ((f * 48.0).ceil() as usize).max(2);
            let point = |a: f32| (cx + r * a.sin(), cy - r * a.cos());
            let end = dir * f * std::f32::consts::TAU;
            let points: Rc<[(f32, f32)]> = (0..=steps).map(|i| point(end * i as f32 / steps as f32)).collect();
            ui.push(Step::Polyline { points, color: warn, width: 6.0, dash: None });
            let (ex, ey) = point(end);
            // The tangent the way it turns, and the outward normal.
            let (tx, ty) = (dir * end.cos(), dir * end.sin());
            let (nx, ny) = (end.sin(), -end.cos());
            let head: Rc<[(f32, f32)]> = Rc::from(vec![
                (ex + tx * 7.0, ey + ty * 7.0),
                (ex - tx * 3.0 + nx * 6.0, ey - ty * 3.0 + ny * 6.0),
                (ex - tx * 3.0 - nx * 6.0, ey - ty * 3.0 - ny * 6.0),
            ]);
            ui.push(Step::Polygon { points: head, fill: Some(warn), stroke: None });
        }
        return;
    }
    let icon =
        |icon: Icon, size: f32, color: Color| Step::Icon { icon, x: cx - size / 2.0, y: cy - size / 2.0, size, color };
    match cell {
        Cell::Result(turn) if turn.base => ui.push(icon(Icon::Anchor, 22.0, ink_2)),
        Cell::Result(_) | Cell::Accepted => ui.push(icon(Icon::Check, 26.0, good)),
        Cell::Probed => ui.push(icon(Icon::Check, 22.0, ink_2)),
        Cell::Here => ui.push(icon(Icon::Hand, 22.0, accent_ink)),
        Cell::Probing => ui.push(Step::Circle { cx, cy, r: 6.0, fill: Some(accent), stroke: None }),
        Cell::Idle | Cell::Waiting => ui.push(Step::Circle { cx, cy, r: 5.0, fill: Some(ink_3), stroke: None }),
    }
}

/// A card at the top of the side with a title and wrapped lines under it. Returns the card.
fn card_text(ui: &mut Ui<Action>, side: Rect, heading: &'static str, body: &'static str) -> Rect {
    let style = TextStyle::new(13.0, 400);
    let lines = widgets::wrap(ui, ui.tr(body), &style, side.w - 28.0, 5);
    let h = 14.0 + lh(17.0) * 1.0 + 4.0 + lines.len() as f32 * 13.0 * 1.375 + 14.0;
    let r = Rect::new(side.x, side.y, side.w, h);
    widgets::card(ui, r);
    let (ink, ink_2) = (ui.theme.ink, ui.theme.ink_2);
    widgets::text_fit(
        ui,
        r.x + 14.0,
        r.y + 14.0,
        lh(17.0),
        ui.tr(heading),
        TextStyle::new(17.0, BOLD),
        ink,
        r.w - 28.0,
    );
    let mut y = r.y + 14.0 + lh(17.0) + 4.0;
    for l in lines {
        widgets::text(ui, r.x + 14.0, y, 13.0 * 1.375, &l, style, ink_2);
        y += 13.0 * 1.375;
    }
    r
}

/// The reason nothing can start, at the side's foot.
fn reason(ui: &mut Ui<Action>, side: Rect, why: &'static str) {
    let style = TextStyle::new(12.0, CONTROL);
    let lines = widgets::wrap(ui, ui.tr(why), &style, side.w, 3);
    let warn = ui.theme.warn;
    let mut y = side.bottom() - lines.len() as f32 * 16.0;
    for l in lines {
        widgets::text(ui, side.x, y, 16.0, &l, style, warn);
        y += 16.0;
    }
}

/// Buttons stacked from the side's foot up: (kind, label, icon, height, action).
fn buttons(ui: &mut Ui<Action>, side: Rect, list: &[(ButtonKind, &'static str, Option<Icon>, f32, f32, Act)]) {
    let mut y = side.bottom();
    for (kind, text, icon, h, size, act) in list.iter().rev() {
        y -= h;
        let mut label = Label::new(ui.tr(text), *size);
        if let Some(i) = icon {
            label = label.icon(*i, 18.0);
        }
        widgets::button(ui, Rect::new(side.x, y, side.w, *h), *kind, label, action(*act), true);
        y -= 10.0;
    }
}

fn ready_side(ui: &mut Ui<Action>, s: &State, side: Rect) {
    if has_check(s) {
        let body = if s.printer.has("z_tilt") {
            "Homes, runs Z tilt adjust, then probes beside each screw and shows how far to turn it."
        } else {
            "Homes, then probes beside each screw and shows how far to turn it."
        };
        card_text(ui, side, "Not checked yet", body);
    }
    if let Some(why) = blocked(s) {
        reason(ui, side, why);
        return;
    }
    let mut list = Vec::new();
    if has_check(s) {
        list.push((ButtonKind::Primary, "Check bed screws", None, 56.0, 16.0, Act::Check));
    }
    if has_by_hand(s) {
        let kind = if has_check(s) { ButtonKind::Plain } else { ButtonKind::Primary };
        list.push((kind, "Level by hand", Some(Icon::Hand), 48.0, 15.0, Act::ByHand));
    }
    buttons(ui, side, &list);
}

fn results_side(ui: &mut Ui<Action>, s: &State, side: Rect, turns: &[Turn]) {
    let t = ui.theme;
    let (ink, ink_2, good) = (t.ink, t.ink_2, t.good);
    let lang = ui.locale();
    let to_turn = turns.iter().filter(|t| !t.level()).count();
    let level = to_turn == 0;
    let deviation = format!("{} {:.3} mm", lang.select("Max deviation", "Макс. отклонение"), max_deviation(turns));
    let hint = "Turn each screw the way its arrow shows, then check again. 01:15 is one full turn and a quarter.";
    let style = TextStyle::new(13.0, 400);
    let lines = if level { Vec::new() } else { widgets::wrap(ui, ui.tr(hint), &style, side.w - 28.0, 5) };
    let (_, pill_h) = widgets::pill_size(ui, &deviation);
    let h = 14.0
        + lh(20.0)
        + 8.0
        + pill_h
        + if lines.is_empty() { 0.0 } else { 8.0 + lines.len() as f32 * 13.0 * 1.375 }
        + 14.0;
    let r = Rect::new(side.x, side.y, side.w, h);
    widgets::card(ui, r);
    let mut y = r.y + 14.0;
    if level {
        ui.push(Step::Icon {
            icon: Icon::Check,
            x: r.x + 14.0,
            y: y + (lh(20.0) - 22.0) / 2.0,
            size: 22.0,
            color: good,
        });
        let style = TextStyle::new(20.0, BOLD);
        widgets::text_fit(ui, r.x + 14.0 + 30.0, y, lh(20.0), ui.tr("Bed is level"), style, good, r.w - 58.0);
    } else {
        let heading = turn_screws(lang, to_turn);
        widgets::text_fit(ui, r.x + 14.0, y, lh(20.0), &heading, TextStyle::new(20.0, BOLD), ink, r.w - 28.0);
    }
    y += lh(20.0) + 8.0;
    widgets::pill(ui, r.x + 14.0, y, &deviation, if level { Tone::Good } else { Tone::Warn });
    y += pill_h + 8.0;
    for l in lines {
        widgets::text(ui, r.x + 14.0, y, 13.0 * 1.375, &l, style, ink_2);
        y += 13.0 * 1.375;
    }
    if let Some(why) = blocked(s) {
        reason(ui, side, why);
        return;
    }
    let mut list = vec![(
        if level { ButtonKind::Plain } else { ButtonKind::Primary },
        "Check again",
        None,
        56.0,
        16.0,
        Act::Check,
    )];
    if homed(s) {
        list.push((ButtonKind::Plain, "Again without homing", None, 44.0, 14.0, Act::Again));
    }
    if has_by_hand(s) {
        list.push((ButtonKind::Plain, "Level by hand", Some(Icon::Hand), 48.0, 15.0, Act::ByHand));
    }
    buttons(ui, side, &list);
}

/// "Turn 2 screws", with Russian's three plural forms. Hungarian keeps the noun singular after a number, as Chinese
/// does with its measure word.
fn turn_screws(lang: Language, n: usize) -> String {
    match lang {
        Language::English if n == 1 => "Turn 1 screw".into(),
        Language::English => format!("Turn {n} screws"),
        Language::Hungarian => format!("Forgass el {n} csavart"),
        Language::Russian => {
            format!("Поверните {n} {}", crate::data::i18n::plural(n as u64, "винт", "винта", "винтов"))
        }
        Language::Chinese => format!("转动 {n} 颗螺丝"),
    }
}

fn running_side(ui: &mut Ui<Action>, s: &State, side: Rect, stage: Stage, full: bool, probing: usize, count: usize) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, good, good_tint, accent, accent_tint, accent_ink, inset) =
        (t.ink, t.ink_2, t.ink_3, t.good, t.good_tint, t.accent, t.accent_tint, t.accent_ink, t.inset);
    let mut stages: Vec<(Stage, &'static str)> = Vec::new();
    if full {
        stages.push((Stage::Homing, "Homing"));
        if s.printer.has("z_tilt") {
            stages.push((Stage::ZTilt, "Z tilt adjust"));
        }
    }
    stages.push((Stage::Probing, "Probing screws"));
    let order = |st: Stage| match st {
        Stage::Homing => 0,
        Stage::ZTilt => 1,
        Stage::Probing => 2,
    };
    let at = stages.iter().position(|(st, _)| *st == stage).unwrap_or(0);
    let total = stages.len();
    let row = 30.0;
    let style = TextStyle::new(17.0, BOLD);
    let heading = widgets::wrap(ui, ui.tr("Checking bed screws…"), &style, side.w - 28.0, 2);
    let line = 17.0 * 1.25;
    let h = 14.0 + heading.len() as f32 * line + 6.0 + stages.len() as f32 * row + 8.0 + 8.0 + 14.0;
    let r = Rect::new(side.x, side.y, side.w, h);
    widgets::card(ui, r);
    let mut y = r.y + 14.0;
    for l in &heading {
        widgets::text(ui, r.x + 14.0, y, line, l, style, ink);
        y += line;
    }
    y += 6.0;
    for (st, name) in stages {
        let done = order(st) < order(stage);
        let now = st == stage;
        let cy = y + row / 2.0;
        let x = r.x + 14.0;
        let fill = if done {
            good_tint
        } else if now {
            accent_tint
        } else {
            inset
        };
        ui.push(Step::Circle { cx: x + 12.0, cy, r: 12.0, fill: Some(fill), stroke: None });
        if done {
            ui.push(Step::Icon { icon: Icon::Check, x: x + 4.5, y: cy - 7.5, size: 15.0, color: good });
        } else {
            ui.push(Step::Circle {
                cx: x + 12.0,
                cy,
                r: 4.0,
                fill: Some(if now { accent } else { ink_3 }),
                stroke: None,
            });
        }
        let (weight, color) = if done {
            (400, ink_2)
        } else if now {
            (BOLD, accent_ink)
        } else {
            (400, ink_3)
        };
        let style = TextStyle::new(15.0, weight);
        let counting = st == Stage::Probing && now && count > 0;
        let counter = format!("{} / {count}", probing + 1);
        let counter_w = if counting { ui.measure(&counter, &TextStyle::new(15.0, BOLD)) + 8.0 } else { 0.0 };
        let room = r.w - 28.0 - 34.0 - counter_w;
        widgets::text_fit(ui, x + 34.0, cy - lh(15.0) / 2.0, lh(15.0), ui.tr(name), style, color, room);
        if counting {
            widgets::text_right(
                ui,
                r.right() - 14.0,
                cy - lh(15.0) / 2.0,
                lh(15.0),
                &counter,
                TextStyle::new(15.0, BOLD),
                accent_ink,
            );
        }
        y += row;
    }
    // The whole check, as Valve Oil UI's bar: each stage a share, the probing share by screw.
    let within = if stage == Stage::Probing && count > 0 { (probing as f32 + 0.5) / count as f32 } else { 0.5 };
    let fraction = (at as f32 + within) / total as f32;
    widgets::bar(ui, Rect::new(r.x + 14.0, y + 8.0, r.w - 28.0, 8.0), fraction);
}

fn failed_side(ui: &mut Ui<Action>, s: &State, side: Rect, phase: &Phase) {
    let t = ui.theme;
    let (bad, ink_2) = (t.bad, t.ink_2);
    let message = match phase {
        Phase::Failed(m) => m.clone(),
        _ => ui.tr("The connection was lost before the check finished.").to_string(),
    };
    let style = TextStyle::new(14.0, 400);
    let lines = widgets::wrap(ui, &message, &style, side.w - 28.0, 6);
    let heading_style = TextStyle::new(18.0, BOLD);
    let heading = widgets::wrap(ui, ui.tr("Check stopped"), &heading_style, side.w - 56.0, 2);
    let line = 18.0 * 1.25;
    let h = 14.0 + heading.len() as f32 * line + 6.0 + lines.len() as f32 * 14.0 * 1.375 + 14.0;
    let r = Rect::new(side.x, side.y, side.w, h);
    widgets::card(ui, r);
    let mut y = r.y + 14.0;
    ui.push(Step::Icon { icon: Icon::CircleAlert, x: r.x + 14.0, y: y + (line - 20.0) / 2.0, size: 20.0, color: bad });
    for l in &heading {
        widgets::text(ui, r.x + 14.0 + 28.0, y, line, l, heading_style, bad);
        y += line;
    }
    y += 6.0;
    for l in lines {
        widgets::text(ui, r.x + 14.0, y, 14.0 * 1.375, &l, style, ink_2);
        y += 14.0 * 1.375;
    }
    if let Some(why) = blocked(s) {
        reason(ui, side, why);
        return;
    }
    if has_check(s) {
        buttons(ui, side, &[(ButtonKind::Primary, "Try again", None, 56.0, 16.0, Act::Check)]);
    } else if has_by_hand(s) {
        buttons(ui, side, &[(ButtonKind::Primary, "Try again", None, 56.0, 16.0, Act::ByHand)]);
    }
}

fn by_hand_side(ui: &mut Ui<Action>, s: &State, side: Rect, list: &[Screw], current: usize, count: usize) {
    let t = ui.theme;
    let (ink, ink_2, ink_3) = (t.ink, t.ink_2, t.ink_3);
    let lang = ui.locale();
    let total = list.len().max(1);
    let name = list.get(current).map_or("—".to_string(), |s| s.name.clone());
    let of = format!("{} {} {total}", current + 1, lang.select("of", "из"));
    let position = if s.printer.text(HELPER, "state") == "fine" {
        format!("{of} · {}", lang.select("fine adjustment", "точная настройка"))
    } else {
        of
    };
    let h = 14.0 + lh(11.0) + 2.0 + 22.0 * 1.25 + lh(14.0) + 10.0 + lh(15.0) + 6.0 + 8.0 + 14.0;
    let r = Rect::new(side.x, side.y, side.w, h);
    widgets::card(ui, r);
    let x = r.x + 14.0;
    let mut y = r.y + 14.0;
    widgets::section_label(ui, x, y, ui.tr("Screw"));
    y += lh(11.0) + 2.0;
    widgets::text_fit(ui, x, y, 22.0 * 1.25, &name, TextStyle::new(22.0, BOLD), ink, r.w - 28.0);
    y += 22.0 * 1.25;
    widgets::text_fit(ui, x, y, lh(14.0), &position, TextStyle::new(14.0, 400), ink_2, r.w - 28.0);
    y += lh(14.0) + 10.0;
    widgets::section_label(ui, x, y + (lh(15.0) - lh(11.0)) / 2.0, ui.tr("Accepted screws"));
    let of = format!(" {} {total}", lang.select("of", "из"));
    let small = TextStyle::new(13.0, 400);
    let left = widgets::text_right(ui, r.right() - 14.0, y + 1.0, lh(15.0), &of, small, ink_3);
    widgets::text_right(ui, left, y, lh(15.0), &count.min(total).to_string(), TextStyle::new(15.0, BOLD), ink);
    y += lh(15.0) + 6.0;
    widgets::bar(ui, Rect::new(x, y, r.w - 28.0, 8.0), count.min(total) as f32 / total as f32);
    let hint = "Slide a sheet of paper under the nozzle and turn the screw until it drags slightly. Press Adjusted if you turned it a lot, or Accept to go on.";
    let style = TextStyle::new(13.0, 400);
    let mut y = r.bottom() + 10.0;
    for l in widgets::wrap(ui, ui.tr(hint), &style, side.w, 6) {
        widgets::text(ui, side.x, y, 13.0 * 1.375, &l, style, ink_2);
        y += 13.0 * 1.375;
    }
    if !s.connected || s.printer.klippy != Klippy::Ready {
        return;
    }
    // Drawn but off until Klipper has answered this connection, so they don't come and go after a reconnect.
    let ready = s.printer.ready();
    let abort = Rect::new(side.x, side.bottom() - 44.0, side.w, 44.0);
    let row = Rect::new(side.x, abort.y - 10.0 - 52.0, side.w, 52.0);
    widgets::button_row(
        ui,
        row,
        10.0,
        &[
            (ButtonKind::Plain, Label::new(ui.tr("Adjusted"), 15.0), action(Act::Adjusted), ready),
            (ButtonKind::Primary, Label::new(ui.tr("Accept"), 15.0), action(Act::Accept), ready),
        ],
    );
    let label = Label::new(ui.tr("Abort"), 14.0).icon(Icon::X, 17.0);
    widgets::button(ui, abort, ButtonKind::Danger, label, action(Act::Abort), ready);
}

/// Calibration's way in, at the foot of its page on the left: "Bed screws" and a chevron.
pub fn entry(ui: &mut Ui<Action>, x: f32, bottom: f32) {
    let t = ui.theme;
    let (ink, ink_3) = (t.ink, t.ink_3);
    let text = ui.tr("Bed screws");
    let style = TextStyle::new(15.0, CONTROL);
    let w = 16.0 + 18.0 + 8.0 + ui.measure(text, &style) + 8.0 + 18.0 + 14.0;
    let r = Rect::new(x, bottom - 48.0, w, 48.0);
    widgets::button(ui, r, ButtonKind::Plain, Label::new("", 15.0), action(Act::Open), true);
    ui.push(Step::Icon { icon: Icon::Scale, x: r.x + 16.0, y: r.center_y() - 9.0, size: 18.0, color: ink });
    let tx = r.x + 16.0 + 18.0 + 8.0;
    widgets::text(ui, tx, r.center_y() - lh(15.0) / 2.0, lh(15.0), text, style, ink);
    ui.push(Step::Icon {
        icon: Icon::ChevronRight,
        x: r.right() - 14.0 - 18.0,
        y: r.center_y() - 9.0,
        size: 18.0,
        color: ink_3,
    });
}

/// From a state file's `view.bed_screws`: `{"open": true, "phase": "probing", "probed": 1}` (see
/// [`crate::fixture`]). Phases: `homing`, `z_tilt`, `probing`, `again` (probing without homing), `by_hand_homing`,
/// `by_hand_moving`, `failed` (with `message`), `interrupted`.
pub fn from_fixture(v: &Value) -> BedScrewsView {
    let phase = match v["phase"].as_str() {
        Some("homing") => Phase::Running { stage: Stage::Homing, full: true },
        Some("z_tilt") => Phase::Running { stage: Stage::ZTilt, full: true },
        Some("probing") => Phase::Running { stage: Stage::Probing, full: true },
        Some("again") => Phase::Running { stage: Stage::Probing, full: false },
        Some("by_hand_homing") => Phase::StartingByHand { homing: true },
        Some("by_hand_moving") => Phase::StartingByHand { homing: false },
        Some("failed") => Phase::Failed(v["message"].as_str().unwrap_or("").to_string()),
        Some("interrupted") => Phase::Interrupted,
        _ => Phase::Ready,
    };
    BedScrewsView {
        open: v["open"].as_bool().unwrap_or(false),
        phase,
        probed: v["probed"].as_u64().map(|p| p as usize),
        ..BedScrewsView::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(status: Value) -> State {
        let mut s = State {
            connected: true,
            commands: vec![CHECK.into(), BY_HAND.into(), "Z_TILT_ADJUST".into()],
            ..State::default()
        };
        s.printer.set_objects(
            &json!({"objects": ["webhooks", "print_stats", "toolhead", "idle_timeout", "z_tilt", TILT, HELPER]}),
        );
        s.printer.set_settings(&json!({
            TILT: {"screw1": [30.0, 30.0], "screw1_name": "Front left", "screw2": [345.0, 30.0], "screw2_name": "Front right",
                   "screw3": [345.0, 345.0], "screw3_name": "Rear right", "screw4": [30.0, 345.0], "screw4_name": "Rear left"},
            HELPER: {"screw1": [30.0, 30.0], "screw1_name": "Front left", "screw2": [345.0, 30.0], "screw2_name": "Front right",
                     "screw3": [345.0, 345.0], "screw3_name": "Last right", "screw4": [30.0, 345.0],
                     "screw4_name": "screw at 30.000,345.000"}
        }));
        s.printer.merge(&json!({"webhooks": {"state": "ready"}, "print_stats": {"state": "standby"}, "toolhead": {"homed_axes": ""}, "idle_timeout": {"state": "Ready"}}));
        s.printer.merge(&status);
        s
    }

    #[test]
    fn the_check_homes_runs_z_tilt_then_probes() {
        let s = state(json!({}));
        let mut view = BedScrewsView::default();
        assert_eq!(check(&s, &mut view, true), Some(Call::gcode("G28".into())));
        assert_eq!(completed(&s, &mut view), Some(Call::gcode("Z_TILT_ADJUST".into())));
        assert_eq!(completed(&s, &mut view), Some(Call::gcode("SCREWS_TILT_CALCULATE".into())));
        assert!(view.probing());
        assert_eq!(completed(&s, &mut view), None);
        assert_eq!(view.phase, Phase::Ready);
    }

    #[test]
    fn without_z_tilt_it_probes_after_homing() {
        let mut s = state(json!({}));
        s.printer.set_objects(&json!({"objects": ["webhooks", "print_stats", "toolhead", "idle_timeout", TILT]}));
        let mut view = BedScrewsView::default();
        check(&s, &mut view, true);
        assert_eq!(completed(&s, &mut view), Some(Call::gcode(CHECK.into())));
    }

    #[test]
    fn again_without_homing_needs_a_homed_printer() {
        let mut view = BedScrewsView::default();
        assert_eq!(check(&state(json!({})), &mut view, false), None);
        let homed = state(json!({"toolhead": {"homed_axes": "xyz"}}));
        assert_eq!(check(&homed, &mut view, false), Some(Call::gcode(CHECK.into())));
        assert_eq!(view.phase, Phase::Running { stage: Stage::Probing, full: false });
    }

    #[test]
    fn by_hand_homes_only_when_it_must() {
        let mut view = BedScrewsView::default();
        assert_eq!(by_hand(&state(json!({})), &mut view), Some(Call::gcode("G28".into())));
        assert_eq!(completed(&state(json!({})), &mut view), Some(Call::gcode(BY_HAND.into())));
        assert_eq!(completed(&state(json!({})), &mut view), None);
        let mut view = BedScrewsView::default();
        let homed = state(json!({"toolhead": {"homed_axes": "xyz"}}));
        assert_eq!(by_hand(&homed, &mut view), Some(Call::gcode(BY_HAND.into())));
    }

    #[test]
    fn nothing_starts_during_a_print_or_while_busy() {
        let mut view = BedScrewsView::default();
        assert_eq!(check(&state(json!({"print_stats": {"state": "printing"}})), &mut view, true), None);
        assert_eq!(check(&state(json!({"idle_timeout": {"state": "Printing"}})), &mut view, true), None);
        assert_eq!(by_hand(&state(json!({HELPER: {"is_active": true}})), &mut view), None);
        let s = state(json!({}));
        check(&s, &mut view, true);
        assert_eq!(check(&s, &mut view, true), None, "one at a time");
    }

    #[test]
    fn a_refusal_or_a_lost_connection_stops_the_check() {
        let s = state(json!({}));
        let mut view = BedScrewsView::default();
        check(&s, &mut view, true);
        failed(&mut view, "Probe triggered prior to movement");
        assert_eq!(view.phase, Phase::Failed("Probe triggered prior to movement".into()));
        assert_eq!(completed(&s, &mut view), None);
        check(&s, &mut view, true);
        interrupted(&mut view);
        assert_eq!(view.phase, Phase::Interrupted);
        // Neither touches a page that ran nothing.
        let mut idle = BedScrewsView::default();
        failed(&mut idle, "x");
        interrupted(&mut idle);
        assert_eq!(idle.phase, Phase::Ready);
    }

    #[test]
    fn probe_lines_name_the_nearest_screw() {
        let s = state(json!({}));
        let list = screws(&s, TILT);
        assert_eq!(probed_screw("// probe at 30.000,30.000 is z=1.234567", &list), Some(0));
        assert_eq!(probed_screw("probe at 340.1,28.9 is z=-0.1", &list), Some(1));
        assert_eq!(probed_screw("probe accuracy results: maximum 1", &list), None);
        let mut view = BedScrewsView::default();
        assert!(!report(&s, &mut view, "probe at 345,345 is z=0"), "only while probing");
        view.phase = Phase::Running { stage: Stage::Probing, full: true };
        assert!(report(&s, &mut view, "// probe at 345.000,345.000 is z=0.5"));
        assert_eq!(view.probed, Some(2));
    }

    #[test]
    fn results_read_klippers_turns_and_heights() {
        let s = state(json!({TILT: {"results": {
            "screw1": {"z": 2.0, "sign": "CW", "adjust": "00:00", "is_base": true},
            "screw2": {"z": 1.825, "sign": "CW", "adjust": "00:15", "is_base": false},
            "screw3": {"z": 2.875, "sign": "CCW", "adjust": "01:15", "is_base": false},
            "screw4": {"z": 1.996, "sign": "CW", "adjust": "00:03", "is_base": false}
        }}}));
        let turns = results(&s, 4);
        assert_eq!(turns.len(), 4);
        assert!(turns[0].base && turns[0].level());
        assert_eq!((turns[1].minutes, turns[1].clockwise, turns[1].level()), (15, true, false));
        assert_eq!((turns[2].minutes, turns[2].clockwise), (75, false));
        assert!(turns[3].level());
        assert!((max_deviation(&turns) - 0.875).abs() < 1e-9);
        assert!(results(&state(json!({TILT: {"results": {}}})), 4).is_empty());
    }

    #[test]
    fn accepted_screws_are_the_ones_just_before_the_current_one() {
        assert_eq!(accepted(1, 1, 4), vec![true, false, false, false]);
        assert_eq!(accepted(0, 2, 4), vec![false, false, true, true], "it started over and kept its count");
        assert_eq!(accepted(2, -1, 4), vec![false; 4], "Klipper's −1 after Adjusted");
    }

    #[test]
    fn screws_take_the_configs_names_or_a_number() {
        let s = state(json!({}));
        let names: Vec<String> = screws(&s, HELPER).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Front left", "Front right", "Last right", "Screw 4"]);
        assert!(available(&s) && has_check(&s) && has_by_hand(&s));
    }

    #[test]
    fn russian_screw_counts() {
        assert_eq!(turn_screws(Language::Russian, 1), "Поверните 1 винт");
        assert_eq!(turn_screws(Language::Russian, 3), "Поверните 3 винта");
        assert_eq!(turn_screws(Language::Russian, 5), "Поверните 5 винтов");
        assert_eq!(turn_screws(Language::English, 1), "Turn 1 screw");
        assert_eq!(turn_screws(Language::Hungarian, 3), "Forgass el 3 csavart");
        assert_eq!(turn_screws(Language::Chinese, 1), "转动 1 颗螺丝");
        assert_eq!(turn_screws(Language::Chinese, 5), "转动 5 颗螺丝");
    }
}
