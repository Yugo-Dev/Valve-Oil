//! The Box page (mockup `box`): the Box tabs with the Box's humidity and temperature and its heater, a tile per slot,
//! and the selected slot's panel with its actions, or the running or failed Box flow. With no Box, the external
//! spool's card on a printer with QIDI's controller.

use super::parts::{idle_spool, pill, pill_width, slot_spool};
use super::{backups, selected, unit, BoxAction, BoxView};
use crate::data::box_model::{self as model, gnum, heat_left, humidity_level, BoxModel, Humidity, SlotStatus};
use crate::data::format;
use crate::data::qbox::{Slot, EXTERNAL_SLOT};
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::image::{image_id, Image};
use crate::gfx::text::TextStyle;
use crate::screens::frame::CONTENT;
use crate::screens::Action;
use crate::ui::frame::Ui;
use crate::ui::segments::{self, Segment};
use crate::ui::step::{Ring, Step};
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, CONTROL, REGULAR, SEMIBOLD};
use std::rc::Rc;

const GAP: f32 = 12.0;
/// The top row: Box tabs 40 tall in the tray's 3 px padding.
const TOP: f32 = 46.0;
/// A slot tile: 10 padding, the 68 spool, the 24 type line, the 18 brand line, the 26 pills, 10, with 4 between.
const TILE: f32 = 168.0;

pub fn draw(ui: &mut Ui<Action>, s: &State, b: &BoxModel, v: &BoxView) {
    if b.base.box_count == 0 {
        external_card(ui, s, b);
        return;
    }
    let c = CONTENT;
    let unit = unit(b, v);
    let sel = selected(b, v);
    let (top, rest) = c.split_top(TOP, GAP);
    let (tiles, panel) = rest.split_top(TILE, GAP);
    top_row(ui, top, s, b, unit, sel);
    let w = (tiles.w - 3.0 * GAP) / 4.0;
    for (k, slot) in b.base.slots.iter().filter(|sl| sl.index != EXTERNAL_SLOT && sl.index / 4 + 1 == unit).enumerate()
    {
        let r = Rect::new(tiles.x + k as f32 * (w + GAP), tiles.y, w, tiles.h);
        tile(ui, r, s, b, slot, sel == Some(slot.index));
    }
    if let Some(slot) = sel.and_then(|i| b.slot(i)) {
        slot_panel(ui, panel, s, b, slot);
    }
}

/// Box tabs, the Box's air, the external spool, and the heater button.
fn top_row(ui: &mut Ui<Action>, r: Rect, s: &State, b: &BoxModel, unit: usize, sel: Option<usize>) {
    let t = ui.theme;
    let (ink_2, ink_3) = (t.ink_2, t.ink_3);
    let mid = r.center_y();
    let mut x = r.x;
    if b.base.box_count > 1 {
        let labels: Vec<String> = (1..=b.base.box_count).map(|n| format!("Box {n}")).collect();
        let options = labels
            .iter()
            .enumerate()
            .map(|(i, l)| Segment {
                label: Label::new(l.as_str(), 15.0),
                on: i + 1 == unit,
                action: BoxAction::Unit(i + 1).into(),
                enabled: true,
            })
            .collect();
        x += segments::segments(ui, x, r.y, 40.0, 16.0, options) + GAP;
    } else {
        x += widgets::section_label(ui, x, mid - lh(11.0) / 2.0, &format!("Box {unit}")) + GAP;
    }
    let climate = b.climate(unit);
    // The heater button at the right first, so the rest knows where to stop.
    let mut right = r.right();
    if let Some(c) = climate.filter(|c| c.heater.is_some()) {
        let target = c.target.filter(|t| *t > 0.0);
        let text = match (target, heat_left(Some(c), s.now).filter(|l| *l > 0.0)) {
            (Some(t), Some(left)) => match s.language() {
                crate::data::i18n::Language::Hungarian => {
                    format!("Fűtés {} °C · {}", gnum(t), format::duration(left, s.language()))
                }
                crate::data::i18n::Language::English => {
                    format!("Heating {} °C · {}", gnum(t), format::duration(left, s.language()))
                }
                crate::data::i18n::Language::Chinese => {
                    format!("正在加热 {} °C · {}", gnum(t), format::duration(left, s.language()))
                }
                crate::data::i18n::Language::Japanese => {
                    format!("{} °C に加熱中 · {}", gnum(t), format::duration(left, s.language()))
                }
                crate::data::i18n::Language::Russian => {
                    format!("Нагрев до {} °C · {}", gnum(t), format::duration(left, s.language()))
                }
            },
            (Some(t), None) => match s.language() {
                crate::data::i18n::Language::Hungarian => format!("Fűtés {} °C", gnum(t)),
                crate::data::i18n::Language::English => format!("Heating {} °C", gnum(t)),
                crate::data::i18n::Language::Chinese => format!("正在加热 {} °C", gnum(t)),
                crate::data::i18n::Language::Japanese => format!("{} °C に加熱中", gnum(t)),
                crate::data::i18n::Language::Russian => format!("Нагрев до {} °C", gnum(t)),
            },
            (None, _) => ui.tr("Heat").into(),
        };
        let style = TextStyle::new(15.0, CONTROL);
        let w = 16.0 + 18.0 + 7.0 + ui.measure(&text, &style) + 16.0;
        let br = Rect::new(r.right() - w, mid - 22.0, w, 44.0);
        let kind = if target.is_some() { ButtonKind::On } else { ButtonKind::Plain };
        widgets::button(
            ui,
            br,
            kind,
            Label::new(&text, 15.0).icon(Icon::Flame, 18.0),
            BoxAction::Heater(unit).into(),
            b.ready,
        );
        right = br.x - GAP;
    }
    if let Some(c) = climate {
        let temp = c.temperature.map(|v| format!("{v:.0} °C"));
        let text = match (c.humidity, &temp) {
            (Some(h), Some(t)) => format!("{h:.0}% · {t}"),
            (Some(h), None) => format!("{h:.0}%"),
            (None, Some(t)) => t.clone(),
            (None, None) => String::new(),
        };
        if !text.is_empty() {
            let (icon, color) = match c.humidity.map(humidity_level) {
                Some(Humidity::Normal) => (Icon::Droplets, t.info),
                Some(Humidity::SlightlyHigh) => (Icon::Droplets, t.warn),
                Some(Humidity::High) => (Icon::Droplets, t.bad),
                None => (Icon::Thermometer, ink_3),
            };
            ui.push(Step::Icon { icon, x, y: mid - 8.5, size: 17.0, color });
            let style = TextStyle::new(15.0, REGULAR);
            x += 17.0 + 6.0 + widgets::text(ui, x + 23.0, mid - lh(15.0) / 2.0, lh(15.0), &text, style, ink_2) + GAP;
        }
    }
    // The external spool, in what's left between.
    if let Some(ext) = b.slot(EXTERNAL_SLOT) {
        let room = right - x;
        if room >= TOP {
            external_chip(ui, Rect::new(x, r.y, room.min(240.0), TOP), b, ext, sel == Some(EXTERNAL_SLOT));
        }
    }
}

/// The external spool as a chip beside the Box's air (VO UI's `ExternalRow`).
fn external_chip(ui: &mut Ui<Action>, r: Rect, b: &BoxModel, ext: &Slot, on: bool) {
    let t = ui.theme;
    let (fill, ring) =
        if on { (t.accent_tint, Ring::inset(t.accent, 2.0)) } else { (t.inset, Ring::inset(t.line, 1.0)) };
    ui.push(Step::Box { r, radius: 12.0, fill, ring: Some(ring) });
    ui.hit(r, BoxAction::Select(EXTERNAL_SLOT).into());
    let loaded = b.base.loaded == Some(EXTERNAL_SLOT);
    // Not at the toolhead: an empty spool, with the saved filament dimmed, so it doesn't read as a spool on the holder.
    let idle = model::external_idle(b, ext);
    if idle {
        idle_spool(ui, r.x + 8.0 + 15.0, r.center_y(), 30.0, ext);
    } else {
        slot_spool(ui, r.x + 8.0 + 15.0, r.center_y(), 30.0, ext, loaded && !on, false);
    }
    let tx = r.x + 8.0 + 30.0 + 8.0;
    let tw = r.right() - 8.0 - tx;
    if tw < 24.0 {
        return;
    }
    let top = r.center_y() - (lh(11.0) + 14.0 * 1.25) / 2.0;
    let label = if loaded {
        ui.tr("External · loaded")
    } else if idle {
        ui.tr("External · not loaded")
    } else {
        ui.tr("External spool")
    };
    let fitted = ui.fit(&label.to_uppercase(), &widgets::SECTION_LABEL, tw);
    widgets::text(ui, tx, top, lh(11.0), &fitted, widgets::SECTION_LABEL, t.ink_3);
    let (name, color) = match (&ext.name, &ext.kind) {
        (None, None) => (ui.tr("Not set").to_string(), t.ink_3),
        (name, kind) => {
            let n = name.clone().or(kind.clone()).unwrap_or_default();
            let ink = if idle { t.ink_3 } else { t.ink };
            ([ext.vendor.clone(), Some(n)].into_iter().flatten().collect::<Vec<_>>().join(" "), ink)
        }
    };
    widgets::text_fit(ui, tx, top + lh(11.0), 14.0 * 1.25, &name, TextStyle::new(14.0, SEMIBOLD), color, tw);
}

/// A slot tile (mockup `BoxScreen`): the spool with its label, the material and tag mark, the brand, the tool badges,
/// and the slot's state.
fn tile(ui: &mut Ui<Action>, r: Rect, s: &State, b: &BoxModel, slot: &Slot, on: bool) {
    let t = ui.theme;
    let (ink, ink_2, ink_3) = (t.ink, t.ink_2, t.ink_3);
    if on {
        ui.push(Step::Box { r, radius: 14.0, fill: t.surface, ring: Some(Ring::inset(t.accent, 2.0)) });
    } else {
        widgets::card(ui, r);
    }
    ui.hit(r, BoxAction::Select(slot.index).into());
    let inner = r.inset_xy(8.0, 10.0);
    let cx = inner.center_x();
    let loaded = b.base.loaded == Some(slot.index);
    slot_spool(ui, cx, inner.y + 34.0, 62.0, slot, loaded, true);
    let mut y = inner.y + 68.0 + 4.0;
    // The material with the tag mark, centred.
    let kind =
        if slot.present { slot.kind.clone().unwrap_or_else(|| ui.tr("Unknown").into()) } else { ui.tr("Empty").into() };
    let style = TextStyle::new(16.0, BOLD);
    let tag = b.from_tag.contains_key(&slot.index);
    let mark = if tag { 4.0 + 14.0 } else { 0.0 };
    let fitted = ui.fit(&kind, &style, inner.w - mark);
    let w = ui.measure(&fitted, &style) + mark;
    let x0 = cx - w / 2.0;
    widgets::text(ui, x0, y, lh(16.0), &fitted, style, ink);
    if tag {
        ui.push(Step::Icon {
            icon: Icon::Nfc,
            x: x0 + w - 14.0,
            y: y + (lh(16.0) - 14.0) / 2.0,
            size: 14.0,
            color: ink_3,
        });
    }
    y += lh(16.0) + 4.0;
    if slot.present {
        // With Spoolman, what's left on the slot's spool follows the brand, or that its new tag needs a spool.
        let brand = slot.vendor.clone().unwrap_or_else(|| "—".into());
        let bs = TextStyle::new(13.0, REGULAR);
        let extra = match spool_of(s, slot) {
            Some(SlotSpool::Spool(sp)) => {
                sp.remaining_weight.map(|w| (format::weight(w.max(0.0), s.language()), ink_2))
            }
            Some(SlotSpool::NewTag) => Some((ui.tr("New spool").to_string(), t.warn)),
            _ => None,
        };
        let mut runs: Vec<(String, Color)> = vec![(brand, ink_2)];
        if let Some((text, color)) = extra {
            runs[0].0.push_str(" · ");
            runs.push((text, color));
        }
        let widths: Vec<f32> = runs.iter().map(|(t, _)| ui.measure(t, &bs)).collect();
        let total: f32 = widths.iter().sum();
        if total <= inner.w || runs.len() == 1 {
            let fitted = ui.fit(&runs[0].0, &bs, inner.w);
            let mut x = cx - total.min(inner.w) / 2.0;
            if runs.len() == 1 {
                let bw = ui.measure(&fitted, &bs);
                widgets::text(ui, cx - bw / 2.0, y, lh(13.0), &fitted, bs, ink_2);
            } else {
                for ((text, color), w) in runs.iter().zip(&widths) {
                    widgets::text(ui, x, y, lh(13.0), text, bs, *color);
                    x += w;
                }
            }
        } else {
            // Too long for both: what's left on the spool wins over the brand.
            let (text, color) = &runs[1];
            let fitted = ui.fit(text, &bs, inner.w);
            let bw = ui.measure(&fitted, &bs);
            widgets::text(ui, cx - bw / 2.0, y, lh(13.0), &fitted, bs, *color);
        }
    }
    y += 18.0 + 4.0;
    // Tool badges and the slot's state, centred on one line.
    let status = match model::slot_status(b, slot) {
        SlotStatus::Tangled => Some((ui.tr("Tangled"), t.warn_tint, t.warn)),
        SlotStatus::Loaded => Some((ui.tr("Loaded"), t.accent_tint, t.accent_ink)),
        SlotStatus::Hub => Some((ui.tr("At hub"), t.warn_tint, t.warn)),
        SlotStatus::Reading => Some((ui.tr("Reading tag"), t.accent_tint, t.accent_ink)),
        _ => None,
    };
    let status_w = status.map_or(0.0, |(s, _, _)| pill_width(ui, s, 12.0));
    let tools = b.base.tools.get(&slot.index).cloned().unwrap_or_default();
    let mut shown: Vec<(String, f32)> = Vec::new();
    let mut total = status_w;
    for tool in tools {
        let tw = pill_width(ui, &tool, 12.0);
        let add = tw + if total > 0.0 { 4.0 } else { 0.0 };
        if total + add > inner.w {
            break;
        }
        total += add;
        shown.push((tool, tw));
    }
    let mut x = cx - total / 2.0;
    for (tool, tw) in &shown {
        pill(ui, x, y, tool, 12.0, Color::TRANSPARENT, ink);
        x += tw + 4.0;
    }
    if let Some((s, fill, color)) = status {
        pill(ui, x, y, s, 12.0, fill, color);
    }
}

/// The buttons a slot shows, in VO UI's order, each with whether it's enabled: only those that fit where its
/// filament is ([`model::shown_buttons`]).
fn slot_buttons(s: &State, b: &BoxModel, slot: &Slot) -> Vec<(&'static str, Icon, BoxAction, bool)> {
    let a = model::slot_actions(b, slot);
    let shown = model::shown_buttons(b, slot);
    let is_box = slot.index != EXTERNAL_SLOT;
    let mut out = Vec::new();
    if is_box && b.tangled.contains(&slot.index) {
        out.push(("Clear Tangled", Icon::CircleCheck, BoxAction::ClearTangled(slot.index), a.clear_tangled));
    }
    if shown.load {
        out.push(("Load", Icon::ArrowDownToLine, BoxAction::Load(slot.index), a.load));
    }
    if shown.unload {
        out.push(("Unload", Icon::ArrowUpFromLine, BoxAction::Unload(slot.index), a.unload));
    }
    if shown.eject {
        out.push(("Eject", Icon::Eject, BoxAction::Eject(slot.index), a.eject));
    }
    if shown.cut {
        out.push(("Cut", Icon::Scissors, BoxAction::Cut, a.cut));
    }
    if is_box && slot.present && !a.rfid_needs_unload {
        out.push(("Read tag", Icon::Nfc, BoxAction::ReadTag(slot.index), a.rfid));
    }
    if b.can_edit_filament && slot.present {
        out.push(("Filament", Icon::Pencil, BoxAction::Edit(slot.index), a.edit));
    } else if is_box && !slot.present && b.can_write_tag {
        out.push(("Write tag", Icon::WriteTag, BoxAction::OpenTagWrite(slot.index), a.write_tag));
    }
    if backups::open(&s.printer, slot.index).is_some() {
        out.push(("Backups", Icon::List, BoxAction::Backups(slot.index), true));
    }
    out
}

/// Notes under a slot's details, most important first: Valve Oil's stranded filament, QIDI's Box warnings, and why
/// loading isn't offered. (text, color, whether it's a warning).
fn hints(ui: &Ui<Action>, b: &BoxModel, slot: &Slot) -> Vec<(String, Color)> {
    let t = ui.theme;
    let a = model::slot_actions(b, slot);
    let shown = model::shown_buttons(b, slot);
    let loads = shown.load || shown.unload;
    let mut out = Vec::new();
    if b.tangled.contains(&slot.index) && slot.index != EXTERNAL_SLOT {
        out.push((ui.tr("Free its filament, then clear Tangled.").into(), t.warn));
    }
    if a.hint.is_some() {
        out.push((model::stranded_hint(b, slot, ui.locale()), t.warn));
    }
    if !b.flow_paused {
        out.extend(b.warnings.iter().map(|w| (w.clone(), t.warn)));
    }
    if slot.index == EXTERNAL_SLOT && model::external_spool_loads(b) && !b.busy && b.toolhead_filament.is_none() {
        out.push((
            ui.tr("Loading and unloading need the toolhead filament sensor, which Klipper isn’t reporting.").into(),
            t.ink_3,
        ));
    }
    if b.print_state == "printing" && loads {
        out.push((ui.tr("Loading and unloading are unavailable while printing.").into(), t.ink_3));
    }
    if !b.can_edit_filament && b.filament_database_invalid {
        out.push((ui.tr("The filament library couldn’t be read. Restart the printer, and reinstall Valve Oil if this message stays.").into(), t.bad));
    }
    out
}

/// The selected slot (mockup panel; VO UI's `SlotPanel` and `Operation`).
fn slot_panel(ui: &mut Ui<Action>, r: Rect, s: &State, b: &BoxModel, slot: &Slot) {
    let t = ui.theme;
    let failed = b.flow_paused && !b.waiting_for_filament;
    match &b.task {
        Some(_) if failed => ui.push(Step::Box {
            r,
            radius: 14.0,
            fill: t.bad_tint.over(t.surface),
            ring: Some(Ring::inset(t.crimson, 1.0)),
        }),
        Some(_) => ui.push(Step::Box {
            r,
            radius: 14.0,
            fill: t.accent_tint.over(t.surface),
            ring: Some(Ring::inset(t.accent.with_alpha(0.5), 1.0)),
        }),
        None => widgets::card(ui, r),
    }
    let (text_area, buttons) = if model::slot_actions(b, slot).rfid_needs_unload {
        let (area, row) = r.inset_xy(GAP, 8.0).split_bottom(52.0, lh(13.0) + 8.0);
        super::parts::rfid_hint(ui, b, row);
        (area, row)
    } else {
        r.inset(12.0).split_bottom(52.0, 8.0)
    };
    if b.task.is_some() {
        operation(ui, text_area, b, slot);
    } else {
        let text_area = match spool_of(s, slot) {
            Some(which) => {
                let button = Rect::new(text_area.right() - SPOOL_BUTTON_W, text_area.y, SPOOL_BUTTON_W, 56.0);
                spool_button(ui, s, button, slot.index, &which);
                Rect::new(text_area.x, text_area.y, button.x - GAP - text_area.x, text_area.h)
            }
            None => text_area,
        };
        slot_text(ui, text_area, s, b, slot);
    }
    let list: Vec<(&str, Icon, Action, bool)> = if b.waiting_for_filament {
        vec![("Stop", Icon::Square, BoxAction::StopFlow.into(), b.ready)]
    } else if failed {
        let mut v = vec![
            ("Retry", Icon::RefreshCw, BoxAction::Retry.into(), b.ready),
            ("Stop", Icon::Square, BoxAction::StopFlow.into(), b.ready),
        ];
        // Stranded filament unloads or ejects even while a failed flow waits.
        let a = model::slot_actions(b, slot);
        if a.unload {
            v.push(("Unload", Icon::ArrowUpFromLine, BoxAction::Unload(slot.index).into(), true));
        }
        if a.eject && slot.index != EXTERNAL_SLOT {
            v.push(("Eject", Icon::Eject, BoxAction::Eject(slot.index).into(), true));
        }
        v
    } else {
        slot_buttons(s, b, slot).into_iter().map(|(l, i, a, on)| (l, i, a.into(), on)).collect()
    };
    let actions: Vec<_> = list
        .into_iter()
        .enumerate()
        .map(|(k, (label, icon, action, on))| {
            // Load is the primary button while it can run, as VO UI's `btn-primary`.
            let kind =
                if (failed && k == 0) || (label == "Load" && on) { ButtonKind::Primary } else { ButtonKind::Plain };
            (kind, Label::new(ui.tr(label), 15.0).icon(icon, 18.0), action, on)
        })
        .collect();
    widgets::button_row(ui, buttons, 8.0, &actions);
}

/// The slot's overline, its name (the edit button when the filament can be set), and its details or a note.
fn slot_text(ui: &mut Ui<Action>, r: Rect, s: &State, b: &BoxModel, slot: &Slot) {
    let t = ui.theme;
    let (ink, ink_2, ink_3) = (t.ink, t.ink_2, t.ink_3);
    let label = model::overline(b, slot, ui.locale()).to_uppercase();
    let reader = if slot.index == EXTERNAL_SLOT { reader_row(ui, s, r, &label) } else { 0.0 };
    let fitted = ui.fit(&label, &widgets::SECTION_LABEL, r.w - reader);
    widgets::text(ui, r.x, r.y, lh(11.0), &fitted, widgets::SECTION_LABEL, ink_3);
    let mut y = r.y + lh(11.0);
    let name = if slot.present { model::filament_name(slot, ui.locale()) } else { Some(ui.tr("Empty").into()) };
    let (name, color) = match name {
        Some(n) if slot.present && !model::external_idle(b, slot) => (n, ink),
        Some(n) => (n, ink_3),
        None => (ui.tr("Unknown filament").into(), ink_3),
    };
    let style = TextStyle::new(19.0, BOLD);
    let editable = b.can_edit_filament && slot.present;
    let a = model::slot_actions(b, slot);
    let pencil = if editable && a.edit { 8.0 + 16.0 } else { 0.0 };
    let name_h = if a.rfid_needs_unload { 24.0 } else { lh(19.0) };
    let w = widgets::text_fit(ui, r.x, y, name_h, &name, style, color, r.w - pencil);
    if pencil > 0.0 {
        ui.push(Step::Icon {
            icon: Icon::Pencil,
            x: r.x + w + 8.0,
            y: y + (name_h - 16.0) / 2.0,
            size: 16.0,
            color: ink_3,
        });
        ui.hit(Rect::new(r.x - 6.0, y, w + pencil + 12.0, lh(19.0)), BoxAction::Edit(slot.index).into());
    }
    y += name_h;
    let hints = hints(ui, b, slot);
    let details = model::details(b, slot, ui.locale()).join(" · ");
    let room = r.bottom() - y;
    let line14 = lh(14.0);
    let mut lines: Vec<(String, TextStyle, Color, f32)> = Vec::new();
    match hints.first() {
        // A warning that needs reading gets both lines.
        Some((h, c)) if *c != ink_3 => {
            let st = TextStyle::new(13.0, REGULAR);
            for l in widgets::wrap(ui, h, &st, r.w, ((room / lh(13.0)).floor() as usize).max(1)) {
                lines.push((l, st, *c, lh(13.0)));
            }
        }
        other => {
            if !details.is_empty() {
                let style = TextStyle::new(14.0, REGULAR);
                let max_lines = if other.is_some() { 1 } else { ((room / line14).floor() as usize).clamp(1, 2) };
                for line in widgets::wrap(ui, &details, &style, r.w, max_lines) {
                    lines.push((line, style, ink_2, line14));
                }
            }
            if let Some((h, c)) = other {
                let st = TextStyle::new(13.0, REGULAR);
                lines.push((ui.fit(h, &st, r.w), st, *c, lh(13.0)));
            }
        }
    }
    for (text, st, c, h) in lines {
        if y + h > r.bottom() + 1.0 {
            break;
        }
        widgets::text(ui, r.x, y, h, &text, st, c);
        y += h;
    }
}

static VALVE_TAG_MARK: &str = include_str!("../../../../../../ui/public/valve-tag-mark.svg");
/// The Valve Tag mark's height beside the reader's row.
const MARK_H: f32 = 20.0;

thread_local! {
    /// The Valve Tag mark at [`MARK_H`], made the first time a reader shows.
    static MARK: std::cell::OnceCell<Option<Rc<Image>>> = const { std::cell::OnceCell::new() };
}

fn valve_tag_mark() -> Option<Rc<Image>> {
    MARK.with(|m| {
        m.get_or_init(|| {
            // 470 by 520: as wide as the mark is at this height.
            let size = ((MARK_H * 470.0 / 520.0).round() as u32, MARK_H as u32);
            let pixmap = crate::gfx::svg::render(VALVE_TAG_MARK, size.0, size.1)?;
            Some(Rc::new(Image::from_pixmap(&pixmap, image_id(&(VALVE_TAG_MARK, size)))))
        })
        .clone()
    })
}

/// The external spool's USB tag reader, while one is plugged in: the Valve Tag mark and its last read, at the right of
/// the overline's line in `r`, in the room the overline leaves or half the line. Returns the width it took with the
/// gap before it.
fn reader_row(ui: &mut Ui<Action>, s: &State, r: Rect, overline: &str) -> f32 {
    let Some(reader) = crate::data::usb_tag_reader::read(s) else { return 0.0 };
    let line = reader.line(s.language());
    // Leading-tight, to stay in the overline's line.
    let style = TextStyle::new(13.0, SEMIBOLD);
    let (line_h, text_h) = (lh(11.0), 13.0 * 1.25);
    let mark = valve_tag_mark();
    let mark_w = mark.as_ref().map_or(0.0, |m| m.width as f32 + 6.0);
    let room = (r.w - ui.measure(overline, &widgets::SECTION_LABEL) - GAP).max(r.w / 2.0) - mark_w;
    let fitted = ui.fit(&line, &style, room);
    let w = ui.measure(&fitted, &style);
    let x = r.right() - w;
    widgets::text(ui, x, r.y + (line_h - text_h) / 2.0, text_h, &fitted, style, ui.theme.ink_2);
    if let Some(m) = mark {
        let (mw, mh) = (m.width as f32, m.height as f32);
        let (mx, my) = ((x - mark_w).round(), (r.y + (line_h - mh) / 2.0).round());
        let clip = Rect::new(mx, my, mw, mh);
        ui.push(Step::Image { image: m, x: mx as i32, y: my as i32, clip, radii: [0.0; 4], opacity: 1.0 });
    }
    w + mark_w + GAP
}

/// A running Box flow, the external spool waiting for filament, or the failed step with its problems.
fn operation(ui: &mut Ui<Action>, r: Rect, b: &BoxModel, slot: &Slot) {
    let t = ui.theme;
    let (ink, ink_2, ink_3) = (t.ink, t.ink_2, t.ink_3);
    let failed = b.flow_paused && !b.waiting_for_filament;
    let (title, icon, icon_color) = if b.waiting_for_filament {
        (ui.tr("Waiting for filament at the toolhead").to_string(), Icon::LoaderCircle, t.accent_ink)
    } else if failed {
        (b.task_text.clone().unwrap_or_default(), Icon::CircleAlert, t.bad)
    } else {
        (b.task_text.clone().unwrap_or_default(), Icon::LoaderCircle, t.accent_ink)
    };
    let mut y = r.y;
    // Only a running flow has the label over it, as in VO UI's Operation.
    if !failed && !b.waiting_for_filament && b.base.box_count > 0 {
        widgets::text(ui, r.x, y, lh(11.0), ui.tr("BOX IS WORKING"), widgets::SECTION_LABEL, ink_3);
        y += lh(11.0);
    }
    ui.push(Step::Icon { icon, x: r.x, y: y + (lh(19.0) - 18.0) / 2.0, size: 18.0, color: icon_color });
    // A heat step's live nozzle temperature at the right, as Control's Extruder shows it.
    let mut title_w = r.w - 26.0;
    if let Some(reading) = b.nozzle_reading.as_deref().filter(|_| !failed && !b.waiting_for_filament) {
        let style = TextStyle::new(17.0, BOLD);
        let left = widgets::text_right(ui, r.right(), y + (lh(19.0) - lh(17.0)) / 2.0, lh(17.0), reading, style, ink);
        let icon_x = left - 4.0 - 16.0;
        ui.push(Step::Icon {
            icon: Icon::Flame,
            x: icon_x,
            y: y + (lh(19.0) - 16.0) / 2.0,
            size: 16.0,
            color: t.accent_ink,
        });
        title_w = icon_x - GAP - (r.x + 26.0);
    }
    widgets::text_fit(ui, r.x + 26.0, y, lh(19.0), &title, TextStyle::new(19.0, BOLD), ink, title_w);
    y += lh(19.0);
    let mut lines: Vec<(String, TextStyle, Color)> = Vec::new();
    if b.waiting_for_filament {
        let st = TextStyle::new(13.0, REGULAR);
        let hint = ui.tr("Push the external spool's filament into the toolhead until the extruder grips it. Loading carries on by itself once the toolhead sensor detects it.");
        for l in widgets::wrap(ui, hint, &st, r.w, 2) {
            lines.push((l, st, ink_2));
        }
    } else if failed {
        let st = TextStyle::new(14.0, REGULAR);
        for p in &b.problems {
            lines.push((ui.fit(p, &st, r.w), st, ink_2));
        }
        let hint = if b.base.box_count > 0 {
            ui.tr("Retry runs the step again; Stop ends the Box operation.")
        } else {
            ui.tr("Retry runs the step again; Stop ends the operation.")
        };
        let st = TextStyle::new(13.0, REGULAR);
        // The hint after the problems when there's room for it.
        let used: f32 = lines.iter().map(|(_, st, _)| lh(st.size)).sum();
        if y + used + lh(13.0) <= r.bottom() + 1.0 {
            lines.push((ui.fit(hint, &st, r.w), st, ink_3));
        }
    } else {
        // What the panel was showing, so the operator sees which slot.
        let st = TextStyle::new(14.0, REGULAR);
        let what = [Some(model::overline(b, slot, ui.locale())), model::filament_name(slot, ui.locale())]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        lines.push((ui.fit(&what, &st, r.w), st, ink_2));
    }
    for (text, st, c) in lines {
        let h = lh(st.size);
        if y + h > r.bottom() + 1.0 {
            break;
        }
        widgets::text(ui, r.x, y, h, &text, st, c);
        y += h;
    }
}

/// With no Box: the external spool's card (VO UI's `ExternalSpoolDeck`) on a printer with QIDI's controller.
fn external_card(ui: &mut Ui<Action>, s: &State, b: &BoxModel) {
    let c = CONTENT;
    let t = ui.theme;
    widgets::card(ui, c);
    let inner = c.inset(16.0);
    let Some(slot) = b.slot(EXTERNAL_SLOT).filter(|_| b.has_controller) else {
        let style = TextStyle::new(16.0, SEMIBOLD);
        let msg = ui.tr("No QIDI Box is connected.");
        let w = ui.measure(msg, &style);
        widgets::text(ui, c.center_x() - w / 2.0, c.center_y() - lh(16.0) / 2.0, lh(16.0), msg, style, t.ink_3);
        return;
    };
    widgets::section_label(ui, inner.x, inner.y, ui.tr("External spool"));
    let body = Rect::new(inner.x, inner.y + lh(11.0) + 12.0, inner.w, inner.h - lh(11.0) - 12.0);
    let loaded = b.base.loaded == Some(EXTERNAL_SLOT);
    if model::external_idle(b, slot) {
        idle_spool(ui, body.x + 34.0, body.y + 34.0, 62.0, slot);
    } else {
        slot_spool(ui, body.x + 34.0, body.y + 34.0, 62.0, slot, loaded, false);
    }
    let text = Rect::new(body.x + 68.0 + 16.0, body.y, body.w - 84.0, 68.0 + 21.0 + 19.5 * 2.0);
    if b.task.is_some() {
        // The flow's own tone around its text, as VO UI's Operation sits above the slot.
        let failed = b.flow_paused && !b.waiting_for_filament;
        let (fill, ring) = if failed {
            (t.bad_tint, Ring::inset(t.crimson, 1.0))
        } else {
            (t.accent_tint, Ring::inset(t.accent.with_alpha(0.5), 1.0))
        };
        let box_r = Rect::new(body.x, text.bottom() + 12.0, body.w, 108.0);
        ui.push(Step::Box { r: box_r, radius: 14.0, fill, ring: Some(ring) });
        operation(ui, box_r.inset_xy(16.0, 12.0), b, slot);
    }
    let text = match spool_of(s, slot).filter(|_| b.task.is_none()) {
        Some(which) => {
            let button = Rect::new(text.right() - SPOOL_BUTTON_W, body.y, SPOOL_BUTTON_W, 56.0);
            spool_button(ui, s, button, slot.index, &which);
            Rect::new(text.x, text.y, button.x - GAP - text.x, text.h)
        }
        None => text,
    };
    slot_text(ui, text, s, b, slot);
    let buttons = Rect::new(body.x, body.bottom() - 52.0, body.w, 52.0);
    let failed = b.flow_paused && !b.waiting_for_filament;
    let list: Vec<(&str, Icon, Action, bool)> = if b.waiting_for_filament {
        vec![("Stop", Icon::Square, BoxAction::StopFlow.into(), b.ready)]
    } else if failed {
        vec![
            ("Retry", Icon::RefreshCw, BoxAction::Retry.into(), b.ready),
            ("Stop", Icon::Square, BoxAction::StopFlow.into(), b.ready),
        ]
    } else {
        slot_buttons(s, b, slot).into_iter().map(|(l, i, a, on)| (l, i, a.into(), on)).collect()
    };
    let actions: Vec<_> = list
        .into_iter()
        .enumerate()
        .map(|(k, (label, icon, action, on))| {
            // Load is the primary button while it can run, as VO UI's `btn-primary`.
            let kind =
                if (failed && k == 0) || (label == "Load" && on) { ButtonKind::Primary } else { ButtonKind::Plain };
            (kind, Label::new(ui.tr(label), 15.0).icon(icon, 18.0), action, on)
        })
        .collect();
    widgets::button_row(ui, buttons, 8.0, &actions);
}

/// What the slot's spool button shows.
enum SlotSpool<'a> {
    Spool(&'a crate::data::spoolman::Spool),
    /// The slot has a spool Spoolman hasn't sent yet.
    Unread(u64),
    NewTag,
    None,
}

const SPOOL_BUTTON_W: f32 = 208.0;

/// The slot's spool when Spoolman is on and Valve Oil's module reports the slots' spools, for a slot with filament or
/// a new tag.
fn spool_of<'a>(s: &'a State, slot: &Slot) -> Option<SlotSpool<'a>> {
    if !s.spoolman {
        return None;
    }
    let ss = crate::data::spoolman::slot_spools(&s.printer)?;
    if ss.needs_spool.contains(&slot.index) {
        return Some(SlotSpool::NewTag);
    }
    match ss.spools.get(&slot.index) {
        Some(id) => Some(s.slot_spools.get(id).map_or(SlotSpool::Unread(*id), SlotSpool::Spool)),
        None if slot.present => Some(SlotSpool::None),
        None => None,
    }
}

/// The slot's spool and what's left on it, or a new tag's need for one, opening the spool page.
fn spool_button(ui: &mut Ui<Action>, s: &State, r: Rect, slot: usize, which: &SlotSpool) {
    let t = ui.theme;
    let new_tag = matches!(which, SlotSpool::NewTag);
    let (fill, ring, ink, ink_2) = if new_tag {
        (t.warn_tint, Ring::inset(t.warn.with_alpha(0.4), 1.0), t.warn, t.warn)
    } else {
        (t.inset, Ring::inset(t.line_strong, 1.0), t.ink, t.ink_2)
    };
    ui.push(Step::Box { r, radius: 12.0, fill, ring: Some(ring) });
    ui.hit(r, BoxAction::OpenSpool(slot).into());
    let spool = match which {
        SlotSpool::Spool(sp) => Some(*sp),
        _ => None,
    };
    super::spool::ring_spool(ui, r.x + 12.0 + 17.0, r.center_y(), 34.0, spool);
    let language = s.language();
    let (top, sub) = match which {
        SlotSpool::Spool(sp) => {
            let left = sp.remaining_weight.map(|w| format::weight(w.max(0.0), language));
            let of = sp.initial_weight.map(|w| format::weight(w, language));
            let sub = match (left, of, language) {
                (Some(l), Some(o), crate::data::i18n::Language::Hungarian) => format!("{l} / {o}"),
                (Some(l), Some(o), crate::data::i18n::Language::English) => format!("{l} of {o}"),
                (Some(l), Some(o), crate::data::i18n::Language::Chinese) => format!("{l} / {o}"),
                (Some(l), Some(o), crate::data::i18n::Language::Japanese) => format!("{l} / {o}"),
                (Some(l), Some(o), crate::data::i18n::Language::Russian) => format!("{l} из {o}"),
                (Some(l), None, _) => l,
                _ => "—".into(),
            };
            (spool_name(language, sp.id), sub)
        }
        SlotSpool::Unread(id) => (spool_name(language, *id), "—".into()),
        SlotSpool::NewTag => (ui.tr("New spool").to_string(), ui.tr("Choose its spool").to_string()),
        SlotSpool::None => (ui.tr("No spool").to_string(), ui.tr("Choose spool").to_string()),
    };
    let tx = r.x + 12.0 + 34.0 + 10.0;
    let tw = r.right() - 12.0 - 18.0 - 6.0 - tx;
    let block = 15.0 * 1.25 + 13.0 * 1.25;
    let y = r.center_y() - block / 2.0;
    widgets::text_fit(ui, tx, y, 15.0 * 1.25, &top, TextStyle::new(15.0, BOLD), ink, tw);
    widgets::text_fit(ui, tx, y + 15.0 * 1.25, 13.0 * 1.25, &sub, TextStyle::new(13.0, REGULAR), ink_2, tw);
    let chevron = if new_tag { t.warn } else { t.ink_3 };
    ui.push(Step::Icon {
        icon: Icon::ChevronRight,
        x: r.right() - 12.0 - 18.0,
        y: r.center_y() - 9.0,
        size: 18.0,
        color: chevron,
    });
}

/// "Spool #3".
fn spool_name(language: crate::data::i18n::Language, id: u64) -> String {
    match language {
        crate::data::i18n::Language::Hungarian => format!("Tekercs #{id}"),
        crate::data::i18n::Language::English => format!("Spool #{id}"),
        crate::data::i18n::Language::Chinese => format!("料盘 #{id}"),
        crate::data::i18n::Language::Japanese => format!("スプール #{id}"),
        crate::data::i18n::Language::Russian => format!("Катушка #{id}"),
    }
}
