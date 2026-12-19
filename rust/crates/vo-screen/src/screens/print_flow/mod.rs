//! The screens around Printing (mockups `print-start`, `tune`, `objects`, `runout`, `finished`, `cancel-ask`, and
//! `temps-chart`, approved 2026-12-06): the print start's stages, Tune, leaving objects out, a pause after a
//! runout, the print start's question about the external spool, a finished print, and the heaters' chart. Their state while the operator uses them is [`PrintView`], part
//! of what the operator is looking at; their touches are [`PrintAction`]s, which `app::print_flow` carries out with
//! VO UI's commands.
//!
//! A run of quick taps on Tune's − and + sends one command, about 300 ms after the last tap, and the panel shows each
//! tap's value at once ([`Pending`]).

pub mod chart;
pub mod finished;
pub mod objects;
pub mod pause_layer;
pub mod runout;
pub mod spool_choice;
pub mod start;
pub mod tune;

use super::frame::Bar;
use super::Action;
use crate::data::commands::print::{self as cmd, tune_fans};
use crate::data::format;
use crate::data::heaters::{self, TargetRange};
use crate::data::job::{Job, JobState};
use crate::data::printer::{Klippy, Printer};
use crate::data::qbox::EXTERNAL_SLOT;
use crate::data::start_stages::{self, Stage};
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::ui::frame::Ui;
use crate::ui::keypad::Key;
use std::time::{Duration, Instant};

/// Tune's Z offset steps, in millimetres.
pub const Z_STEPS: [f64; 3] = [0.005, 0.01, 0.05];
/// Tune's pressure advance step, VO UI's.
pub const PA_STEP: f64 = 0.001;
/// The heaters' chart's target step, in degrees. The keypad sets any other target.
pub const TEMP_STEP: f64 = 5.0;
/// How long after the last tap of a run its command goes.
pub const SETTLE_TAPS: Duration = Duration::from_millis(300);
/// How long a sent value is shown before Klipper reports it, at most.
pub const SHOW_SENT: Duration = Duration::from_secs(2);
/// How long Cancel is held to cancel without asking, as VO UI's hold button.
pub const CANCEL_HOLD: Duration = Duration::from_millis(1200);
/// How long a sent Resume or continue keeps its buttons busy at most, waiting for Moonraker's answer.
pub const BUSY_AT_MOST: Duration = Duration::from_secs(120);

/// The page shown on Home during a print, besides the print's own card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Main,
    Tune,
    Objects,
}

/// Something over the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Overlay {
    /// The heaters' chart.
    Temps,
    /// Asking whether to leave an object out.
    LeaveOut(String),
    /// The keypad for a heater's target over the chart, with what's typed, and whether Set refused it (the range shows
    /// in red).
    Keypad { heater: String, entry: String, refused: bool },
    /// Pause at layer, as it's being set.
    PauseAtLayer(PauseDraft),
}

/// Pause at layer's choices before Accept.
#[derive(Clone, Debug, PartialEq)]
pub struct PauseDraft {
    pub next: bool,
    pub next_call: String,
    pub at: bool,
    pub at_call: String,
    pub layer: u32,
}

/// A value Tune or the chart sets.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Knob {
    Heater(String),
    Speed,
    Flow,
    ZOffset,
    PressureAdvance,
    Fan(String),
}

/// A value tapped to but not yet reported by Klipper.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub knob: Knob,
    pub value: f64,
    /// When its command goes, while taps are still coming.
    pub due: Option<Instant>,
    /// The value last sent and when, until Klipper reports it.
    pub sent: Option<(f64, Instant)>,
}

/// The print screens' state while the operator uses them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PrintView {
    pub page: Page,
    pub slip: Option<(f64, SlipPage)>,
    pub overlay: Option<Overlay>,
    /// Index into [`Z_STEPS`].
    pub z_step: usize,
    pub pending: Vec<Pending>,
    /// The first object row shown in Objects' list.
    pub list_top: usize,
    /// `list_top` when the finger went down, while dragging the list.
    pub drag_from: Option<usize>,
    /// When a held Cancel cancels.
    pub cancel_hold: Option<Instant>,
    /// Resume was sent and Moonraker hasn't answered.
    pub resume_sent: Option<Instant>,
    pub recovery: runout::Recovery,
    /// The toolhead on Objects' plate, read from Klipper once a second while it shows (None: as Klipper has it).
    pub toolhead: Option<((f64, f64), Instant)>,
}

impl PrintView {
    /// The next time something here needs the loop: a run of taps' command, or a held Cancel.
    pub fn due(&self) -> Option<Instant> {
        self.pending.iter().filter_map(|p| p.due).chain(self.cancel_hold).chain(self.recovery.due()).min()
    }

    /// Takes a tapped value; its command goes [`SETTLE_TAPS`] after `now` unless another tap comes.
    pub fn tap(&mut self, knob: Knob, value: f64, now: Instant) {
        match self.pending.iter_mut().find(|p| p.knob == knob) {
            Some(p) => {
                p.value = value;
                p.due = Some(now + SETTLE_TAPS);
            }
            None => self.pending.push(Pending { knob, value, due: Some(now + SETTLE_TAPS), sent: None }),
        }
    }

    /// Leaves the print's pages and anything over them; values on their way stay.
    pub fn leave(&mut self) {
        self.page = Page::Main;
        self.overlay = None;
        self.list_top = 0;
        self.drag_from = None;
    }
}

/// What a touch on the print screens asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintAction {
    /// Back to the print from Tune or Objects.
    Back,
    Objects,
    PauseAtLayer,
    /// − (false) or + (true).
    Step(Knob, bool),
    /// The keypad for a heater's target.
    Keypad(String),
    Key(Key),
    ZStep(usize),
    /// The polar cooler's switch.
    PolarCooler,
    /// Ask whether to leave an object out.
    Ask(String),
    /// Leave it out, confirmed.
    LeaveOut(String),
    /// Continue after a runout from a slot.
    Continue(usize),
    SpoolPage(usize),
    RetryRunout,
    Slip(f64, SlipPage),
    /// Done with a finished print.
    Done,
    /// Close what's over the screen.
    Close,
    /// A touch on a card over the screen that does nothing, so it doesn't fall through to what closes it.
    Ignore,
    Pause(PauseEdit),
}

/// A change to Pause at layer's draft.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PauseEdit {
    Next,
    At,
    NextCall(&'static str),
    AtCall(&'static str),
    Layer(bool),
    Accept,
}

impl From<PrintAction> for Action {
    fn from(a: PrintAction) -> Action {
        Action::Print(a)
    }
}

/// A runout pause as `vo_box_runout_continue` reports it (VO UI's `useRunout`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Runout {
    /// The slot that ran out, [`EXTERNAL_SLOT`] for the external spool.
    pub slot: usize,
    /// The family of the filament that ran out, empty when it isn't known.
    pub family: String,
    /// The slots the printer offers to continue from, in its order, [`EXTERNAL_SLOT`] for the external spool.
    pub choices: Vec<usize>,
    /// The slot the runout setting would pick, first in `choices`.
    pub suggested: Option<usize>,
    pub continuing: Option<usize>,
    pub error: String,
    /// QIDI's wrap detection paused the print because the Box couldn't feed the slot (`cause` "tangled"), not a
    /// runout.
    pub tangled: bool,
    /// The slot the print's Resume carries on from: the running tool's saved slot (`value_t<tool>`), which a Box load
    /// during the pause moves, else the slot that ran out.
    pub resume_slot: usize,
}

impl Runout {
    /// The external spool ran out, rather than a Box slot.
    pub fn external(&self) -> bool {
        self.slot == EXTERNAL_SLOT
    }
}

/// `useRunout`: the print is paused because a Box slot ran out, or the external spool with a Box connected.
pub fn runout(p: &Printer) -> Option<Runout> {
    let r = p.status.get("vo_box_runout_continue")?;
    if p.text("print_stats", "state") != "paused" || r.get("runout").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    let slot_at = |key: &str| r.get(key).and_then(|v| v.as_i64()).filter(|s| *s >= 0).map(|s| s as usize);
    let choices = r.get("choices").and_then(|v| v.as_array()).map_or_else(Vec::new, |a| {
        a.iter().filter_map(|v| v.as_i64()).filter(|s| *s >= 0).map(|s| s as usize).collect()
    });
    let slot = slot_at("runout_slot")?;
    let resume_slot = slot_at("tool")
        .and_then(|tool| crate::data::qbox::slot_number(p.variable(&format!("value_t{tool}"))))
        .filter(|s| *s <= EXTERNAL_SLOT)
        .unwrap_or(slot);
    Some(Runout {
        slot,
        family: r.get("family").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        choices,
        suggested: slot_at("suggested"),
        continuing: slot_at("continuing"),
        error: r.get("error").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        tangled: r.get("cause").and_then(|v| v.as_str()) == Some("tangled"),
        resume_slot,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlipPage {
    Result,
    Details,
    Home,
}

/// What Home shows for the print.
#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Start(Vec<Stage>),
    Tune,
    Objects,
    Runout(Runout),
    /// Paused at the start, asking whether to print every filament from the external spool.
    SpoolChoice,
    Finished,
    StepLoss(finished::Slip, SlipPage),
}

/// The print screen Home shows instead of Printing or Home, if any.
pub fn screen(s: &State, view: &PrintView, job: &Job) -> Option<Screen> {
    let p = &s.printer;
    if p.klippy != Klippy::Ready {
        return None;
    }
    if let Some(slip) = finished::Slip::read(s) {
        let page = view.slip.filter(|(at, _)| *at == slip.slipped).map_or(SlipPage::Result, |(_, page)| page);
        return (page != SlipPage::Home).then_some(Screen::StepLoss(slip, page));
    }
    if job.state.active() {
        match view.page {
            Page::Tune => return Some(Screen::Tune),
            Page::Objects if objects::any(p) => return Some(Screen::Objects),
            _ => {}
        }
        if spool_choice::pending(p) {
            return Some(Screen::SpoolChoice);
        }
        if let Some(r) = runout(p) {
            return Some(Screen::Runout(r));
        }
        return start_stages::read(p).map(Screen::Start);
    }
    file_loaded(job).then_some(Screen::Finished)
}

/// The print has ended with its file still loaded, which Done resets.
pub fn file_loaded(job: &Job) -> bool {
    matches!(job.state, JobState::Complete | JobState::Cancelled | JobState::Error) && !job.filename.is_empty()
}

/// Draws the print screen Home shows, if there is one; false leaves Home to Printing or Home.
pub fn draw(ui: &mut Ui<Action>, s: &State, view: &PrintView, job: &Job) -> bool {
    draw_screen(ui, s, view, job, screen(s, view, job).as_ref())
}

/// [`draw`], for the print screen [`screen`] gave.
pub fn draw_screen(ui: &mut Ui<Action>, s: &State, view: &PrintView, job: &Job, screen: Option<&Screen>) -> bool {
    match screen {
        Some(Screen::Start(stages)) => start::draw(ui, s, job, stages),
        Some(Screen::Tune) => tune::draw(ui, s, view),
        Some(Screen::Objects) => objects::draw(ui, s, view),
        Some(Screen::Runout(r)) => runout::draw(ui, s, view, r),
        Some(Screen::SpoolChoice) => spool_choice::draw(ui, s, view),
        Some(Screen::Finished) => finished::draw(ui, s, job),
        Some(Screen::StepLoss(slip, page)) => slip.draw(ui, s, *page),
        None => return false,
    }
    true
}

/// What's over the screen.
pub fn overlay(ui: &mut Ui<Action>, s: &State, view: &PrintView) {
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    match &view.overlay {
        Some(Overlay::Temps) => chart::draw(ui, s, view, screen),
        Some(Overlay::LeaveOut(name)) => objects::ask_dialog(ui, screen, name),
        Some(Overlay::Keypad { heater, entry, refused }) => chart::keypad(ui, s, screen, heater, entry, *refused),
        Some(Overlay::PauseAtLayer(draft)) => pause_layer::draw(ui, s, screen, draft),
        None => {}
    }
}

/// The top bar for the print screens: a page's title with Back, a runout's status, or how the print ended.
pub fn bar(s: &State, view: &PrintView, job: &Job) -> Option<Bar> {
    bar_for(s, job, screen(s, view, job).as_ref())
}

/// [`bar`], for the print screen [`screen`] gave.
pub fn bar_for(s: &State, job: &Job, screen: Option<&Screen>) -> Option<Bar> {
    let screen = screen?;
    let name = format::display_name(&job.filename);
    let progress = Some(job.progress());
    let back = |title: &'static str| {
        Some((format!("{} · {name}", crate::data::i18n::text(s.language(), title)), Action::Print(PrintAction::Back)))
    };
    match screen {
        Screen::Tune => Some(Bar { back: back("Tune"), progress, ..Bar::default() }),
        Screen::Objects => Some(Bar { back: back("Objects"), progress, ..Bar::default() }),
        Screen::Runout(r) => {
            let slot = if r.external() {
                crate::data::i18n::text(s.language(), "external spool").to_string()
            } else {
                crate::data::qbox::slot_label(r.slot)
            };
            let status = match (s.language(), r.tangled) {
                (crate::data::i18n::Language::Hungarian, false) => format!("Szünet · {slot} kifogyott"),
                (crate::data::i18n::Language::English, false) => format!("Paused · {slot} ran out"),
                (crate::data::i18n::Language::Russian, false) => format!("Пауза · закончился филамент: {slot}"),
                (crate::data::i18n::Language::Hungarian, true) => format!("Szünet · adagolási hiba: {slot}"),
                (crate::data::i18n::Language::English, true) => format!("Paused · The Box couldn't feed {slot}"),
                (crate::data::i18n::Language::Russian, true) => format!("Пауза · Box не смог подать {slot}"),
                (crate::data::i18n::Language::Chinese, false) => format!("暂停 · {slot} 耗材用尽"),
                (crate::data::i18n::Language::Japanese, false) => format!("一時停止 · {slot} のフィラメント切れ"),
                (crate::data::i18n::Language::Chinese, true) => format!("暂停 · Box 无法送入 {slot}"),
                (crate::data::i18n::Language::Japanese, true) => format!("一時停止 · Box が {slot} を送れません"),
            };
            Some(Bar { status, warn: true, progress, ..Bar::default() })
        }
        Screen::SpoolChoice => Some(Bar {
            status: match s.language() {
                crate::data::i18n::Language::Hungarian => "Szünet · külső tekercs a fejnél".into(),
                crate::data::i18n::Language::English => "Paused · external spool at the toolhead".into(),
                crate::data::i18n::Language::Russian => "Пауза · внешняя катушка у печатающей головки".into(),
                crate::data::i18n::Language::Chinese => "暂停 · 工具头处为外置料盘".into(),
                crate::data::i18n::Language::Japanese => "一時停止 · ツールヘッドに外部スプール".into(),
            },
            warn: true,
            progress,
            ..Bar::default()
        }),
        Screen::StepLoss(slip, _) => Some(Bar { status: slip.status(s), warn: true, ..Bar::default() }),
        Screen::Finished => {
            let at = s
                .last_job
                .as_ref()
                .filter(|j| j.filename == job.filename)
                .and_then(|j| j.end_time)
                .map(|t| match s.language() {
                    crate::data::i18n::Language::Hungarian => {
                        format!(" · {}", format::clock(t, s.twelve_hour, s.language()))
                    }
                    crate::data::i18n::Language::English => {
                        format!(" at {}", format::clock(t, s.twelve_hour, s.language()))
                    }
                    crate::data::i18n::Language::Russian => {
                        format!(" в {}", format::clock(t, s.twelve_hour, s.language()))
                    }
                    crate::data::i18n::Language::Chinese => {
                        format!("，{}", format::clock(t, s.twelve_hour, s.language()))
                    }
                    crate::data::i18n::Language::Japanese => {
                        format!("、{}", format::clock(t, s.twelve_hour, s.language()))
                    }
                })
                .unwrap_or_default();
            let (status, progress) = match (s.language(), job.state) {
                (crate::data::i18n::Language::Hungarian, JobState::Complete) => (format!("Elkészült{at}"), Some(1.0)),
                (crate::data::i18n::Language::English, JobState::Complete) => (format!("Finished{at}"), Some(1.0)),
                (crate::data::i18n::Language::Hungarian, JobState::Cancelled) => (format!("Megszakítva{at}"), progress),
                (crate::data::i18n::Language::English, JobState::Cancelled) => (format!("Cancelled{at}"), progress),
                (crate::data::i18n::Language::Hungarian, _) => ("Hiba miatt leállt".to_string(), progress),
                (crate::data::i18n::Language::English, _) => ("Stopped with an error".to_string(), progress),
                (crate::data::i18n::Language::Russian, JobState::Complete) => (format!("Завершено{at}"), Some(1.0)),
                (crate::data::i18n::Language::Russian, JobState::Cancelled) => (format!("Отменено{at}"), progress),
                (crate::data::i18n::Language::Russian, _) => ("Остановлено из-за ошибки".to_string(), progress),
                (crate::data::i18n::Language::Chinese, JobState::Complete) => (format!("已完成{at}"), Some(1.0)),
                (crate::data::i18n::Language::Japanese, JobState::Complete) => (format!("完了{at}"), Some(1.0)),
                (crate::data::i18n::Language::Chinese, JobState::Cancelled) => (format!("已取消{at}"), progress),
                (crate::data::i18n::Language::Japanese, JobState::Cancelled) => (format!("キャンセル{at}"), progress),
                (crate::data::i18n::Language::Chinese, _) => ("因错误停止".to_string(), progress),
                (crate::data::i18n::Language::Japanese, _) => ("エラーで停止".to_string(), progress),
            };
            Some(Bar { status, progress, ..Bar::default() })
        }
        Screen::Start(_) => None,
    }
}

/// The value Klipper reports for a knob: a heater's target, speed and flow in percent, the Z offset in millimetres,
/// pressure advance, a fan in percent.
pub fn reported(p: &Printer, knob: &Knob) -> f64 {
    let percent = |v: Option<f64>| (v.unwrap_or(1.0) * 100.0).round();
    match knob {
        Knob::Heater(o) => p.num(o, "target").unwrap_or(0.0),
        Knob::Speed => percent(p.num("gcode_move", "speed_factor")),
        Knob::Flow => percent(p.num("gcode_move", "extrude_factor")),
        Knob::ZOffset => p.get("gcode_move", "homing_origin").get(2).and_then(|v| v.as_f64()).unwrap_or(0.0),
        Knob::PressureAdvance => p.num("extruder", "pressure_advance").unwrap_or(0.0),
        Knob::Fan(o) => (p.num(o, "speed").unwrap_or(0.0) * 100.0).round(),
    }
}

/// The value shown for a knob: the last tap's while it's on its way, else Klipper's.
pub fn shown(s: &State, view: &PrintView, knob: &Knob) -> f64 {
    view.pending.iter().find(|p| p.knob == *knob).map_or_else(|| reported(&s.printer, knob), |p| p.value)
}

/// A heater's targets from its configuration and its advertised maximum.
pub fn heater_range(p: &Printer, object: &str, target: f64) -> TargetRange {
    heaters::target_range(p.settings.get(object), heaters::advertised_max(&p.settings, object), target)
}

/// Where − (`up` false) or + takes a knob from what's shown, or None when it does nothing there.
pub fn next(s: &State, view: &PrintView, knob: &Knob, up: bool) -> Option<f64> {
    let v = shown(s, view, knob);
    let stepped = |step: f64, min: f64, max: f64| {
        if up {
            (v < max).then(|| ((v + step).min(max) * 10000.0).round() / 10000.0)
        } else {
            (v > min).then(|| ((v - step).max(min) * 10000.0).round() / 10000.0)
        }
    };
    match knob {
        Knob::Heater(o) => {
            let range = heater_range(&s.printer, o, v);
            let (down, upward) = heaters::target_steps(v, range, TEMP_STEP, heaters::start_target(o));
            if up {
                upward
            } else {
                down
            }
        }
        Knob::Speed => stepped(5.0, 10.0, 500.0),
        Knob::Flow => stepped(1.0, 50.0, 200.0),
        Knob::ZOffset => stepped(Z_STEPS[view.z_step.min(Z_STEPS.len() - 1)], -5.0, 5.0),
        Knob::PressureAdvance => stepped(PA_STEP, 0.0, 2.0),
        Knob::Fan(_) => stepped(10.0, 0.0, 100.0),
    }
}

/// The command that takes a knob from `base` (what Klipper has, or will once what was sent arrives) to `value`, or
/// None when there's nothing to change.
pub fn command(p: &Printer, knob: &Knob, value: f64, base: f64) -> Option<String> {
    let same = match knob {
        Knob::ZOffset | Knob::PressureAdvance => ((value - base) * 1000.0).round() == 0.0,
        _ => value.round() == base.round(),
    };
    if same {
        return None;
    }
    Some(match knob {
        Knob::Heater(o) => heaters::heater_gcode(o, value.round()),
        Knob::Speed => cmd::speed(value),
        Knob::Flow => cmd::flow(value),
        Knob::ZOffset => cmd::z_adjust(value - base),
        Knob::PressureAdvance => cmd::pressure_advance(value),
        Knob::Fan(o) => cmd::fan(tune_fans(p).into_iter().find(|f| f.object == *o)?.p, value),
    })
}

/// Whether Klipper reports `value` for a knob.
pub fn arrived(p: &Printer, knob: &Knob, value: f64) -> bool {
    let now = reported(p, knob);
    match knob {
        Knob::ZOffset | Knob::PressureAdvance => (now - value).abs() < 0.0005,
        _ => now.round() == value.round(),
    }
}

/// A value as Tune and the heaters' chart show it: "250°" or "Off", "100%", "−0.020", "0.032", "80%" or "Off".
pub fn value_text(knob: &Knob, v: f64) -> String {
    match knob {
        Knob::Heater(_) if v.round() <= 0.0 => "Off".into(),
        Knob::Heater(_) => format!("{:.0}°", v),
        Knob::Speed | Knob::Flow => format!("{:.0}%", v),
        Knob::ZOffset if v < -0.0005 => format!("−{:.3}", -v),
        Knob::ZOffset => format!("{:.3}", v.abs()),
        Knob::PressureAdvance => format!("{:.3}", v),
        Knob::Fan(_) if v.round() <= 0.0 => "Off".into(),
        Knob::Fan(_) => format!("{:.0}%", v),
    }
}

/// Every print screen and overlay drawn from `s` whatever it shows, for warming the glyphs and icons they use.
pub fn warm(ui: &mut Ui<Action>, s: &State) {
    let job = Job::read(&s.printer);
    let view = PrintView::default();
    let stages = vec![Stage { name: "level".into(), state: start_stages::StageState::Now, detail: None }];
    start::draw(ui, s, &job, &stages);
    tune::draw(ui, s, &view);
    objects::draw(ui, s, &view);
    let r = Runout { slot: 0, choices: vec![EXTERNAL_SLOT], ..Runout::default() };
    runout::draw(ui, s, &view, &r);
    spool_choice::draw(ui, s, &view);
    finished::draw(ui, s, &job);
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    chart::draw(ui, s, &view, screen);
    chart::keypad(ui, s, screen, "extruder", "250", false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn printing() -> State {
        let mut s = State { connected: true, ..State::default() };
        s.printer.set_objects(&json!({"objects": ["extruder", "heater_bed", "gcode_move", "fan_generic cooling_fan", "print_stats", "vo_box_runout_continue"]}));
        s.printer.merge(&json!({
            "webhooks": {"state": "ready"},
            "print_stats": {"state": "printing", "filename": "a.gcode"},
            "extruder": {"target": 250.0},
            "gcode_move": {"speed_factor": 1.0, "extrude_factor": 0.98, "homing_origin": [0.0, 0.0, -0.02, 0.0]},
            "fan_generic cooling_fan": {"speed": 0.8},
        }));
        s.printer.set_settings(&json!({"extruder": {"min_temp": 0, "max_temp": 360}}));
        s
    }

    #[test]
    fn taps_step_from_the_shown_value() {
        let s = printing();
        let mut v = PrintView::default();
        let now = Instant::now();
        assert_eq!(next(&s, &v, &Knob::Speed, true), Some(105.0));
        v.tap(Knob::Speed, 105.0, now);
        assert_eq!(next(&s, &v, &Knob::Speed, true), Some(110.0), "the next tap steps from the tapped value");
        assert_eq!(next(&s, &v, &Knob::Flow, false), Some(97.0));
        assert_eq!(next(&s, &v, &Knob::ZOffset, true), Some(-0.015));
        v.z_step = 2;
        assert_eq!(next(&s, &v, &Knob::ZOffset, false), Some(-0.07));
        assert_eq!(next(&s, &v, &Knob::Heater("extruder".into()), true), Some(255.0));
        assert_eq!(next(&s, &v, &Knob::Fan("fan_generic cooling_fan".into()), true), Some(90.0));
        v.tap(Knob::Fan("fan_generic cooling_fan".into()), 100.0, now);
        assert_eq!(next(&s, &v, &Knob::Fan("fan_generic cooling_fan".into()), true), None, "at 100% + does nothing");
        assert_eq!(v.pending.len(), 2);
        assert_eq!(v.due(), Some(now + SETTLE_TAPS));
    }

    #[test]
    fn one_command_for_a_run_of_taps() {
        let s = printing();
        let p = &s.printer;
        assert_eq!(command(p, &Knob::Speed, 110.0, 100.0).as_deref(), Some("M220 S110"));
        assert_eq!(command(p, &Knob::Speed, 100.0, 100.0), None, "back where it was sends nothing");
        assert_eq!(command(p, &Knob::Flow, 97.0, 98.0).as_deref(), Some("M221 S97"));
        assert_eq!(
            command(p, &Knob::ZOffset, -0.005, -0.02).as_deref(),
            Some("SET_GCODE_OFFSET Z_ADJUST=0.015 MOVE=1")
        );
        assert_eq!(
            command(p, &Knob::Heater("extruder".into()), 0.0, 250.0).as_deref(),
            Some("SET_HEATER_TEMPERATURE HEATER=extruder TARGET=0")
        );
        assert_eq!(
            command(p, &Knob::Fan("fan_generic cooling_fan".into()), 40.0, 80.0).as_deref(),
            Some("M106 P0 S102")
        );
        assert!(arrived(p, &Knob::ZOffset, -0.02));
        assert!(arrived(p, &Knob::Flow, 98.0));
    }

    #[test]
    fn values_as_tune_shows_them() {
        assert_eq!(value_text(&Knob::Heater("extruder".into()), 250.0), "250°");
        assert_eq!(value_text(&Knob::Heater("extruder".into()), 0.0), "Off");
        assert_eq!(value_text(&Knob::ZOffset, -0.02), "−0.020");
        assert_eq!(value_text(&Knob::ZOffset, 0.0), "0.000");
        assert_eq!(value_text(&Knob::ZOffset, -0.0), "0.000");
        assert_eq!(value_text(&Knob::Fan("fan".into()), 0.0), "Off");
    }

    #[test]
    fn screens_follow_the_print() {
        let mut s = printing();
        let mut v = PrintView::default();
        assert_eq!(screen(&s, &v, &Job::read(&s.printer)), None, "Printing draws itself");
        v.page = Page::Tune;
        assert_eq!(screen(&s, &v, &Job::read(&s.printer)), Some(Screen::Tune));
        v.page = Page::Main;
        s.printer.merge(&json!({"print_stats": {"state": "paused"}, "vo_box_runout_continue": {"runout": true, "source": "box", "tool": 1, "runout_slot": 1, "family": "PLA", "choices": [3, 0, 16], "suggested": 3, "continuing": -1, "error": ""}}));
        let r = Runout {
            slot: 1,
            family: "PLA".into(),
            choices: vec![3, 0, EXTERNAL_SLOT],
            suggested: Some(3),
            resume_slot: 1,
            ..Runout::default()
        };
        assert_eq!(screen(&s, &v, &Job::read(&s.printer)), Some(Screen::Runout(r)));
        s.printer.set_objects(&json!({"objects": ["print_stats", "vo_box_runout_continue", spool_choice::MACRO]}));
        s.printer.merge(&json!({spool_choice::MACRO: {"pending": 1}}));
        assert_eq!(screen(&s, &v, &Job::read(&s.printer)), Some(Screen::SpoolChoice), "the start's question first");
        s.printer.merge(&json!({spool_choice::MACRO: {"pending": 0}}));
        assert!(matches!(screen(&s, &v, &Job::read(&s.printer)), Some(Screen::Runout(_))), "answered");
        s.printer.merge(&json!({"vo_box_runout_continue": {"source": "external", "runout_slot": 16, "choices": [0], "suggested": -1}}));
        let Some(Screen::Runout(r)) = screen(&s, &v, &Job::read(&s.printer)) else {
            panic!("the external spool ran out")
        };
        assert!(r.external() && r.suggested.is_none() && r.choices == [0]);
        s.printer.merge(&json!({"print_stats": {"state": "complete"}}));
        assert_eq!(screen(&s, &v, &Job::read(&s.printer)), Some(Screen::Finished));
        s.printer.merge(&json!({"print_stats": {"state": "standby", "filename": ""}}));
        assert_eq!(screen(&s, &v, &Job::read(&s.printer)), None);
    }
}
