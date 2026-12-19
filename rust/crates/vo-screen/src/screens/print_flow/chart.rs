//! The heaters' chart over the screen (mockup `temps-chart`, approved 2026-12-06), from touching a heater: every
//! heater's last ten minutes on one scale with its target dashed, and each heater's reading with − target +. Targets
//! step by 5°, and touching one opens the keypad for any other.

use super::super::Action;
use super::{heater_range, next, shown, value_text, Knob, PrintAction, PrintView};
use crate::data::heaters;
use crate::data::printer::heater_label;
use crate::data::printer::{Heater, HISTORY};
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::{baseline, TextStyle};
use crate::ui::frame::Ui;
use crate::ui::keypad::{self, Key};
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};
use std::rc::Rc;

const WIDTH: f32 = 720.0;
const HEIGHT: f32 = 338.0;
const CHART_W: f32 = 600.0;
const CHART_H: f32 = 190.0;
/// The scale's labels take the chart's first 30 px.
const LABELS: f32 = 30.0;
/// Every other sample is drawn, counted from the printer's sample clock so the line moves only when a kept one arrives.
const EVERY: u64 = 2;

/// The scale's top for the highest reading or target: 8% above it, at least 50 °C.
pub fn top(highest: f32) -> f32 {
    (highest * 1.08).max(50.0)
}

/// The degrees between grid lines for a scale up to `top`.
pub fn grid_step(top: f32) -> f32 {
    if top > 150.0 {
        50.0
    } else if top > 75.0 {
        25.0
    } else {
        10.0
    }
}

pub fn draw(ui: &mut Ui<Action>, s: &State, view: &PrintView, screen: Rect) {
    let close = Action::Print(PrintAction::Close);
    widgets::dim(ui, screen);
    ui.hit(screen, close.clone());
    let r = screen.center(WIDTH, HEIGHT);
    widgets::card(ui, r);
    ui.hit(r, Action::Print(PrintAction::Ignore));
    let t = ui.theme;
    let (ink, ink_2, ink_3, line, inset) = (t.ink, t.ink_2, t.ink_3, t.line, t.inset);
    let inner = r.inset(16.0);

    // Temperatures, last 10 minutes, and close.
    let head = Rect::new(inner.x, inner.y, inner.w, 44.0);
    let base = baseline(head.center_y() - lh(18.0) / 2.0, lh(18.0), 18.0);
    let title_style = TextStyle::new(18.0, BOLD);
    let w = widgets::text_runs(ui, head.x, base, &[(ui.tr("Temperatures"), title_style, ink, 0.0)]);
    widgets::text_runs(
        ui,
        head.x + w + 12.0,
        base,
        &[(ui.tr("Last 10 minutes"), TextStyle::new(13.0, 400), ink_3, 0.0)],
    );
    let x_button = Rect::new(head.right() - 44.0, head.y, 44.0, 44.0);
    widgets::button(ui, x_button, ButtonKind::Plain, Label::new(ui.tr(""), 16.0).icon(Icon::X, 20.0), close, true);

    // The chart.
    let heaters: Vec<Heater> = s.printer.heaters(false).into_iter().take(4).collect();
    let c = Rect::new(inner.x + (inner.w - CHART_W) / 2.0, head.bottom() + 8.0, CHART_W, CHART_H);
    let p = &s.printer;
    let clock = p.clock;
    let end = clock - clock % EVERY;
    let span = (HISTORY as u64 - 1) - (HISTORY as u64 - 1) % EVERY;
    let first = end.saturating_sub(span);
    let mut highest = 0.0f32;
    let mut series: Vec<(Vec<(u64, f32)>, f32, usize)> = Vec::new();
    for h in &heaters {
        let target = p.num(&h.object, "target").unwrap_or(0.0) as f32;
        let kept: Vec<(u64, f32)> = p.logs.get(&h.object).map_or(Vec::new(), |log| {
            log.temps
                .iter()
                .enumerate()
                .map(|(i, v)| (log.first + i as u64, *v))
                .filter(|(a, _)| *a % EVERY == 0 && *a >= first && *a <= end)
                .collect()
        });
        highest = kept.iter().map(|(_, v)| *v).fold(highest.max(target), f32::max);
        series.push((kept, target, h.series));
    }
    let top = top(highest);
    let y = |v: f32| ((c.y + 6.0 + (CHART_H - 12.0) * (1.0 - v / top)) * 10.0).round() / 10.0;
    let step = grid_step(top);
    let mut g = step;
    let label_style = TextStyle::new(12.0, 400);
    while g < top {
        let gy = y(g);
        ui.push(Step::Box {
            r: Rect::new(c.x + LABELS, gy - 0.5, CHART_W - LABELS, 1.0),
            radius: 0.0,
            fill: line,
            ring: None,
        });
        let text = format!("{g:.0}");
        ui.push(Step::Text { x: c.x, baseline: gy + 4.0, text, style: label_style, color: ink_3 });
        g += step;
    }
    let plot_w = CHART_W - LABELS;
    let x = |a: u64| ((c.x + LABELS + plot_w - (end - a) as f32 / span as f32 * plot_w) * 10.0).round() / 10.0;
    for (kept, target, n) in &series {
        let color = t.series(*n);
        if *target > 0.0 {
            let ty = y(*target);
            let points = Rc::from(vec![(c.x + LABELS, ty), (c.right(), ty)]);
            ui.push(Step::Polyline { points, color: color.with_alpha(0.45), width: 1.0, dash: Some((3.0, 4.0)) });
        }
        if kept.len() >= 2 {
            let points: Vec<(f32, f32)> = kept.iter().map(|(a, v)| (x(*a), y(*v))).collect();
            ui.push(Step::Polyline { points: Rc::from(points), color, width: 2.0, dash: None });
        }
    }

    // Each heater's reading and − target +.
    let row = Rect::new(inner.x, inner.bottom() - 56.0, inner.w, 56.0);
    let n = heaters.len().max(3) as f32;
    let tw = (row.w - 8.0 * (n - 1.0)) / n;
    for (i, h) in heaters.iter().enumerate() {
        let tile = Rect::new(row.x + i as f32 * (tw + 8.0), row.y, tw, row.h);
        widgets::rounded(ui, tile, 12.0, inset);
        let inner = tile.inset(6.0);
        widgets::swatch(ui, inner.x, inner.center_y() - 9.0, t.series(h.series));
        let knob = Knob::Heater(h.object.clone());
        let tx = inner.x + 4.0 + 6.0;
        let now = p.num(&h.object, "temperature").map_or("—".to_string(), |v| format!("{v:.0}°"));
        // The name and reading keep their width and − target + give way, as the mockup's flex row shrinks them.
        let text_w = ui
            .measure(&crate::data::printer::heater_label(&h.object, s.language()), &TextStyle::new(13.0, SEMIBOLD))
            .max(ui.measure(&now, &TextStyle::new(16.0, BOLD)));
        let k = ((inner.right() - tx - text_w - 6.0 - 12.0) / 122.0).clamp(0.6, 1.0);
        let (bw, vw) = (40.0 * k, 48.0 * k);
        let plus = Rect::new(inner.right() - bw, inner.y, bw, 44.0);
        let target_box = Rect::new(plus.x - 6.0 - vw, inner.y, vw, 44.0);
        let minus = Rect::new(target_box.x - 6.0 - bw, inner.y, bw, 44.0);
        let (h1, h2) = (13.0 * 1.25, 16.0 * 1.25);
        let top_y = inner.center_y() - (h1 + h2) / 2.0;
        let name_w = minus.x - 6.0 - tx;
        widgets::text_fit(
            ui,
            tx,
            top_y,
            h1,
            &crate::data::printer::heater_label(&h.object, s.language()),
            TextStyle::new(13.0, SEMIBOLD),
            ink_2,
            name_w,
        );
        widgets::text_fit(ui, tx, top_y + h1, h2, &now, TextStyle::new(16.0, BOLD), ink, name_w);
        let step = |up: bool| Action::Print(PrintAction::Step(knob.clone(), up));
        let (down, up) = (next(s, view, &knob, false), next(s, view, &knob, true));
        widgets::button(ui, minus, ButtonKind::Plain, Label::new(ui.tr("−"), 20.0), step(false), down.is_some());
        widgets::button(ui, plus, ButtonKind::Plain, Label::new(ui.tr("+"), 20.0), step(true), up.is_some());
        let text = value_text(&knob, shown(s, view, &knob));
        let text = crate::data::i18n::text(s.language(), &text);
        let style = TextStyle::new(15.0, BOLD);
        let fitted = ui.fit(text, &style, target_box.w);
        let w = ui.measure(&fitted, &style);
        ui.hit(target_box, Action::Print(PrintAction::Keypad(h.object.clone())));
        let color = if view.pending.iter().any(|p| p.knob == knob) { t.accent_ink } else { ink };
        widgets::text(
            ui,
            target_box.center_x() - w / 2.0,
            target_box.center_y() - lh(15.0) / 2.0,
            lh(15.0),
            &fitted,
            style,
            color,
        );
    }
}

/// What the keypad shows for a heater, and whether Set can take the entry: (title, range, entry's error, can set).
pub fn keypad_state(s: &State, heater: &str, entry: &str) -> (String, String, bool, bool) {
    let p = &s.printer;
    let target = p.num(heater, "target").unwrap_or(0.0);
    let range = heater_range(p, heater, target);
    let name = heater_label(heater, s.language());
    let title = match s.language() {
        crate::data::i18n::Language::Hungarian => format!("{name} célértéke"),
        crate::data::i18n::Language::English => format!("{name} target"),
        crate::data::i18n::Language::Russian => format!("Цель: {name}"),
        crate::data::i18n::Language::Chinese => format!("{name} 目标"),
        crate::data::i18n::Language::Japanese => format!("{name} の目標"),
    };
    let span = if range.locked || range.max <= 0.0 {
        crate::data::i18n::text(s.language(), "Off only").to_string()
    } else {
        match s.language() {
            crate::data::i18n::Language::Hungarian => {
                format!("{:.0}–{:.0} °C", range.min.max(0.0).ceil(), range.max.floor())
            }
            crate::data::i18n::Language::English => {
                format!("{:.0} to {:.0} °C", range.min.max(0.0).ceil(), range.max.floor())
            }
            crate::data::i18n::Language::Russian => {
                format!("{:.0}–{:.0} °C", range.min.max(0.0).ceil(), range.max.floor())
            }
            crate::data::i18n::Language::Chinese => {
                format!("{:.0} 至 {:.0} °C", range.min.max(0.0).ceil(), range.max.floor())
            }
            crate::data::i18n::Language::Japanese => {
                format!("{:.0}〜{:.0}°", range.min.max(0.0).ceil(), range.max.floor())
            }
        }
    };
    let value = entry.parse::<f64>().ok();
    let error = value.is_some_and(|v| heaters::target_error(v, range, s.language()).is_some());
    (title, span, error, value.is_some() && !error)
}

/// The keypad over the screen for a heater's target. Set takes any entry; one out of range is refused with the range
/// in red, as VO UI refuses it with the range in a message.
pub fn keypad(ui: &mut Ui<Action>, s: &State, screen: Rect, heater: &str, entry: &str, refused: bool) {
    let (title, span, _, _) = keypad_state(s, heater, entry);
    let on = |k: Key| Action::Print(PrintAction::Key(k));
    let look = keypad::KeypadLook {
        title: &title,
        range: &span,
        entry,
        selected: false,
        error: refused,
        can_set: !entry.is_empty(),
        off: true,
    };
    keypad::keypad(ui, screen, &look, on);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scale() {
        assert_eq!(top(250.0), 270.0);
        assert_eq!(top(20.0), 50.0);
        assert_eq!(grid_step(270.0), 50.0);
        assert_eq!(grid_step(100.0), 25.0);
        assert_eq!(grid_step(50.0), 10.0);
    }

    #[test]
    fn keypad_takes_targets_in_range() {
        let mut s = State::default();
        s.printer.set_objects(&json!({"objects": ["heater_generic chamber"]}));
        s.printer.set_settings(&json!({"heater_generic chamber": {"min_temp": 0, "max_temp": 70, "target_min_temp": 30, "target_max_temp": 68}}));
        let (title, span, error, can_set) = keypad_state(&s, "heater_generic chamber", "6");
        assert_eq!((title.as_str(), span.as_str()), ("Chamber target", "30 to 68 °C"));
        assert!(error && !can_set, "6 is below the lowest target");
        assert!(keypad_state(&s, "heater_generic chamber", "60").3);
        assert!(keypad_state(&s, "heater_generic chamber", "0").3, "0 turns it off");
        assert!(!keypad_state(&s, "heater_generic chamber", "").3);
    }
}
