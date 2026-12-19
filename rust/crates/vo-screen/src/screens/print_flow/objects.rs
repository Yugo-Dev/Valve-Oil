//! Objects (mockups `objects` and `objects-ask`, approved 2026-12-06): the plate from above with each object the
//! file defines, the one printing now in the accent, the others in green, those left out dashed in red, and the
//! toolhead with faint crosshairs; beside it the list, each object with Leave out. Leaving one out asks first, in
//! one line, and sends VO UI's `EXCLUDE_OBJECT`.

use super::super::frame::CONTENT;
use super::super::{scroll, Action};
use super::{PrintAction, PrintView};
use crate::data::printer::Printer;
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::{baseline, TextStyle};
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::widgets::{self, ButtonKind, Label, BOLD, CONTROL};
use serde_json::Value;
use std::rc::Rc;

const GAP: f32 = 12.0;
const MAP: f32 = 376.0;
pub const ROW: f32 = 70.0;

/// The toolhead's fields Objects reads while it shows, and `exclude_object`'s current object.
pub fn subscription() -> [(&'static str, Value); 2] {
    [("toolhead", serde_json::json!(["position", "axis_minimum", "axis_maximum"])), ("exclude_object", Value::Null)]
}

/// An object the file defines.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub center: Option<(f64, f64)>,
    pub polygon: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartState {
    Now,
    Printing,
    LeftOut,
}

fn point(v: &Value) -> Option<(f64, f64)> {
    Some((v.get(0)?.as_f64()?, v.get(1)?.as_f64()?))
}

/// `useExcludeObject`: the objects, with each one's state.
pub fn parts(p: &Printer) -> Vec<(Part, PartState)> {
    let excluded: Vec<&str> = p
        .get("exclude_object", "excluded_objects")
        .as_array()
        .map_or(Vec::new(), |a| a.iter().filter_map(Value::as_str).collect());
    let current = p.text("exclude_object", "current_object");
    p.get("exclude_object", "objects")
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|o| {
                    let name = o.get("name")?.as_str()?.to_string();
                    let polygon = o
                        .get("polygon")
                        .and_then(Value::as_array)
                        .map_or(Vec::new(), |a| a.iter().filter_map(point).collect());
                    let state = if excluded.contains(&name.as_str()) {
                        PartState::LeftOut
                    } else if name == current {
                        PartState::Now
                    } else {
                        PartState::Printing
                    };
                    Some((Part { center: o.get("center").and_then(point), name, polygon }, state))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Klipper's named objects, as [`parts`] reads them.
fn names(p: &Printer) -> impl Iterator<Item = &str> {
    p.get("exclude_object", "objects").as_array().into_iter().flatten().filter_map(|o| o.get("name")?.as_str())
}

/// How many objects the file defines, and how many are left out: what [`parts`] gives, counted without building
/// the parts and their outlines, since Tune and the page's checks ask for it every frame.
pub fn count(p: &Printer) -> (usize, usize) {
    let excluded = p.get("exclude_object", "excluded_objects").as_array();
    let left_out = |name: &str| excluded.is_some_and(|a| a.iter().any(|v| v.as_str() == Some(name)));
    names(p).fold((0, 0), |(all, out), name| (all + 1, out + usize::from(left_out(name))))
}

/// Whether the file defines any objects.
pub fn any(p: &Printer) -> bool {
    names(p).next().is_some()
}

/// `partLabel`: Klipper's object names as people read them.
pub fn label(name: &str) -> String {
    name.replace('_', " ")
}

/// The bed's corners (x0, y0, x1, y1) as VO UI's map takes them.
fn bed(p: &Printer) -> (f64, f64, f64, f64) {
    let axis = |field: &str, i: usize| p.get("toolhead", field).get(i).and_then(Value::as_f64);
    let setting =
        |stepper: &str, field: &str| p.settings.get(stepper).and_then(|s| s.get(field)).and_then(Value::as_f64);
    let x0 = axis("axis_minimum", 0).or_else(|| setting("stepper_x", "position_min")).unwrap_or(0.0);
    let y0 = axis("axis_minimum", 1).or_else(|| setting("stepper_y", "position_min")).unwrap_or(0.0);
    let x1 = axis("axis_maximum", 0).or_else(|| setting("stepper_x", "position_max")).unwrap_or(300.0);
    let y1 = axis("axis_maximum", 1).or_else(|| setting("stepper_y", "position_max")).unwrap_or(300.0);
    (x0.max(0.0), y0.max(0.0), x1, y1)
}

pub(crate) const LIST: scroll::Rows = scroll::Rows {
    area: Rect::new(CONTENT.x + MAP + 20.0 + GAP, CONTENT.y, CONTENT.w - MAP - 20.0 - GAP, CONTENT.h),
    height: ROW,
};

fn color(ui: &Ui<Action>, state: PartState) -> Color {
    match state {
        PartState::Now => ui.theme.accent,
        PartState::Printing => ui.theme.good,
        PartState::LeftOut => ui.theme.bad,
    }
}

pub fn draw(ui: &mut Ui<Action>, s: &State, view: &PrintView) {
    let p = &s.printer;
    let all = parts(p);
    let map_card = Rect::new(CONTENT.x, CONTENT.y, MAP + 20.0, CONTENT.h);
    widgets::card(ui, map_card);
    let picked = match &view.overlay {
        Some(super::Overlay::LeaveOut(name)) => Some(name.as_str()),
        _ => None,
    };
    let toolhead = view.toolhead.map(|(at, _)| at);
    plate(ui, Rect::new(map_card.x + 10.0, map_card.y + 10.0, MAP, MAP), p, &all, picked, toolhead);
    list(ui, LIST.area, &all, view.list_top);
}

/// The mockup's `ObjectsMap`.
fn plate(
    ui: &mut Ui<Action>,
    m: Rect,
    p: &Printer,
    all: &[(Part, PartState)],
    picked: Option<&str>,
    toolhead: Option<(f64, f64)>,
) {
    let t = ui.theme;
    let (ink, inset, line) = (t.ink, t.inset, t.line);
    ui.push(Step::Box { r: m, radius: 12.0, fill: inset, ring: None });
    for i in 1..4 {
        let at = (MAP * i as f32 / 4.0).round();
        ui.push(Step::Box {
            r: Rect::new(m.x + at - 0.5, m.y + 8.0, 1.0, MAP - 16.0),
            radius: 0.0,
            fill: line,
            ring: None,
        });
        ui.push(Step::Box {
            r: Rect::new(m.x + 8.0, m.y + at - 0.5, MAP - 16.0, 1.0),
            radius: 0.0,
            fill: line,
            ring: None,
        });
    }
    // The bed in the square, 10 in from each edge, Y up.
    let (x0, y0, x1, y1) = bed(p);
    let span = (x1 - x0).max(y1 - y0).max(1.0);
    let scale = (MAP as f64 - 20.0) / span;
    let ox = m.x as f64 + 10.0 + ((span - (x1 - x0)) * scale) / 2.0;
    let oy = m.y as f64 + 10.0 + ((span - (y1 - y0)) * scale) / 2.0;
    let at = |(x, y): (f64, f64)| (((x - x0) * scale + ox) as f32, ((y1 - y) * scale + oy) as f32);
    for (part, state) in all {
        let c = color(ui, *state);
        let gone = *state == PartState::LeftOut;
        let width = if picked == Some(part.name.as_str()) { 3.5 } else { 2.0 };
        let (cx, cy) = if part.polygon.len() >= 3 {
            let points: Vec<(f32, f32)> = part.polygon.iter().map(|v| at(*v)).collect();
            let n = points.len() as f32;
            let centroid = (points.iter().map(|p| p.0).sum::<f32>() / n, points.iter().map(|p| p.1).sum::<f32>() / n);
            let (mut lx, mut ly, mut hx, mut hy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (x, y) in &points {
                (lx, ly, hx, hy) = (lx.min(*x), ly.min(*y), hx.max(*x), hy.max(*y));
            }
            ui.push(Step::Polygon {
                points: Rc::from(points),
                fill: Some(c.with_alpha(if gone { 0.08 } else { 0.22 })),
                stroke: Some((c, width, gone.then_some((4.0, 4.0)))),
            });
            if !gone {
                let pad = 6.0;
                ui.hit(Rect::new(lx - pad, ly - pad, hx - lx + 2.0 * pad, hy - ly + 2.0 * pad), ask(&part.name));
            }
            centroid
        } else if let Some(center) = part.center {
            let (x, y) = at(center);
            ui.push(Step::Circle { cx: x, cy: y, r: 6.0, fill: Some(c), stroke: None });
            if !gone {
                ui.hit(Rect::new(x - 14.0, y - 14.0, 28.0, 28.0), ask(&part.name));
            }
            (x, y - 14.0)
        } else {
            continue;
        };
        let style = TextStyle::new(13.0, BOLD);
        let name = label(&part.name);
        let w = ui.measure(&name, &style);
        ui.push(Step::Text { x: (cx - w / 2.0).round(), baseline: (cy + 5.0).round(), text: name, style, color: ink });
    }
    // The toolhead: a ring and dot with crosshairs, on whole pixels, where the app last read it (once a second).
    let pos = p.get("toolhead", "position");
    let reported = pos.get(0).and_then(Value::as_f64).zip(pos.get(1).and_then(Value::as_f64));
    if let Some((x, y)) = toolhead.or(reported) {
        let (tx, ty) = at((x, y));
        let (tx, ty) = (tx.clamp(m.x + 8.0, m.right() - 8.0).round(), ty.clamp(m.y + 8.0, m.bottom() - 8.0).round());
        let hair = ink.with_alpha(0.35);
        let v = Rect::new(tx - 0.5, m.y + 8.0, 1.0, MAP - 16.0);
        let h = Rect::new(m.x + 8.0, ty - 0.5, MAP - 16.0, 1.0);
        ui.push(Step::Box { r: v, radius: 0.0, fill: hair, ring: None });
        ui.push(Step::Box { r: h, radius: 0.0, fill: hair, ring: None });
        ui.push(Step::Circle { cx: tx, cy: ty, r: 9.0, fill: None, stroke: Some((ink, 2.5, None)) });
        ui.push(Step::Circle { cx: tx, cy: ty, r: 3.5, fill: Some(ink), stroke: None });
    }
}

fn ask(name: &str) -> Action {
    Action::Print(PrintAction::Ask(name.to_string()))
}

/// The list: a 70 tall row per object from `top`, as many as fit.
fn list(ui: &mut Ui<Action>, r: Rect, all: &[(Part, PartState)], top: usize) {
    widgets::card(ui, r);
    let t = ui.theme;
    let (ink, ink_3, line) = (t.ink, t.ink_3, t.line);
    let shown = LIST.shown();
    let top = top.min(LIST.last_top(all.len()));
    for (i, (part, state)) in all.iter().skip(top).take(shown).enumerate() {
        let row = Rect::new(r.x, r.y + i as f32 * ROW, r.w, ROW);
        if i > 0 {
            ui.push(Step::Box { r: Rect::new(row.x, row.y, row.w, 1.0), radius: 0.0, fill: line, ring: None });
        }
        let inner = row.inset_xy(12.0, 0.0);
        let mid = row.center_y();
        let c = color(ui, *state);
        ui.push(Step::Box { r: Rect::new(inner.x, mid - 7.0, 14.0, 14.0), radius: 4.0, fill: c, ring: None });
        let gone = *state == PartState::LeftOut;
        let mut right = inner.right();
        if !gone {
            let style = TextStyle::new(15.0, CONTROL);
            let w = ui.measure(ui.tr("Leave out"), &style) + 24.0;
            let b = Rect::new(inner.right() - w, mid - 25.0, w, 50.0);
            widgets::button(ui, b, ButtonKind::Danger, Label::new(ui.tr("Leave out"), 15.0), ask(&part.name), true);
            right = b.x - 10.0;
        }
        let x = inner.x + 14.0 + 10.0;
        let (name_h, sub_h) = (16.0 * 1.25, 13.0 * 1.25);
        let y = mid - (name_h + sub_h) / 2.0;
        let style = TextStyle::new(16.0, BOLD);
        let drawn =
            widgets::text_fit(ui, x, y, name_h, &label(&part.name), style, if gone { ink_3 } else { ink }, right - x);
        if gone {
            let strike = baseline(y, name_h, 16.0) - 16.0 * 0.3;
            ui.push(Step::Box {
                r: Rect::new(x, strike.round() - 0.5, drawn, 1.5),
                radius: 0.0,
                fill: ink_3,
                ring: None,
            });
        }
        let sub = match state {
            PartState::Now => "Printing now",
            PartState::Printing => "Printing",
            PartState::LeftOut => "Left out",
        };
        widgets::text(ui, x, y + name_h, sub_h, ui.tr(sub), TextStyle::new(13.0, 400), ink_3);
    }
}

/// The one-line question over the screen.
pub fn ask_dialog(ui: &mut Ui<Action>, screen: Rect, name: &str) {
    widgets::confirm(
        ui,
        screen,
        &match ui.locale() {
            crate::data::i18n::Language::Hungarian => format!("Kihagyod a nyomtatásból? {}", label(name)),
            crate::data::i18n::Language::English => format!("Leave {} out of the print?", label(name)),
            crate::data::i18n::Language::Russian => format!("Исключить {} из печати?", label(name)),
            crate::data::i18n::Language::Chinese => format!("将 {} 排除在打印之外吗？", label(name)),
            crate::data::i18n::Language::Japanese => format!("{} を印刷から除外しますか？", label(name)),
        },
        Label::new(ui.tr("Keep it"), 16.0),
        (Label::new(ui.tr("Leave out"), 16.0).icon(Icon::X, 20.0), ButtonKind::Danger),
        Action::Print(PrintAction::Close),
        Action::Print(PrintAction::LeaveOut(name.to_string())),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn objects_and_their_states() {
        let mut p = Printer::default();
        p.merge(&json!({"exclude_object": {
            "objects": [
                {"name": "stand", "center": [195, 195], "polygon": [[150, 150], [240, 150], [240, 240], [150, 240]]},
                {"name": "clip_1", "polygon": [[80, 260], [130, 260], [130, 310]]},
                {"name": "clip_3", "center": [285, 105]}
            ],
            "excluded_objects": ["clip_3"],
            "current_object": "stand"
        }}));
        let all = parts(&p);
        assert_eq!(
            all.iter().map(|(o, st)| (o.name.as_str(), *st)).collect::<Vec<_>>(),
            vec![("stand", PartState::Now), ("clip_1", PartState::Printing), ("clip_3", PartState::LeftOut)]
        );
        assert_eq!(count(&p), (3, 1));
        assert_eq!(label("clip_1"), "clip 1");
        assert_eq!(count(&Printer::default()), (0, 0));
        assert!(any(&p) && !any(&Printer::default()));
    }

    #[test]
    fn the_count_is_the_parts() {
        let mut p = Printer::default();
        p.merge(&json!({"exclude_object": {
            "objects": [{"name": "a"}, {"center": [1, 2]}, {"name": "b"}, {"name": "c"}],
            "excluded_objects": ["b", "gone", "c"],
        }}));
        let all = parts(&p);
        let out = all.iter().filter(|(_, st)| *st == PartState::LeftOut).count();
        assert_eq!(count(&p), (all.len(), out));
        assert_eq!(count(&p), (3, 2));
    }
}
