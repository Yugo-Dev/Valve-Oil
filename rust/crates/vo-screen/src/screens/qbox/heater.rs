//! A Box's heater (mockups `box-heat` and `box-heating`), as VO UI's heater dialog runs it. Heat holds a temperature,
//! during a print or between prints, up to the lowest Box limit among the Box's filaments, and can turn itself off
//! after a number of hours through Valve Oil's timed heat (`vo_box_heat`, which takes over QIDI's
//! `BOX_START_DRYING`). While the heater is off, the page is the temperature and when to turn off. While it runs,
//! it's that run: how close to its target, the time left when it has one, and the ways to change it.

use super::BoxAction;
use crate::data::box_model::{self as model, gnum, heat_left, humidity_level, BoxModel, Humidity};
use crate::data::format;
use crate::data::qbox::Climate;
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::{baseline, TextStyle};
use crate::screens::frame::CONTENT;
use crate::screens::Action;
use crate::ui::frame::Ui;
use crate::ui::step::{Ring, Step};
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, REGULAR, SEMIBOLD};

const TEMPS: [u32; 6] = [40, 45, 50, 55, 60, 65];
const HOURS: [u32; 4] = [4, 8, 12, 24];
/// The stepper's hours before any are chosen, as QIDI's filament list dries for 12 hours.
const HOURS_SHOWN: u32 = 12;
const CHIP: f32 = 46.0;
const GAP: f32 = 8.0;

/// When the heat turns off: as it is now (keep), never, or after a number of hours from when it's sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnOff {
    Keep,
    Never,
    Hours(u32),
}

/// The heater page's choices.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaterSetup {
    pub number: usize,
    pub heat_to: f64,
    pub turn_off: TurnOff,
}

fn config_max(s: &State, b: &BoxModel, number: usize) -> f64 {
    model::heater_config_max(&s.printer, b.climate(number).and_then(|c| c.heater.as_deref()))
}

/// The highest Heat target: the Box's filaments' lowest limit, capped by the heater's configuration.
pub fn heat_max(s: &State, b: &BoxModel, number: usize) -> f64 {
    model::heater_max(b, number, config_max(s, b, number))
}

fn clamp_hours(h: f64) -> u32 {
    h.round().clamp(1.0, 24.0) as u32
}

fn heating(c: Option<&Climate>) -> Option<f64> {
    c.and_then(|c| c.target).filter(|t| *t > 0.0)
}

/// What the page sends: a timed heat, the time cleared with the target put straight back, or the target alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heat {
    For(u32),
    ClearTime,
    Target,
}

impl HeaterSetup {
    /// As VO UI's dialog opens: the current target and its time kept while it heats, else 45 °C held until turned
    /// off.
    pub fn open(s: &State, b: &BoxModel, number: usize) -> HeaterSetup {
        let max = heat_max(s, b, number);
        match heating(b.climate(number)) {
            Some(t) => HeaterSetup { number, heat_to: t, turn_off: TurnOff::Keep },
            None => HeaterSetup { number, heat_to: max.min(45.0), turn_off: TurnOff::Never },
        }
    }

    pub fn apply(&mut self, a: BoxAction) {
        match a {
            BoxAction::HeatTo(t) => self.heat_to = t as f64,
            BoxAction::TurnOff(TurnOff::Hours(h)) => self.turn_off = TurnOff::Hours(clamp_hours(h as f64)),
            BoxAction::TurnOff(t) => self.turn_off = t,
            _ => {}
        }
    }

    fn hours(&self, b: &BoxModel) -> Option<u32> {
        match self.turn_off {
            TurnOff::Hours(h) if b.can_time_heat => Some(h),
            _ => None,
        }
    }

    /// What the Heat button sends, or None when the target is outside the Box's limit or nothing changed while the
    /// Box heats. With hours the heat starts again for them. Clearing the time puts the target back at once.
    /// Otherwise only the target changes, which keeps any time running.
    pub fn heat(&self, s: &State, b: &BoxModel) -> Option<Heat> {
        let c = b.climate(self.number)?;
        c.heater.as_ref()?;
        let max = heat_max(s, b, self.number);
        if !b.ready || max <= 0.0 || self.heat_to <= 0.0 || self.heat_to > max {
            return None;
        }
        let left = heat_left(Some(c), s.now);
        if heating(Some(c)).is_some_and(|t| !self.changed(b, t, left)) {
            return None;
        }
        Some(match self.hours(b) {
            Some(h) => Heat::For(h),
            None if self.turn_off == TurnOff::Never && left.is_some() => Heat::ClearTime,
            None => Heat::Target,
        })
    }

    /// Something to send while the heater runs: another target, hours, or Never on a timed heat.
    fn changed(&self, b: &BoxModel, target: f64, left: Option<f64>) -> bool {
        self.heat_to != target || self.hours(b).is_some() || (self.turn_off == TurnOff::Never && left.is_some())
    }

    /// The Heat button's words.
    fn label(&self, b: &BoxModel, language: crate::data::i18n::Language) -> String {
        match (language, self.hours(b)) {
            (crate::data::i18n::Language::Hungarian, Some(h)) => {
                format!("Fűtés {} °C-ra, {h} órán át", gnum(self.heat_to))
            }
            (crate::data::i18n::Language::English, Some(h)) => format!("Heat to {} °C for {h} h", gnum(self.heat_to)),
            (crate::data::i18n::Language::Chinese, Some(h)) => {
                format!("加热到 {} °C，持续 {h} 小时", gnum(self.heat_to))
            }
            (crate::data::i18n::Language::Japanese, Some(h)) => {
                format!("{} °C で {h} 時間加熱", gnum(self.heat_to))
            }
            (crate::data::i18n::Language::Hungarian, None) => format!("Fűtés {} °C-ra", gnum(self.heat_to)),
            (crate::data::i18n::Language::English, None) => format!("Heat to {} °C", gnum(self.heat_to)),
            (crate::data::i18n::Language::Chinese, None) => format!("加热到 {} °C", gnum(self.heat_to)),
            (crate::data::i18n::Language::Japanese, None) => format!("{} °C に加熱", gnum(self.heat_to)),
            (crate::data::i18n::Language::Russian, Some(h)) => format!("Нагреть до {} °C на {h} ч", gnum(self.heat_to)),
            (crate::data::i18n::Language::Russian, None) => format!("Нагреть до {} °C", gnum(self.heat_to)),
        }
    }

    /// The stepper's hours: the ones chosen, else the hours left while a timed heat runs, else 12.
    fn shown(&self, left: Option<f64>) -> u32 {
        match self.turn_off {
            TurnOff::Hours(h) => h,
            _ => left.map_or(HOURS_SHOWN, |l| clamp_hours((l / 3600.0).ceil())),
        }
    }
}

pub fn draw(ui: &mut Ui<Action>, s: &State, b: &BoxModel, h: &HeaterSetup) {
    let Some(c) = b.climate(h.number) else { return };
    widgets::card(ui, CONTENT);
    let inner = CONTENT.inset(16.0);
    if heating(Some(c)).is_some() {
        running(ui, s, b, h, c, inner);
    } else {
        off(ui, s, b, h, c, inner);
    }
}

/// While the heater is off: the Box now, the temperature, and when to turn off, or why Heat stays off.
fn off(ui: &mut Ui<Action>, s: &State, b: &BoxModel, h: &HeaterSetup, c: &Climate, inner: Rect) {
    let ink_3 = ui.theme.ink_3;
    let max = heat_max(s, b, h.number);
    let cfg = config_max(s, b, h.number);
    readings(ui, Rect::new(inner.x, inner.y, inner.w, 44.0), c);
    let mut y = inner.y + 44.0 + 16.0;
    let limiters = model::heat_limiters(b, h.number);
    let types = model::list_and(&limit_types(&limiters, s.language()), s.language());
    let where_ = model::list_and(&limiters.iter().map(|sl| sl.label.clone()).collect::<Vec<_>>(), s.language());
    if max <= 0.0 {
        let text = match s.language() {
            crate::data::i18n::Language::Hungarian => {
                format!("A QIDI 0 °C-os fűtési korlátot ad meg ehhez az anyaghoz ({types}). A fűtés kikapcsolva marad, amíg itt van · {where_}.")
            }
            crate::data::i18n::Language::English => {
                format!("QIDI's filament settings give {types} a Box heating limit of 0 °C, so Heat stays off while it's in {where_}.")
            }
            crate::data::i18n::Language::Chinese => {
                format!(
                    "QIDI 的耗材设置将 {types} 的 Box 加热上限设为 0 °C，因此当它位于 {where_} 时，加热功能保持关闭。"
                )
            }
            crate::data::i18n::Language::Japanese => {
                format!(
                    "QIDI のフィラメント設定では {types} の Box 加熱上限が 0 °C のため、{where_}にある間は加熱できません。"
                )
            }
            crate::data::i18n::Language::Russian => {
                format!("В настройках QIDI для {types} задан предел нагрева Box 0 °C, поэтому нагрев недоступен, пока этот филамент находится в {where_}.")
            }
        };
        warn(ui, inner.x, y, inner.w, &text, 4);
        return;
    }
    y = field(ui, inner.x, y, "Temperature");
    temps(ui, inner.x, y, inner.w, h.heat_to, max);
    y += CHIP + 8.0;
    if !limiters.is_empty() && max < cfg {
        let note = match s.language() {
            crate::data::i18n::Language::Hungarian => {
                format!("Legfeljebb {} °C a QIDI szerint ({types}, {where_}).", gnum(max))
            }
            crate::data::i18n::Language::English => {
                format!("Up to {} °C, QIDI's limit for {types} in {where_}.", gnum(max))
            }
            crate::data::i18n::Language::Chinese => {
                format!("最高 {} °C，这是 QIDI 为 {where_} 中的 {types} 设定的限制。", gnum(max))
            }
            crate::data::i18n::Language::Japanese => {
                format!("最大 {} °C（{where_}の {types} に対する QIDI の上限）。", gnum(max))
            }
            crate::data::i18n::Language::Russian => {
                format!("До {} °C — предел QIDI для {types} в {where_}.", gnum(max))
            }
        };
        let st = TextStyle::new(14.0, REGULAR);
        for l in widgets::wrap(ui, &note, &st, inner.w, 2) {
            widgets::text(ui, inner.x, y, lh(14.0), &l, st, ink_3);
            y += lh(14.0);
        }
    }
    if b.can_time_heat {
        let y = field(ui, inner.x, y + 16.0, "Turn off after");
        turn_off_after(ui, inner.x, y, inner.w, h, None);
    }
    let start = Rect::new(inner.x, inner.bottom() - 56.0, inner.w, 56.0);
    let ok = h.heat(s, b).is_some();
    let label = h.label(b, s.language());
    widgets::button(
        ui,
        start,
        ButtonKind::Primary,
        Label::new(&label, 17.0).icon(Icon::Flame, 20.0),
        BoxAction::StartHeat.into(),
        ok,
    );
}

/// While the heater runs: how close to its target, the time left, and the ways to change or end it.
fn running(ui: &mut Ui<Action>, s: &State, b: &BoxModel, h: &HeaterSetup, c: &Climate, inner: Rect) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent, accent_ink) = (t.ink, t.ink_2, t.ink_3, t.accent, t.accent_ink);
    let target = c.target.unwrap_or(0.0);
    let left = heat_left(Some(c), s.now);
    let max = heat_max(s, b, h.number);

    // VO UI's `.hd-status`: the run in an accent tint.
    let panel = Rect::new(inner.x, inner.y, inner.w, 122.0);
    ui.push(Step::Box {
        r: panel,
        radius: 12.0,
        fill: t.accent_tint,
        ring: Some(Ring::inset(accent.with_alpha(0.45), 1.0)),
    });
    let p = panel.inset_xy(14.0, 12.0);
    let mut y = p.y;
    ui.push(Step::Icon { icon: Icon::Flame, x: p.x, y: y + (lh(20.0) - 20.0) / 2.0, size: 20.0, color: accent_ink });
    let title = match s.language() {
        crate::data::i18n::Language::Hungarian => format!("Fűtés {} °C-ra", gnum(target)),
        crate::data::i18n::Language::English => format!("Heating to {} °C", gnum(target)),
        crate::data::i18n::Language::Chinese => format!("正在加热到 {} °C", gnum(target)),
        crate::data::i18n::Language::Japanese => format!("{} °C に加熱中", gnum(target)),
        crate::data::i18n::Language::Russian => format!("Нагрев до {} °C", gnum(target)),
    };
    widgets::text(ui, p.x + 20.0 + 8.0, y, lh(20.0), &title, TextStyle::new(20.0, BOLD), accent_ink);
    now_right(ui, p.right(), y + lh(20.0) / 2.0, c);
    y += lh(20.0) + 4.0;
    let base = baseline(y, lh(15.0), 15.0);
    match left {
        Some(l) if l > 0.0 => {
            let time = match s.language() {
                crate::data::i18n::Language::Hungarian => format!("Még {}", format::duration(l, s.language())),
                crate::data::i18n::Language::English => format!("{} left", format::duration(l, s.language())),
                crate::data::i18n::Language::Chinese => format!("剩余 {}", format::duration(l, s.language())),
                crate::data::i18n::Language::Japanese => format!("残り {}", format::duration(l, s.language())),
                crate::data::i18n::Language::Russian => format!("Осталось {}", format::duration(l, s.language())),
            };
            let ends = match s.language() {
                crate::data::i18n::Language::Hungarian => {
                    format!(" · vége {}", format::clock(s.now + l, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::English => {
                    format!(" · ends {}", format::clock(s.now + l, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::Chinese => {
                    format!(" · {} 结束", format::clock(s.now + l, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::Japanese => {
                    format!(" · {} に終了", format::clock(s.now + l, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::Russian => {
                    format!(" · до {}", format::clock(s.now + l, s.twelve_hour, s.language()))
                }
            };
            widgets::text_runs(
                ui,
                p.x,
                base,
                &[
                    (&time, TextStyle::new(15.0, SEMIBOLD), ink, 0.0),
                    (&ends, TextStyle::new(15.0, REGULAR), ink_2, 0.0),
                ],
            )
        }
        Some(_) => widgets::text(ui, p.x, y, lh(15.0), ui.tr("Ending"), TextStyle::new(15.0, SEMIBOLD), ink),
        None => widgets::text(
            ui,
            p.x,
            y,
            lh(15.0),
            ui.tr("Holds until you turn it off."),
            TextStyle::new(15.0, REGULAR),
            ink_2,
        ),
    };
    y += lh(15.0) + 10.0;
    let (fraction, caption) = progress(c, s.language());
    let track = Rect::new(p.x, y, p.w, 6.0);
    ui.push(Step::Box { r: track, radius: 3.0, fill: accent.with_alpha(0.18), ring: None });
    let w = (track.w * fraction).round();
    if w > 0.0 {
        ui.push(Step::Box { r: Rect::new(track.x, track.y, w, track.h), radius: 3.0, fill: accent, ring: None });
    }
    y += 6.0 + 6.0;
    widgets::text(ui, p.x, y, lh(13.0), &caption, TextStyle::new(13.0, REGULAR), ink_3);

    let mut y = panel.bottom() + 14.0;
    if max > 0.0 {
        y = field(ui, inner.x, y, "Change to");
        temps(ui, inner.x, y, inner.w, h.heat_to, max);
        y += CHIP + 14.0;
        if b.can_time_heat {
            let y = field(ui, inner.x, y, "Turn off after");
            turn_off_after(ui, inner.x, y, inner.w, h, left);
        }
    }
    let (off, change) =
        Rect::new(inner.x, inner.bottom() - 56.0, inner.w, 56.0).split_left((inner.w - 12.0) / 2.0, 12.0);
    widgets::button(
        ui,
        off,
        ButtonKind::Danger,
        Label::new(ui.tr("Turn off"), 17.0),
        BoxAction::HeatOff.into(),
        b.ready,
    );
    if max > 0.0 && h.changed(b, target, left) {
        let label = h.label(b, s.language());
        let ok = h.heat(s, b).is_some();
        widgets::button(
            ui,
            change,
            ButtonKind::Primary,
            Label::new(&label, 17.0).icon(Icon::Flame, 20.0),
            BoxAction::StartHeat.into(),
            ok,
        );
    }
}

/// A field's small uppercase label; returns where its control goes.
fn field(ui: &mut Ui<Action>, x: f32, y: f32, label: &'static str) -> f32 {
    widgets::section_label(ui, x, y, ui.tr(label));
    y + lh(11.0) + 10.0
}

/// The filament types that set the limit, each once.
fn limit_types(limiters: &[&crate::data::qbox::Slot], language: crate::data::i18n::Language) -> Vec<String> {
    let mut types: Vec<String> = Vec::new();
    for sl in limiters {
        let name = sl.kind.clone().or(sl.name.clone()).unwrap_or_else(|| match language {
            crate::data::i18n::Language::Chinese => "耗材".into(),
            crate::data::i18n::Language::Japanese => "フィラメント".into(),
            _ => "filament".into(),
        });
        if !types.contains(&name) {
            types.push(name);
        }
    }
    types
}

/// A row of temperature chips up to `max`, the chosen one marked, each a sixth of the row.
fn temps(ui: &mut Ui<Action>, x: f32, y: f32, w: f32, chosen: f64, max: f64) {
    let cw = (w - GAP * (TEMPS.len() as f32 - 1.0)) / TEMPS.len() as f32;
    for (k, t) in TEMPS.iter().filter(|t| **t as f64 <= max).enumerate() {
        let r = Rect::new(x + k as f32 * (cw + GAP), y, cw, CHIP);
        chip(ui, r, &format!("{t} °C"), *t as f64 == chosen, BoxAction::HeatTo(*t));
    }
}

fn chip(ui: &mut Ui<Action>, r: Rect, text: &str, on: bool, action: BoxAction) {
    let kind = if on { ButtonKind::On } else { ButtonKind::Plain };
    widgets::button(ui, r, kind, Label::new(text, 16.0), action.into(), true);
}

/// Never, a few common lengths, or any whole number of hours from 1 to 24. While a timed heat runs and nothing's
/// chosen yet, none is marked and the stepper starts from the hours left.
fn turn_off_after(ui: &mut Ui<Action>, x: f32, y: f32, w: f32, h: &HeaterSetup, left: Option<f64>) {
    let t = ui.theme;
    let (inset, ink, ink_3) = (t.inset, t.ink, t.ink_3);
    let cw = 84.0;
    let never = h.turn_off == TurnOff::Never || (h.turn_off == TurnOff::Keep && left.is_none());
    let never_text = ui.tr("Never").to_string();
    chip(ui, Rect::new(x, y, cw, CHIP), &never_text, never, BoxAction::TurnOff(TurnOff::Never));
    for (k, hr) in HOURS.iter().enumerate() {
        let r = Rect::new(x + (k + 1) as f32 * (cw + GAP), y, cw, CHIP);
        let text = match ui.locale() {
            crate::data::i18n::Language::Hungarian => format!("{hr} ó"),
            crate::data::i18n::Language::English => format!("{hr} h"),
            crate::data::i18n::Language::Chinese => format!("{hr} 小时"),
            crate::data::i18n::Language::Japanese => format!("{hr} 時間"),
            crate::data::i18n::Language::Russian => format!("{hr} ч"),
        };
        chip(ui, r, &text, h.turn_off == TurnOff::Hours(*hr), BoxAction::TurnOff(TurnOff::Hours(*hr)));
    }
    // The stepper in the rest of the row.
    let shown = h.shown(left);
    let sx = x + 5.0 * (cw + GAP) + 8.0;
    let plus = Rect::new(x + w - CHIP, y, CHIP, CHIP);
    let minus = Rect::new(sx, y, CHIP, CHIP);
    let value = Rect::new(minus.right() + 6.0, y, plus.x - 6.0 - minus.right() - 6.0, CHIP);
    widgets::button(
        ui,
        minus,
        ButtonKind::Plain,
        Label::new(ui.tr(""), 20.0).icon(Icon::Minus, 20.0),
        BoxAction::TurnOff(TurnOff::Hours(shown.saturating_sub(1).max(1))).into(),
        shown > 1,
    );
    ui.push(Step::Box { r: value, radius: 10.0, fill: inset, ring: Some(Ring::inset(t.line, 1.0)) });
    let num = TextStyle::new(20.0, BOLD);
    let unit = TextStyle::new(14.0, SEMIBOLD);
    let n = shown.to_string();
    let hour = match ui.locale() {
        crate::data::i18n::Language::Hungarian => "ó",
        crate::data::i18n::Language::English => "h",
        crate::data::i18n::Language::Chinese => "小时",
        crate::data::i18n::Language::Japanese => "時間",
        crate::data::i18n::Language::Russian => "ч",
    };
    let (nw, uw) = (ui.measure(&n, &num), ui.measure(hour, &unit));
    let tx = value.center_x() - (nw + 5.0 + uw) / 2.0;
    let base = baseline(value.center_y() - lh(20.0) / 2.0, lh(20.0), 20.0);
    widgets::text_runs(ui, tx, base, &[(&n, num, ink, 0.0), (hour, unit, ink_3, 5.0)]);
    widgets::button(
        ui,
        plus,
        ButtonKind::Plain,
        Label::new(ui.tr(""), 20.0).icon(Icon::Plus, 20.0),
        BoxAction::TurnOff(TurnOff::Hours((shown + 1).min(24))).into(),
        shown < 24,
    );
}

/// VO UI's `.hd-read`: the Box's temperature and humidity in one strip.
fn readings(ui: &mut Ui<Action>, r: Rect, c: &Climate) {
    let t = ui.theme;
    let (ink, ink_3) = (t.ink, t.ink_3);
    ui.push(Step::Box { r, radius: 12.0, fill: t.inset, ring: Some(Ring::inset(t.line, 1.0)) });
    let mid = r.center_y();
    let base = baseline(mid - lh(16.0) / 2.0, lh(16.0), 16.0);
    let mut x = r.x + 14.0;
    let temp = c.temperature.map_or("—".to_string(), |v| format!("{v:.0} °C"));
    let hum = c.humidity.map_or("—".to_string(), |v| format!("{v:.0}%"));
    let hc = humidity_color(ui, c.humidity);
    for (icon, color, value, what) in
        [(Icon::Thermometer, ink_3, temp, ui.tr("in the Box")), (Icon::Droplets, hc, hum, ui.tr("humidity"))]
    {
        ui.push(Step::Icon { icon, x, y: mid - 8.0, size: 16.0, color });
        x += 16.0 + 7.0;
        let runs =
            [(value.as_str(), TextStyle::new(16.0, BOLD), ink, 0.0), (what, TextStyle::new(16.0, REGULAR), ink_3, 6.0)];
        x += widgets::text_runs(ui, x, base, &runs) + 22.0;
    }
}

/// The Box's temperature and humidity at the right of the run's headline, ending at `right` and centred on `mid`.
fn now_right(ui: &mut Ui<Action>, right: f32, mid: f32, c: &Climate) {
    let t = ui.theme;
    let ink = t.ink;
    let style = TextStyle::new(15.0, SEMIBOLD);
    let base = baseline(mid - lh(15.0) / 2.0, lh(15.0), 15.0);
    let temp = c.temperature.map_or("—".to_string(), |v| format!("{v:.0} °C"));
    let hum = c.humidity.map_or("—".to_string(), |v| format!("{v:.0}%"));
    let hc = humidity_color(ui, c.humidity);
    let mut x = right;
    for (icon, color, value) in [(Icon::Droplets, hc, hum), (Icon::Thermometer, t.ink_3, temp)] {
        let w = ui.measure(&value, &style);
        x -= w;
        widgets::text_runs(ui, x, base, &[(value.as_str(), style, ink, 0.0)]);
        x -= 6.0 + 15.0;
        ui.push(Step::Icon { icon, x, y: mid - 7.5, size: 15.0, color });
        x -= 16.0;
    }
}

/// How far the Box has come from room temperature to its target, full once it's within a degree, and its caption.
fn progress(c: &Climate, language: crate::data::i18n::Language) -> (f32, String) {
    let target = c.target.unwrap_or(0.0);
    let now = c.temperature.unwrap_or(0.0);
    if target - now <= 1.0 {
        (
            1.0,
            match language {
                crate::data::i18n::Language::Hungarian => format!("{} °C-on", gnum(target)),
                crate::data::i18n::Language::English => format!("At {} °C", gnum(target)),
                crate::data::i18n::Language::Chinese => format!("已达到 {} °C", gnum(target)),
                crate::data::i18n::Language::Japanese => format!("{} °C に到達", gnum(target)),
                crate::data::i18n::Language::Russian => format!("Достигнуто {} °C", gnum(target)),
            },
        )
    } else {
        let p = ((now - 25.0) / (target - 25.0).max(1.0)).clamp(0.0, 1.0) as f32;
        let temp = c.temperature.map_or("—".to_string(), |v| format!("{v:.0}"));
        (
            p,
            match language {
                crate::data::i18n::Language::Hungarian => format!("{temp} / {} °C", gnum(target)),
                crate::data::i18n::Language::English => format!("{temp} of {} °C", gnum(target)),
                crate::data::i18n::Language::Chinese => format!("{temp} / {} °C", gnum(target)),
                crate::data::i18n::Language::Japanese => format!("{temp} / {}°", gnum(target)),
                crate::data::i18n::Language::Russian => format!("{temp} из {} °C", gnum(target)),
            },
        )
    }
}

/// VO UI's `.hd-warn`: an orange-tinted note with a warning sign. Returns its height.
fn warn(ui: &mut Ui<Action>, x: f32, y: f32, w: f32, text: &str, max_lines: usize) -> f32 {
    let t = ui.theme;
    let style = TextStyle::new(15.0, REGULAR);
    let line = 15.0 * 1.4;
    let lines = widgets::wrap(ui, text, &style, w - 24.0 - 16.0 - 8.0, max_lines);
    let h = 20.0 + line * lines.len() as f32;
    ui.push(Step::Box { r: Rect::new(x, y, w, h), radius: 10.0, fill: t.warn.with_alpha(0.12), ring: None });
    ui.push(Step::Icon { icon: Icon::TriangleAlert, x: x + 12.0, y: y + 10.0 + 2.0, size: 16.0, color: t.warn });
    let ink = t.ink;
    for (i, l) in lines.iter().enumerate() {
        widgets::text(ui, x + 12.0 + 16.0 + 8.0, y + 10.0 + i as f32 * line, line, l, style, ink);
    }
    h
}

fn humidity_color(ui: &Ui<Action>, h: Option<f64>) -> Color {
    let t = ui.theme;
    match h.map(humidity_level) {
        Some(Humidity::Normal) => t.info,
        Some(Humidity::SlightlyHigh) => t.warn,
        Some(Humidity::High) => t.bad,
        None => t.ink_3,
    }
}
