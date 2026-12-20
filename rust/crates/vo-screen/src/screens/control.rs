//! Control (mockups `control-move`, `control-heat`, `control-heat-keypad`, and `control-fans`, approved 2026-12-06, and
//! Move's `control-move-extrude`, `control-move-extrude-cold`, and `control-move-extrude-unhomed`, approved 2026-12-08),
//! with its three tabs in the top bar.
//!
//! - Move: the toolhead's X, Y, and Z; step sizes; the X and Y pad with Home XY; the bed's Top, Up, Down, and Bottom;
//!   the extruder; homing, No homing, and Motors off. Up moves the bed toward the nozzle (Z−) and Down away (Z+)
//!   whatever VO UI's "Invert Z control" says. Moves are refused while a print runs, and homing and Motors off while
//!   one runs or is paused, as VO UI does: a paused print's toolhead can be moved aside, but homing or turning the
//!   motors off would lose the position the print resumes from, and the printer refuses homing during a print. A jog or
//!   a bed move needs its axis homed, unless VO UI's "Move without homing" is on (No homing,
//!   offered while an axis isn't homed and Klipper has SET_KINEMATIC_POSITION). It asks first, as VO UI does unless
//!   Fluidd's FORCE_MOVE warning is off, jogs the unhomed axes with no limits and the motors off after each move, and
//!   turns off when every axis is homed, a print starts, or the operator leaves Move.
//!   The extruder is VO UI's Extrude section without its tool buttons: the nozzle's temperature, Retract, VO UI's
//!   lengths, Extrude, and the speed, which opens a keypad without Off. Retract and Extrude work as VO UI's do: not
//!   while a print runs (a paused one can), not while Klipper says the extruder can't move, and not at a speed of 0.
//!   They run the extruder whatever feeds the nozzle.
//! - Temperatures: VO UI's presets and Cool down, and − target + for each heater Klipper reports (Box heaters are on
//!   the Box screen). − and + step as VO UI's do, show the new target at once, and send one command for a quick run of
//!   taps; touching the target opens a keypad.
//! - Fans: a slider for each fan Valve Oil sets (QIDI's part, auxiliary, and exhaust fans, or Klipper's part fan),
//!   sent when the finger lifts, the polar cooler's switch where it is offered (as on Tune), and All fans off.
//!
//! Until Klipper has answered the screen's subscription after a reconnect or a Klipper restart ([`Printer::ready`]),
//! Control shows the last status it read with every control that acts on the printer off, as VO UI does.
//!
//! Every command is VO UI's (`src/data/control.rs` and `src/data/heaters.rs`).

use super::frame::{BAR, CONTENT};
use super::Action;
use crate::data::commands::Call;
use crate::data::control::{
    self, Fan, Toolhead, DEFAULT_E_LENGTH, DEFAULT_STEP, E_LENGTHS, E_SPEED, FORCE_MOVE_COMMAND, STEPS, Z_SPEED,
    Z_STEP_MAX,
};
use crate::data::heaters::{self, TargetRange, TARGET_STEP};
use crate::data::lights::{self, Effect, LightChange, LightState, Speed};
use crate::data::printer::{Heater, Printer};
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::{baseline, TextStyle};
use crate::ui::frame::Ui;
use crate::ui::keypad::{self, Key, KeypadLook};
use crate::ui::segments::{self, Segment};
use crate::ui::slider::{self, slider_value, THUMB};
use crate::ui::step::{Ring, Step};
use crate::ui::toggle;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, CONTROL, SEMIBOLD};
use serde_json::Value;
use std::time::{Duration, Instant};

/// How long after the last tap on − or + the target is sent.
pub const SEND_AFTER: Duration = Duration::from_millis(300);
/// How long after a move without homing ends Move waits for Klipper to report the motors off.
const SETTLE: Duration = Duration::from_secs(3);
/// Why a move without homing didn't start, shown until the printer finishes.
pub const WAIT: &str = "Wait for the printer to finish the last command.";
/// How long a sent target or fan speed is shown before Klipper reports it, after which Klipper's is shown again.
const SHOW_SENT: Duration = Duration::from_secs(3);
/// The keypad's object while it sets the extrude speed rather than a heater's target.
pub const SPEED_KEYPAD: &str = "extrude speed";
/// The extrude speeds the speed keypad takes, in mm/s.
const SPEED_RANGE: (f64, f64) = (1.0, 999.0);

/// Control's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Sub {
    #[default]
    Move,
    Heat,
    Fans,
    Lights,
}

/// What a touch on Control asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Sub(Sub),
    /// Choose a step size (an index into [`STEPS`]).
    Step(usize),
    /// Jog an axis one step, + or −.
    Jog(char, i8),
    /// The bed to Top (true) or Bottom.
    ZEnd(bool),
    /// A homing command, as VO UI sends it.
    Home(&'static str),
    MotorsOff,
    /// "Move without homing", switched.
    Unhomed,
    /// "Move without homing" accepted at its question.
    UnhomedNow,
    /// Apply a preset (an index into the state's presets).
    Preset(usize),
    CoolDown,
    CoolDownNow,
    /// Close the keypad or the question.
    Dismiss,
    /// − (false) or + (true) on a heater's target.
    Target(String, bool),
    /// Open the keypad for a heater.
    Keypad(String),
    Key(Key),
    /// A fan's slider (an index into the fans), dragged.
    Fan(usize),
    FansOff,
    /// The polar cooler's switch.
    PolarCooler,
    CaselightToggle,
    CaselightSleep(bool),
    RgbSleep(bool),
    RgbPower,
    RgbPicker(bool),
    RgbEffect(Effect),
    RgbColor(usize),
    RgbBrightness,
    RgbSpeed(Speed),
    RgbReverse,
    /// Choose an extrude length (an index into [`E_LENGTHS`]).
    ELength(usize),
    /// Extrude (true) or retract (false) the chosen length at the chosen speed.
    Extrude(bool),
    /// Open the keypad for the extrude speed.
    SpeedKeypad,
}

/// A heater target shown before Klipper reports it: waiting to be sent after a run of taps, or sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub object: String,
    pub value: f64,
    /// When to send it, while taps may still come.
    pub due: Option<Instant>,
    /// When it was sent.
    pub sent: Option<Instant>,
}

/// The keypad open for a heater, or for the extrude speed ([`SPEED_KEYPAD`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Keypad {
    pub object: String,
    /// The digits typed, or "0" for Off.
    pub entry: String,
    /// The entry is still the target the keypad opened with; the first digit replaces it.
    pub fresh: bool,
}

/// Control's own state: kept while the VO screen runs, as VO UI keeps its step for the session.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlView {
    pub sub: Sub,
    pub step: usize,
    pub keypad: Option<Keypad>,
    /// Asking whether to cool down during a print.
    pub ask_cool_down: bool,
    /// "Move without homing" is switched on.
    pub unhomed: bool,
    /// Asking before "Move without homing" turns on.
    pub ask_unhomed: bool,
    /// The operator accepted "Move without homing"'s question since the VO screen started, as VO UI remembers it per
    /// browser, so it switches without asking again.
    pub unhomed_ack: bool,
    /// Homes and moves without homing sent and not yet finished, which a move without homing waits for (VO UI's
    /// `tracked`), so it can't queue behind a home it would undo.
    pub inflight: u32,
    /// A move without homing is running (None) or has finished (when) and Klipper hasn't yet reported the motors off.
    /// QIDI's Klipper marks every axis homed from SET_KINEMATIC_POSITION until the move's M84, so meanwhile Move
    /// shows every axis as unhomed, as they are once it ends.
    pub forced: Option<Option<Instant>>,
    pub drafts: Vec<Draft>,
    /// The fan being dragged: its index, its value when the drag began, and its value now.
    pub dragging: Option<(usize, f64, f64)>,
    /// Fan speeds sent and not yet reported: fan object, percent, when.
    pub fans_sent: Vec<(String, f64, Instant)>,
    /// The RGB effect picker sub-page is open over Lights.
    pub light_picker: bool,
    /// The RGB brightness slider being dragged: its value when the drag began and its value now.
    pub dragging_rgb: Option<(f64, f64)>,
    /// RGB brightness sent and not yet reported: percent, when.
    pub rgb_brightness_sent: Option<(f64, Instant)>,
    /// Why a touch did nothing, for the app to show as VO UI's error toast.
    pub say: Option<String>,
    /// The extrude length (an index into [`E_LENGTHS`]) and speed in mm/s, kept as the step is.
    pub e_length: usize,
    pub e_speed: f64,
}

impl Default for ControlView {
    fn default() -> Self {
        ControlView {
            sub: Sub::Move,
            step: DEFAULT_STEP,
            keypad: None,
            ask_cool_down: false,
            unhomed: false,
            ask_unhomed: false,
            unhomed_ack: false,
            inflight: 0,
            forced: None,
            drafts: Vec::new(),
            dragging: None,
            fans_sent: Vec::new(),
            light_picker: false,
            dragging_rgb: None,
            rgb_brightness_sent: None,
            say: None,
            e_length: DEFAULT_E_LENGTH,
            e_speed: E_SPEED,
        }
    }
}

impl ControlView {
    /// Closes the keypad and the questions, as when the operator leaves Control.
    pub fn close(&mut self) {
        self.keypad = None;
        self.ask_cool_down = false;
        self.ask_unhomed = false;
        self.dragging = None;
        self.light_picker = false;
        self.dragging_rgb = None;
    }

    /// Turns "Move without homing" off, as when the operator leaves Move or the screen sleeps.
    pub fn leave_move(&mut self) {
        self.close();
        self.unhomed = false;
    }

    /// Whether unhomed axes move: "Move without homing" is on, no print is running or paused, and an axis isn't homed.
    pub fn moving_unhomed(&self, p: &Printer) -> bool {
        self.unhomed && !p.job_active() && !all_homed(&self.toolhead(p))
    }

    /// The toolhead as Move shows it: with no axis homed while a move without homing hasn't settled.
    pub fn toolhead(&self, p: &Printer) -> Toolhead {
        let mut th = Toolhead::read(p);
        if self.forced.is_some() {
            th.homed.clear();
        }
        th
    }

    /// A home or a move without homing finished. True when nothing is left running.
    pub fn move_done(&mut self, now: Instant) -> bool {
        self.inflight = self.inflight.saturating_sub(1);
        if self.inflight == 0 && self.forced == Some(None) {
            self.forced = Some(Some(now));
        }
        self.inflight == 0
    }

    /// Forgets a finished move without homing once Klipper reports an axis unhomed again, or after [`SETTLE`] when
    /// a home sent meanwhile homed every axis. True when that changed what Move shows.
    pub fn settle(&mut self, p: &Printer, now: Instant) -> bool {
        let Some(Some(at)) = self.forced else { return false };
        if !all_homed(&Toolhead::read(p)) || now.duration_since(at) >= SETTLE {
            self.forced = None;
            return true;
        }
        false
    }

    /// Whether the toolhead's position needs to be subscribed: Move is showing.
    pub fn watching_moves(&self, on_control: bool) -> bool {
        on_control && self.sub == Sub::Move
    }

    /// When the next target waiting for taps to stop is due.
    pub fn due(&self) -> Option<Instant> {
        self.drafts.iter().filter_map(|d| d.due).min()
    }

    /// The commands due by `now`: each heater target whose taps have stopped, unless Klipper already has it. Forgets
    /// targets and speeds Klipper has reported, or that it didn't take in time. Returns the commands and whether
    /// anything shown changed.
    pub fn flush(&mut self, p: &Printer, now: Instant) -> (Vec<Call>, bool) {
        let mut calls = Vec::new();
        let before = (self.drafts.len(), self.fans_sent.len(), self.rgb_brightness_sent.is_some());
        // A target tapped before Klipper went away waits for it to be ready again.
        let ready = p.ready();
        for d in self.drafts.iter_mut() {
            if ready && d.due.is_some_and(|due| due <= now) {
                d.due = None;
                if klipper_target(p, &d.object) != d.value {
                    calls.push(Call::gcode(heaters::heater_gcode(&d.object, d.value)));
                    d.sent = Some(now);
                }
            }
        }
        self.drafts.retain(|d| {
            d.due.is_some()
                || d.sent
                    .is_some_and(|at| now.duration_since(at) < SHOW_SENT && klipper_target(p, &d.object) != d.value)
        });
        self.fans_sent.retain(|(o, pct, at)| now.duration_since(*at) < SHOW_SENT && control::fan_percent(p, o) != *pct);
        if let Some((pct, at)) = self.rgb_brightness_sent {
            let st = LightState::read(p);
            let current = if st.is_on() { st.brightness } else { 0.0 };
            if now.duration_since(at) >= SHOW_SENT || current == pct {
                self.rgb_brightness_sent = None;
            }
        }
        (calls, before != (self.drafts.len(), self.fans_sent.len(), self.rgb_brightness_sent.is_some()))
    }

    /// The target shown for a heater: one tapped or sent, else Klipper's.
    pub fn target(&self, p: &Printer, object: &str) -> f64 {
        self.drafts.iter().find(|d| d.object == object).map_or_else(|| klipper_target(p, object), |d| d.value)
    }

    /// RGB brightness shown: dragged, sent, or Klipper's (0 when off).
    pub fn rgb_brightness(&self, p: &Printer) -> f64 {
        if let Some((_, v)) = self.dragging_rgb {
            return v;
        }
        if let Some((v, _)) = self.rgb_brightness_sent {
            return v;
        }
        let st = LightState::read(p);
        if st.is_on() {
            st.brightness
        } else {
            0.0
        }
    }

    /// A fan's speed shown: dragged, sent, or Klipper's.
    pub fn fan_percent(&self, p: &Printer, index: usize, fan: &Fan) -> f64 {
        if let Some((_, _, v)) = self.dragging.filter(|(i, _, _)| *i == index) {
            return v;
        }
        self.fans_sent
            .iter()
            .find(|(o, _, _)| *o == fan.object)
            .map_or_else(|| control::fan_percent(p, &fan.object), |f| f.1)
    }

    /// Whether Retract and Extrude work, as VO UI's: no print running, Klipper says the extruder can move, and a
    /// speed above 0. A paused print can extrude.
    pub fn can_extrude(&self, p: &Printer) -> bool {
        !p.printing() && control::can_extrude(p) && self.e_speed > 0.0
    }

    fn set_draft(&mut self, object: &str, value: f64, due: Option<Instant>, sent: Option<Instant>) {
        self.drafts.retain(|d| d.object != object);
        self.drafts.push(Draft { object: object.to_string(), value, due, sent });
    }
}

fn all_homed(th: &Toolhead) -> bool {
    ['X', 'Y', 'Z'].iter().all(|a| th.homed(*a))
}

/// Whether Klipper can move without homing: it has SET_KINEMATIC_POSITION.
fn can_move_unhomed(s: &State) -> bool {
    s.commands.iter().any(|c| c == FORCE_MOVE_COMMAND)
}

/// Whether a command is one a move without homing waits for: a home, or another move without homing.
pub fn waits_for(call: &Call) -> bool {
    let script = call.params["script"].as_str().unwrap_or("");
    script.starts_with("G28") || script.starts_with(FORCE_MOVE_COMMAND)
}

fn klipper_target(p: &Printer, object: &str) -> f64 {
    p.num(object, "target").unwrap_or(0.0)
}

/// The heaters Control sets: Klipper's, in VO UI's order, without the Box heaters (the Box screen dries).
pub fn heaters(p: &Printer) -> Vec<Heater> {
    p.heaters(false)
}

pub(crate) fn range_of(p: &Printer, object: &str, target: f64) -> TargetRange {
    // Box heaters, whose limit comes from their filaments, are on the Box screen.
    let config = p.settings.get(&object.to_lowercase()).unwrap_or(&Value::Null);
    heaters::target_range(Some(config), heaters::advertised_max(&p.settings, object), target)
}

/// What − and + would set a heater's target to.
fn steps_for(view: &ControlView, p: &Printer, object: &str) -> (Option<f64>, Option<f64>) {
    let cur = view.target(p, object);
    let range = range_of(p, object, klipper_target(p, object));
    heaters::target_steps(cur, range, TARGET_STEP, heaters::start_target(object))
}

/// The keypad's range: the lowest and highest targets besides off.
fn keypad_range(range: TargetRange) -> (f64, f64) {
    (range.min.ceil().max(0.0), range.max.floor())
}

/// The keypad's entry as a target, when Set may send it.
fn keypad_value(p: &Printer, k: &Keypad) -> Option<f64> {
    let v: f64 = k.entry.parse().ok()?;
    let range = range_of(p, &k.object, klipper_target(p, &k.object));
    heaters::target_ok(v, range).then_some(v)
}

/// Whether a Control action acts on the printer, or on its status, so it waits for Klipper to be ready. The tabs, step
/// sizes, extrude lengths and speed, closing a question or keypad, typing in a keypad, the effect picker, and the
/// screen's own case light setting don't. `heater_keypad` says Set would send a heater's target.
fn acts_on_printer(a: &Act, heater_keypad: bool) -> bool {
    match a {
        Act::Sub(_)
        | Act::Step(_)
        | Act::Dismiss
        | Act::CaselightSleep(_)
        | Act::RgbSleep(_)
        | Act::RgbPicker(_)
        | Act::ELength(_)
        | Act::SpeedKeypad => false,
        Act::Key(key) => heater_keypad && *key == Key::Set,
        _ => true,
    }
}

/// Carries out a touch on Control. Returns the commands to send.
pub fn act(view: &mut ControlView, s: &State, a: Act, now: Instant) -> Vec<Call> {
    let p = &s.printer;
    // Until Klipper has answered this connection, the status shown is the last one read, and nothing acts on it.
    let heater_keypad = view.keypad.as_ref().is_some_and(|k| k.object != SPEED_KEYPAD);
    if !p.ready() && acts_on_printer(&a, heater_keypad) {
        return Vec::new();
    }
    let busy = p.job_active();
    let printing = p.printing();
    let th = view.toolhead(p);
    let gcode = |g: String| vec![Call::gcode(g)];
    match a {
        Act::Sub(sub) => {
            if sub == view.sub {
                view.close();
            } else {
                view.leave_move();
            }
            view.sub = sub;
        }
        Act::Step(i) if i < STEPS.len() => view.step = i,
        Act::Step(_) => {}
        Act::Jog(axis, dir) if !printing && th.homed(axis) => {
            let step = STEPS[view.step.min(STEPS.len() - 1)];
            let step = if axis == 'Z' { step.min(Z_STEP_MAX) } else { step };
            if let Some(g) = control::jog(p, axis, dir as f64 * step) {
                return gcode(g);
            }
            view.say = Some(match s.language() {
                crate::data::i18n::Language::Hungarian => format!("A(z) {axis} tengely elérte a mozgáshatárt."),
                crate::data::i18n::Language::English => format!("{axis} is at the end of its travel."),
                crate::data::i18n::Language::Russian => format!("Ось {axis} достигла границы хода."),
                crate::data::i18n::Language::Chinese => format!("{axis} 轴已到达行程终点。"),
                crate::data::i18n::Language::Japanese => format!("{axis} は移動範囲の端にあります。"),
            });
        }
        Act::Jog(axis, dir) if view.moving_unhomed(p) => {
            let step = STEPS[view.step.min(STEPS.len() - 1)];
            let step = if axis == 'Z' { step.min(Z_STEP_MAX) } else { step };
            if view.inflight > 0 || p.text("idle_timeout", "state") == "Printing" {
                view.say = Some(crate::data::i18n::text(s.language(), WAIT).into());
            } else if let Some(g) = control::unhomed_move(&th, axis, dir as f64 * step) {
                view.forced = Some(None);
                return gcode(g);
            }
        }
        Act::ZEnd(top) if !printing && th.homed('Z') => {
            let (up, down) = control::z_ends(th.max[2]);
            let z = if top { Some(up) } else { down };
            if let Some(z) = z {
                return gcode(control::move_gcode(&[('Z', z)], Z_SPEED, true, control::client_macro(p)));
            }
        }
        Act::Home(cmd) if !busy => return gcode(cmd.to_string()),
        Act::MotorsOff if !busy && control::steppers_on(p) => return gcode("M84".into()),
        Act::Jog(..) | Act::ZEnd(_) | Act::Home(_) | Act::MotorsOff => {}
        Act::Unhomed if view.unhomed => view.unhomed = false,
        Act::Unhomed if !busy && !all_homed(&th) && can_move_unhomed(s) => {
            if s.skip_unhomed_warning || view.unhomed_ack {
                view.unhomed = true;
            } else {
                view.ask_unhomed = true;
            }
        }
        Act::Unhomed => {}
        Act::UnhomedNow => {
            view.ask_unhomed = false;
            view.unhomed_ack = true;
            view.unhomed = true;
        }
        Act::Preset(i) => {
            let script = s.presets.get(i).map(|pr| pr.gcode(&s.printer.settings)).unwrap_or_default();
            if !script.is_empty() {
                return gcode(script);
            }
        }
        // VO UI asks before turning the heaters off during a print.
        Act::CoolDown if busy => view.ask_cool_down = true,
        Act::CoolDown | Act::CoolDownNow => {
            view.ask_cool_down = false;
            view.drafts.clear();
            return gcode("TURN_OFF_HEATERS".into());
        }
        Act::Dismiss => view.close(),
        Act::Target(object, up) => {
            let (down_to, up_to) = steps_for(view, p, &object);
            if let Some(v) = if up { up_to } else { down_to } {
                view.set_draft(&object, v, Some(now + SEND_AFTER), None);
            }
        }
        Act::Keypad(object) => {
            let cur = view.target(p, &object);
            let range = range_of(p, &object, klipper_target(p, &object));
            if !(range.locked && cur == 0.0) {
                view.keypad = Some(Keypad { object, entry: format!("{}", heaters::js_round(cur)), fresh: true });
            }
        }
        Act::Key(key) => return keypad_key(view, p, s.language(), key, now),
        // A slider changes only by dragging; a tap does nothing, as on VO UI's sliders.
        Act::Fan(_) | Act::RgbBrightness | Act::CaselightSleep(_) | Act::RgbSleep(_) => {}
        Act::FansOff => return control::fans_off(p).into_iter().map(Call::gcode).collect(),
        Act::PolarCooler => {
            if let Some(on) = control::polar_cooler(p) {
                return gcode(control::polar_cooler_switch(on));
            }
        }
        Act::CaselightToggle if lights::has_caselight(p) => return vec![lights::toggle_caselight(p)],
        Act::CaselightToggle => {}
        Act::RgbPower if lights::has_rgb(p) => {
            let st = LightState::read(p);
            let next = if st.is_on() { "off" } else { "on" };
            return gcode(lights::effect_gcode(LightChange { effect: Some(next), ..LightChange::default() }));
        }
        Act::RgbPower => {}
        Act::RgbPicker(open) => view.light_picker = open && lights::has_rgb(p),
        Act::RgbEffect(effect) if lights::has_rgb(p) => {
            view.light_picker = false;
            return gcode(lights::effect_gcode(LightChange { effect: Some(effect.id()), ..LightChange::default() }));
        }
        Act::RgbEffect(_) => {}
        Act::RgbColor(i) if lights::has_rgb(p) => {
            if let Some(&hex) = lights::SWATCHES.get(i) {
                let st = LightState::read(p);
                let effect = match st.effect {
                    Some(e) if e.takes_color() => e.id(),
                    _ => Effect::Solid.id(),
                };
                return gcode(lights::effect_gcode(LightChange {
                    effect: Some(effect),
                    rgb: Some(lights::hue_of(hex)),
                    ..LightChange::default()
                }));
            }
        }
        Act::RgbColor(_) => {}
        Act::RgbSpeed(speed) if lights::has_rgb(p) => {
            return gcode(lights::effect_gcode(LightChange { speed: Some(speed), ..LightChange::default() }));
        }
        Act::RgbSpeed(_) => {}
        Act::RgbReverse if lights::has_rgb(p) => {
            let st = LightState::read(p);
            let dir = if st.direction != 0 { 0 } else { 1 };
            return gcode(lights::effect_gcode(LightChange { direction: Some(dir), ..LightChange::default() }));
        }
        Act::RgbReverse => {}
        Act::ELength(i) if i < E_LENGTHS.len() => view.e_length = i,
        Act::ELength(_) => {}
        Act::Extrude(push) if view.can_extrude(p) => {
            let len = E_LENGTHS[view.e_length.min(E_LENGTHS.len() - 1)];
            let amount = if push { len } else { -len };
            return gcode(control::extrude_gcode(amount, view.e_speed, control::client_macro(p)));
        }
        Act::Extrude(_) => {}
        Act::SpeedKeypad => {
            let entry = format!("{}", heaters::js_round(view.e_speed));
            view.keypad = Some(Keypad { object: SPEED_KEYPAD.into(), entry, fresh: true });
        }
    }
    Vec::new()
}

/// The speed keypad's entry as a speed, when Set may take it.
fn speed_value(entry: &str) -> Option<f64> {
    entry.parse::<f64>().ok().filter(|v| (SPEED_RANGE.0..=SPEED_RANGE.1).contains(v))
}

fn keypad_key(
    view: &mut ControlView,
    p: &Printer,
    language: crate::data::i18n::Language,
    key: Key,
    now: Instant,
) -> Vec<Call> {
    let Some(k) = view.keypad.as_mut() else { return Vec::new() };
    if k.object == SPEED_KEYPAD {
        match key {
            Key::Cancel => view.keypad = None,
            Key::Set => {
                if let Some(v) = speed_value(&k.entry) {
                    view.e_speed = v;
                    view.keypad = None;
                }
            }
            // The speed keypad has no Off.
            Key::Off | Key::Card => {}
            Key::Digit(_) | Key::Delete => {
                let from = if k.fresh { "" } else { k.entry.as_str() };
                k.entry = keypad::press(from, key);
                k.fresh = false;
            }
        }
        return Vec::new();
    }
    match key {
        Key::Digit(d) => {
            if k.fresh || k.entry == "0" {
                k.entry.clear();
            }
            k.fresh = false;
            if k.entry.len() < 3 {
                k.entry.push(char::from(b'0' + d));
            }
        }
        Key::Off => {
            k.entry = "0".into();
            k.fresh = false;
        }
        Key::Delete => {
            if k.fresh {
                k.entry.clear();
            } else {
                k.entry.pop();
            }
            k.fresh = false;
        }
        Key::Cancel => view.keypad = None,
        Key::Card => {}
        Key::Set => {
            if let Some(v) = keypad_value(p, k) {
                let object = k.object.clone();
                view.keypad = None;
                if klipper_target(p, &object) == v {
                    view.drafts.retain(|d| d.object != object);
                    return Vec::new();
                }
                view.set_draft(&object, v, None, Some(now));
                return vec![Call::gcode(heaters::heater_gcode(&object, v))];
            }
            // Set takes any entry and says why one can't be set, as VO UI's target field does.
            if let Ok(v) = k.entry.parse::<f64>() {
                let range = range_of(p, &k.object, klipper_target(p, &k.object));
                view.say = heaters::target_error(v, range, language);
            }
        }
    }
    Vec::new()
}

// ---- fans: dragging ----

/// The Fans tab's rows: the fans, then the polar cooler where it is offered.
fn fans_tab_rows(p: &Printer) -> usize {
    control::fans(p).len() + control::polar_cooler(p).is_some() as usize
}

/// The rows and the fan sliders' tracks, one per row, for `n` rows.
fn fan_rows(n: usize) -> Vec<(Rect, Rect)> {
    let (card, _) = fans_areas();
    let h = card.h / n.max(1) as f32;
    (0..n)
        .map(|i| {
            let row = Rect::new(card.x, card.y + i as f32 * h, card.w, h);
            let x = row.x + 16.0 + 20.0 + 16.0 + 260.0 + 16.0;
            let right = row.right() - 16.0 - 64.0 - 16.0;
            (row, Rect::new(x, row.center_y() - 22.0, right - x, 44.0))
        })
        .collect()
}

fn fans_areas() -> (Rect, Rect) {
    CONTENT.split_bottom(52.0, 12.0)
}

/// A finger dragging from `from` to `to` on Control. Returns whether the screen changed.
pub fn drag(view: &mut ControlView, s: &State, a: &Act, from: (f32, f32), to: (f32, f32)) -> bool {
    if !s.printer.ready() {
        return false;
    }
    match *a {
        Act::Fan(i) => {
            let fans = control::fans(&s.printer);
            let (Some(fan), Some((_, track))) = (fans.get(i), fan_rows(fans_tab_rows(&s.printer)).get(i).copied())
            else {
                return false;
            };
            let start = match view.dragging {
                Some((j, start, _)) if j == i => start,
                _ => view.fan_percent(&s.printer, i, fan),
            };
            let v = slider_value(start as f32, to.0 - from.0, track.w, 0.0, 100.0, 1.0) as f64;
            let changed = view.dragging.map(|d| d.2) != Some(v);
            view.dragging = Some((i, start, v));
            changed
        }
        Act::RgbBrightness if lights::has_rgb(&s.printer) => {
            let track = rgb_brightness_track(lights::has_caselight(&s.printer));
            let start = view.dragging_rgb.map_or_else(|| view.rgb_brightness(&s.printer), |d| d.0);
            let v = slider_value(start as f32, to.0 - from.0, track.w, 0.0, 100.0, 1.0) as f64;
            let changed = view.dragging_rgb.map(|d| d.1) != Some(v);
            view.dragging_rgb = Some((start, v));
            changed
        }
        _ => false,
    }
}

/// The finger lifted: a dragged fan's speed or RGB brightness is sent.
pub fn release(view: &mut ControlView, s: &State, now: Instant) -> Vec<Call> {
    if !s.printer.ready() {
        // Klipper went away mid-drag: the slider goes back to what Klipper last reported.
        view.dragging = None;
        view.dragging_rgb = None;
        return Vec::new();
    }
    if let Some((i, start, v)) = view.dragging.take() {
        let fans = control::fans(&s.printer);
        let Some(fan) = fans.get(i) else { return Vec::new() };
        if v == start {
            return Vec::new();
        }
        view.fans_sent.retain(|(o, _, _)| *o != fan.object);
        view.fans_sent.push((fan.object.clone(), v, now));
        return vec![Call::gcode(control::fan_gcode(fan, v))];
    }
    if let Some((start, v)) = view.dragging_rgb.take() {
        if v == start || !lights::has_rgb(&s.printer) {
            return Vec::new();
        }
        view.rgb_brightness_sent = Some((v, now));
        let st = LightState::read(&s.printer);
        let change = if v == 0.0 {
            LightChange { effect: Some("off"), ..LightChange::default() }
        } else {
            LightChange {
                effect: Some(st.effect.map_or("on", Effect::id)),
                brightness: Some(v),
                ..LightChange::default()
            }
        };
        return vec![Call::gcode(lights::effect_gcode(change))];
    }
    Vec::new()
}

// ---- drawing ----

/// The top bar's tabs, from `x` across the bar.
pub fn title(ui: &mut Ui<Action>, s: &State, view: &ControlView, x: f32) {
    // Options 38 tall with 16 px sides, in a box 3 px bigger all round.
    let y = ((BAR - 1.0) - (38.0 + 6.0)) / 2.0;
    let shown = shown_sub(s, view);
    let tab = |icon, text, sub| Segment {
        label: Label::new(ui.tr(text), 15.0).icon(icon, 17.0),
        on: shown == sub,
        action: Action::Control(Act::Sub(sub)),
        enabled: true,
    };
    let mut options = Vec::new();
    if !crate::data::bed_dry::drying(&s.printer) {
        options.push(tab(Icon::Move, "Move", Sub::Move));
    }
    options.extend([tab(Icon::Flame, "Temperatures", Sub::Heat), tab(Icon::Fan, "Fans", Sub::Fans)]);
    if lights::has_any(&s.printer) || view.sub == Sub::Lights {
        options.push(tab(Icon::Lightbulb, "Lights", Sub::Lights));
    }
    segments::segments(ui, x, y, 38.0, 16.0, options);
}

/// The tab Control shows: Temperatures in place of Move while the bed dries, since Move is hidden then.
pub fn shown_sub(s: &State, view: &ControlView) -> Sub {
    match view.sub {
        Sub::Move if crate::data::bed_dry::drying(&s.printer) => Sub::Heat,
        sub => sub,
    }
}

pub fn draw(ui: &mut Ui<Action>, s: &State, view: &ControlView) {
    let from = ui.hit_count();
    match shown_sub(s, view) {
        Sub::Move => draw_move(ui, s, view),
        Sub::Heat => draw_heat(ui, s, view),
        Sub::Fans => draw_fans(ui, s, view),
        Sub::Lights if view.light_picker => draw_light_picker(ui, s),
        Sub::Lights => draw_lights(ui, s, view),
    }
    // Until Klipper has answered this connection, the page shows the last status read and its controls are off. The
    // buttons are drawn off; this also takes the targets that aren't buttons, such as the color swatches.
    if !s.printer.ready() {
        let heater_keypad = view.keypad.as_ref().is_some_and(|k| k.object != SPEED_KEYPAD);
        ui.retain_hits(from, |a| !matches!(a, Action::Control(a) if acts_on_printer(a, heater_keypad)));
    }
}

fn ui_act(a: Act) -> Action {
    Action::Control(a)
}

/// The text color of a `.btn` of `kind`, faded when disabled, as [`widgets::button`] colors its label.
fn ink_of(ui: &Ui<Action>, kind: ButtonKind, enabled: bool) -> Color {
    let t = ui.theme;
    let ink = match kind {
        ButtonKind::Plain => t.ink,
        ButtonKind::Primary => t.on_accent,
        ButtonKind::Danger => t.bad,
        ButtonKind::On => t.accent_ink,
        ButtonKind::Hot => t.bad,
        ButtonKind::DangerOn => t.surface,
    };
    if enabled {
        ink
    } else {
        ink.with_alpha(0.45)
    }
}

/// The mockups' `J` stacked: the icon over the text, 2 px apart, centred.
fn jog_button(
    ui: &mut Ui<Action>,
    r: Rect,
    kind: ButtonKind,
    icon: Icon,
    icon_size: f32,
    text: &str,
    size: f32,
    a: Act,
    enabled: bool,
) {
    let text = crate::data::i18n::text(ui.locale(), text);
    widgets::button(ui, r, kind, Label::new(ui.tr(""), size), ui_act(a), enabled);
    let ink = ink_of(ui, kind, enabled);
    let h = icon_size + 2.0 + lh(size);
    let top = r.center_y() - h / 2.0;
    ui.push(Step::Icon { icon, x: r.center_x() - icon_size / 2.0, y: top, size: icon_size, color: ink });
    let style = TextStyle::new(size, CONTROL);
    let w = ui.measure(text, &style);
    let line_top = top + icon_size + 2.0;
    ui.push(Step::Text {
        x: r.center_x() - w / 2.0,
        baseline: baseline(line_top, lh(size), size),
        text: text.into(),
        style,
        color: ink,
    });
}

/// The bed's buttons: the icon and text in a row from 12 px in, so the icons line up.
fn bed_button(ui: &mut Ui<Action>, r: Rect, kind: ButtonKind, icon: Icon, text: &str, a: Act, enabled: bool) {
    let text = crate::data::i18n::text(ui.locale(), text);
    widgets::button(ui, r, kind, Label::new(ui.tr(""), 14.0), ui_act(a), enabled);
    let ink = ink_of(ui, kind, enabled);
    ui.push(Step::Icon { icon, x: r.x + 12.0, y: r.center_y() - 10.0, size: 20.0, color: ink });
    let top = r.center_y() - lh(14.0) / 2.0;
    widgets::text(ui, r.x + 12.0 + 20.0 + 8.0, top, lh(14.0), text, TextStyle::new(14.0, CONTROL), ink);
}

/// A button with an icon and text in a row, `gap` apart.
fn row_button(
    ui: &mut Ui<Action>,
    r: Rect,
    kind: ButtonKind,
    icon: Icon,
    icon_size: f32,
    text: &str,
    size: f32,
    gap: f32,
    a: Act,
    enabled: bool,
) {
    let text = crate::data::i18n::text(ui.locale(), text);
    widgets::button(ui, r, kind, Label::new(ui.tr(""), size), ui_act(a), enabled);
    let ink = ink_of(ui, kind, enabled);
    widgets::centered_label(ui, r, &Label::new(text, size).icon(icon, icon_size), CONTROL, gap, ink);
}

/// The width of a `.btn` with an icon and text and `side` padding.
fn row_button_width(ui: &Ui<Action>, text: &str, size: f32, icon: f32, side: f32) -> f32 {
    let text = crate::data::i18n::text(ui.locale(), text);
    2.0 * side + icon + 7.0 + ui.measure(text, &TextStyle::new(size, CONTROL))
}

fn draw_move(ui: &mut Ui<Action>, s: &State, view: &ControlView) {
    let p = &s.printer;
    let th = view.toolhead(p);
    // Off until Klipper has answered this connection, as after a reconnect the position shown is the last one read.
    let ready = p.ready();
    let busy = p.job_active() || !ready;
    let printing = p.printing() || !ready;
    let free = view.moving_unhomed(p);
    let show_unhomed = can_move_unhomed(s) && (free || !all_homed(&th));
    // The mockup's area is 412 tall inside the 424 below the bar, so its content ends 12 px above the others'.
    let area = Rect::new(CONTENT.x, CONTENT.y, CONTENT.w, CONTENT.h - 12.0);
    let t = ui.theme;
    let ink = t.ink;

    // X, Y, and Z across the top.
    let tile_h = 6.0 + lh(11.0) + lh(20.0) + 6.0;
    let (tiles, rest) = area.split_top(tile_h, 12.0);
    let tw = (tiles.w - 24.0) / 3.0;
    for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
        let r = Rect::new(tiles.x + i as f32 * (tw + 12.0), tiles.y, tw, tiles.h);
        widgets::card(ui, r);
        widgets::section_label(ui, r.x + 12.0, r.y + 6.0, axis);
        let digits = if i == 2 { 3 } else { 2 };
        let v = th.position[i].map_or("—".to_string(), |v| format!("{v:.digits$}"));
        widgets::text(ui, r.x + 12.0, r.y + 6.0 + lh(11.0), lh(20.0), &v, TextStyle::new(20.0, BOLD), ink);
    }

    // Homing, Move without homing, and Motors off along the bottom.
    let (grid, bottom) = rest.split_bottom(68.0, 12.0);
    widgets::card(ui, bottom);
    let row = bottom.inset_xy(12.0, 8.0);
    let heading = ui.tr("Homing");
    let heading_w = ui.measure(&heading.to_uppercase(), &widgets::SECTION_LABEL).max(52.0);
    widgets::section_label(ui, row.x, row.center_y() - lh(11.0) / 2.0, heading);
    let mut x = row.x + heading_w + 12.0;
    let all_w = if show_unhomed { 52.0 } else { row_button_width(ui, "All", 16.0, 18.0, 12.0).max(96.0) };
    let axis_w = if show_unhomed { 48.0 } else { (64.0 - (heading_w - 52.0 + all_w - 96.0) / 3.0).max(44.0) };
    let gap = if show_unhomed { 4.0 } else { 8.0 };
    for (axis, cmd) in [("X", "G28 X"), ("Y", "G28 Y"), ("Z", "G28 Z")] {
        let r = Rect::new(x, row.y, axis_w, 52.0);
        widgets::button(ui, r, ButtonKind::Plain, Label::new(axis, 16.0), ui_act(Act::Home(cmd)), !busy);
        x += axis_w + gap;
    }
    let all = Rect::new(x, row.y, all_w, 52.0);
    if show_unhomed {
        widgets::button(ui, all, ButtonKind::Primary, Label::new("XYZ", 16.0), ui_act(Act::Home("G28")), !busy);
    } else {
        row_button(ui, all, ButtonKind::Primary, Icon::House, 18.0, "All", 16.0, 6.0, Act::Home("G28"), !busy);
    }
    // Motors off is hidden while moving without homing, which turns the motors off after each move.
    let mut right = row.right();
    if !free {
        let mw = if show_unhomed {
            32.0 + ui.measure(ui.tr("Motors off"), &TextStyle::new(15.0, CONTROL))
        } else {
            row_button_width(ui, "Motors off", 15.0, 18.0, 16.0)
        };
        let unhomed_w = if show_unhomed {
            32.0 + ui.measure(ui.tr("No homing"), &TextStyle::new(15.0, CONTROL)) + 8.0
        } else {
            0.0
        };
        let mw = mw.min(right - all.right() - 8.0 - unhomed_w);
        let motors = Rect::new(right - mw, row.y, mw, 52.0);
        let can_off = !busy && control::steppers_on(p);
        if show_unhomed {
            widgets::button(
                ui,
                motors,
                ButtonKind::Plain,
                Label::new(ui.tr("Motors off"), 15.0).stacked(),
                ui_act(Act::MotorsOff),
                can_off,
            );
        } else {
            row_button(
                ui,
                motors,
                ButtonKind::Plain,
                Icon::Power,
                18.0,
                "Motors off",
                15.0,
                7.0,
                Act::MotorsOff,
                can_off,
            );
        }
        right = motors.x - 8.0;
    }
    // VO UI's "Move without homing" switch, beside Motors off while an axis isn't homed.
    if show_unhomed {
        let (kind, text) = if free { (ButtonKind::DangerOn, "Unhomed") } else { (ButtonKind::Danger, "No homing") };
        let w = 32.0 + ui.measure(ui.tr(text), &TextStyle::new(15.0, CONTROL));
        let r = Rect::new(right - w, row.y, w, 52.0);
        widgets::button(ui, r, kind, Label::new(ui.tr(text), 15.0), ui_act(Act::Unhomed), !busy);
    }

    // Step sizes, the X and Y pad, the bed, and the extruder.
    let (steps, rest) = grid.split_left(96.0, 12.0);
    let (rest, extruder) = rest.split_right(176.0, 12.0);
    let (pad, bed) = rest.split_right(112.0, 12.0);
    let column = |ui: &mut Ui<Action>, r: Rect, label: &str| -> Vec<Rect> {
        widgets::card(ui, r);
        let inner = r.inset(8.0);
        let label = crate::data::i18n::text(ui.locale(), label);
        let lw = ui.measure(&label.to_uppercase(), &widgets::SECTION_LABEL);
        widgets::section_label(ui, inner.center_x() - lw / 2.0, inner.y, label);
        let cells = Rect::new(inner.x, inner.y + lh(11.0) + 6.0, inner.w, inner.h - lh(11.0) - 6.0);
        let h = (cells.h - 18.0) / 4.0;
        (0..4).map(|i| Rect::new(cells.x, cells.y + i as f32 * (h + 6.0), cells.w, h)).collect()
    };
    for (i, (r, v)) in column(ui, steps, "Step mm").into_iter().zip(STEPS).enumerate() {
        let kind = if i == view.step { ButtonKind::On } else { ButtonKind::Plain };
        let label = if v < 1.0 { format!("{v}") } else { format!("{v:.0}") };
        widgets::button(ui, r, kind, Label::new(&label, 17.0), ui_act(Act::Step(i)), true);
    }

    widgets::card(ui, pad);
    let cell = 68.0;
    let g = pad.center(3.0 * cell + 16.0, 3.0 * cell + 16.0);
    let at = |col: f32, row: f32| Rect::new(g.x + col * (cell + 8.0), g.y + row * (cell + 8.0), cell, cell);
    // An unhomed axis that moves without homing is red, as VO UI's `.hot`.
    // A paused print's toolhead jogs, as on VO UI; homing waits for the print to end.
    let jogs = |axis: char| !printing && (th.homed(axis) || free);
    let kind = |axis: char| if free && !th.homed(axis) { ButtonKind::Hot } else { ButtonKind::Plain };
    let (xk, yk) = (kind('X'), kind('Y'));
    jog_button(ui, at(1.0, 0.0), yk, Icon::ArrowUp, 26.0, "Y+", 14.0, Act::Jog('Y', 1), jogs('Y'));
    jog_button(ui, at(0.0, 1.0), xk, Icon::ArrowLeft, 26.0, "X−", 14.0, Act::Jog('X', -1), jogs('X'));
    jog_button(ui, at(1.0, 1.0), ButtonKind::Primary, Icon::House, 24.0, "XY", 14.0, Act::Home("G28 X Y"), !busy);
    jog_button(ui, at(2.0, 1.0), xk, Icon::ArrowRight, 26.0, "X+", 14.0, Act::Jog('X', 1), jogs('X'));
    jog_button(ui, at(1.0, 2.0), yk, Icon::ArrowDown, 26.0, "Y−", 14.0, Act::Jog('Y', -1), jogs('Y'));

    // Up brings the bed toward the nozzle (Z−), Down takes it away (Z+). Top and Bottom need Z homed.
    let z = !printing && th.homed('Z');
    let has_bottom = control::z_ends(th.max[2]).1.is_some();
    let rows = column(ui, bed, "Bed");
    let zk = kind('Z');
    bed_button(ui, rows[0], ButtonKind::Plain, Icon::ArrowUpToLine, "Top", Act::ZEnd(true), z);
    bed_button(ui, rows[1], zk, Icon::ArrowUp, "Up", Act::Jog('Z', -1), jogs('Z'));
    bed_button(ui, rows[2], zk, Icon::ArrowDown, "Down", Act::Jog('Z', 1), jogs('Z'));
    bed_button(ui, rows[3], ButtonKind::Plain, Icon::ArrowDownToLine, "Bottom", Act::ZEnd(false), z && has_bottom);

    draw_extruder(ui, s, view, extruder);

    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    if view.ask_unhomed {
        let body = "Unhomed axes will move with no limits, so the toolhead can hit the frame and the bed can hit the \
                    nozzle. After each move the motors switch off, so every axis needs homing again before printing.";
        let yes = Label::new(ui.tr("Move without homing"), 16.0);
        ask(ui, screen, "Move without homing?", body, yes, Act::UnhomedNow);
    }
    if let Some(k) = view.keypad.as_ref().filter(|k| k.object == SPEED_KEYPAD) {
        let range = match s.language() {
            crate::data::i18n::Language::Hungarian => format!("{}–{} mm/s", SPEED_RANGE.0, SPEED_RANGE.1),
            crate::data::i18n::Language::English => format!("{} to {} mm/s", SPEED_RANGE.0, SPEED_RANGE.1),
            crate::data::i18n::Language::Russian => format!("{}–{} мм/с", SPEED_RANGE.0, SPEED_RANGE.1),
            crate::data::i18n::Language::Chinese => format!("{}–{} mm/s", SPEED_RANGE.0, SPEED_RANGE.1),
            crate::data::i18n::Language::Japanese => format!("{}〜{} mm/s", SPEED_RANGE.0, SPEED_RANGE.1),
        };
        let look = KeypadLook {
            title: ui.tr("Extrude speed"),
            range: &range,
            entry: &k.entry,
            selected: k.fresh,
            error: false,
            can_set: speed_value(&k.entry).is_some(),
            off: false,
        };
        keypad::keypad(ui, screen, &look, |key| ui_act(Act::Key(key)));
    }
}

/// VO UI's Extrude section as Move's fourth column: the nozzle's temperature, Retract, the lengths, Extrude, and the
/// speed. While Klipper says the extruder can't move, the temperature is blue and the speed gives way to VO UI's
/// "heat to" line.
fn draw_extruder(ui: &mut Ui<Action>, s: &State, view: &ControlView, r: Rect) {
    let p = &s.printer;
    let t = ui.theme;
    let (ink, ink_3, info, inset, accent_ink) = (t.ink, t.ink_3, t.info, t.inset, t.accent_ink);
    let hot = control::can_extrude(p);
    let ok = view.can_extrude(p) && p.ready();
    widgets::card(ui, r);
    let inner = r.inset(8.0);

    // The label and the nozzle's temperature, then Retract, the lengths, Extrude, and the speed; Retract and Extrude
    // share what's left.
    let (head_h, seg_h, foot_h, gap) = (40.0, 42.0, 34.0, 6.0);
    let btn_h = (inner.h - head_h - seg_h - foot_h - 4.0 * gap) / 2.0;
    let head = Rect::new(inner.x, inner.y, inner.w, head_h);
    let retract = Rect::new(inner.x, head.bottom() + gap, inner.w, btn_h);
    let seg = Rect::new(inner.x, retract.bottom() + gap, inner.w, seg_h);
    let extrude = Rect::new(inner.x, seg.bottom() + gap, inner.w, btn_h);
    let foot = Rect::new(inner.x, extrude.bottom() + gap, inner.w, foot_h);

    widgets::section_label(ui, head.x + 4.0, head.center_y() - lh(11.0) / 2.0, ui.tr("Extruder"));
    let temp = Rect::new(head.right() - 76.0, head.y, 76.0, head_h);
    widgets::rounded(ui, temp, 10.0, inset);
    let now = p.num("extruder", "temperature").map_or("—".to_string(), |v| format!("{}°", heaters::js_round(v)));
    let (icon, icon_ink, text_ink) = if hot { (Icon::Flame, accent_ink, ink) } else { (Icon::Snowflake, info, info) };
    let style = TextStyle::new(16.0, BOLD);
    let w = 15.0 + 4.0 + ui.measure(&now, &style);
    let x = temp.center_x() - w / 2.0;
    ui.push(Step::Icon { icon, x, y: temp.center_y() - 7.5, size: 15.0, color: icon_ink });
    widgets::text(ui, x + 19.0, temp.center_y() - lh(16.0) / 2.0, lh(16.0), &now, style, text_ink);

    row_button(ui, retract, ButtonKind::Plain, Icon::ArrowUp, 20.0, "Retract", 16.0, 8.0, Act::Extrude(false), ok);

    // VO UI's lengths, sharing the row evenly.
    let t = ui.theme;
    ui.push(Step::Box { r: seg, radius: 12.0, fill: t.surface, ring: Some(Ring::inset(t.line, 1.0)) });
    let n = E_LENGTHS.len() as f32;
    let sw = (seg.w - 6.0 - 3.0 * (n - 1.0)) / n;
    for (i, len) in E_LENGTHS.iter().enumerate() {
        let b = Rect::new(seg.x + 3.0 + i as f32 * (sw + 3.0), seg.y + 3.0, sw, seg_h - 6.0);
        let on = i == view.e_length;
        let label = format!("{len:.0}");
        let action = ui_act(Act::ELength(i));
        let color = if on {
            ui.push(Step::Box { r: b, radius: 9.0, fill: t.accent_tint, ring: Some(Ring::inset(t.accent, 1.5)) });
            t.accent_ink
        } else {
            if ui.is_pressed(&action) {
                ui.push(Step::Box { r: b, radius: 9.0, fill: t.hover, ring: None });
            }
            ui.hit(b, action);
            t.ink_2
        };
        widgets::centered_label(ui, b, &Label::new(&label, 15.0), CONTROL, 6.0, color);
    }

    let kind = if ok { ButtonKind::Primary } else { ButtonKind::Plain };
    row_button(ui, extrude, kind, Icon::ArrowDown, 20.0, "Extrude", 16.0, 8.0, Act::Extrude(true), ok);

    if hot {
        // "at [speed] mm/s", right-aligned, the speed opening its keypad.
        let small = TextStyle::new(14.0, 400);
        let unit_w = ui.measure(ui.tr("mm/s"), &small);
        let unit_x = foot.right() - unit_w;
        let text_y = foot.center_y() - lh(14.0) / 2.0;
        widgets::text(ui, unit_x, text_y, lh(14.0), ui.tr("mm/s"), small, ink_3);
        let field = Rect::new(unit_x - 6.0 - 52.0, foot.y, 52.0, foot_h);
        widgets::rounded(ui, field, 10.0, inset);
        let speed = format!("{}", heaters::js_round(view.e_speed));
        let bold = TextStyle::new(16.0, BOLD);
        let sw = ui.measure(&speed, &bold);
        widgets::text(ui, field.center_x() - sw / 2.0, foot.center_y() - lh(16.0) / 2.0, lh(16.0), &speed, bold, ink);
        ui.hit(field, ui_act(Act::SpeedKeypad));
        let at_w = ui.measure(ui.tr("at"), &small);
        widgets::text(ui, field.x - 6.0 - at_w, text_y, lh(14.0), ui.tr("at"), small, ink_3);
    } else {
        let text = match s.language() {
            crate::data::i18n::Language::Hungarian => {
                format!("Fűtés {} °C-ra", heaters::js_round(control::min_extrude_temp(p)))
            }
            crate::data::i18n::Language::English => {
                format!("Heat to {} °C", heaters::js_round(control::min_extrude_temp(p)))
            }
            crate::data::i18n::Language::Russian => {
                format!("Нагреть до {} °C", heaters::js_round(control::min_extrude_temp(p)))
            }
            crate::data::i18n::Language::Chinese => {
                format!("加热至 {} °C", heaters::js_round(control::min_extrude_temp(p)))
            }
            crate::data::i18n::Language::Japanese => {
                format!("{} °C まで加熱", heaters::js_round(control::min_extrude_temp(p)))
            }
        };
        let style = TextStyle::new(14.0, SEMIBOLD);
        let w = 14.0 + 6.0 + ui.measure(&text, &style);
        let x = foot.center_x() - w / 2.0;
        ui.push(Step::Icon { icon: Icon::Snowflake, x, y: foot.center_y() - 7.0, size: 14.0, color: info });
        widgets::text(ui, x + 20.0, foot.center_y() - lh(14.0) / 2.0, lh(14.0), &text, style, info);
    }
}

fn draw_heat(ui: &mut Ui<Action>, s: &State, view: &ControlView) {
    let p = &s.printer;
    let t = ui.theme;
    let (ink, ink_3, accent_ink, inset, line) = (t.ink, t.ink_3, t.accent_ink, t.inset, t.line);
    let (bar, card) = CONTENT.split_top(48.0, 12.0);

    // Presets, then Cool down at the right.
    let cw = row_button_width(ui, "Cool down", 15.0, 18.0, 13.0);
    let cool = Rect::new(bar.right() - cw, bar.y, cw, 48.0);
    let ready = p.ready();
    row_button(ui, cool, ButtonKind::Plain, Icon::Snowflake, 18.0, "Cool down", 15.0, 7.0, Act::CoolDown, ready);
    let lw = widgets::section_label(ui, bar.x, bar.center_y() - lh(11.0) / 2.0, ui.tr("Presets"));
    let mut x = bar.x + lw + 4.0 + 8.0;
    if s.presets.is_empty() {
        let msg = ui.tr("No presets yet. Add them in VO UI's Settings.");
        let style = TextStyle::new(14.0, 400);
        widgets::text_fit(ui, x, bar.center_y() - lh(14.0) / 2.0, lh(14.0), msg, style, ink_3, cool.x - 8.0 - x);
    }
    for (i, preset) in s.presets.iter().enumerate() {
        let w = 40.0 + ui.measure(&preset.name, &TextStyle::new(16.0, CONTROL));
        if x + w > cool.x - 8.0 {
            break;
        }
        widgets::button(
            ui,
            Rect::new(x, bar.y, w, 48.0),
            ButtonKind::Plain,
            Label::new(&preset.name, 16.0),
            ui_act(Act::Preset(i)),
            ready,
        );
        x += w + 8.0;
    }

    // A row for each heater.
    widgets::card(ui, card);
    let list = heaters(p);
    let h = card.h / list.len().max(1) as f32;
    for (i, heater) in list.iter().enumerate() {
        let row = Rect::new(card.x, card.y + i as f32 * h, card.w, h);
        if i > 0 {
            ui.push(Step::Box { r: Rect::new(row.x, row.y, row.w, 1.0), radius: 0.0, fill: line, ring: None });
        }
        let object = heater.object.as_str();
        let target = view.target(p, object);
        let on = target > 0.0;
        let mid = row.center_y();
        let icon = match object {
            "extruder" => Icon::Flame,
            "heater_bed" => Icon::Layers,
            _ => Icon::Thermometer,
        };
        let x0 = row.x + 16.0;
        ui.push(Step::Icon { icon, x: x0, y: mid - 10.0, size: 20.0, color: if on { accent_ink } else { ink_3 } });
        let name_x = x0 + 20.0 + 16.0;
        widgets::text_fit(
            ui,
            name_x,
            mid - lh(17.0) / 2.0,
            lh(17.0),
            &crate::data::printer::heater_label(&heater.object, s.language()),
            TextStyle::new(17.0, SEMIBOLD),
            ink,
            100.0,
        );
        let temp = p.num(object, "temperature");
        let reading = temp.map_or("—".to_string(), |v| format!("{v:.0}°"));
        let temp_x = name_x + 100.0 + 16.0;
        widgets::text(ui, temp_x, mid - lh(30.0) / 2.0, lh(30.0), &reading, TextStyle::new(30.0, BOLD), ink);
        let (doing, color) = match (on, temp) {
            (false, _) => ("Off", ink_3),
            (true, Some(now)) if now < target - 1.5 => ("Heating", accent_ink),
            (true, Some(now)) if now > target + 1.5 => ("Cooling", accent_ink),
            (true, _) => ("At target", accent_ink),
        };
        widgets::text(
            ui,
            temp_x + 90.0 + 16.0,
            mid - lh(14.0) / 2.0,
            lh(14.0),
            ui.tr(doing),
            TextStyle::new(14.0, SEMIBOLD),
            color,
        );

        // − target +, the target in an inset box that opens the keypad.
        let (down, up) = steps_for(view, p, object);
        let plus = Rect::new(row.right() - 16.0 - 56.0, mid - 28.0, 56.0, 56.0);
        let value = Rect::new(plus.x - 8.0 - 104.0, plus.y, 104.0, 56.0);
        let minus = Rect::new(value.x - 8.0 - 56.0, plus.y, 56.0, 56.0);
        widgets::button(
            ui,
            minus,
            ButtonKind::Plain,
            Label::new(ui.tr("−"), 24.0),
            ui_act(Act::Target(heater.object.clone(), false)),
            ready && down.is_some(),
        );
        widgets::button(
            ui,
            plus,
            ButtonKind::Plain,
            Label::new(ui.tr("+"), 24.0),
            ui_act(Act::Target(heater.object.clone(), true)),
            ready && up.is_some(),
        );
        widgets::rounded(ui, value, 12.0, inset);
        let shown = if on { format!("{}°", heaters::js_round(target)) } else { ui.tr("Off").to_string() };
        let style = TextStyle::new(26.0, BOLD);
        let w = ui.measure(&shown, &style);
        widgets::text(
            ui,
            value.center_x() - w / 2.0,
            value.center_y() - lh(26.0) / 2.0,
            lh(26.0),
            &shown,
            style,
            if on { ink } else { ink_3 },
        );
        let range = range_of(p, object, klipper_target(p, object));
        if !(range.locked && !on) {
            ui.hit(value, ui_act(Act::Keypad(heater.object.clone())));
        }
    }

    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    if let Some(k) = view.keypad.as_ref().filter(|k| k.object != SPEED_KEYPAD) {
        let name = crate::data::printer::heater_label(&k.object, s.language());
        let range = range_of(p, &k.object, klipper_target(p, &k.object));
        let (lo, hi) = keypad_range(range);
        let title = match s.language() {
            crate::data::i18n::Language::Hungarian => format!("{name} célértéke"),
            crate::data::i18n::Language::English => format!("{name} target"),
            crate::data::i18n::Language::Russian => format!("Цель: {name}"),
            crate::data::i18n::Language::Chinese => format!("{name} 目标温度"),
            crate::data::i18n::Language::Japanese => format!("{name} の目標温度"),
        };
        let range_text = match s.language() {
            crate::data::i18n::Language::Hungarian => format!("{lo}–{hi} °C"),
            crate::data::i18n::Language::English => format!("{lo} to {hi} °C"),
            crate::data::i18n::Language::Russian => format!("{lo}–{hi} °C"),
            crate::data::i18n::Language::Chinese => format!("{lo}–{hi} °C"),
            crate::data::i18n::Language::Japanese => format!("{lo}〜{hi}°"),
        };
        let entry = if k.entry == "0" { ui.tr("Off").to_string() } else { k.entry.clone() };
        let look = KeypadLook {
            title: &title,
            range: &range_text,
            entry: &entry,
            selected: k.fresh,
            error: false,
            can_set: !k.entry.is_empty(),
            off: true,
        };
        keypad::keypad(ui, screen, &look, |key| ui_act(Act::Key(key)));
    }
    if view.ask_cool_down {
        cool_down_ask(ui, screen);
    }
}

/// VO UI's question before cooling down during a print.
fn cool_down_ask(ui: &mut Ui<Action>, screen: Rect) {
    let body = "The printer is busy. Turning off the heaters may result in a failed print.";
    let cool = Label::new(ui.tr("Cool down"), 16.0).icon(Icon::Snowflake, 20.0);
    ask(ui, screen, "Turn off the heaters?", body, cool, Act::CoolDownNow);
}

/// A question with a body, Cancel, and a danger button for `yes`, in a card 440 wide over the whole screen.
fn ask(ui: &mut Ui<Action>, screen: Rect, title: &str, body: &str, yes: Label, on_yes: Act) {
    let title = crate::data::i18n::text(ui.locale(), title);
    let body = crate::data::i18n::text(ui.locale(), body);
    widgets::dim(ui, screen);
    ui.hit(screen, ui_act(Act::Dismiss));
    let body_style = TextStyle::new(15.0, 400);
    let lines = widgets::wrap(ui, body, &body_style, 560.0, 6);
    let h = 20.0 + lh(20.0) + 8.0 + lines.len() as f32 * lh(15.0) + 20.0 + 56.0 + 20.0;
    let r = screen.center(600.0, h);
    widgets::card(ui, r);
    ui.hit(r, ui_act(Act::Key(Key::Card)));
    let inner = r.inset(20.0);
    let t = ui.theme;
    let (ink, ink_2) = (t.ink, t.ink_2);
    widgets::text(ui, inner.x, inner.y, lh(20.0), title, TextStyle::new(20.0, BOLD), ink);
    for (i, l) in lines.iter().enumerate() {
        widgets::text(ui, inner.x, inner.y + lh(20.0) + 8.0 + i as f32 * lh(15.0), lh(15.0), l, body_style, ink_2);
    }
    let row = Rect::new(inner.x, inner.bottom() - 56.0, inner.w, 56.0);
    let half = (row.w - 12.0) / 2.0;
    widgets::button(
        ui,
        Rect::new(row.x, row.y, half, 56.0),
        ButtonKind::Plain,
        Label::new(ui.tr("Cancel"), 16.0),
        ui_act(Act::Dismiss),
        true,
    );
    widgets::button(
        ui,
        Rect::new(row.x + half + 12.0, row.y, half, 56.0),
        ButtonKind::Danger,
        yes,
        ui_act(on_yes),
        true,
    );
}

fn draw_fans(ui: &mut Ui<Action>, s: &State, view: &ControlView) {
    let p = &s.printer;
    let t = ui.theme;
    let (ink, ink_3, accent_ink, line) = (t.ink, t.ink_3, t.accent_ink, t.line);
    let (card, off) = fans_areas();
    widgets::card(ui, card);
    let fans = control::fans(p);
    let polar = control::polar_cooler(p);
    let rows = fan_rows(fans_tab_rows(p));
    if fans.is_empty() && polar.is_none() {
        let msg = ui.tr("Klipper reports no fans Valve Oil sets.");
        let style = TextStyle::new(16.0, SEMIBOLD);
        let w = ui.measure(msg, &style);
        widgets::text(ui, card.center_x() - w / 2.0, card.center_y() - lh(16.0) / 2.0, lh(16.0), msg, style, ink_3);
    }
    if let (Some(on), Some(&(row, _))) = (polar, rows.get(fans.len())) {
        if !fans.is_empty() {
            ui.push(Step::Box { r: Rect::new(row.x, row.y, row.w, 1.0), radius: 0.0, fill: line, ring: None });
        }
        let mid = row.center_y();
        let icon_color = if on { accent_ink } else { ink_3 };
        ui.push(Step::Icon { icon: Icon::Snowflake, x: row.x + 16.0, y: mid - 10.0, size: 20.0, color: icon_color });
        let name = ui.tr("Polar cooler");
        widgets::text(ui, row.x + 52.0, mid - lh(17.0) / 2.0, lh(17.0), name, TextStyle::new(17.0, SEMIBOLD), ink);
        let x = row.right() - 16.0 - toggle::WIDTH;
        toggle::toggle(ui, x, mid - toggle::HEIGHT / 2.0, on, row, ui_act(Act::PolarCooler), p.ready());
    }
    for (i, ((row, track), fan)) in rows.into_iter().zip(&fans).enumerate() {
        if i > 0 {
            ui.push(Step::Box { r: Rect::new(row.x, row.y, row.w, 1.0), radius: 0.0, fill: line, ring: None });
        }
        let v = view.fan_percent(p, i, fan);
        let on = v > 0.0;
        let mid = row.center_y();
        ui.push(Step::Icon {
            icon: Icon::Fan,
            x: row.x + 16.0,
            y: mid - 10.0,
            size: 20.0,
            color: if on { accent_ink } else { ink_3 },
        });
        let name_x = row.x + 16.0 + 20.0 + 16.0;
        let name_style = TextStyle::new(17.0, SEMIBOLD);
        let name_lines = widgets::wrap(ui, crate::data::i18n::text(ui.locale(), fan.name), &name_style, 260.0, 2);
        let name_y = mid - name_lines.len() as f32 * lh(17.0) / 2.0;
        for (line, text) in name_lines.iter().enumerate() {
            widgets::text(ui, name_x, name_y + line as f32 * lh(17.0), lh(17.0), text, name_style, ink);
        }
        let target = Rect::new(track.x - THUMB / 2.0, row.y, track.w + THUMB, row.h);
        slider::slider(ui, track, (v / 100.0) as f32, target, ui_act(Act::Fan(i)), p.ready());
        let shown = if on { format!("{v:.0}%") } else { ui.tr("Off").to_string() };
        let value_right = row.right() - 16.0;
        widgets::text_right(
            ui,
            value_right,
            mid - lh(20.0) / 2.0,
            lh(20.0),
            &shown,
            TextStyle::new(20.0, BOLD),
            if on { ink } else { ink_3 },
        );
    }
    let running = !control::fans_off(p).is_empty() && p.ready();
    widgets::button(ui, off, ButtonKind::Plain, Label::new(ui.tr("All fans off"), 16.0), ui_act(Act::FansOff), running);
}

fn light_row(ui: &mut Ui<Action>, r: Rect, title: &str, first: bool) -> Rect {
    let (line, ink) = (ui.theme.line, ui.theme.ink);
    if !first {
        ui.push(Step::Box { r: Rect::new(r.x, r.y, r.w, 1.0), radius: 0.0, fill: line, ring: None });
    }
    let inner = Rect::new(r.x + 16.0, r.y, r.w - 32.0, r.h);
    widgets::text(
        ui,
        inner.x,
        inner.center_y() - lh(16.0) / 2.0,
        lh(16.0),
        crate::data::i18n::text(ui.locale(), title),
        TextStyle::new(16.0, SEMIBOLD),
        ink,
    );
    inner
}

fn rgb_card_y(has_caselight: bool) -> f32 {
    if has_caselight {
        CONTENT.y + 56.0 + 12.0
    } else {
        CONTENT.y
    }
}

fn rgb_brightness_track(has_caselight: bool) -> Rect {
    let row_y = rgb_card_y(has_caselight) + 56.0 * 2.0;
    let right = CONTENT.right() - 16.0;
    let value_w = 68.0;
    let track_w = 320.0;
    let track_x = right - value_w - 16.0 - track_w;
    Rect::new(track_x, row_y + (56.0 - 44.0) / 2.0, track_w, 44.0)
}

/// The print's progress while one runs or is paused, which Printer status shows instead of breathing.
pub fn print_progress(s: &State) -> Option<f64> {
    let job = crate::data::job::Job::read(&s.printer);
    (job.state.active() && s.printer.klippy == crate::data::printer::Klippy::Ready).then(|| job.progress())
}

/// The moment the effect previews show, in ms: now between prints, offset by 2250 ms so whole-minute fixture
/// timestamps show every effect mid-cycle while live time sweeps smoothly. During a print the previews hold still at
/// that mid-cycle moment, so the screen doesn't redraw them while it prints.
pub fn led_time(now: f64, printing: bool) -> f64 {
    if printing {
        2250.0
    } else {
        now * 1000.0 + 2250.0
    }
}

fn draw_led_strip(ui: &mut Ui<Action>, s: &State, r: Rect, effect: Option<Effect>, st: LightState) {
    let (inset, line) = (ui.theme.inset, ui.theme.line);
    ui.push(Step::Box {
        r,
        radius: 6.0,
        fill: Color::rgb(12, 15, 22),
        ring: Some(crate::ui::step::Ring::inset(line, 1.0)),
    });
    let count = 7usize;
    let pad = 4.0;
    let gap = 3.0;
    let seg_w = (r.w - pad * 2.0 - gap * (count as f32 - 1.0)) / count as f32;
    let seg_h = (r.h - pad * 2.0).max(4.0);
    let progress = print_progress(s);
    let t_ms = led_time(s.now, progress.is_some());
    for i in 0..count {
        let sx = r.x + pad + i as f32 * (seg_w + gap);
        let fill =
            lights::preview_led(effect, i, count, t_ms, st.rgb(), st.brightness, st.speed, st.direction, progress)
                .unwrap_or(inset);
        ui.push(Step::Box { r: Rect::new(sx, r.y + pad, seg_w, seg_h), radius: 2.0, fill, ring: None });
    }
}

fn effect_row_button(ui: &mut Ui<Action>, s: &State, st: LightState, right: f32, cy: f32) {
    let action = ui_act(Act::RgbPicker(true));
    let style = TextStyle::new(15.0, CONTROL);
    let label = crate::data::i18n::text(s.language(), st.effect_label());
    let strip_w = 88.0;
    let w = 8.0 + strip_w + 12.0 + ui.measure(label, &style) + 10.0 + 18.0 + 10.0;
    let b = Rect::new(right - w, cy - 21.0, w, 42.0);
    let t = ui.theme;
    let fill = if ui.is_pressed(&action) { t.hover_2 } else { t.inset };
    let (line_strong, ink, ink_3) = (t.line_strong, t.ink, t.ink_3);
    ui.push(Step::Box { r: b, radius: 10.0, fill, ring: Some(crate::ui::step::Ring::outset(line_strong, 1.0)) });
    draw_led_strip(ui, s, Rect::new(b.x + 8.0, b.center_y() - 10.0, strip_w, 20.0), st.effect, st);
    let x = b.x + 8.0 + strip_w + 12.0;
    widgets::text(ui, x, b.center_y() - lh(15.0) / 2.0, lh(15.0), label, style, ink);
    ui.push(Step::Icon {
        icon: Icon::ChevronRight,
        x: b.right() - 10.0 - 18.0,
        y: b.center_y() - 9.0,
        size: 18.0,
        color: ink_3,
    });
    ui.hit(b, action);
}

fn draw_lights(ui: &mut Ui<Action>, s: &State, view: &ControlView) {
    let bottom = draw_lights_cards(ui, s, view);
    let p = &s.printer;
    let (has_case, has_rgb) = (lights::has_caselight(p), lights::has_rgb(p));
    if !has_case && !has_rgb {
        return;
    }
    // Which lights standby turns off, one button each, right to left: RGB, then the case light.
    let card = Rect::new(CONTENT.x, bottom + 12.0, CONTENT.w, 56.0);
    widgets::card(ui, card);
    let r = light_row(ui, card, "Turn off when screen sleeps", true);
    let prefs = &s.system.prefs;
    let mut right = r.right();
    for (has, on, label, icon, act) in [
        (has_rgb, prefs.rgb_sleep, "RGB", None, Act::RgbSleep(!prefs.rgb_sleep)),
        (
            has_case,
            prefs.caselight_sleep,
            "Case light",
            Some(Icon::Lightbulb),
            Act::CaselightSleep(!prefs.caselight_sleep),
        ),
    ] {
        if !has {
            continue;
        }
        let mut label = Label::new(ui.tr(label), 15.0);
        if let Some(icon) = icon {
            label = label.icon(icon, 17.0);
        }
        let w = label.width(ui);
        let b = Rect::new(right - w, r.center_y() - 20.0, w, 40.0);
        widgets::button(ui, b, if on { ButtonKind::On } else { ButtonKind::Plain }, label, ui_act(act), true);
        right = b.x - 8.0;
    }
}

/// The case light's card and the RGB light's, or the note that there are no lights; returns where they end.
fn draw_lights_cards(ui: &mut Ui<Action>, s: &State, view: &ControlView) -> f32 {
    let p = &s.printer;
    let t = ui.theme;
    let (ink, ink_2, ink_3) = (t.ink, t.ink_2, t.ink_3);
    let has_case = lights::has_caselight(p);
    let has_rgb = lights::has_rgb(p);

    if !has_case && !has_rgb {
        widgets::card(ui, CONTENT);
        let msg = ui.tr("Klipper reports no lights Valve Oil controls.");
        let style = TextStyle::new(16.0, SEMIBOLD);
        let w = ui.measure(msg, &style);
        widgets::text(
            ui,
            CONTENT.center_x() - w / 2.0,
            CONTENT.center_y() - lh(16.0) / 2.0,
            lh(16.0),
            msg,
            style,
            ink_3,
        );
        return CONTENT.bottom();
    }

    if has_case {
        let card = Rect::new(CONTENT.x, CONTENT.y, CONTENT.w, 56.0);
        widgets::card(ui, card);
        let on = lights::caselight_on(p);
        let r = light_row(ui, Rect::new(card.x, card.y, card.w, 56.0), "Case light", true);
        let b = Rect::new(r.right() - 96.0, r.center_y() - 20.0, 96.0, 40.0);
        widgets::button(
            ui,
            b,
            if on { ButtonKind::On } else { ButtonKind::Plain },
            Label::new(ui.tr(if on { "On" } else { "Off" }), 15.0).icon(Icon::Lightbulb, 17.0),
            ui_act(Act::CaselightToggle),
            p.ready(),
        );
    }

    let mut bottom = CONTENT.y + 56.0;
    if has_rgb {
        let st = LightState::read(p);
        let y = rgb_card_y(has_case);
        let show_speed = st.effect.is_some_and(Effect::has_period);
        let status_only = st.effect == Some(Effect::Status);
        let rows_h = if status_only {
            56.0 + 96.0
        } else if show_speed {
            56.0 * 4.0
        } else {
            56.0 * 3.0
        };
        let card = Rect::new(CONTENT.x, y, CONTENT.w, rows_h);
        bottom = card.bottom();
        widgets::card(ui, card);

        // Row 1: RGB power toggle + effect picker button.
        let r = light_row(ui, Rect::new(card.x, card.y, card.w, 56.0), "RGB", true);
        let power_w = 88.0;
        let power = Rect::new(r.right() - power_w, r.center_y() - 21.0, power_w, 42.0);
        widgets::button(
            ui,
            power,
            if st.is_on() { ButtonKind::On } else { ButtonKind::Plain },
            Label::new(ui.tr(if st.is_on() { "On" } else { "Off" }), 15.0),
            ui_act(Act::RgbPower),
            p.ready(),
        );
        effect_row_button(ui, s, st, power.x - 10.0, r.center_y());

        if status_only {
            let note_row = Rect::new(card.x, card.y + 56.0, card.w, 96.0);
            ui.push(Step::Box {
                r: Rect::new(note_row.x, note_row.y, note_row.w, 1.0),
                radius: 0.0,
                fill: t.line,
                ring: None,
            });
            let note = ui.tr("QIDI's own status light. It breathes while idle and fills with the print's progress. Another effect replaces it until you pick Printer status again.");
            let style = TextStyle::new(14.0, 500);
            let line_h = lh(14.0);
            for (i, line) in widgets::wrap(ui, note, &style, note_row.w - 32.0, 3).into_iter().enumerate() {
                widgets::text(
                    ui,
                    note_row.x + 16.0,
                    note_row.y + 16.0 + i as f32 * line_h,
                    line_h,
                    &line,
                    style,
                    ink_2,
                );
            }
            return bottom;
        }

        // Row 2: Color swatches.
        let r = light_row(ui, Rect::new(card.x, card.y + 56.0, card.w, 56.0), "Color", false);
        let sw_size = 38.0;
        let sw_gap = 8.0;
        let total_w = lights::SWATCHES.len() as f32 * sw_size + (lights::SWATCHES.len() - 1) as f32 * sw_gap;
        let mut x = r.right() - total_w;
        let chosen_color = st.effect.is_some_and(Effect::takes_color);
        for (i, hex) in lights::SWATCHES.iter().enumerate() {
            let sw = Rect::new(x, r.center_y() - sw_size / 2.0, sw_size, sw_size);
            let active = chosen_color && lights::hue_of(*hex) == st.rgb();
            if active {
                ui.push(Step::Box { r: sw.inset(-3.0), radius: 13.0, fill: ink, ring: None });
                ui.push(Step::Box { r: sw.inset(-1.5), radius: 11.5, fill: t.surface, ring: None });
            }
            ui.push(Step::Box { r: sw, radius: 10.0, fill: Color::hex(*hex), ring: None });
            if active {
                ui.push(Step::Icon {
                    icon: Icon::Check,
                    x: sw.x + 10.0,
                    y: sw.y + 10.0,
                    size: 18.0,
                    color: Color::hex(0x1b1407),
                });
            }
            ui.hit(sw.inset(-3.0), ui_act(Act::RgbColor(i)));
            x += sw_size + sw_gap;
        }

        // Row 3: Brightness slider.
        let r = light_row(ui, Rect::new(card.x, card.y + 112.0, card.w, 56.0), "Brightness", false);
        let v = view.rgb_brightness(p);
        let track = rgb_brightness_track(has_case);
        let target = Rect::new(track.x - THUMB / 2.0, r.y, track.w + THUMB, r.h);
        slider::slider(ui, track, (v / 100.0) as f32, target, ui_act(Act::RgbBrightness), p.ready());
        let shown = if v > 0.0 { format!("{v:.0}%") } else { ui.tr("Off").to_string() };
        widgets::text_right(
            ui,
            r.right(),
            r.center_y() - lh(18.0) / 2.0,
            lh(18.0),
            &shown,
            TextStyle::new(18.0, BOLD),
            if v > 0.0 { ink } else { ink_3 },
        );

        // Row 4: Speed (+ Reverse when the effect supports direction).
        if show_speed {
            let r = light_row(ui, Rect::new(card.x, card.y + 168.0, card.w, 56.0), "Speed", false);
            let mut right = r.right();
            if st.effect.is_some_and(Effect::has_direction) {
                let rev_w = 96.0;
                let rev = Rect::new(right - rev_w, r.center_y() - 20.0, rev_w, 40.0);
                let reversed = st.direction == 0;
                widgets::button(
                    ui,
                    rev,
                    if reversed { ButtonKind::On } else { ButtonKind::Plain },
                    Label::new(ui.tr("Reverse"), 15.0),
                    ui_act(Act::RgbReverse),
                    p.ready(),
                );
                right = rev.x - 10.0;
            }
            let choices: Vec<Segment<Action>> = Speed::ALL
                .into_iter()
                .map(|sp| Segment {
                    label: Label::new(ui.tr(sp.label()), 15.0),
                    on: st.speed == sp,
                    action: ui_act(Act::RgbSpeed(sp)),
                    enabled: p.ready(),
                })
                .collect();
            let sw = segments::width(ui, &choices, 16.0);
            segments::segments(ui, right - sw, r.center_y() - 22.0, 38.0, 16.0, choices);
        }
    }
    bottom
}

fn draw_light_picker(ui: &mut Ui<Action>, s: &State) {
    let st = LightState::read(&s.printer);
    let cols = 4usize;
    let gap = 12.0;
    let cw = (CONTENT.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = 144.0;
    let start_y = CONTENT.y + (CONTENT.h - (ch * 2.0 + gap)) / 2.0;
    let t = ui.theme;
    for (i, effect) in Effect::ALL.into_iter().enumerate() {
        let col = (i % cols) as f32;
        let row = (i / cols) as f32;
        let r = Rect::new(CONTENT.x + col * (cw + gap), start_y + row * (ch + gap), cw, ch);
        let action = ui_act(Act::RgbEffect(effect));
        let chosen = st.effect == Some(effect);
        let fill = if ui.is_pressed(&action) { t.hover_2 } else { t.surface };
        let ring = if chosen {
            crate::ui::step::Ring::inset(t.accent, 2.0)
        } else {
            crate::ui::step::Ring::inset(t.line_strong, 1.0)
        };
        ui.push(Step::Box { r, radius: 14.0, fill, ring: Some(ring) });
        let strip = Rect::new(r.x + 12.0, r.y + 18.0, r.w - 24.0, 44.0);
        draw_led_strip(ui, s, strip, Some(effect), st);
        let label_style = TextStyle::new(16.0, SEMIBOLD);
        let lines =
            widgets::wrap(ui, ui.tr(effect.label()), &label_style, r.w - 28.0 - if chosen { 24.0 } else { 0.0 }, 2);
        let label_y = r.bottom() - 14.0 - lines.len() as f32 * lh(16.0);
        for (line, text) in lines.iter().enumerate() {
            widgets::text(
                ui,
                r.x + 14.0,
                label_y + line as f32 * lh(16.0),
                lh(16.0),
                text,
                label_style,
                if chosen { t.accent_ink } else { t.ink },
            );
        }
        if chosen {
            ui.push(Step::Icon {
                icon: Icon::Check,
                x: r.right() - 14.0 - 18.0,
                y: label_y + (lh(16.0) - 18.0) / 2.0,
                size: 18.0,
                color: t.accent_ink,
            });
        }
        ui.hit(r, action);
    }
}

/// Control's view from a fixture's `view.control`: `{"tab": "heat", "step": 2, "keypad": {"heater": "...",
/// "entry": "6"}}`, with `ask_cool_down`, `unhomed` ("Move without homing" on), and `ask_unhomed`. The keypad's heater
/// `"extrude speed"` is the speed keypad.
pub fn from_fixture(v: &Value) -> ControlView {
    let mut view = ControlView {
        sub: match v["tab"].as_str() {
            Some("heat") => Sub::Heat,
            Some("fans") => Sub::Fans,
            Some("lights") => Sub::Lights,
            _ => Sub::Move,
        },
        light_picker: v["light_picker"].as_bool().unwrap_or(false),
        ..ControlView::default()
    };
    if let Some(step) = v["step"].as_u64() {
        view.step = step as usize;
    }
    if let Some(object) = v["keypad"]["heater"].as_str() {
        view.keypad = Some(Keypad {
            object: object.to_string(),
            entry: v["keypad"]["entry"].as_str().unwrap_or("").to_string(),
            fresh: false,
        });
    }
    view.ask_cool_down = v["ask_cool_down"].as_bool().unwrap_or(false);
    view.unhomed = v["unhomed"].as_bool().unwrap_or(false);
    view.ask_unhomed = v["ask_unhomed"].as_bool().unwrap_or(false);
    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn max4() -> State {
        let mut s = State { connected: true, ..State::default() };
        s.printer.set_objects(&json!({"objects": ["webhooks", "print_stats", "toolhead", "stepper_enable", "extruder", "heater_bed", "heater_generic chamber", "heater_generic heater_box1", "fan_generic cooling_fan", "fan_generic auxiliary_cooling_fan", "fan_generic chamber_circulation_fan", "gcode_macro M106"]}));
        s.printer.merge(&json!({
            "webhooks": {"state": "ready"},
            "print_stats": {"state": "standby"},
            "toolhead": {"position": [195.0, 120.5, 10.0, 0.0], "homed_axes": "xyz", "axis_minimum": [-2.0, -2.0, 0.0, 0.0], "axis_maximum": [392.0, 392.0, 342.0, 0.0]},
            "stepper_enable": {"steppers": {"stepper_x": true}},
            "extruder": {"temperature": 212.0, "target": 250.0},
            "heater_bed": {"temperature": 58.0, "target": 60.0},
            "heater_generic chamber": {"temperature": 38.0, "target": 0.0},
        }));
        s.printer.set_settings(&json!({
            "extruder": {"min_temp": 0, "max_temp": 375, "target_max_temp": 350},
            "heater_bed": {"min_temp": -100, "max_temp": 125},
            "heater_generic chamber": {"min_temp": -100, "max_temp": 68, "target_min_temp": 30},
        }));
        s
    }

    fn scripts(calls: Vec<Call>) -> Vec<String> {
        calls.into_iter().map(|c| c.params["script"].as_str().unwrap_or("").to_string()).collect()
    }

    #[test]
    fn moves_send_vo_ui_commands() {
        let s = max4();
        let mut v = ControlView::default();
        let now = Instant::now();
        let wrap = |g: &str, line: &str| {
            format!("SAVE_GCODE_STATE NAME=_ui_movement\n{g}\n{line}\nRESTORE_GCODE_STATE NAME=_ui_movement")
        };
        assert_eq!(scripts(act(&mut v, &s, Act::Jog('X', 1), now)), [wrap("G91", "G1 X10 F7800")]);
        // Up is toward the nozzle: Z−. Z steps stop at 25.
        act(&mut v, &s, Act::Step(3), now);
        assert_eq!(scripts(act(&mut v, &s, Act::Jog('Z', -1), now)), [wrap("G91", "G1 Z-10 F600")], "clamped at Z 0");
        assert_eq!(scripts(act(&mut v, &s, Act::Jog('Z', 1), now)), [wrap("G91", "G1 Z25 F600")]);
        assert_eq!(scripts(act(&mut v, &s, Act::ZEnd(true), now)), [wrap("G90", "G1 Z10 F600")]);
        assert_eq!(scripts(act(&mut v, &s, Act::ZEnd(false), now)), [wrap("G90", "G1 Z332 F600")]);
        assert_eq!(scripts(act(&mut v, &s, Act::Home("G28 X Y"), now)), ["G28 X Y"]);
        assert_eq!(scripts(act(&mut v, &s, Act::Home("G28 Z"), now)), ["G28 Z"]);
        assert_eq!(scripts(act(&mut v, &s, Act::MotorsOff, now)), ["M84"]);
    }

    #[test]
    fn no_moves_while_printing_or_unhomed_and_no_homing_while_paused() {
        let mut s = max4();
        let mut v = ControlView::default();
        let now = Instant::now();
        let homes = [Act::Home("G28"), Act::Home("G28 X Y"), Act::Home("G28 X"), Act::Home("G28 Z")];
        s.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        for a in [Act::Jog('X', 1), Act::Jog('Z', 1), Act::ZEnd(true)].into_iter().chain(homes.clone()) {
            assert!(act(&mut v, &s, a.clone(), now).is_empty(), "{a:?} while printing");
        }
        assert!(act(&mut v, &s, Act::MotorsOff, now).is_empty(), "Motors off while printing");
        // Paused, the toolhead and the bed move aside, as on VO UI; homing and Motors off would lose the position
        // the print resumes from.
        s.printer.merge(&json!({"print_stats": {"state": "paused"}}));
        for a in [Act::Jog('X', 1), Act::Jog('Y', -1), Act::Jog('Z', 1), Act::ZEnd(false)] {
            assert_eq!(act(&mut v, &s, a.clone(), now).len(), 1, "{a:?} while paused");
        }
        for a in homes.into_iter().chain([Act::MotorsOff, Act::Unhomed]) {
            assert!(act(&mut v, &s, a.clone(), now).is_empty(), "{a:?} while paused");
        }
        assert!(!v.ask_unhomed && !v.unhomed, "no moves without homing while paused");
        let mut s = max4();
        s.printer.merge(&json!({"toolhead": {"homed_axes": "xy"}}));
        assert!(act(&mut v, &s, Act::Jog('Z', 1), now).is_empty());
        assert!(act(&mut v, &s, Act::ZEnd(false), now).is_empty());
        assert_eq!(act(&mut v, &s, Act::Jog('Y', 1), now).len(), 1);
        s.printer.merge(&json!({"stepper_enable": {"steppers": {"stepper_x": false}}}));
        assert!(act(&mut v, &s, Act::MotorsOff, now).is_empty(), "nothing powered");
    }

    /// The Control actions a fixture's screen offers, after `edit`.
    fn offered(name: &str, edit: impl Fn(&mut State)) -> Vec<Act> {
        use crate::gfx::color::Theme;
        use crate::gfx::text::Fonts;
        use crate::screens::{build, Look};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        let (mut s, v) = crate::fixture::load(&path).unwrap();
        edit(&mut s);
        let look = Look { theme: Theme::dark(None), logo: None, mark: None, big_mark: None };
        let hits = build(&s, &look, &v, &Fonts::new(), None).hits;
        hits.into_iter().filter_map(|(_, a)| if let Action::Control(a) = a { Some(a) } else { None }).collect()
    }

    #[test]
    fn move_offers_jogs_but_not_homing_while_paused() {
        let paused = offered("control-move.json", |s| s.printer.merge(&json!({"print_stats": {"state": "paused"}})));
        for a in [Act::Jog('X', 1), Act::Jog('Y', -1), Act::Jog('Z', -1), Act::Jog('Z', 1), Act::ZEnd(true)] {
            assert!(paused.contains(&a), "{a:?} while paused");
        }
        assert!(!paused.iter().any(|a| matches!(a, Act::Home(_) | Act::MotorsOff)), "{paused:?}");
        let printing =
            offered("control-move.json", |s| s.printer.merge(&json!({"print_stats": {"state": "printing"}})));
        assert!(!printing.iter().any(|a| matches!(a, Act::Jog(..) | Act::ZEnd(_) | Act::Home(_) | Act::MotorsOff)));
        let idle = offered("control-move.json", |_| {});
        for a in [Act::Jog('X', 1), Act::Home("G28"), Act::Home("G28 X Y"), Act::Home("G28 Z"), Act::MotorsOff] {
            assert!(idle.contains(&a), "{a:?} between prints");
        }
    }

    #[test]
    fn moves_without_homing_as_vo_ui_does() {
        let mut s = max4();
        s.printer.merge(&json!({"toolhead": {"homed_axes": "z"}}));
        let mut v = ControlView::default();
        let now = Instant::now();
        assert!(act(&mut v, &s, Act::Jog('X', 1), now).is_empty(), "unhomed X doesn't move");
        act(&mut v, &s, Act::Unhomed, now);
        assert!(!v.unhomed && !v.ask_unhomed, "not offered without SET_KINEMATIC_POSITION");

        s.commands = vec!["SET_KINEMATIC_POSITION".into()];
        act(&mut v, &s, Act::Unhomed, now);
        assert!(v.ask_unhomed && !v.unhomed, "asks first");
        act(&mut v, &s, Act::Dismiss, now);
        assert!(!v.ask_unhomed && !v.unhomed);
        act(&mut v, &s, Act::Unhomed, now);
        act(&mut v, &s, Act::UnhomedNow, now);
        assert!(v.moving_unhomed(&s.printer));
        let homed_z = act(&mut v, &s, Act::Jog('Z', 1), now);
        assert!(!waits_for(&homed_z[0]), "a homed axis jogs the usual way");
        assert!(act(&mut v, &s, Act::ZEnd(true), now).len() == 1);
        assert_eq!(
            scripts(act(&mut v, &s, Act::Jog('X', -1), now)),
            ["SET_KINEMATIC_POSITION X=195.0 Y=195.0\nG91\nG1 X-10 F3000\nG90\nM84"]
        );
        v.forced = None;

        // Waits for a home or another move without homing, and for Klipper to be idle.
        v.inflight = 1;
        assert!(act(&mut v, &s, Act::Jog('Y', 1), now).is_empty());
        assert!(v.say.take().is_some());
        v.inflight = 0;
        s.printer.merge(&json!({"idle_timeout": {"state": "Printing"}}));
        assert!(act(&mut v, &s, Act::Jog('Y', 1), now).is_empty());
        s.printer.merge(&json!({"idle_timeout": {"state": "Ready"}}));
        assert!(waits_for(&act(&mut v, &s, Act::Jog('Y', 1), now)[0]));
        assert!(waits_for(&act(&mut v, &s, Act::Home("G28"), now)[0]));

        // While a move without homing runs, Klipper reports every axis homed until its M84: Move still shows them
        // unhomed, and refuses another move until it finishes.
        v.inflight = 1;
        v.forced = Some(None);
        s.printer.merge(&json!({"toolhead": {"homed_axes": "xyz"}}));
        assert!(v.moving_unhomed(&s.printer), "still moving without homing mid-move");
        assert!(act(&mut v, &s, Act::Jog('Z', 1), now).is_empty(), "Z, homed before, is unhomed after M84");
        assert_eq!(v.say.take().as_deref(), Some(WAIT));
        assert!(v.move_done(now));
        assert!(!v.settle(&s.printer, now), "kept until Klipper reports the motors off");
        s.printer.merge(&json!({"toolhead": {"homed_axes": ""}}));
        assert!(v.settle(&s.printer, now) && v.forced.is_none());
        v.forced = Some(Some(now));
        s.printer.merge(&json!({"toolhead": {"homed_axes": "xyz"}}));
        assert!(v.settle(&s.printer, now + SETTLE), "a home sent meanwhile");
        assert!(!v.moving_unhomed(&s.printer));
        s.printer.merge(&json!({"toolhead": {"homed_axes": "z"}}));

        // Off with the switch, and on again without asking.
        act(&mut v, &s, Act::Unhomed, now);
        assert!(!v.unhomed);
        act(&mut v, &s, Act::Unhomed, now);
        assert!(v.unhomed && !v.ask_unhomed, "asked once");
        // Not while printing, nor once every axis is homed, nor after leaving Move.
        s.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        assert!(!v.moving_unhomed(&s.printer));
        assert!(act(&mut v, &s, Act::Jog('X', 1), now).is_empty());
        s.printer.merge(&json!({"print_stats": {"state": "standby"}, "toolhead": {"homed_axes": "xyz"}}));
        assert!(!v.moving_unhomed(&s.printer));
        s.printer.merge(&json!({"toolhead": {"homed_axes": ""}}));
        act(&mut v, &s, Act::Sub(Sub::Move), now);
        assert!(v.moving_unhomed(&s.printer), "touching Move again keeps it");
        act(&mut v, &s, Act::Sub(Sub::Heat), now);
        assert!(!v.unhomed);

        // Without Fluidd's FORCE_MOVE warning, it switches on without asking.
        let mut v = ControlView::default();
        s.skip_unhomed_warning = true;
        act(&mut v, &s, Act::Unhomed, now);
        assert!(v.unhomed && !v.ask_unhomed);
    }

    #[test]
    fn a_run_of_taps_sends_one_target() {
        let s = max4();
        let mut v = ControlView::default();
        let t0 = Instant::now();
        let chamber = "heater_generic chamber".to_string();
        // Off, then + starts at 40, then 45, 50.
        for i in 0..3 {
            let at = t0 + Duration::from_millis(100 * i);
            assert!(act(&mut v, &s, Act::Target(chamber.clone(), true), at).is_empty());
            assert!(v.flush(&s.printer, at).0.is_empty(), "nothing until the taps stop");
        }
        assert_eq!(v.target(&s.printer, &chamber), 50.0, "shown at the tap");
        let due = v.due().unwrap();
        assert_eq!(due, t0 + Duration::from_millis(200) + SEND_AFTER);
        let (calls, _) = v.flush(&s.printer, due);
        assert_eq!(scripts(calls), ["SET_HEATER_TEMPERATURE HEATER=chamber TARGET=50"]);
        assert_eq!(v.target(&s.printer, &chamber), 50.0, "still shown until Klipper reports it");
        assert!(v.flush(&s.printer, due + Duration::from_millis(10)).0.is_empty(), "sent once");
        let mut s2 = max4();
        s2.printer.merge(&json!({"heater_generic chamber": {"target": 50.0}}));
        v.flush(&s2.printer, due + Duration::from_millis(20));
        assert!(v.drafts.is_empty());
    }

    #[test]
    fn targets_step_through_the_limits() {
        let mut s = max4();
        s.printer.merge(&json!({"heater_generic chamber": {"target": 65.0}}));
        let mut v = ControlView::default();
        let now = Instant::now();
        let chamber = "heater_generic chamber".to_string();
        act(&mut v, &s, Act::Target(chamber.clone(), true), now);
        assert_eq!(v.target(&s.printer, &chamber), 68.0);
        act(&mut v, &s, Act::Target(chamber.clone(), false), now);
        assert_eq!(v.target(&s.printer, &chamber), 65.0);
        // Back to Klipper's target: nothing is sent.
        let (calls, _) = v.flush(&s.printer, now + SEND_AFTER);
        assert!(calls.is_empty());
    }

    #[test]
    fn keypad_sets_within_the_range_or_off() {
        let s = max4();
        let mut v = ControlView::default();
        let now = Instant::now();
        let chamber = "heater_generic chamber".to_string();
        act(&mut v, &s, Act::Keypad(chamber.clone()), now);
        assert_eq!(v.keypad.as_ref().unwrap().entry, "0");
        for k in [Key::Digit(2), Key::Digit(5)] {
            act(&mut v, &s, Act::Key(k), now);
        }
        let k = v.keypad.as_ref().unwrap();
        assert_eq!(k.entry, "25");
        assert!(keypad_value(&s.printer, k).is_none(), "below the chamber's 30");
        assert!(act(&mut v, &s, Act::Key(Key::Set), now).is_empty());
        act(&mut v, &s, Act::Key(Key::Delete), now);
        act(&mut v, &s, Act::Key(Key::Digit(0)), now);
        assert!(act(&mut v, &s, Act::Key(Key::Set), now).is_empty(), "20 is below 30 too");
        act(&mut v, &s, Act::Key(Key::Delete), now);
        act(&mut v, &s, Act::Key(Key::Delete), now);
        for k in [Key::Digit(6), Key::Digit(0)] {
            act(&mut v, &s, Act::Key(k), now);
        }
        assert_eq!(
            scripts(act(&mut v, &s, Act::Key(Key::Set), now)),
            ["SET_HEATER_TEMPERATURE HEATER=chamber TARGET=60"]
        );
        assert!(v.keypad.is_none());
        assert_eq!(v.target(&s.printer, &chamber), 60.0);
        act(&mut v, &s, Act::Keypad("extruder".into()), now);
        act(&mut v, &s, Act::Key(Key::Off), now);
        assert_eq!(
            scripts(act(&mut v, &s, Act::Key(Key::Set), now)),
            ["SET_HEATER_TEMPERATURE HEATER=extruder TARGET=0"]
        );
    }

    #[test]
    fn presets_cool_down_and_fans() {
        let mut s = max4();
        s.set_fluidd_settings(&json!({"dashboard": {"tempPresets": [{"id": 1, "name": "PLA", "values": {"extruder": {"value": 220, "type": "heater", "active": true}, "auxiliary_cooling_fan": {"value": 50, "type": "fan_speed", "active": true}}, "gcode": ""}]}}));
        let mut v = ControlView::default();
        let now = Instant::now();
        assert_eq!(
            scripts(act(&mut v, &s, Act::Preset(0), now)),
            ["SET_HEATER_TEMPERATURE HEATER=extruder TARGET=220\nM106 P2 S128"],
            "in the preset's order, as VO UI's Object.entries"
        );
        assert_eq!(scripts(act(&mut v, &s, Act::CoolDown, now)), ["TURN_OFF_HEATERS"]);
        s.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        assert!(act(&mut v, &s, Act::CoolDown, now).is_empty());
        assert!(v.ask_cool_down, "asks during a print, as VO UI does");
        assert_eq!(scripts(act(&mut v, &s, Act::CoolDownNow, now)), ["TURN_OFF_HEATERS"]);

        // A drag on the aux fan's slider sends one command when the finger lifts.
        v.sub = Sub::Fans;
        let (_, track) = fan_rows(3)[1];
        assert!(drag(&mut v, &s, &Act::Fan(1), (track.x, track.y), (track.x + track.w * 0.4, track.y)));
        assert!(drag(&mut v, &s, &Act::Fan(1), (track.x, track.y), (track.x + track.w * 0.41, track.y)));
        assert_eq!(scripts(release(&mut v, &s, now)), ["M106 P2 S105"]);
        assert!(release(&mut v, &s, now).is_empty());
        assert_eq!(v.fan_percent(&s.printer, 1, &control::fans(&s.printer)[1]), 41.0);
        assert!(act(&mut v, &s, Act::Fan(1), now).is_empty(), "a tap does nothing");
    }

    #[test]
    fn fans_tab_switches_the_polar_cooler_where_offered() {
        let mut s = State::default();
        s.printer.klippy = crate::data::printer::Klippy::Ready;
        s.printer
            .set_objects(&json!({"objects": ["fan_generic cooling_fan", "output_pin polar_cooler", "save_variables"]}));
        s.printer.merge(&json!({"output_pin polar_cooler": {"value": 1.0}}));
        s.printer.merge(&json!({"save_variables": {"variables": {"vo_polar_cooler_attached": 0}}}));
        let mut v = ControlView { sub: Sub::Fans, ..ControlView::default() };
        let now = Instant::now();
        assert!(act(&mut v, &s, Act::PolarCooler, now).is_empty(), "not offered when marked not attached");
        assert_eq!(fans_tab_rows(&s.printer), 1);
        s.printer.merge(&json!({"save_variables": {"variables": {"vo_polar_cooler_attached": 1}}}));
        assert_eq!(fans_tab_rows(&s.printer), 2);
        assert_eq!(scripts(act(&mut v, &s, Act::PolarCooler, now)), ["SET_PIN PIN=polar_cooler VALUE=0"]);
        s.printer.merge(&json!({"output_pin polar_cooler": {"value": 0.0}}));
        assert_eq!(scripts(act(&mut v, &s, Act::PolarCooler, now)), ["SET_PIN PIN=polar_cooler VALUE=1"]);
    }

    #[test]
    fn lights_tab_drives_caselight_and_rgb_effects() {
        let mut s = State::default();
        s.printer.klippy = crate::data::printer::Klippy::Ready;
        s.printer
            .set_objects(&json!({"objects": ["output_pin caselight", "neopixel RGB", "gcode_macro VO_LIGHT_EFFECT"]}));
        s.printer.set_settings(&json!({"output_pin caselight": {"scale": 1.0}}));
        s.printer.merge(&json!({
            "output_pin caselight": {"value": 1.0},
            "gcode_macro VO_LIGHT_EFFECT": {
                "effect": "status",
                "red": 255,
                "green": 255,
                "blue": 255,
                "brightness": 100,
                "speed": "normal",
                "direction": 1
            }
        }));
        let mut v = ControlView { sub: Sub::Lights, ..ControlView::default() };
        let now = Instant::now();

        assert_eq!(scripts(act(&mut v, &s, Act::CaselightToggle, now)), ["SET_PIN PIN=caselight VALUE=0"]);
        assert_eq!(scripts(act(&mut v, &s, Act::RgbPower, now)), ["VO_LIGHT_EFFECT EFFECT=off"]);
        assert!(act(&mut v, &s, Act::RgbPicker(true), now).is_empty());
        assert!(v.light_picker);
        assert_eq!(scripts(act(&mut v, &s, Act::RgbEffect(Effect::Rainbow), now)), ["VO_LIGHT_EFFECT EFFECT=rainbow"]);
        assert!(!v.light_picker);

        // Picking a color while on Printer status switches to Solid with the normalized hue.
        assert_eq!(
            scripts(act(&mut v, &s, Act::RgbColor(3), now)),
            ["VO_LIGHT_EFFECT EFFECT=solid RED=255 GREEN=59 BLUE=48"]
        );

        // Dragging brightness sends one command on release; dragging to 0 turns the strip off.
        let track = rgb_brightness_track(true);
        assert!(drag(
            &mut v,
            &s,
            &Act::RgbBrightness,
            (track.x + track.w, track.y),
            (track.x + track.w * 0.6, track.y)
        ));
        assert_eq!(scripts(release(&mut v, &s, now)), ["VO_LIGHT_EFFECT EFFECT=status BRIGHTNESS=60"]);
        assert_eq!(v.rgb_brightness(&s.printer), 60.0);
        assert_eq!(scripts(act(&mut v, &s, Act::RgbSpeed(Speed::Fast), now)), ["VO_LIGHT_EFFECT SPEED=fast"]);
        assert_eq!(scripts(act(&mut v, &s, Act::RgbReverse, now)), ["VO_LIGHT_EFFECT DIRECTION=0"]);
    }

    #[test]
    fn extrude_and_retract_send_vo_ui_commands() {
        let mut s = max4();
        s.printer.merge(&json!({"extruder": {"can_extrude": true}}));
        let mut v = ControlView::default();
        let now = Instant::now();
        let wrap = |line: &str| {
            format!("SAVE_GCODE_STATE NAME=_ui_retract\nM83\n{line}\nRESTORE_GCODE_STATE NAME=_ui_retract")
        };
        assert_eq!(scripts(act(&mut v, &s, Act::Extrude(true), now)), [wrap("G1 E10 F300")], "10 mm at 5 mm/s");
        act(&mut v, &s, Act::ELength(2), now);
        assert_eq!(scripts(act(&mut v, &s, Act::Extrude(false), now)), [wrap("G1 E-25 F300")]);
        act(&mut v, &s, Act::ELength(9), now);
        assert_eq!(v.e_length, 2, "no such length");

        // Through the client move macro when the printer has it, whatever feeds the nozzle.
        let mut objects = s.printer.objects.clone();
        objects.push("gcode_macro _CLIENT_LINEAR_MOVE".into());
        s.printer.set_objects(&json!({ "objects": objects }));
        s.printer.merge(&json!({"extruder": {"can_extrude": true}}));
        assert_eq!(scripts(act(&mut v, &s, Act::Extrude(true), now)), ["_CLIENT_LINEAR_MOVE E=25 F=300"]);

        // A paused print can extrude; a running one, a cold nozzle, and a speed of 0 can't.
        s.printer.merge(&json!({"print_stats": {"state": "paused"}}));
        assert_eq!(act(&mut v, &s, Act::Extrude(true), now).len(), 1, "paused");
        s.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        assert!(act(&mut v, &s, Act::Extrude(true), now).is_empty(), "printing");
        s.printer.merge(&json!({"print_stats": {"state": "standby"}, "extruder": {"can_extrude": false}}));
        assert!(act(&mut v, &s, Act::Extrude(false), now).is_empty(), "cold");
        s.printer.merge(&json!({"extruder": {"can_extrude": true}}));
        v.e_speed = 0.0;
        assert!(act(&mut v, &s, Act::Extrude(true), now).is_empty(), "speed 0");
    }

    #[test]
    fn speed_keypad_takes_1_to_999() {
        let mut s = max4();
        s.printer.merge(&json!({"extruder": {"can_extrude": true}}));
        let mut v = ControlView::default();
        let now = Instant::now();
        act(&mut v, &s, Act::SpeedKeypad, now);
        assert_eq!(
            v.keypad.as_ref().map(|k| (k.object.as_str(), k.entry.as_str(), k.fresh)),
            Some((SPEED_KEYPAD, "5", true))
        );
        // The first digit replaces the speed it opened with; Off does nothing.
        for key in [Key::Digit(1), Key::Off, Key::Digit(2)] {
            act(&mut v, &s, Act::Key(key), now);
        }
        assert_eq!(v.keypad.as_ref().unwrap().entry, "12");
        act(&mut v, &s, Act::Key(Key::Set), now);
        assert_eq!((v.keypad.is_none(), v.e_speed), (true, 12.0));
        let wrap = "SAVE_GCODE_STATE NAME=_ui_retract\nM83\nG1 E10 F720\nRESTORE_GCODE_STATE NAME=_ui_retract";
        assert_eq!(scripts(act(&mut v, &s, Act::Extrude(true), now)), [wrap]);

        // 0 and nothing can't be set; Cancel keeps the speed.
        act(&mut v, &s, Act::SpeedKeypad, now);
        act(&mut v, &s, Act::Key(Key::Digit(0)), now);
        act(&mut v, &s, Act::Key(Key::Set), now);
        assert!(v.keypad.is_some(), "0 refused");
        act(&mut v, &s, Act::Key(Key::Delete), now);
        act(&mut v, &s, Act::Key(Key::Set), now);
        assert!(v.keypad.is_some(), "empty refused");
        act(&mut v, &s, Act::Key(Key::Cancel), now);
        assert_eq!((v.keypad.is_none(), v.e_speed), (true, 12.0));
        assert_eq!(speed_value("999"), Some(999.0));
        assert_eq!(speed_value("0"), None);
    }
}
