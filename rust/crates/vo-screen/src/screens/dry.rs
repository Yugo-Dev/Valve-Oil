//! Dry, opened from Home's Dry beside Preheat between prints, as VO UI's Dry: a filament from Valve Oil's filament
//! library, which fills in its bed drying temperature and time, either changed with − and +, and Start, which asks
//! for an empty bed before `VO_BED_DRY` homes, lowers the bed, and parks the toolhead. While Klipper does that the page
//! says the printer is getting ready, and once it heats, to put the spools on the bed. The filament rows open the Box
//! slot picker's Material, Brand, and Filament pages. Home shows the running dry, from either client.

use super::frame::CONTENT;
use super::qbox::edit;
use super::qbox::Step;
use super::{scroll, Action};
use crate::data::bed_dry::{self, HOURS, TEMPS};
use crate::data::filaments::{self, Filament};
use crate::data::i18n::Language;
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::step::Step as Draw;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};

/// The − and + steps.
const TEMP_STEP: f64 = 5.0;
const HOURS_STEP: f64 = 1.0;
const GAP: f32 = 12.0;
/// A section label's line, and the gap under it.
const LABEL: f32 = 16.5;
const LABEL_GAP: f32 = 6.0;
const ROW: f32 = 56.0;
const STEPPER: f32 = 64.0;

/// Where the page is: choosing, the printer getting ready, or ready for the spools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Choose,
    Preparing,
    Ready,
}

/// The page's choices: the filament picked, the type shown while none is, the temperature and hours, the picker
/// page open over them, and how far its list is scrolled.
#[derive(Clone, Debug, PartialEq)]
pub struct Dry {
    pub filament: Option<String>,
    pub material: String,
    pub temp: f64,
    pub hours: f64,
    pub step: Option<Step>,
    pub list_y: f32,
    /// The list's scroll where the finger went down on it.
    pub drag: Option<f32>,
    pub phase: Phase,
}

/// What a touch on Dry, or on Home's running dry, asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Open,
    Back,
    Step(Step),
    Family(String),
    Type(String),
    Brand(String),
    Filament(String),
    /// − (false) or + (true) on the temperature.
    Temp(bool),
    /// − (false) or + (true) on the time.
    Hours(bool),
    /// Start, which asks for an empty bed first.
    Start,
    /// The empty bed confirmed: `VO_BED_DRY`.
    Confirm,
    /// Closes the page once the spools are on the bed.
    Done,
    /// Home's Stop while the bed dries.
    Stop,
}

fn act_of(a: Act) -> Action {
    Action::Dry(a)
}

/// The whole library, where the default pick is found.
fn database(s: &State) -> Option<&[Filament]> {
    s.filament_db.as_deref().filter(|db| !db.is_empty())
}

/// The library's filaments the extruder reaches, which the picker offers, as the Box slot picker does.
fn offered(s: &State) -> Option<&[Filament]> {
    database(s).map(|db| &db[..s.filament_offered.min(db.len())]).filter(|o| !o.is_empty())
}

impl Dry {
    /// The page as it opens: the filament at the toolhead, else QIDI PLA Basic, with its drying values.
    pub fn open(s: &State) -> Dry {
        let mut d = Dry {
            filament: None,
            material: String::new(),
            temp: bed_dry::DEFAULT_TEMP,
            hours: bed_dry::DEFAULT_HOURS,
            step: None,
            list_y: 0.0,
            drag: None,
            phase: Phase::Choose,
        };
        d.pick_default(s);
        d
    }

    fn pick_default(&mut self, s: &State) {
        match bed_dry::default_pick(s) {
            Some(f) => self.pick(Some(f)),
            None => {
                self.material = offered(s)
                    .and_then(|offer| {
                        let family = filaments::families(offer).into_iter().next()?;
                        filaments::types(offer, &family).into_iter().next()
                    })
                    .unwrap_or_default()
            }
        }
    }

    /// The library was read: the page opened before it picks its default now.
    pub fn library_read(&mut self, s: &State) {
        if self.filament.is_none() && self.phase == Phase::Choose {
            self.pick_default(s);
        }
    }

    fn current<'a>(&self, db: &'a [Filament]) -> Option<&'a Filament> {
        db.iter().find(|f| Some(&f.id) == self.filament.as_ref())
    }

    /// The type shown: the picked filament's, else the one chosen.
    fn shown_type(&self, db: &[Filament]) -> String {
        self.current(db).map(|f| f.kind.clone()).unwrap_or_else(|| self.material.clone())
    }

    /// Picks a filament and fills in its drying values.
    fn pick(&mut self, f: Option<&Filament>) {
        let Some(f) = f else { return };
        self.filament = Some(f.id.clone());
        self.material = f.kind.clone();
        let (temp, hours) = bed_dry::values(f);
        self.temp = temp.unwrap_or(self.temp);
        self.hours = hours.unwrap_or(self.hours);
    }

    fn apply(&mut self, s: &State, a: Act) {
        let (db, offer) = (database(s), offered(s));
        let vendor = db.and_then(|db| self.current(db)).map(|f| f.vendor.clone());
        match a {
            Act::Step(step) => {
                self.step = Some(step);
                self.list_y = 0.0;
            }
            Act::Family(family) => {
                if let Some(offer) = offer {
                    self.pick(filaments::pick_family(offer, &family, vendor.as_deref()));
                    // A family with one type is picked whole; with several, its types show to pick from.
                    if filaments::types(offer, &family).len() <= 1 {
                        self.step = None;
                    }
                }
            }
            Act::Type(kind) => {
                if let Some(offer) = offer {
                    self.pick(filaments::pick_type(offer, &kind, vendor.as_deref()));
                }
                self.step = None;
            }
            Act::Brand(v) => {
                if let Some((db, offer)) = db.zip(offer) {
                    let kind = self.shown_type(db);
                    self.pick(filaments::pick_brand(offer, &kind, &v));
                }
                self.step = None;
            }
            Act::Filament(id) => {
                if let Some(db) = db {
                    let f = db.iter().find(|f| f.id == id);
                    self.pick(f);
                }
                self.step = None;
            }
            Act::Temp(up) => {
                let (down, up_to) = bed_dry::steps(self.temp, TEMP_STEP, TEMPS);
                if let Some(v) = if up { up_to } else { down } {
                    self.temp = v;
                }
            }
            Act::Hours(up) => {
                let (down, up_to) = bed_dry::steps(self.hours, HOURS_STEP, HOURS);
                if let Some(v) = if up { up_to } else { down } {
                    self.hours = v;
                }
            }
            _ => {}
        }
    }

    /// A finger went down at (x, y): the Brand and Filament lists scroll from there.
    pub fn press(&mut self, x: f32, y: f32) {
        let list = matches!(self.step, Some(Step::Brand | Step::Filament)) && self.phase == Phase::Choose;
        self.drag = (list && edit::list_viewport().contains(x, y)).then_some(self.list_y);
    }

    /// A drag from `from` to `to` scrolls the list the press landed in. Returns whether it moved.
    pub fn drag(&mut self, ui: &Ui<Action>, s: &State, from: (f32, f32), to: (f32, f32)) -> bool {
        let Some(base) = self.drag else { return false };
        let (options, _, h) = list(ui, s, self);
        let max = edit::list_limit(options.len(), h);
        scroll::pixels(&mut self.list_y, base, from.1, to.1, max)
    }
}

/// Carries out a touch on Dry's choices; the app sends Start, Confirm, and Stop.
pub fn act(page: &mut Option<Dry>, s: &State, a: Act) {
    match a {
        Act::Open if bed_dry::offered(&s.printer) => *page = Some(Dry::open(s)),
        Act::Back => match page.as_mut() {
            Some(d) if d.step.is_some() && d.phase == Phase::Choose => d.step = None,
            _ => *page = None,
        },
        Act::Done => *page = None,
        a => {
            if let Some(d) = page.as_mut().filter(|d| d.phase == Phase::Choose) {
                d.apply(s, a);
            }
        }
    }
}

/// The page shows over Home: not while a dry runs that this page didn't start, as Home shows that one.
pub fn shows(s: &State, d: &Dry) -> bool {
    d.phase != Phase::Choose || !bed_dry::drying(&s.printer)
}

/// The time as − and + show it: "12 h", "8.5 h".
fn hours_label(hours: f64, language: Language) -> String {
    let h = bed_dry::hours_text(hours);
    match language {
        Language::Hungarian => format!("{h} ó"),
        Language::English => format!("{h} h"),
        Language::Russian => format!("{h} ч"),
        Language::Chinese => format!("{h} 小时"),
        Language::Japanese => format!("{h} 時間"),
    }
}

pub fn draw(ui: &mut Ui<Action>, s: &State, d: &Dry) {
    match d.phase {
        Phase::Preparing => message(ui, ui.tr("Getting ready…"), false),
        Phase::Ready => message(ui, ui.tr("Put the spools on the bed."), true),
        Phase::Choose => match d.step {
            Some(Step::Material) => material_page(ui, s, d),
            Some(Step::Brand | Step::Filament) => list_page(ui, s, d),
            _ => summary(ui, s, d),
        },
    }
}

/// Getting ready, or the spools' turn with Done.
fn message(ui: &mut Ui<Action>, text: &str, done: bool) {
    let t = ui.theme;
    let c = CONTENT;
    let style = TextStyle::new(22.0, BOLD);
    let block = 40.0 + 16.0 + lh(22.0) + if done { 24.0 + 56.0 } else { 0.0 };
    let top = c.center_y() - block / 2.0;
    ui.push(Draw::Icon { icon: Icon::Droplets, x: c.center_x() - 20.0, y: top, size: 40.0, color: t.accent_ink });
    let fitted = ui.fit(text, &style, c.w);
    let w = ui.measure(&fitted, &style);
    widgets::text(ui, c.center_x() - w / 2.0, top + 56.0, lh(22.0), &fitted, style, t.ink);
    if done {
        let r = Rect::new(c.center_x() - 110.0, top + 56.0 + lh(22.0) + 24.0, 220.0, 56.0);
        let label = Label::new(ui.tr("Done"), 17.0).icon(Icon::Check, 20.0);
        widgets::button(ui, r, ButtonKind::Primary, label, act_of(Act::Done), true);
    }
}

/// The choices: the filament's rows on the left, the temperature and time on the right, and Start under them.
fn summary(ui: &mut Ui<Action>, s: &State, d: &Dry) {
    let c = CONTENT;
    let (top, bottom) = c.split_bottom(56.0, GAP);
    let (left, right) = top.split_left((top.w - GAP) / 2.0, GAP);
    let ready = s.printer.ready();
    if let Some((db, offer)) = database(s).zip(offered(s)) {
        widgets::section_label(ui, left.x, left.y, ui.tr("Filament"));
        let rows = filament_rows(ui, db, offer, d);
        let card = Rect::new(left.x, left.y + LABEL + LABEL_GAP, left.w, rows.len() as f32 * ROW);
        widgets::card(ui, card);
        for (i, (step, value)) in rows.into_iter().enumerate() {
            row(ui, Rect::new(card.x, card.y + i as f32 * ROW, card.w, ROW), i == 0, step, value);
        }
    }
    let mut y = right.y;
    let (down, up) = bed_dry::steps(d.temp, TEMP_STEP, TEMPS);
    widgets::section_label(ui, right.x, y, ui.tr("Temperature"));
    y += LABEL + LABEL_GAP;
    let temp = format!("{:.0} °C", d.temp);
    stepper(ui, Rect::new(right.x, y, right.w, STEPPER), &temp, (down.is_some(), up.is_some()), Act::Temp);
    y += STEPPER + 16.0;
    let (down, up) = bed_dry::steps(d.hours, HOURS_STEP, HOURS);
    widgets::section_label(ui, right.x, y, ui.tr("Time"));
    y += LABEL + LABEL_GAP;
    let hours = hours_label(d.hours, ui.locale());
    stepper(ui, Rect::new(right.x, y, right.w, STEPPER), &hours, (down.is_some(), up.is_some()), Act::Hours);

    let start = Rect::new(bottom.right() - 220.0, bottom.y, 220.0, bottom.h);
    let label = Label::new(ui.locale().select("Start", "Начать"), 17.0).icon(Icon::Play, 20.0);
    widgets::button(ui, start, ButtonKind::Primary, label, act_of(Act::Start), ready);
    // The filament picked, in full, beside Start.
    if let Some(f) = database(s).and_then(|db| d.current(db)) {
        let style = TextStyle::new(16.0, SEMIBOLD);
        let top = bottom.center_y() - lh(16.0) / 2.0;
        widgets::text_fit(ui, bottom.x, top, lh(16.0), &f.name, style, ui.theme.ink_2, start.x - GAP - bottom.x);
    }
}

/// What a filament row shows.
enum Value {
    /// The family, and the type when it isn't the family's plain one.
    Material(String, Option<String>),
    Text(String),
}

/// Material, Brand, and Filament when the brand makes several of the type, as the Box slot picker's summary has them.
fn filament_rows(ui: &Ui<Action>, db: &[Filament], offer: &[Filament], d: &Dry) -> Vec<(Step, Value)> {
    let kind = d.shown_type(db);
    let family = filaments::family_of(&kind).to_string();
    let sub = (kind != family && !kind.is_empty()).then(|| filaments::type_label(offer, &kind, ui.locale()));
    let current = d.current(db);
    let mut rows = vec![
        (Step::Material, Value::Material(family, sub)),
        (Step::Brand, Value::Text(current.map(|f| f.vendor.clone()).unwrap_or_default())),
    ];
    if let Some(f) = current.filter(|f| filaments::filaments(offer, &kind, Some(&f.vendor)).len() > 1) {
        rows.push((Step::Filament, Value::Text(filaments::product_label(f).to_string())));
    }
    rows
}

/// A filament row: its name, what's picked, and a chevron, opening the step's page.
fn row(ui: &mut Ui<Action>, r: Rect, first: bool, step: Step, value: Value) {
    let t = ui.theme;
    let (line, ink, ink_3, hover) = (t.line, t.ink, t.ink_3, t.hover_2);
    let action = act_of(Act::Step(step));
    if ui.is_pressed(&action) {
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
    }
    ui.hit(r, action);
}

/// − value + across `r`.
fn stepper(ui: &mut Ui<Action>, r: Rect, value: &str, on: (bool, bool), make: fn(bool) -> Act) {
    let t = ui.theme;
    let minus = Rect::new(r.x, r.y, r.h, r.h);
    let plus = Rect::new(r.right() - r.h, r.y, r.h, r.h);
    let field = Rect::new(minus.right() + 8.0, r.y, plus.x - 8.0 - minus.right() - 8.0, r.h);
    let blank = ui.tr("");
    widgets::button(
        ui,
        minus,
        ButtonKind::Plain,
        Label::new(blank, 22.0).icon(Icon::Minus, 24.0),
        act_of(make(false)),
        on.0,
    );
    ui.push(Draw::Box { r: field, radius: 12.0, fill: t.inset, ring: None });
    let style = TextStyle::new(26.0, BOLD);
    let w = ui.measure(value, &style);
    widgets::text(ui, field.center_x() - w / 2.0, field.center_y() - lh(26.0) / 2.0, lh(26.0), value, style, t.ink);
    widgets::button(
        ui,
        plus,
        ButtonKind::Plain,
        Label::new(blank, 22.0).icon(Icon::Plus, 24.0),
        act_of(make(true)),
        on.1,
    );
}

fn material_page(ui: &mut Ui<Action>, s: &State, d: &Dry) {
    let Some((db, offer)) = database(s).zip(offered(s)) else { return };
    let kind = d.shown_type(db);
    let family = |v: String| act_of(Act::Family(v));
    let kind_of = |v: String| act_of(Act::Type(v));
    edit::material_choices(ui, offer, &kind, family, kind_of, true);
}

/// The open list's options, label, and chips' height.
fn list(ui: &Ui<Action>, s: &State, d: &Dry) -> (Vec<(String, String)>, String, f32) {
    match database(s).zip(offered(s)) {
        Some((db, offer)) => {
            edit::list_options(ui, offer, &d.shown_type(db), d.current(db), d.step == Some(Step::Brand))
        }
        None => (Vec::new(), String::new(), 48.0),
    }
}

fn list_page(ui: &mut Ui<Action>, s: &State, d: &Dry) {
    let (options, label, h) = list(ui, s, d);
    let brand = d.step == Some(Step::Brand);
    let value = database(s).and_then(|db| d.current(db)).map(|f| if brand { f.vendor.clone() } else { f.id.clone() });
    let make = |v: String| if brand { act_of(Act::Brand(v)) } else { act_of(Act::Filament(v)) };
    edit::list_choices(ui, &options, &label, h, d.list_y, value.as_deref(), make, true);
}

/// The page from a fixture's `view.dry`: `{}` as it opens, with `filament`, `temp`, `hours`, `step` (`material`,
/// `brand`, `filament`), and `phase` (`preparing`, `ready`).
pub fn from_fixture(v: &serde_json::Value, s: &State) -> Option<Dry> {
    if !v.is_object() {
        return None;
    }
    let mut d = Dry::open(s);
    if let Some(id) = v["filament"].as_str() {
        d.apply(s, Act::Filament(id.to_string()));
    }
    d.temp = v["temp"].as_f64().unwrap_or(d.temp);
    d.hours = v["hours"].as_f64().unwrap_or(d.hours);
    d.step = match v["step"].as_str() {
        Some("material") => Some(Step::Material),
        Some("brand") => Some(Step::Brand),
        Some("filament") => Some(Step::Filament),
        _ => None,
    };
    d.phase = match v["phase"].as_str() {
        Some("preparing") => Phase::Preparing,
        Some("ready") => Phase::Ready,
        _ => Phase::Choose,
    };
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn fixture(name: &str) -> State {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        crate::fixture::load(&path).unwrap().0
    }

    fn picked(d: &Dry) -> (Option<&str>, f64, f64) {
        (d.filament.as_deref(), d.temp, d.hours)
    }

    #[test]
    fn the_default_pick_is_the_toolheads_filament_then_qidi_pla_basic_then_the_first() {
        let s = fixture("dry.json");
        assert_eq!(picked(&Dry::open(&s)), (Some("QFG03"), 65.0, 12.0), "QIDI PETG Tough is at the toolhead");
        let mut s = fixture("dry.json");
        s.printer.merge(&serde_json::json!({"save_variables": {"variables": {"slot_sync": "slot-1"}}}));
        s.printer
            .merge(&serde_json::json!({"filament_switch_sensor filament_switch_sensor": {"filament_detected": false}}));
        assert_eq!(picked(&Dry::open(&s)), (Some("QFA00"), 50.0, 12.0), "nothing loaded: QIDI PLA Basic");
        let mut db = s.filament_db.take().unwrap();
        db.retain(|f| f.id != "QFA00");
        let first = db[0].id.clone();
        s.set_filament_db(Some(db));
        assert_eq!(Dry::open(&s).filament, Some(first), "without it, the library's first");
        s.set_filament_db(None);
        assert_eq!(picked(&Dry::open(&s)), (None, 50.0, 12.0), "no library: 50 °C for 12 h");
    }

    #[test]
    fn picking_a_filament_fills_in_its_values_and_steps_change_them() {
        let s = fixture("dry.json");
        let mut page = None;
        act(&mut page, &s, Act::Open);
        act(&mut page, &s, Act::Family("TPU".into()));
        let d = page.as_ref().unwrap();
        assert_eq!((d.material.as_str(), d.temp, d.hours), ("TPU", 50.0, 16.0));
        act(&mut page, &s, Act::Filament("QFA05".into()));
        assert_eq!(picked(page.as_ref().unwrap()), (Some("QFA05"), 50.0, 12.0), "QIDI PLA Silk");
        for _ in 0..6 {
            act(&mut page, &s, Act::Hours(true));
        }
        act(&mut page, &s, Act::Temp(false));
        assert_eq!(picked(page.as_ref().unwrap()), (Some("QFA05"), 45.0, 18.0));
        for _ in 0..30 {
            act(&mut page, &s, Act::Hours(true));
            act(&mut page, &s, Act::Temp(true));
        }
        assert_eq!(picked(page.as_ref().unwrap()), (Some("QFA05"), 100.0, 24.0), "kept in range");
        let d = page.as_ref().unwrap();
        assert_eq!(crate::data::commands::bed_dry(d.temp, d.hours).params["script"], "VO_BED_DRY TEMP=100 HOURS=24");
    }

    #[test]
    fn the_picker_leaves_out_filaments_the_nozzle_cant_reach() {
        let mut s = fixture("dry.json");
        s.printer.set_settings(&serde_json::json!({"extruder": {"max_temp": 300}}));
        s.offer_filaments();
        let mut page = None;
        act(&mut page, &s, Act::Open);
        act(&mut page, &s, Act::Family("PPS".into()));
        assert_ne!(page.as_ref().unwrap().material, "PPS-CF", "QIDI PPS-CF needs 350 °C");
    }

    #[test]
    fn back_closes_a_picker_page_then_dry() {
        let s = fixture("dry.json");
        let mut page = None;
        act(&mut page, &s, Act::Open);
        act(&mut page, &s, Act::Step(Step::Brand));
        act(&mut page, &s, Act::Back);
        assert_eq!(page.as_ref().map(|d| d.step), Some(None));
        act(&mut page, &s, Act::Back);
        assert!(page.is_none());
    }
}
