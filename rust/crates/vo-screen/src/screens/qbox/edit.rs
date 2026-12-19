//! A slot's filament (mockups `box-slot-edit`, `box-slot-edit-material`, `box-slot-edit-filament`, and
//! `box-slot-edit-color`), as VO UI's filament dialog sets it. The page is a summary. Same as, a sideways strip of the
//! other slots holding filament, copies one's filament and color. Under it are a row each for Material, Brand,
//! Filament (only when the brand makes several of the type), and Color, and Save and the tag buttons at the bottom.
//! Each row opens a page of large choices, and picking one returns to the summary. Material shows the families and,
//! under the picked one, its types when it has several. Brand and Filament scroll when they don't fit, and Color shows
//! In use (each color the slots hold, once) as a sideways strip over the whole palette. The choices are Valve Oil's
//! filament library, without the filaments beyond the extruder's `max_temp`.

use super::parts;
use super::{BoxAction, Step};
use crate::data::box_model::{self as model, BoxModel};
use crate::data::filaments::{self, Filament, Picked};
use crate::data::i18n::{self, Language};
use crate::data::qbox::{Slot, EXTERNAL_SLOT};
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::screens::frame::{CONTENT, RAIL};
use crate::screens::{scroll, Action};
use crate::ui::frame::Ui;
use crate::ui::step::{Ring, Step as Draw};
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, CONTROL, SEMIBOLD};

/// What scrolls on the filament page: Same as and In use sideways, and the Brand and Filament pages' choices down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    SameAs,
    InUse,
    List,
}

/// The filament page's choices so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub slot: usize,
    pub picked: Picked,
    /// The type shown while no database filament is picked.
    pub material: String,
    /// The page of choices open over the summary.
    pub step: Option<Step>,
    /// How far Same as, In use, and the open page's choices are scrolled.
    pub same_as_x: f32,
    pub in_use_x: f32,
    pub list_y: f32,
    /// Where the finger went down: what it scrolls and how far that was scrolled then.
    pub drag: Option<(Scroll, f32)>,
    /// Opened from an empty Box slot only to write a spool tag (no Save, Read tag, or Same as).
    pub tag_only: bool,
    /// A tag write started from this page, with its card over it.
    pub tag: Option<super::tag::TagRun>,
}

/// The whole filament library, where a slot's saved filament is found.
fn database<'a>(s: &'a State, b: &BoxModel) -> Option<&'a [Filament]> {
    if b.has_controller {
        s.filament_db.as_deref()
    } else {
        None
    }
}

/// The library's filaments the extruder reaches, which the pickers offer.
fn offered<'a>(s: &'a State, b: &BoxModel) -> Option<&'a [Filament]> {
    database(s, b).map(|db| &db[..s.filament_offered.min(db.len())])
}

/// The palette offered: VO UI's.
fn palette() -> Vec<Color> {
    filaments::PALETTE.iter().map(|(c, _)| Color::hex(*c)).collect()
}

/// A slot holds filament: a Box slot with filament at its inlet, or the external spool with a saved filament.
fn holding(slot: &Slot) -> bool {
    if slot.index == EXTERNAL_SLOT {
        slot.filament_id.is_some()
    } else {
        slot.present
    }
}

/// Same as: the other slots holding a filament this page can pick, in slot order. The tag-only page has none, since
/// a tag write sets a spool and not another slot.
pub(super) fn same_as<'a>(s: &State, b: &'a BoxModel, e: &Edit) -> Vec<&'a Slot> {
    if e.tag_only {
        return Vec::new();
    }
    let db = offered(s, b);
    b.base
        .slots
        .iter()
        .filter(|sl| sl.index != e.slot && holding(sl))
        .filter(|sl| match (db, sl.filament_id.as_ref()) {
            (Some(db), Some(id)) => db.iter().any(|f| &f.id == id),
            _ => false,
        })
        .collect()
}

/// In use: each color the slots holding filament have, the edited slot's included, once in slot order with every
/// slot holding it.
pub(super) fn in_use(b: &BoxModel) -> Vec<(Color, String)> {
    let mut out: Vec<(Color, String)> = Vec::new();
    for sl in b.base.slots.iter().filter(|sl| holding(sl)) {
        let Some(c) = sl.color else { continue };
        match out.iter_mut().find(|(k, _)| *k == c) {
            Some((_, labels)) => {
                labels.push(' ');
                labels.push_str(&sl.label);
            }
            None => out.push((c, sl.label.clone())),
        }
    }
    out
}

/// A color's name: the palette's, translated, `Custom #RRGGBB` for any other, or No color.
pub fn color_text(language: Language, c: Option<Color>) -> String {
    match c {
        None => i18n::text(language, "No color").to_string(),
        Some(c) => match filaments::color_name(c) {
            Some(name) => i18n::text(language, name).to_string(),
            None => match language {
                Language::Hungarian => format!("Egyéni #{}", filaments::hex6(c)),
                Language::English => format!("Custom #{}", filaments::hex6(c)),
                Language::Chinese => format!("自定义 #{}", filaments::hex6(c)),
                Language::Japanese => format!("カスタム #{}", filaments::hex6(c)),
                Language::Russian => format!("Свой #{}", filaments::hex6(c)),
            },
        },
    }
}

impl Edit {
    /// The page as VO UI's dialog opens: the slot's saved filament, vendor, and color, on the summary.
    pub fn open(s: &State, b: &BoxModel, slot: &Slot) -> Edit {
        let (db, offer) = (database(s, b), offered(s, b).unwrap_or_default());
        let filament = match db {
            Some(db) => db.iter().find(|f| Some(&f.id) == slot.filament_id.as_ref()).map(|f| f.id.clone()),
            None => None,
        };
        let material = db
            .and_then(|db| {
                db.iter().find(|f| Some(&f.id) == filament.as_ref()).map(|f| f.kind.clone()).or_else(|| {
                    let family = filaments::families(offer).into_iter().next()?;
                    filaments::types(offer, &family).into_iter().next()
                })
            })
            .unwrap_or_default();
        Edit {
            slot: slot.index,
            picked: Picked { filament, color: slot.color },
            material,
            step: None,
            same_as_x: 0.0,
            in_use_x: 0.0,
            list_y: 0.0,
            drag: None,
            tag_only: false,
            tag: None,
        }
    }

    /// Opened from an empty Box slot to write a spool tag (VO UI's `TagWriteDialog`): the slot's saved filament and
    /// color, as [`Edit::open`], with Save, Read tag, and Same as left off the page.
    pub fn open_tag_write(s: &State, b: &BoxModel, slot: &Slot) -> Edit {
        let mut e = Self::open(s, b, slot);
        e.tag_only = true;
        e
    }

    fn current<'a>(&self, db: &'a [Filament]) -> Option<&'a Filament> {
        db.iter().find(|f| Some(&f.id) == self.picked.filament.as_ref())
    }

    /// The type shown: the picked filament's, else the one chosen.
    fn shown_type(&self, db: &[Filament]) -> String {
        self.current(db).map(|f| f.kind.clone()).unwrap_or_else(|| self.material.clone())
    }

    fn pick(&mut self, f: Option<&Filament>) {
        if let Some(f) = f {
            self.picked.filament = Some(f.id.clone());
            self.material = f.kind.clone();
        }
    }

    pub fn apply(&mut self, s: &State, b: &BoxModel, a: BoxAction) {
        let (db, offer) = (database(s, b), offered(s, b));
        let vendor = db.and_then(|db| self.current(db)).map(|f| f.vendor.clone());
        match a {
            BoxAction::Step(step) => {
                self.step = Some(step);
                self.list_y = 0.0;
                self.in_use_x = 0.0;
            }
            BoxAction::Family(family) => {
                if let Some(offer) = offer {
                    self.pick(filaments::pick_family(offer, &family, vendor.as_deref()));
                    // A family with one type is picked whole; with several, its types show to pick from.
                    if filaments::types(offer, &family).len() <= 1 {
                        self.step = None;
                    }
                }
            }
            BoxAction::Type(kind) => {
                if let Some(offer) = offer {
                    self.pick(filaments::pick_type(offer, &kind, vendor.as_deref()));
                }
                self.step = None;
            }
            BoxAction::Brand(v) => {
                if let Some((db, offer)) = db.zip(offer) {
                    let kind = self.shown_type(db);
                    self.pick(filaments::pick_brand(offer, &kind, &v));
                }
                self.step = None;
            }
            BoxAction::Filament(id) => {
                self.picked.filament = Some(id);
                if let Some(f) = db.and_then(|db| self.current(db)) {
                    self.material = f.kind.clone();
                }
                self.step = None;
            }
            BoxAction::Color(c) => {
                self.picked.color = Some(c);
                self.step = None;
            }
            BoxAction::SameAs(i) => {
                if let Some(sl) = same_as(s, b, self).into_iter().find(|sl| sl.index == i) {
                    self.picked.filament = sl.filament_id.clone();
                    if sl.color.is_some() {
                        self.picked.color = sl.color;
                    }
                    if let Some(f) = db.and_then(|db| self.current(db)) {
                        self.material = f.kind.clone();
                    }
                }
            }
            _ => {}
        }
    }

    /// The scroll offset of `what`.
    fn offset(&self, what: Scroll) -> f32 {
        match what {
            Scroll::SameAs => self.same_as_x,
            Scroll::InUse => self.in_use_x,
            Scroll::List => self.list_y,
        }
    }

    /// A finger went down at (x, y): remembers what it scrolls, if anything.
    pub fn press(&mut self, s: &State, b: &BoxModel, x: f32, y: f32) {
        self.drag = if self.tag.is_some() {
            None
        } else {
            [Scroll::SameAs, Scroll::InUse, Scroll::List]
                .into_iter()
                .find(|what| viewport(s, b, self, *what).is_some_and(|r| r.contains(x, y)))
                .map(|what| (what, self.offset(what)))
        };
    }

    /// A drag from `from` to `to` scrolls only what the press landed in. Returns whether it moved.
    pub fn drag(&mut self, ui: &Ui<Action>, s: &State, b: &BoxModel, from: (f32, f32), to: (f32, f32)) -> bool {
        let Some((what, base)) = self.drag else { return false };
        if self.tag.is_some() || viewport(s, b, self, what).is_none() {
            return false;
        }
        let max = max_scroll(ui, s, b, self, what);
        match what {
            Scroll::SameAs => scroll::pixels(&mut self.same_as_x, base, from.0, to.0, max),
            Scroll::InUse => scroll::pixels(&mut self.in_use_x, base, from.0, to.0, max),
            Scroll::List => scroll::pixels(&mut self.list_y, base, from.1, to.1, max),
        }
    }
}

fn picked_data_name(s: &State, b: &BoxModel, e: &Edit) -> Option<String> {
    let id = e.picked.filament.as_ref();
    database(s, b)?.iter().find(|f| Some(&f.id) == id).map(|f| f.name.clone())
}

fn picked_label(language: Language, name: Option<String>) -> String {
    name.unwrap_or_else(|| i18n::text(language, "Choose a filament").into())
}

/// The picked filament's name, or the owned fallback used by tag-write state.
pub fn picked_name(s: &State, b: &BoxModel, e: &Edit) -> String {
    picked_data_name(s, b, e).unwrap_or_else(|| i18n::text(s.language(), "Choose a filament").into())
}

// ---- layout ---------------------------------------------------------------------------------------------------------

const LABEL: f32 = 16.5; // lh(11.0), a section label's line
const LABEL_GAP: f32 = 6.0;
const CARD_W: f32 = 164.0;
const CARD_H: f32 = 56.0;
const SWATCH_H: f32 = 44.0;
const STRIP_GAP: f32 = 8.0;
/// The strips run from the rail to the panel's edge, past the content's 12 px padding, as the mockup's `-mx-3`.
const STRIP_X: f32 = RAIL;
const STRIP_W: f32 = 800.0 - RAIL;
const LIST_COLS: usize = 4;
const LIST_PAD: f32 = 4.0;

/// Where the strip under the page's first label sits, `h` tall.
fn strip(h: f32) -> Rect {
    Rect::new(STRIP_X, CONTENT.y + LABEL + LABEL_GAP, STRIP_W, h)
}

/// The Brand and Filament pages' list, under their label, with room for the chips' edges at either end.
pub(crate) fn list_viewport() -> Rect {
    let top = CONTENT.y + LABEL + LABEL_GAP - LIST_PAD;
    Rect::new(CONTENT.x, top, CONTENT.w, CONTENT.bottom() + LIST_PAD - top)
}

pub(crate) fn list_limit(n: usize, h: f32) -> f32 {
    scroll::overflow(parts::grid_height(n, LIST_COLS, h) + 2.0 * LIST_PAD, list_viewport().h)
}

/// What `what` scrolls in on the page shown, if it shows.
fn viewport(s: &State, b: &BoxModel, e: &Edit, what: Scroll) -> Option<Rect> {
    match (what, e.step) {
        (Scroll::SameAs, None) => (!same_as(s, b, e).is_empty()).then(|| strip(CARD_H)),
        (Scroll::InUse, Some(Step::Color)) => (!in_use(b).is_empty()).then(|| strip(SWATCH_H)),
        (Scroll::List, Some(Step::Brand | Step::Filament)) => Some(list_viewport()),
        _ => None,
    }
}

/// How far `what` can scroll.
fn max_scroll(ui: &Ui<Action>, s: &State, b: &BoxModel, e: &Edit, what: Scroll) -> f32 {
    match what {
        Scroll::SameAs => {
            let n = same_as(s, b, e).len() as f32;
            scroll::overflow(24.0 + n * CARD_W + (n - 1.0).max(0.0) * STRIP_GAP, STRIP_W)
        }
        Scroll::InUse => {
            let colors = in_use(b);
            let widths: f32 =
                colors.iter().map(|(c, labels)| in_use_width(ui, labels, e.picked.color == Some(*c))).sum();
            scroll::overflow(24.0 + widths + (colors.len() as f32 - 1.0).max(0.0) * STRIP_GAP, STRIP_W)
        }
        Scroll::List => {
            let (options, _, h) = list(ui, s, b, e);
            list_limit(options.len(), h)
        }
    }
}

// ---- drawing --------------------------------------------------------------------------------------------------------

pub fn draw(ui: &mut Ui<Action>, s: &State, b: &BoxModel, e: &Edit) {
    let Some(slot) = b.slot(e.slot) else { return };
    let enabled = model::edit_free(b, slot);
    match e.step {
        None => summary(ui, s, b, e, slot, enabled),
        Some(Step::Material) => material_page(ui, s, b, e, enabled),
        Some(Step::Brand | Step::Filament) => list_page(ui, s, b, e, enabled),
        Some(Step::Color) => color_page(ui, s, b, e, enabled),
    }
}

/// The summary: Same as, the four rows, and Read tag, Write tag, the picked filament, and Save.
fn summary(ui: &mut Ui<Action>, s: &State, b: &BoxModel, e: &Edit, slot: &Slot, enabled: bool) {
    let (top, bottom) = CONTENT.split_bottom(52.0, 10.0);
    bottom_row(ui, s, b, e, slot, bottom, enabled);

    let mut y = top.y;
    let others = same_as(s, b, e);
    if !others.is_empty() {
        widgets::section_label(ui, top.x, y, ui.tr("Same as"));
        y += LABEL + LABEL_GAP;
        let hits = ui.hit_count();
        let db = database(s, b);
        let max = max_scroll(ui, s, b, e, Scroll::SameAs);
        let mut x = CONTENT.x - e.same_as_x.clamp(0.0, max);
        for sl in others {
            let r = Rect::new(x, y, CARD_W, CARD_H);
            x += CARD_W + STRIP_GAP;
            if r.right() < STRIP_X || r.x > 800.0 {
                continue;
            }
            same_as_card(ui, db, e, sl, r, enabled);
        }
        ui.clip_hits(hits, strip(CARD_H));
        y += CARD_H + 4.0 + 12.0;
    }

    let rows = summary_rows(ui, s, b, e);
    let card = Rect::new(top.x, y, top.w, rows.len() as f32 * 52.0);
    widgets::card(ui, card);
    for (i, (step, value)) in rows.into_iter().enumerate() {
        let r = Rect::new(card.x, card.y + i as f32 * 52.0, card.w, 52.0);
        summary_row(ui, r, i == 0, step, value, enabled);
    }
}

/// What a summary row shows.
enum Value {
    /// The family, and the type when it isn't the family's plain one.
    Material(String, Option<String>),
    Text(String),
    Color(Option<Color>, String),
}

fn summary_rows(ui: &Ui<Action>, s: &State, b: &BoxModel, e: &Edit) -> Vec<(Step, Value)> {
    let language = ui.locale();
    let color = (Step::Color, Value::Color(e.picked.color, color_text(language, e.picked.color)));
    match database(s, b).zip(offered(s, b)) {
        Some((db, offer)) => {
            let kind = e.shown_type(db);
            let family = filaments::family_of(&kind).to_string();
            let sub = (kind != family && !kind.is_empty()).then(|| filaments::type_label(offer, &kind, language));
            let current = e.current(db);
            let mut rows = vec![
                (Step::Material, Value::Material(family, sub)),
                (Step::Brand, Value::Text(current.map(|f| f.vendor.clone()).unwrap_or_default())),
            ];
            if let Some(f) = current.filter(|f| filaments::filaments(offer, &kind, Some(&f.vendor)).len() > 1) {
                rows.push((Step::Filament, Value::Text(filaments::product_label(f).to_string())));
            }
            rows.push(color);
            rows
        }
        None => vec![color],
    }
}

/// A summary row: its name, what's picked, and a chevron, opening the step's page.
fn summary_row(ui: &mut Ui<Action>, r: Rect, first: bool, step: Step, value: Value, enabled: bool) {
    let t = ui.theme;
    let (line, ink, ink_3, hover) = (t.line, t.ink, t.ink_3, t.hover_2);
    let action: Action = BoxAction::Step(step).into();
    if enabled && ui.is_pressed(&action) {
        ui.push(Draw::Box { r: r.inset(3.0), radius: 10.0, fill: hover, ring: None });
    }
    if !first {
        ui.push(Draw::Box { r: Rect::new(r.x, r.y, r.w, 1.0), radius: 0.0, fill: line, ring: None });
    }
    let cy = r.center_y() + if first { 0.0 } else { 0.5 };
    let inner = r.inset_xy(16.0, 0.0);
    widgets::section_label(ui, inner.x, cy - LABEL / 2.0, ui.tr(step.name()));
    let chevron = inner.right() - 20.0;
    ui.push(Draw::Icon { icon: Icon::ChevronRight, x: chevron, y: cy - 10.0, size: 20.0, color: ink_3 });
    let x = inner.x + 90.0 + 12.0;
    let room = chevron - 12.0 - x;
    let style = TextStyle::new(17.0, SEMIBOLD);
    let top = cy - lh(17.0) / 2.0;
    match value {
        Value::Material(family, sub) => {
            let w = widgets::text_fit(ui, x, top, lh(17.0), &family, style, ink, room);
            if let Some(sub) = sub {
                let rest = format!("· {sub}");
                widgets::text_fit(ui, x + w + 8.0, top, lh(17.0), &rest, style, ink_3, (room - w - 8.0).max(0.0));
            }
        }
        Value::Text(text) => {
            widgets::text_fit(ui, x, top, lh(17.0), &text, style, ink, room);
        }
        Value::Color(c, name) => {
            let sw = Rect::new(x, cy - 12.0, 24.0, 24.0);
            let ring = Some(Ring::inset(Color::hex_alpha(0xffffff, 0.2), 1.0));
            ui.push(Draw::Box { r: sw, radius: 6.0, fill: c.unwrap_or(Color::TRANSPARENT), ring });
            widgets::text_fit(ui, sw.right() + 8.0, top, lh(17.0), &name, style, ink, (room - 32.0).max(0.0));
        }
    }
    if enabled {
        ui.hit(r, action);
    }
}

/// A Same as card: the slot's spool with its label, the filament without its brand, and the brand under it.
fn same_as_card(ui: &mut Ui<Action>, db: Option<&[Filament]>, e: &Edit, sl: &Slot, r: Rect, enabled: bool) {
    let copied = sl.filament_id == e.picked.filament && sl.color == e.picked.color;
    let kind = if copied { ButtonKind::On } else { ButtonKind::Plain };
    widgets::button(ui, r, kind, Label::new("", 14.0), BoxAction::SameAs(sl.index).into(), enabled);
    parts::slot_spool(ui, r.x + 8.0 + 19.0, r.center_y(), 38.0, sl, false, true);
    let id = sl.filament_id.as_deref().unwrap_or_default();
    let (name, brand) = match db.and_then(|db| db.iter().find(|f| f.id == id)) {
        Some(f) => (filaments::short_name(f).to_string(), f.vendor.clone()),
        None => (String::new(), String::new()),
    };
    let t = ui.theme;
    let ink = if copied { t.accent_ink } else { t.ink };
    let ink = if enabled { ink } else { ink.with_alpha(0.45) };
    let x = r.x + 8.0 + 38.0 + 8.0;
    let w = r.right() - 8.0 - x;
    let top = r.center_y() - (17.5 + 15.0) / 2.0;
    widgets::text_fit(ui, x, top, 17.5, &name, TextStyle::new(14.0, CONTROL), ink, w);
    widgets::text_fit(ui, x, top + 17.5, 15.0, &brand, TextStyle::new(12.0, CONTROL), t.ink_3, w);
}

/// The bottom row: Read tag, Write tag, the picked filament, and Save, or the picked filament and a primary Write
/// tag on an empty slot.
fn bottom_row(ui: &mut Ui<Action>, s: &State, b: &BoxModel, e: &Edit, slot: &Slot, bottom: Rect, enabled: bool) {
    let a = model::slot_actions(b, slot);
    let mut left = bottom.x;
    let primary = if e.tag_only {
        let style = TextStyle::new(16.0, widgets::CONTROL);
        let w = (20.0 + 18.0 + 7.0 + ui.measure(ui.tr("Write tag"), &style) + 20.0).max(160.0);
        let rect = Rect::new(bottom.right() - w, bottom.y, w, 52.0);
        let on = enabled && b.can_write_tag && e.picked.filament.is_some() && e.picked.color.is_some();
        widgets::button(
            ui,
            rect,
            ButtonKind::Primary,
            Label::new(ui.tr("Write tag"), 16.0).icon(Icon::WriteTag, 18.0),
            BoxAction::WriteTag.into(),
            on,
        );
        rect
    } else {
        if slot.index != EXTERNAL_SLOT {
            let style = TextStyle::new(15.0, widgets::CONTROL);
            if a.rfid_needs_unload {
                parts::rfid_hint(ui, b, bottom);
            } else if slot.present {
                let w = 20.0 + 18.0 + 7.0 + ui.measure(ui.tr("Read tag"), &style) + 20.0;
                widgets::button(
                    ui,
                    Rect::new(bottom.x, bottom.y, w, 52.0),
                    ButtonKind::Plain,
                    Label::new(ui.tr("Read tag"), 15.0).icon(Icon::Nfc, 18.0),
                    BoxAction::ReadTag(slot.index).into(),
                    a.rfid,
                );
                left += w + 12.0;
            }
            // Write tag writes the picked filament and color to the spool's tag, after saving them to the slot. It
            // turns the spool, so it waits for the Box, even where the filament can be set.
            if b.can_write_tag {
                let w = 20.0 + 18.0 + 7.0 + ui.measure(ui.tr("Write tag"), &style) + 20.0;
                let on = !b.busy && e.picked.filament.is_some() && e.picked.color.is_some();
                widgets::button(
                    ui,
                    Rect::new(left, bottom.y, w, 52.0),
                    ButtonKind::Plain,
                    Label::new(ui.tr("Write tag"), 15.0).icon(Icon::WriteTag, 18.0),
                    BoxAction::WriteTag.into(),
                    on,
                );
                left += w + 12.0;
            }
        }
        let save = Rect::new(bottom.right() - 140.0, bottom.y, 140.0, 52.0);
        widgets::button(
            ui,
            save,
            ButtonKind::Primary,
            Label::new(ui.tr("Save"), 16.0),
            BoxAction::Save.into(),
            enabled && e.picked.filament.is_some(),
        );
        save
    };
    let name = picked_label(s.language(), picked_data_name(s, b, e));
    let name_style = TextStyle::new(15.0, SEMIBOLD);
    let max_w = primary.x - 12.0 - left - 34.0 - 8.0;
    let fitted = ui.fit(&name, &name_style, max_w.max(0.0));
    let w = ui.measure(&fitted, &name_style);
    let start = if e.tag_only { left } else { primary.x - 12.0 - w - 8.0 - 34.0 };
    let mid = bottom.center_y();
    widgets::spool(ui, start + 17.0, mid, 34.0, e.picked.color, true, false);
    widgets::text(ui, start + 42.0, mid - lh(15.0) / 2.0, lh(15.0), &fitted, name_style, ui.theme.ink);
}

/// The Material page: the families, then the picked family's types when it has several.
fn material_page(ui: &mut Ui<Action>, s: &State, b: &BoxModel, e: &Edit, enabled: bool) {
    let Some((db, offer)) = database(s, b).zip(offered(s, b)) else { return };
    let kind = e.shown_type(db);
    let family = |v: String| -> Action { BoxAction::Family(v).into() };
    let kind_of = |v: String| -> Action { BoxAction::Type(v).into() };
    material_choices(ui, offer, &kind, family, kind_of, enabled);
}

/// The Material page's choices with `kind` picked: the families, then the picked family's types when it has several.
/// Dry's filament picker shows them too.
pub(crate) fn material_choices(
    ui: &mut Ui<Action>,
    offer: &[Filament],
    kind: &str,
    family_act: impl Fn(String) -> Action,
    type_act: impl Fn(String) -> Action,
    enabled: bool,
) {
    let c = CONTENT;
    let family = filaments::family_of(kind).to_string();
    let pairs = |v: Vec<String>| v.into_iter().map(|x| (x.clone(), x)).collect::<Vec<_>>();
    let families = pairs(filaments::families(offer));
    let mut y = c.y;
    widgets::section_label(ui, c.x, y, ui.tr("Material"));
    y += LABEL + LABEL_GAP;
    parts::chip_grid(
        ui,
        Rect::new(c.x, y, c.w, 0.0),
        None,
        6,
        48.0,
        16.0,
        &families,
        Some(&family),
        family_act,
        enabled,
    );
    y += parts::grid_height(families.len(), 6, 48.0) + 12.0;
    let types = filaments::types(offer, &family);
    if types.len() > 1 {
        let label = match ui.locale() {
            Language::Hungarian => format!("{family} típusa"),
            Language::English => format!("{family} type"),
            Language::Chinese => format!("{family} 类型"),
            Language::Japanese => format!("{family} の種類"),
            Language::Russian => format!("Тип {family}"),
        };
        widgets::section_label(ui, c.x, y, &label);
        y += LABEL + LABEL_GAP;
        let options: Vec<(String, String)> =
            types.iter().map(|t| (t.clone(), filaments::type_label(offer, t, ui.locale()))).collect();
        parts::chip_grid(ui, Rect::new(c.x, y, c.w, 0.0), None, 4, 48.0, 16.0, &options, Some(kind), type_act, enabled);
    }
}

/// The open list page's options, its label, and its chips' height: brands or filaments of the type.
fn list(ui: &Ui<Action>, s: &State, b: &BoxModel, e: &Edit) -> (Vec<(String, String)>, String, f32) {
    match database(s, b).zip(offered(s, b)) {
        Some((db, offer)) => list_options(ui, offer, &e.shown_type(db), e.current(db), e.step == Some(Step::Brand)),
        None => (Vec::new(), String::new(), 48.0),
    }
}

/// A list page's options, its label, and its chips' height: the brands making `kind`, or the filaments of it the
/// current filament's brand makes. Dry's filament picker lists them too.
pub(crate) fn list_options(
    ui: &Ui<Action>,
    offer: &[Filament],
    kind: &str,
    current: Option<&Filament>,
    brand: bool,
) -> (Vec<(String, String)>, String, f32) {
    if brand {
        let options = filaments::brands(offer, kind).into_iter().map(|v| (v.clone(), v)).collect();
        // A support names what it supports: PLA Support, or PAHT Support where its family has several.
        let label = filaments::type_label(offer, kind, ui.locale());
        let name = match ui.locale() {
            _ if !filaments::is_support(kind) => kind.to_string(),
            _ if label != ui.tr("Support") => label,
            Language::Hungarian => format!("{} {label}", filaments::family_of(kind)),
            Language::English => format!("{} {label}", filaments::family_of(kind)),
            Language::Chinese => format!("{} {label}", filaments::family_of(kind)),
            Language::Japanese => format!("{} {label}", filaments::family_of(kind)),
            Language::Russian => format!("{label} {}", filaments::family_of(kind)),
        };
        let label = match ui.locale() {
            Language::Hungarian => format!("{name} gyártói"),
            Language::English => format!("{name} brands"),
            Language::Chinese => format!("{name} 品牌"),
            Language::Japanese => format!("{name} のブランド"),
            Language::Russian => format!("Бренды {name}"),
        };
        (options, label, 52.0)
    } else {
        let vendor = current.map(|f| f.vendor.as_str());
        let options = filaments::filaments(offer, kind, vendor)
            .into_iter()
            .map(|f| (f.id.clone(), filaments::product_label(f).to_string()))
            .collect();
        (options, format!("{} {kind}", vendor.unwrap_or_default()), 48.0)
    }
}

/// The Brand or Filament page: every choice four across, scrolling when they don't fit.
fn list_page(ui: &mut Ui<Action>, s: &State, b: &BoxModel, e: &Edit, enabled: bool) {
    let (options, label, h) = list(ui, s, b, e);
    let brand = e.step == Some(Step::Brand);
    let value =
        database(s, b).and_then(|db| e.current(db)).map(|f| if brand { f.vendor.clone() } else { f.id.clone() });
    let make = |v: String| -> Action {
        if brand {
            BoxAction::Brand(v).into()
        } else {
            BoxAction::Filament(v).into()
        }
    };
    list_choices(ui, &options, &label, h, e.list_y, value.as_deref(), make, enabled);
}

/// A list page's choices four across under its label, scrolled down `scroll`, with `value` chosen.
#[allow(clippy::too_many_arguments)]
pub(crate) fn list_choices(
    ui: &mut Ui<Action>,
    options: &[(String, String)],
    label: &str,
    h: f32,
    scroll: f32,
    value: Option<&str>,
    make: impl Fn(String) -> Action,
    enabled: bool,
) {
    let v = list_viewport();
    let scroll = scroll.clamp(0.0, list_limit(options.len(), h));
    let hits = ui.hit_count();
    let grid = Rect::new(v.x, v.y + LIST_PAD - scroll, v.w, 0.0);
    parts::chip_grid(ui, grid, Some(v), LIST_COLS, h, 16.0, options, value, make, enabled);
    scroll::clip(ui, v, hits, RAIL);
    widgets::section_label(ui, CONTENT.x, CONTENT.y, label);
}

/// How wide an In use swatch is: its slots' labels, with the check in front when it's the picked color.
fn in_use_width(ui: &Ui<Action>, labels: &str, on: bool) -> f32 {
    let text = ui.measure(labels, &TextStyle::new(13.0, BOLD)) + if on { 16.0 + 4.0 } else { 0.0 };
    (text + 16.0).max(70.0)
}

/// The Color page: In use as a sideways strip, then the whole palette at once.
fn color_page(ui: &mut Ui<Action>, s: &State, b: &BoxModel, e: &Edit, enabled: bool) {
    let c = CONTENT;
    let mut y = c.y;
    let used = in_use(b);
    if !used.is_empty() {
        widgets::section_label(ui, c.x, y, ui.tr("In use"));
        y += LABEL + LABEL_GAP;
        let hits = ui.hit_count();
        let max = max_scroll(ui, s, b, e, Scroll::InUse);
        let mut x = c.x - e.in_use_x.clamp(0.0, max);
        for (color, labels) in &used {
            let on = e.picked.color == Some(*color);
            let w = in_use_width(ui, labels, on);
            let r = Rect::new(x, y, w, SWATCH_H);
            x += w + STRIP_GAP;
            if r.right() < STRIP_X - 4.0 || r.x > 800.0 {
                continue;
            }
            swatch(ui, r, *color, on, enabled);
            let ink = if color.luma() > 0.5 { Color::hex(0x222222) } else { Color::WHITE };
            let style = TextStyle::new(13.0, BOLD);
            let tw = ui.measure(labels, &style) + if on { 20.0 } else { 0.0 };
            let mut tx = r.center_x() - tw / 2.0;
            if on {
                ui.push(Draw::Icon { icon: Icon::Check, x: tx, y: r.center_y() - 8.0, size: 16.0, color: ink });
                tx += 20.0;
            }
            widgets::text(ui, tx, r.center_y() - lh(13.0) / 2.0, lh(13.0), labels, style, ink);
        }
        ui.clip_hits(hits, strip(SWATCH_H));
        y += SWATCH_H + 4.0 + 12.0;
    }
    let label = format!("{} · {}", ui.tr("Color"), color_text(ui.locale(), e.picked.color));
    widgets::section_label(ui, c.x, y, &label);
    y += LABEL + LABEL_GAP;
    const COLS: usize = 9;
    let gap = 8.0;
    let w = (c.w - gap * (COLS as f32 - 1.0)) / COLS as f32;
    for (i, color) in palette().into_iter().enumerate() {
        let r = Rect::new(c.x + (i % COLS) as f32 * (w + gap), y + (i / COLS) as f32 * (SWATCH_H + gap), w, SWATCH_H);
        let on = e.picked.color == Some(color);
        swatch(ui, r, color, on, enabled);
        if on {
            let ink = if color.luma() > 0.5 { Color::hex(0x222222) } else { Color::WHITE };
            let (x, y) = (r.center_x() - 10.0, r.center_y() - 10.0);
            ui.push(Draw::Icon { icon: Icon::Check, x, y, size: 20.0, color: ink });
        }
    }
}

/// A color to pick, 12 px corners, with the accent ring around it when it's the picked one.
fn swatch(ui: &mut Ui<Action>, r: Rect, color: Color, on: bool, enabled: bool) {
    let t = ui.theme;
    if on {
        ui.push(Draw::Box { r: r.inset(-4.0), radius: 16.0, fill: t.accent, ring: None });
        ui.push(Draw::Box { r: r.inset(-2.0), radius: 14.0, fill: t.page, ring: None });
    }
    let ring = (!on).then(|| Ring::inset(Color::hex_alpha(0xffffff, 0.12), 1.0));
    let fill = if enabled { color } else { color.with_alpha(0.45) };
    ui.push(Draw::Box { r, radius: 12.0, fill, ring });
    if enabled {
        ui.hit(r, BoxAction::Color(color).into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owned_fallback_is_translated() {
        assert_eq!(picked_label(Language::Russian, Some("Settings".into())), "Settings");
        assert_eq!(picked_label(Language::Russian, None), "Выберите филамент");
    }

    #[test]
    fn colors_are_named_or_custom() {
        assert_eq!(color_text(Language::English, Some(Color::hex(0x33373D))), "Charcoal");
        assert_eq!(color_text(Language::Russian, Some(Color::hex(0x33373D))), "Графитовый");
        assert_eq!(color_text(Language::English, Some(Color::hex(0xF2EFE8))), "Custom #F2EFE8");
        assert_eq!(color_text(Language::Chinese, Some(Color::hex(0xF2EFE8))), "自定义 #F2EFE8");
        assert_eq!(color_text(Language::English, None), "No color");
    }
}
