//! The Box tab (mockups `box`, approved 2026-12-06, the `box-slot-edit` pages, and `box-heat`, `box-heating`): each
//! Box's slots and the selected slot's filament and actions, setting a slot's filament and color from a summary with a
//! page per choice, and the Box heater's Heat with its optional time. Everything does what VO UI's Box card does (`components/home-deck/BoxDeck.tsx`, `components/box/*`), with its
//! commands and guards. Use QIDI Box, which every later print follows, sits in the top bar over the slots.
//!
//! The Box tab's own state (which Box, which slot, and a page over the slots) lives in [`BoxView`], part of the
//! screens' `View`; [`act`] carries out a [`BoxAction`] and returns what the app sends.

mod backups;
pub(crate) mod edit;
mod heater;
mod parts;
mod slots;
pub mod spool;
pub mod tag;

use super::{Action, Tab, View};
use crate::data::box_model::{self as model, cmd, BoxModel};
use crate::data::commands::{self, Call};
use crate::data::filaments;
use crate::data::qbox::{self, EXTERNAL_SLOT};
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::toggle;
use crate::ui::widgets::{self, lh, SEMIBOLD};
use serde_json::Value;

pub use backups::Editor as BackupEditor;
pub use edit::Edit;
use heater::Heat;
pub use heater::{HeaterSetup, TurnOff};

/// What the Box tab shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BoxView {
    /// The Box chosen in the tabs (1-based); None follows the selected slot.
    pub unit: Option<usize>,
    /// The slot the operator picked; None follows the loaded slot.
    pub selected: Option<usize>,
    pub page: Page,
}

/// The slots, or a page over them with a back button.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Page {
    #[default]
    Slots,
    Edit(Edit),
    /// A slot's ordered backups.
    Backup(BackupEditor),
    Heater(HeaterSetup),
    /// A slot's Spoolman spool.
    Spool(spool::SpoolPage),
}

/// A page of choices the filament page's summary opens. Picking one returns to the summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Material,
    Brand,
    Filament,
    Color,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Step::Material => "Material",
            Step::Brand => "Brand",
            Step::Filament => "Filament",
            Step::Color => "Color",
        }
    }
}

/// What a touch on the Box tab asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum BoxAction {
    /// Open the Box tab on a slot's Box with the slot selected, or on Box 1 (Home's Loaded card and Box strip).
    Open(Option<usize>),
    Unit(usize),
    Select(usize),
    Load(usize),
    Unload(usize),
    /// Out of the Box altogether, from the toolhead or the slot.
    Eject(usize),
    /// Clear a slot's Tangled mark.
    ClearTangled(usize),
    Cut,
    ReadTag(usize),
    Retry,
    StopFlow,
    /// The slot's filament page.
    Edit(usize),
    /// The filament page opened from an empty Box slot only to write a spool tag.
    OpenTagWrite(usize),
    /// Edit a source slot's ordered replacements.
    Backups(usize),
    BackupAdd(usize),
    BackupRemove(usize),
    BackupSave,
    /// Box N's heater page.
    Heater(usize),
    /// Use QIDI Box on or off, for every later print.
    UseBox(bool),
    Back,
    // The filament page.
    /// Open a page of choices from the summary.
    Step(Step),
    /// A material family, such as PLA, and its first type.
    Family(String),
    /// A type in the family, such as PLA-CF.
    Type(String),
    Brand(String),
    Filament(String),
    Color(Color),
    /// Same as: another slot's filament and color.
    SameAs(usize),
    Save,
    /// Open the tag card to pick the tag's format, or after a write, write again in the same format.
    WriteTag,
    /// The tag card's format.
    TagFormat(crate::data::box_model::TagFormat),
    /// The tag card's Write: save, then write the picked filament and color to the spool's tag.
    TagStart,
    /// Close the tag card (the write carries on), or before a write, go back to the filament page.
    TagClose,
    /// Back to the filament page after a failed write, to try again.
    TagAgain,
    // The heater page.
    HeatTo(u32),
    TurnOff(TurnOff),
    /// Heat as chosen: start, change the target, or set or clear the time.
    StartHeat,
    HeatOff,
    /// A slot's Spoolman spool page (Home's Loaded card and the slot's spool button).
    OpenSpool(usize),
    /// On the spool page.
    Spool(spool::SpoolAct),
}

impl From<BoxAction> for Action {
    fn from(a: BoxAction) -> Action {
        Action::Box(a)
    }
}

/// What carrying out an action needs from the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Send(Call),
    /// Read the Box heaters' configured limits (`configfile.settings`).
    HeaterSettings,
    /// The tag write's command, whose reply ends the write.
    TagWrite(Call),
    /// Read the tag format last written (`box.tag_format`), which the tag card starts on.
    ReadTagFormat,
    /// Keep the tag format just written, here and in Moonraker's database for VO UI and the next write.
    SaveTagFormat(crate::data::box_model::TagFormat),
    /// Read Spoolman's list and Fluidd's Spoolman settings for the spool page, and the slots' spools.
    SpoolPage,
    /// Read the slots' spools again.
    SpoolRows,
    /// Set the filament left on a spool, in grams.
    SpoolWeight(u64, u32),
    /// Sort the spool list this way, and save it as VO UI does.
    Sort(crate::data::spoolman::SortOrder),
}

fn gcode(script: String) -> Effect {
    Effect::Send(Call::gcode(script))
}

/// The slot shown in the panel: the one picked when it's on the Box shown, else Valve Oil's stranded slot, the loaded
/// slot, the first with filament, or the first (BoxDeck's fallback, per Box).
pub fn selected(b: &BoxModel, v: &BoxView) -> Option<usize> {
    let unit = unit(b, v);
    let on_unit = |i: usize| i == EXTERNAL_SLOT || (i / 4 + 1 == unit);
    if let Some(s) = v.selected.filter(|s| b.slot(*s).is_some() && on_unit(*s)) {
        return Some(s);
    }
    if b.base.box_count == 0 {
        return b.slot(EXTERNAL_SLOT).map(|s| s.index);
    }
    let in_unit = |i: &usize| *i != EXTERNAL_SLOT && i / 4 + 1 == unit;
    b.stranded_slot
        .filter(in_unit)
        .or(b.base.loaded.filter(in_unit))
        .or_else(|| b.base.slots.iter().map(|s| s.index).find(|i| in_unit(i) && b.slot(*i).is_some_and(|s| s.present)))
        .or_else(|| b.base.slots.iter().map(|s| s.index).find(in_unit))
}

/// The Box shown: the one chosen, else the selected or loaded slot's, else Box 1.
pub fn unit(b: &BoxModel, v: &BoxView) -> usize {
    let count = b.base.box_count.max(1);
    let of = |i: usize| (i != EXTERNAL_SLOT).then_some(i / 4 + 1);
    v.unit.or_else(|| v.selected.and_then(of)).or_else(|| b.base.loaded.and_then(of)).unwrap_or(1).clamp(1, count)
}

/// Draw scrolling pages under the rail and top bar.
pub fn under_frame(v: &BoxView) -> bool {
    matches!(v.page, Page::Edit(_) | Page::Spool(_) | Page::Backup(_))
}

/// Draws the Box tab.
pub fn draw(ui: &mut Ui<Action>, s: &State, v: &BoxView) {
    let b = model::derive(s);
    match &v.page {
        Page::Edit(e) if b.slot(e.slot).is_some() => edit::draw(ui, s, &b, e),
        Page::Heater(h) if b.climate(h.number).is_some_and(|c| c.heater.is_some()) => heater::draw(ui, s, &b, h),
        Page::Spool(p) if s.spoolman => spool::draw(ui, s, p),
        Page::Backup(editor) => {
            let current = b.ready && backups::source(&s.printer, editor.source).as_ref() == Some(&editor.original);
            backups::draw(ui, &b, editor, current);
        }
        _ => slots::draw(ui, s, &b, v),
    }
}

/// What the Box tab draws over the frame: a tag write's card over the filament page.
pub fn over(ui: &mut Ui<Action>, s: &State, v: &BoxView) {
    if let Page::Spool(p) = &v.page {
        if s.spoolman {
            spool::over(ui, s, p);
        }
    }
    if let Page::Edit(e) = &v.page {
        if let Some(run) = &e.tag {
            let b = model::derive(s);
            if b.slot(e.slot).is_some() {
                tag::draw(ui, &s.printer, run, !b.busy && b.can_write_tag, s.tag_format);
            }
        }
    }
}

/// The top bar's title and back button over a page, or None on the slots.
pub fn title(v: &BoxView, language: crate::data::i18n::Language) -> Option<String> {
    match &v.page {
        Page::Slots => None,
        Page::Edit(Edit { slot, step: Some(step), .. }) => Some(format!(
            "{} · {}",
            crate::data::qbox::slot_label(*slot),
            crate::data::i18n::text(language, step.name())
        )),
        Page::Edit(e) if e.tag_only => Some(match language {
            crate::data::i18n::Language::Hungarian => {
                format!("Címkeírás · Box {} · {}", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::English => {
                format!("Write tag · Box {} · {}", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::Chinese => {
                format!("写入标签 · Box {} · {}", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::Japanese => {
                format!("タグに書き込む · Box {} · {}", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::Russian => {
                format!("Запись метки · Box {} · {}", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
        }),
        Page::Edit(e) if e.slot == EXTERNAL_SLOT => {
            Some(crate::data::i18n::text(language, "External spool filament").into())
        }
        Page::Edit(e) => Some(match language {
            crate::data::i18n::Language::Hungarian => {
                format!("Box {} · {} szál", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::English => {
                format!("Box {} · {} filament", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::Chinese => {
                format!("Box {} · {} 耗材", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::Japanese => {
                format!("Box {} · {} のフィラメント", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
            crate::data::i18n::Language::Russian => {
                format!("Box {} · филамент {}", e.slot / 4 + 1, crate::data::qbox::slot_label(e.slot))
            }
        }),
        Page::Heater(h) => Some(match language {
            crate::data::i18n::Language::Hungarian => format!("Box {} fűtése", h.number),
            crate::data::i18n::Language::English => format!("Box {} heater", h.number),
            crate::data::i18n::Language::Chinese => format!("Box {} 加热器", h.number),
            crate::data::i18n::Language::Japanese => format!("Box {} ヒーター", h.number),
            crate::data::i18n::Language::Russian => format!("Нагрев Box {}", h.number),
        }),
        Page::Spool(p) => Some(spool::title(p.slot, language)),
        Page::Backup(_) => Some(crate::data::i18n::text(language, "Backups").into()),
    }
}

/// The button a Box page puts in the top bar: the spool page's search, while its list shows.
pub fn bar_action(s: &State, v: &BoxView) -> Option<Action> {
    match &v.page {
        Page::Spool(p) if s.spoolman && p.keys.is_none() && spool::available(s) > 0 => {
            Some(BoxAction::Spool(spool::SpoolAct::Search).into())
        }
        _ => None,
    }
}

const SWITCH_LABEL: &str = "Use QIDI Box";
const SWITCH_STYLE: TextStyle = TextStyle::new(15.0, SEMIBOLD);

/// Use QIDI Box in the top bar, (on, changeable), shown with a Box attached. It can't be changed while Klipper isn't
/// ready or a print is running or paused, as VO UI's Box card.
pub fn use_box_switch(s: &State) -> Option<(bool, bool)> {
    let p = &s.printer;
    if qbox::derive(p).box_count == 0 {
        return None;
    }
    let ready = s.connected && p.ready();
    let printing = matches!(p.text("print_stats", "state"), "printing" | "paused");
    Some((qbox::box_enabled(p), ready && !printing))
}

/// How wide Use QIDI Box is in the top bar.
pub fn switch_width(ui: &Ui<Action>) -> f32 {
    ui.measure(ui.tr(SWITCH_LABEL), &SWITCH_STYLE) + 10.0 + toggle::WIDTH
}

/// Draws Use QIDI Box in the top bar, ending at `right` and centred on `mid`; the label and the switch are one target.
pub fn draw_switch(ui: &mut Ui<Action>, right: f32, mid: f32, on: bool, enabled: bool) {
    let w = switch_width(ui);
    let x = right - w;
    let ink = if enabled { ui.theme.ink } else { ui.theme.ink_3 };
    widgets::text(ui, x, mid - lh(15.0) / 2.0, lh(15.0), ui.tr(SWITCH_LABEL), SWITCH_STYLE, ink);
    let target = Rect::new(x - 8.0, mid - 22.0, w + 16.0, 44.0);
    let tx = right - toggle::WIDTH;
    toggle::toggle(ui, tx, mid - toggle::HEIGHT / 2.0, on, target, BoxAction::UseBox(!on).into(), enabled);
}

/// What opening the Box tab needs: the heaters' limits, once Klipper has said what they are, and the slots' spools
/// read again, since Spoolman may have changed them.
pub fn on_show(s: &State) -> Vec<Effect> {
    let has_heater = s.printer.objects.iter().any(|o| o.starts_with("heater_generic heater_box"));
    let known = s.printer.settings.keys().any(|k| k.starts_with("heater_generic heater_box"));
    let mut out = Vec::new();
    if has_heater && !known {
        out.push(Effect::HeaterSettings);
    }
    if s.spoolman {
        out.push(Effect::SpoolRows);
    }
    out
}

/// Keeps the Box heaters' sections of `configfile.settings`.
pub fn take_settings(s: &mut State, result: &Value) {
    if let Some(settings) = result["status"]["configfile"]["settings"].as_object() {
        for (k, v) in settings {
            if k.starts_with("heater_generic heater_box") {
                s.printer.settings.insert(k.clone(), v.clone());
            }
        }
    }
}

/// Carries out a Box action: changes what's shown and returns what to send, as VO UI sends it.
pub fn act(view: &mut View, s: &mut State, a: BoxAction) -> Vec<Effect> {
    let b = model::derive(s);
    let v = &mut view.qbox;
    let slot_of = |i: usize| b.slot(i).cloned();
    match a {
        BoxAction::Open(slot) => {
            view.tab = Tab::Box;
            view.dialog = None;
            v.page = Page::Slots;
            // On the slot's Box, or Box 1, the one Home's strip shows.
            v.selected = slot.or(v.selected);
            v.unit = Some(slot.filter(|i| *i != EXTERNAL_SLOT).map_or(1, |i| i / 4 + 1));
            return on_show(s);
        }
        BoxAction::Unit(n) => {
            v.unit = Some(n);
            v.selected = None;
        }
        BoxAction::Select(i) => v.selected = Some(i),
        BoxAction::UseBox(on) => {
            if matches!(use_box_switch(s), Some((_, true))) {
                return vec![Effect::Send(commands::use_box(on))];
            }
        }
        BoxAction::Load(i) => {
            if slot_of(i).is_some_and(|sl| model::slot_actions(&b, &sl).load) {
                return vec![gcode(cmd::load(&b, i))];
            }
        }
        BoxAction::Unload(i) => {
            if slot_of(i).is_some_and(|sl| model::slot_actions(&b, &sl).unload) {
                return vec![gcode(cmd::unload(&b, i))];
            }
        }
        BoxAction::Eject(i) => {
            if slot_of(i).is_some_and(|sl| model::slot_actions(&b, &sl).eject) {
                return vec![gcode(cmd::eject(&b, i))];
            }
        }
        BoxAction::ClearTangled(i) => {
            if slot_of(i).is_some_and(|sl| model::slot_actions(&b, &sl).clear_tangled) {
                return vec![gcode(cmd::clear_tangled(i))];
            }
        }
        BoxAction::Cut => {
            if b.can_cut && !b.mapping_locked {
                return vec![gcode(cmd::cut())];
            }
        }
        BoxAction::ReadTag(i) => {
            if slot_of(i).is_some_and(|sl| model::slot_actions(&b, &sl).rfid) {
                // From the filament page, reading the tag closes it, as VO UI's dialog does.
                v.page = Page::Slots;
                return vec![gcode(cmd::rfid(&b, i))];
            }
        }
        BoxAction::Retry if b.ready => return vec![gcode(cmd::retry())],
        BoxAction::StopFlow if b.ready => return vec![gcode(cmd::stop())],
        BoxAction::Retry | BoxAction::StopFlow => {}
        BoxAction::Edit(i) => {
            if let Some(sl) = slot_of(i).filter(|sl| model::slot_actions(&b, sl).edit) {
                v.selected = Some(i);
                v.page = Page::Edit(Edit::open(s, &b, &sl));
            }
        }
        BoxAction::Backups(i) => {
            if let Some(editor) = backups::open(&s.printer, i) {
                v.selected = Some(i);
                v.page = Page::Backup(editor);
            }
        }
        BoxAction::OpenTagWrite(i) => {
            if let Some(sl) = slot_of(i).filter(|sl| !sl.present && model::slot_actions(&b, sl).write_tag) {
                v.selected = Some(i);
                v.page = Page::Edit(Edit::open_tag_write(s, &b, &sl));
            }
        }
        BoxAction::Heater(n) => {
            if b.ready && b.climate(n).is_some_and(|c| c.heater.is_some()) {
                v.page = Page::Heater(HeaterSetup::open(s, &b, n));
                return on_show(s);
            }
        }
        BoxAction::WriteTag => {
            let Page::Edit(e) = &mut v.page else { return Vec::new() };
            if e.picked.filament.is_none() || e.picked.color.is_none() || b.busy || !b.can_write_tag {
                return Vec::new();
            }
            match e.tag.as_ref().map(|r| &r.phase) {
                // Write again: the same format, at once.
                Some(tag::Phase::Done) => {
                    let format = e.tag.as_ref().and_then(|r| r.format).unwrap_or(s.tag_format);
                    return start_tag_write(s, &b, e, format);
                }
                Some(_) => return Vec::new(),
                None => {}
            }
            let Some(color) = e.picked.color else { return Vec::new() };
            e.tag = Some(tag::TagRun {
                slot: e.slot,
                after: 0,
                filament: edit::picked_name(s, &b, e),
                color,
                turns: tag::turns(&s.printer, e.slot),
                format: None,
                phase: tag::Phase::Ready,
            });
            return vec![Effect::ReadTagFormat];
        }
        BoxAction::TagFormat(f) => {
            if let Page::Edit(e) = &mut v.page {
                if let Some(run) = e.tag.as_mut().filter(|r| r.phase == tag::Phase::Ready) {
                    run.format = Some(f);
                }
            }
        }
        BoxAction::TagStart => {
            let Page::Edit(e) = &mut v.page else { return Vec::new() };
            let Some(format) = e.tag.as_ref().filter(|r| r.phase == tag::Phase::Ready).map(|r| r.format(s.tag_format))
            else {
                return Vec::new();
            };
            if b.busy || !b.can_write_tag {
                return Vec::new();
            }
            return start_tag_write(s, &b, e, format);
        }
        BoxAction::TagClose => {
            if let Page::Edit(e) = &mut v.page {
                match e.tag.as_ref().map(|r| &r.phase) {
                    Some(tag::Phase::Ready) => e.tag = None,
                    Some(_) => v.page = Page::Slots,
                    None => {}
                }
            }
        }
        BoxAction::TagAgain => {
            if let Page::Edit(e) = &mut v.page {
                if e.tag.as_ref().is_some_and(|r| r.phase != tag::Phase::Running) {
                    e.tag = None;
                }
            }
        }
        BoxAction::Back => match &mut v.page {
            Page::Edit(e) if e.step.is_some() => e.step = None,
            Page::Spool(p) if p.covered() => {
                p.back();
            }
            _ => v.page = Page::Slots,
        },
        BoxAction::OpenSpool(i) => {
            if s.spoolman && slot_of(i).is_some() {
                view.tab = Tab::Box;
                view.dialog = None;
                v.selected = Some(i);
                v.unit = (i != EXTERNAL_SLOT).then_some(i / 4 + 1).or(v.unit);
                v.page = Page::Spool(spool::SpoolPage::open(s, i));
                return vec![Effect::SpoolPage];
            }
        }
        BoxAction::Spool(a) => return spool::act(&mut v.page, s, a),
        BoxAction::Save => {
            if let Page::Edit(e) = &v.page {
                let Some(sl) = slot_of(e.slot) else { return Vec::new() };
                if !model::edit_free(&b, &sl) || e.tag_only || e.picked.filament.is_none() {
                    return Vec::new();
                }
                if !b.has_controller || s.filament_db.is_none() {
                    return Vec::new();
                }
                let script = filaments::save_script(&sl, &e.picked);
                v.page = Page::Slots;
                return script.map(gcode).into_iter().collect();
            }
        }
        BoxAction::BackupAdd(slot) => {
            if let Page::Backup(editor) = &mut v.page {
                if backups::source(&s.printer, editor.source).is_some() {
                    editor.add(slot);
                }
            }
        }
        BoxAction::BackupRemove(slot) => {
            if let Page::Backup(editor) = &mut v.page {
                editor.remove(slot);
            }
        }
        BoxAction::BackupSave => {
            let Page::Backup(editor) = &v.page else { return Vec::new() };
            if !b.ready
                || !editor.can_save()
                || backups::source(&s.printer, editor.source).as_ref() != Some(&editor.original)
            {
                return Vec::new();
            }
            let order = if editor.order.is_empty() {
                "clear".into()
            } else {
                editor.order.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
            };
            let source = editor.source;
            v.page = Page::Slots;
            return vec![gcode(format!("VO_BOX_BACKUPS SLOT={source} ORDER={order}"))];
        }
        a @ (BoxAction::Step(_)
        | BoxAction::Family(_)
        | BoxAction::Type(_)
        | BoxAction::Brand(_)
        | BoxAction::Filament(_)
        | BoxAction::Color(_)
        | BoxAction::SameAs(_)) => {
            if let Page::Edit(e) = &mut v.page {
                if b.slot(e.slot).is_some_and(|sl| model::edit_free(&b, sl)) {
                    e.apply(s, &b, a);
                }
            }
        }
        a @ (BoxAction::HeatTo(_) | BoxAction::TurnOff(_)) => {
            if let Page::Heater(h) = &mut v.page {
                h.apply(a);
            }
        }
        BoxAction::StartHeat => {
            if let Page::Heater(h) = &v.page {
                let n = h.number;
                let Some(heater) = b.climate(n).and_then(|c| c.heater.clone()) else { return Vec::new() };
                let script = match h.heat(s, &b) {
                    Some(Heat::For(hours)) => cmd::heat_for(n, h.heat_to, hours),
                    Some(Heat::ClearTime) => cmd::clear_time(n, &heater, h.heat_to),
                    Some(Heat::Target) => cmd::heater(&heater, h.heat_to),
                    None => return Vec::new(),
                };
                // Back to the slots, as VO UI's dialog closes.
                v.page = Page::Slots;
                return vec![gcode(script)];
            }
        }
        BoxAction::HeatOff => {
            if let Page::Heater(h) = &v.page {
                if let (true, Some(heater)) = (b.ready, b.climate(h.number).and_then(|c| c.heater.clone())) {
                    return vec![gcode(cmd::heater(&heater, 0.0))];
                }
            }
        }
    }
    Vec::new()
}

/// A finger went down at (x, y): on the filament page, the strip or list it landed in is where a drag scrolls.
pub fn press(view: &mut View, s: &State, x: f32, y: f32) {
    if view.tab != Tab::Box || view.dialog.is_some() {
        return;
    }
    match &mut view.qbox.page {
        Page::Backup(editor) => editor.press(x, y),
        Page::Edit(e) => {
            let b = model::derive(s);
            e.press(s, &b, x, y);
        }
        Page::Spool(p) => spool::press(p, s, x, y),
        _ => {}
    }
}

/// A finger dragged from `from` to `to`: scrolls the strip or list the press landed in. Returns whether it moved.
pub fn drag(view: &mut View, ui: &Ui<Action>, s: &State, from: (f32, f32), to: (f32, f32)) -> bool {
    if view.tab != Tab::Box || view.dialog.is_some() {
        return false;
    }
    match &mut view.qbox.page {
        Page::Backup(editor) => editor.drag(from, to),
        Page::Edit(e) => {
            let b = model::derive(s);
            e.drag(ui, s, &b, from, to)
        }
        Page::Spool(p) => spool::drag(p, s, from, to),
        _ => false,
    }
}

/// Saves the slot with the picked filament and color, then writes them to the spool's tag in FORMAT, which is kept as
/// the last written.
fn start_tag_write(s: &State, b: &BoxModel, e: &mut Edit, format: crate::data::box_model::TagFormat) -> Vec<Effect> {
    let Some(sl) = b.slot(e.slot).cloned() else { return Vec::new() };
    let (Some(filament), Some(color)) = (e.picked.filament.clone(), e.picked.color) else { return Vec::new() };
    let save = filaments::save_script(&sl, &e.picked);
    e.tag = Some(tag::TagRun {
        slot: e.slot,
        after: tag::job(&s.printer).map_or(0, |j| j.run),
        filament: edit::picked_name(s, b, e),
        color,
        turns: tag::turns(&s.printer, e.slot),
        format: Some(format),
        phase: tag::Phase::Running,
    });
    let write = Call::gcode(cmd::write_tag(e.slot, &filament, &[color], format));
    save.map(gcode).into_iter().chain([Effect::SaveTagFormat(format), Effect::TagWrite(write)]).collect()
}

/// Picks the filament page's choices from a fixture: `{"page": "edit", "slot": 1, "color": "#rrggbb"}`, with
/// `"filament"` (an ID), `"step"` (`"material"`, `"brand"`, `"filament"`, or `"color"`), and the scroll offsets
/// `"same_as_x"`, `"in_use_x"`, and `"list_y"` when given, `{"page": "heater", "box": 1, "temp": 45, "hours": 4}`
/// (`"hours": "never"` for Never), or `{"page": "spool", "slot": 1}` with `"material"`, `"search"`, `"list_y"`,
/// `"typing"` (the keyboard's text), `"picker"` (`"material"`, `"sort"` or `"registration"`), `"ask"` (`"mismatched_filament"`,
/// `"no_spool"`, `"no_filament"`, or `"no_required_length"`) with its `"spool"`, and `"weigh"` (a spool ID) with its
/// keypad `"entry"`.
pub fn view_from_json(v: &Value, s: &State) -> BoxView {
    let mut view = BoxView {
        unit: v["unit"].as_u64().map(|n| n as usize),
        selected: v["selected"].as_u64().map(|n| n as usize),
        page: Page::Slots,
    };
    let b = model::derive(s);
    match v["page"].as_str() {
        Some("edit") => {
            let i = v["slot"].as_u64().unwrap_or(0) as usize;
            if let Some(sl) = b.slot(i).cloned() {
                let mut e = if v["tag_only"].as_bool().unwrap_or(false) {
                    Edit::open_tag_write(s, &b, &sl)
                } else {
                    Edit::open(s, &b, &sl)
                };
                if let Some(c) = v["color"].as_str().and_then(Color::parse) {
                    e.picked.color = Some(c);
                }
                if let Some(id) = v["filament"].as_str() {
                    e.picked.filament = Some(id.to_string());
                }
                e.step = match v["step"].as_str() {
                    Some("material") => Some(Step::Material),
                    Some("brand") => Some(Step::Brand),
                    Some("filament") => Some(Step::Filament),
                    Some("color") => Some(Step::Color),
                    _ => None,
                };
                e.same_as_x = v["same_as_x"].as_f64().unwrap_or(0.0) as f32;
                e.in_use_x = v["in_use_x"].as_f64().unwrap_or(0.0) as f32;
                e.list_y = v["list_y"].as_f64().unwrap_or(0.0) as f32;
                let name = edit::picked_name(s, &b, &e);
                let color = e.picked.color.unwrap_or(Color::WHITE);
                e.tag = tag::from_fixture(&v["tag"], i, name, color);
                view.page = Page::Edit(e);
            }
        }
        Some("spool") => {
            let mut p = spool::SpoolPage::open(s, v["slot"].as_u64().unwrap_or(0) as usize);
            p.material = v["material"].as_str().map(String::from);
            p.search = v["search"].as_str().unwrap_or("").to_string();
            p.list_y = v["list_y"].as_f64().unwrap_or(0.0) as f32;
            p.keys = v["typing"].as_str().map(|t| crate::ui::keyboard::Keys::new(t, 40));
            p.picker = match v["picker"].as_str() {
                Some("material") => Some(spool::Picker::Material),
                Some("sort") => Some(spool::Picker::Sort),
                Some("registration") => Some(spool::Picker::Registration),
                _ => None,
            };
            if let Some(ask) = v["ask"].as_str() {
                let check = match ask {
                    "no_spool" => crate::data::spoolman::Check::NoSpool,
                    "no_filament" => crate::data::spoolman::Check::NoFilament,
                    "no_required_length" => crate::data::spoolman::Check::NoRequiredLength,
                    _ => crate::data::spoolman::Check::Mismatched,
                };
                p.ask = Some((v["spool"].as_u64(), vec![check]));
            }
            if let Some(id) = v["weigh"].as_u64() {
                p.weight = Some((spool::Weight::Remaining(id), v["entry"].as_str().unwrap_or("").to_string(), false));
            }
            view.page = Page::Spool(p);
        }
        Some("heater") => {
            let n = v["box"].as_u64().unwrap_or(1) as usize;
            let mut h = HeaterSetup::open(s, &b, n);
            if let Some(t) = v["temp"].as_f64() {
                h.heat_to = t;
            }
            if let Some(hours) = v["hours"].as_u64() {
                h.turn_off = TurnOff::Hours(hours as u32);
            } else if v["hours"] == "never" {
                h.turn_off = TurnOff::Never;
            }
            view.page = Page::Heater(h);
        }
        _ => {}
    }
    view
}

#[cfg(test)]
mod tests;
