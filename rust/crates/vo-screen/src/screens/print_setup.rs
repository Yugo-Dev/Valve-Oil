//! The print setup (mockup `print-setup`, approved 2026-12-06): VO UI's print dialog (`components/PrintDialog.tsx`)
//! for the panel. The file's picture, time, filament, layer, and slicer beside Start print; each tool's source, a
//! loaded slot of the matching type matched by nearest color or the external spool; the bed mesh; and the polar cooler
//! where one is attached. All of them are for this print only. The sources are saved as each tool's `value_t<n>`, the
//! external spool's as slot 16 for every tool, which Valve Oil's print start prints from with the Box off until the
//! print ends. The mesh and cooler are sent with Valve Oil's VO_PRINT_CHOICE. Use QIDI Box itself is the Box tab's.

use super::files::FilesAction;
use super::frame::CONTENT;
use super::{scroll, Action, Tab};
use crate::data::files::{
    choice_defaults, file_tools, match_slots, slicer_name, slots_for_tool, FileTool, PrintChoice,
};
use crate::data::format;
use crate::data::job::FileMeta;
use crate::data::qbox::{self, BoxState, Slot, EXTERNAL_SLOT};
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::picker::{self, Choice};
use crate::ui::step::{Ring, Step};
use crate::ui::toggle;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, CONTROL, SEMIBOLD};
use std::cell::Cell;
use std::collections::BTreeMap;

/// The size the file's picture is decoded at.
pub const THUMB: u32 = 140;
const LEFT_W: f32 = 220.0;
const GAP: f32 = 12.0;
/// A row with a toggle: the 32 px switch sits on its text's baseline, which makes the row 38 tall in the mockup. The
/// filament source card's title row keeps that height.
const TOGGLE_ROW: f32 = 38.0;
const SLOT_H: f32 = 52.0;
const LABEL_W: f32 = 92.0;
const OPTION_ROW: f32 = 64.0;
const FOOTNOTE: &str = "For this print only. The printer's settings stay as they are.";

/// The print setup's choices so far.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Setup {
    pub filename: String,
    /// Each tool's chosen source: a Box slot, or [`EXTERNAL_SLOT`] for every tool when the external spool is chosen.
    pub mapping: BTreeMap<u32, usize>,
    /// The slots were matched to the file's tools once its metadata came.
    pub matched: bool,
    /// The operator's mesh, when changed.
    pub mesh: Option<String>,
    /// The operator's polar cooler choice, when changed.
    pub polar_cooler: Option<bool>,
    /// The mesh picker is open.
    pub choosing_mesh: bool,
    /// Start print is under way.
    pub starting: bool,
    /// Why the last start failed.
    pub error: Option<String>,
    /// How far the right column is scrolled.
    pub scroll: f32,
    /// How far the right column could scroll when last drawn, which a drag keeps within.
    pub most: Cell<f32>,
    /// Where the back arrow returns to: Files, or Home for Print again.
    pub from: Tab,
}

impl Setup {
    pub fn new(filename: &str) -> Setup {
        Setup { filename: filename.to_string(), from: Tab::Files, ..Setup::default() }
    }
}

/// What the print setup shows and allows, from the state and the choices.
pub struct Info<'a> {
    pub meta: Option<&'a FileMeta>,
    pub qbox: BoxState,
    pub has_box: bool,
    /// QIDI's `enable_box`.
    pub use_box: bool,
    /// The external spool is chosen for this print.
    pub external: bool,
    /// The file's tools and whether it named them; None until its metadata is read.
    pub tools: Option<(Vec<FileTool>, bool)>,
    pub defaults: PrintChoice,
    pub chosen: PrintChoice,
    pub mapping_ok: bool,
    pub busy: bool,
    /// The bed dries: Start is hidden, with a line saying to stop the dry.
    pub drying: bool,
    pub can_start: bool,
}

pub fn info<'a>(s: &'a State, setup: &Setup) -> Info<'a> {
    let meta = s.files.meta(&setup.filename);
    let qbox = qbox::derive(&s.printer);
    let has_box = qbox.box_count > 0;
    let use_box = qbox::box_enabled(&s.printer);
    let external = has_box && use_box && external_chosen(setup);
    let tools = meta.map(file_tools);
    let defaults = choice_defaults(&s.printer);
    let chosen = PrintChoice {
        mesh: setup.mesh.clone().unwrap_or_else(|| defaults.mesh.clone()),
        polar_cooler: defaults.polar_cooler.map(|d| setup.polar_cooler.unwrap_or(d)),
    };
    let mapping_ok = match &tools {
        Some((list, named)) if has_box && use_box => {
            let missing = list.iter().filter(|t| !setup.mapping.contains_key(&t.tool)).count();
            if *named {
                missing == 0
            } else {
                missing < list.len()
            }
        }
        _ => true,
    };
    let busy = s.printer.job_active();
    let ready = s.connected && s.printer.ready();
    let drying = crate::data::bed_dry::drying(&s.printer);
    let can_start = ready && !busy && !drying && mapping_ok && !setup.starting && meta.is_some();
    Info { meta, qbox, has_box, use_box, external, tools, defaults, chosen, mapping_ok, busy, drying, can_start }
}

/// The Klipper scripts and Moonraker call Start print sends, in order (`PrintDialog`'s `start`): each tool's source
/// while Use QIDI Box is on (slot 16 for every tool on the external spool), the print's choices when they differ from
/// the printer's, then the print. With Use QIDI Box off no source is saved. `enable_box` is never saved here.
pub fn start_scripts(s: &State, setup: &Setup) -> (Option<String>, Option<String>) {
    let i = info(s, setup);
    let mapping = match &i.tools {
        Some((tools, _)) if i.has_box && i.use_box => {
            let lines: Vec<String> = tools
                .iter()
                .filter_map(|t| setup.mapping.get(&t.tool).map(|slot| crate::data::commands::map_tool(t.tool, *slot)))
                .collect();
            (!lines.is_empty()).then(|| lines.join("\n"))
        }
        _ => None,
    };
    (mapping, crate::data::commands::print_choice(&setup.filename, &i.chosen, &i.defaults))
}

/// The external spool is chosen: every tool is on it, since one spool feeds the whole print.
pub fn external_chosen(setup: &Setup) -> bool {
    setup.mapping.values().any(|slot| *slot == EXTERNAL_SLOT)
}

/// A Box slot touched for a tool: chosen, or cleared when it was. From the external spool, every tool leaves it, and
/// the others are matched again to the Box slots left, as the print setup first matched them.
pub fn choose_slot(setup: &mut Setup, tools: &[FileTool], slots: &[Slot], tool: u32, slot: usize) {
    if external_chosen(setup) {
        let others: Vec<FileTool> = tools.iter().filter(|t| t.tool != tool).cloned().collect();
        let left: Vec<Slot> = slots.iter().filter(|s| s.index != slot).cloned().collect();
        setup.mapping = match_slots(&others, &left);
        setup.mapping.insert(tool, slot);
    } else if setup.mapping.get(&tool) == Some(&slot) {
        setup.mapping.remove(&tool);
    } else {
        setup.mapping.insert(tool, slot);
    }
}

/// The external spool touched: every tool on it, or, when it was chosen, every tool back on its matched Box slot.
pub fn choose_external(setup: &mut Setup, tools: &[FileTool], slots: &[Slot]) {
    setup.mapping = if external_chosen(setup) {
        match_slots(tools, slots)
    } else {
        tools.iter().map(|t| (t.tool, EXTERNAL_SLOT)).collect()
    };
}

fn act(a: FilesAction) -> Action {
    Action::Files(a)
}

pub fn draw(ui: &mut Ui<Action>, s: &State, setup: &Setup) {
    let i = info(s, setup);
    let (left, right) = CONTENT.split_left(LEFT_W, GAP);
    left_card(ui, s, setup, &i, left);
    // Drawn once where it's scrolled to, which a drag keeps within the column; only when the column has since got
    // shorter is it drawn again, scrolled back to its end.
    let mark = ui.mark();
    let scroll = setup.scroll.max(0.0);
    let height = right_column(ui, s, setup, &i, right, scroll);
    let most = scroll::overflow(height, right.h);
    setup.most.set(most);
    if scroll > most {
        ui.rewind(mark);
        right_column(ui, s, setup, &i, right, most);
    }
    scroll::clip(ui, right, mark.1, right.x - GAP / 2.0);
}

/// What opens over the print setup: the bed mesh picker.
pub fn over(ui: &mut Ui<Action>, s: &State, setup: &Setup) {
    if setup.choosing_mesh {
        let i = info(s, setup);
        let profiles = s.files.profiles.clone().unwrap_or_default();
        let mut labels: Vec<(String, String)> = vec![(String::new(), ui.tr("Measure the print’s area").to_string())];
        labels.extend(profiles.iter().map(|p| {
            let label = match s.language() {
                crate::data::i18n::Language::Hungarian => format!("Betöltés · {p}"),
                crate::data::i18n::Language::English => format!("Load {p}"),
                crate::data::i18n::Language::Russian => format!("Загрузить {p}"),
                crate::data::i18n::Language::Chinese => format!("加载 {p}"),
                crate::data::i18n::Language::Japanese => format!("{p} を読み込む"),
            };
            (p.clone(), label)
        }));
        if !i.chosen.mesh.is_empty() && !profiles.contains(&i.chosen.mesh) {
            let label = match s.language() {
                crate::data::i18n::Language::Hungarian => format!("Betöltés · {} (nincs mentve)", i.chosen.mesh),
                crate::data::i18n::Language::English => format!("Load {} (not saved)", i.chosen.mesh),
                crate::data::i18n::Language::Russian => format!("Загрузить {} (не сохранено)", i.chosen.mesh),
                crate::data::i18n::Language::Chinese => format!("加载 {}（未保存）", i.chosen.mesh),
                crate::data::i18n::Language::Japanese => format!("{} を読み込む（未保存）", i.chosen.mesh),
            };
            labels.push((i.chosen.mesh.clone(), label));
        }
        let choices: Vec<Choice<Action>> = labels
            .iter()
            .map(|(value, label)| Choice {
                label,
                action: act(FilesAction::Mesh(value.clone())),
                chosen: *value == i.chosen.mesh,
            })
            .collect();
        picker::picker(ui, Rect::new(0.0, 0.0, 800.0, 480.0), ui.tr("Bed mesh"), &choices, act(FilesAction::CloseMenu));
    }
}

/// The left card: the picture, the slicer's numbers, and Start print.
fn left_card(ui: &mut Ui<Action>, s: &State, setup: &Setup, i: &Info, r: Rect) {
    let t = ui.theme;
    let (inset, ink, ink_3, warn) = (t.inset, t.ink, t.ink_3, t.warn);
    widgets::card(ui, r);
    let inner = r.inset(12.0);
    let pic = Rect::new(inner.x, inner.y, inner.w, 150.0);
    ui.push(Step::Box { r: pic, radius: 12.0, fill: inset, ring: None });
    match s.files.thumb(&setup.filename, THUMB) {
        Some(img) => {
            let (x, y) =
                ((pic.center_x() - img.width as f32 / 2.0).round(), (pic.center_y() - img.height as f32 / 2.0).round());
            ui.push(Step::Image {
                image: img.clone(),
                x: x as i32,
                y: y as i32,
                clip: pic,
                radii: [12.0; 4],
                opacity: 1.0,
            });
        }
        None => ui.push(Step::Icon {
            icon: Icon::Layers,
            x: pic.center_x() - 14.0,
            y: pic.center_y() - 14.0,
            size: 28.0,
            color: ink_3,
        }),
    }
    let m = i.meta;
    let dash = || "—".to_string();
    let stats = [
        (
            ui.tr("Time"),
            m.and_then(|m| m.estimated_time).map(|t| format::duration(t, s.language())).unwrap_or_else(dash),
        ),
        (
            ui.tr("Filament"),
            m.and_then(|m| m.filament_weight_total).map(|g| format::weight(g, s.language())).unwrap_or_else(dash),
        ),
        (
            ui.tr("Layer"),
            m.and_then(|m| m.layer_height)
                .map(|h| match s.language() {
                    crate::data::i18n::Language::Hungarian => format!("{h:.2} mm"),
                    crate::data::i18n::Language::English => format!("{h:.2} mm"),
                    crate::data::i18n::Language::Russian => format!("{h:.2} мм"),
                    crate::data::i18n::Language::Chinese => format!("{h:.2} mm"),
                    crate::data::i18n::Language::Japanese => format!("{h:.2} mm"),
                })
                .unwrap_or_else(dash),
        ),
        (ui.tr("Slicer"), m.and_then(|m| m.slicer.as_deref()).map(slicer_name).unwrap_or_else(dash)),
    ];
    let col_w = (inner.w - 8.0) / 2.0;
    let stat_h = lh(11.0) + 18.0 * 1.25;
    let top = pic.bottom() + 8.0;
    for (n, (k, v)) in stats.iter().enumerate() {
        let x = inner.x + (n % 2) as f32 * (col_w + 8.0);
        let y = top + (n / 2) as f32 * (stat_h + 6.0);
        widgets::section_label(ui, x, y, k);
        widgets::text_fit(ui, x, y + lh(11.0), 18.0 * 1.25, v, TextStyle::new(18.0, BOLD), ink, col_w);
    }
    let start = Rect::new(inner.x, inner.bottom() - 56.0, inner.w, 56.0);
    if i.busy {
        let style = TextStyle::new(13.0, SEMIBOLD);
        let lines =
            widgets::wrap(ui, ui.tr("A print is running. Start this one after it finishes."), &style, inner.w, 3);
        let mut y = start.y - 8.0 - lines.len() as f32 * lh(13.0);
        for line in lines {
            widgets::text(ui, inner.x, y, lh(13.0), &line, style, warn);
            y += lh(13.0);
        }
    }
    // While the bed dries Start is hidden, and the line in its place says why.
    if i.drying {
        let style = TextStyle::new(13.0, SEMIBOLD);
        let lines =
            widgets::wrap(ui, ui.tr("Filament is drying on the bed. Stop the dry to print."), &style, inner.w, 3);
        let mut y = start.bottom() - lines.len() as f32 * lh(13.0);
        for line in lines {
            widgets::text(ui, inner.x, y, lh(13.0), &line, style, warn);
            y += lh(13.0);
        }
        return;
    }
    let label = ui.tr(if setup.starting { "Starting…" } else { "Start print" });
    widgets::button(
        ui,
        start,
        ButtonKind::Primary,
        Label::new(label, 17.0).icon(Icon::Play, 20.0),
        act(FilesAction::Start),
        i.can_start,
    );
}

/// How a note reads: an error, a warning, or something to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Bad,
    Warn,
    Info,
}

/// A tinted note with an icon, wrapped to `w`. Returns its height.
fn note(ui: &mut Ui<Action>, x: f32, y: f32, w: f32, text: &str, tone: Tone, draw: bool) -> f32 {
    let t = ui.theme;
    let (fill, icon, icon_color) = match tone {
        Tone::Bad => (t.bad_tint, Icon::TriangleAlert, t.bad),
        Tone::Warn => (t.warn_tint, Icon::TriangleAlert, t.warn),
        Tone::Info => (t.inset, Icon::Info, t.info),
    };
    let ink = t.ink;
    let style = TextStyle::new(13.0, 400);
    let lines = widgets::wrap(ui, text, &style, w - 24.0 - 16.0 - 8.0, 3);
    let h = 8.0 + lines.len() as f32 * lh(13.0) + 8.0;
    if draw {
        ui.push(Step::Box { r: Rect::new(x, y, w, h), radius: 8.0, fill, ring: None });
        ui.push(Step::Icon { icon, x: x + 12.0, y: y + 8.0 + (lh(13.0) - 16.0) / 2.0, size: 16.0, color: icon_color });
        let mut ly = y + 8.0;
        for line in lines {
            widgets::text(ui, x + 12.0 + 16.0 + 8.0, ly, lh(13.0), &line, style, ink);
            ly += lh(13.0);
        }
    }
    h
}

/// The right column, scrolled by `scroll`. Returns its height.
fn right_column(ui: &mut Ui<Action>, s: &State, setup: &Setup, i: &Info, r: Rect, scroll: f32) -> f32 {
    let mut y = r.y - scroll;
    if let Some(e) = &setup.error {
        y += note(ui, r.x, y, r.w, e, Tone::Bad, true) + GAP;
    }
    if let (true, Some((tools, _))) = (i.has_box, &i.tools) {
        y += box_card(ui, s, setup, i, tools, Rect::new(r.x, y, r.w, 0.0)) + GAP;
    }
    let polar = i.chosen.polar_cooler;
    let card_h = OPTION_ROW * if polar.is_some() { 2.0 } else { 1.0 };
    options_card(ui, s, setup, i, Rect::new(r.x, y, r.w, card_h));
    y += card_h + GAP;
    let ink_3 = ui.theme.ink_3;
    widgets::text_fit(ui, r.x + 4.0, y, lh(13.0), ui.tr(FOOTNOTE), TextStyle::new(13.0, 400), ink_3, r.w - 8.0);
    y += lh(13.0);
    y - (r.y - scroll)
}

/// Each tool's source: its matching Box slots and the external spool, or, with Use QIDI Box off, the external spool
/// with a note saying where the Box is turned on. Returns the card's height.
fn box_card(ui: &mut Ui<Action>, s: &State, setup: &Setup, i: &Info, tools: &[FileTool], r: Rect) -> f32 {
    let t = ui.theme;
    let ink = t.ink;
    let inner_x = r.x + 12.0;
    let inner_w = r.w - 24.0;
    let mut rows: Vec<(f32, Box<dyn Fn(&mut Ui<Action>, f32)>)> = Vec::new();
    let enabled = !setup.starting;
    let slot_w = inner_w - LABEL_W - 8.0;
    let per_row = 2usize;
    let external = i.qbox.slot(EXTERNAL_SLOT).cloned().unwrap_or_default();
    for tool in tools {
        let label = format!("T{} · {}", tool.tool, if tool.kind.is_empty() { "?" } else { &tool.kind });
        let color = tool.color;
        let options: Vec<Slot> = slots_for_tool(tool, &i.qbox.slots).into_iter().cloned().collect();
        let chosen = setup.mapping.get(&tool.tool).copied();
        let tool_n = tool.tool;
        let kind = tool.kind.clone();
        let external = external.clone();
        let (h, body): (f32, Box<dyn Fn(&mut Ui<Action>, f32)>) = if !i.use_box {
            (
                28.0,
                Box::new(move |ui: &mut Ui<Action>, y: f32| {
                    let ink_3 = ui.theme.ink_3;
                    widgets::text(
                        ui,
                        inner_x + LABEL_W + 8.0,
                        y + (28.0 - lh(14.0)) / 2.0,
                        lh(14.0),
                        ui.tr("External spool"),
                        TextStyle::new(14.0, 400),
                        ink_3,
                    );
                }),
            )
        } else {
            // The Box slots, then the external spool; with no Box slot to offer, why beside it.
            let cells = options.len() + 1 + options.is_empty() as usize;
            let n_rows = cells.div_ceil(per_row);
            let h = n_rows as f32 * SLOT_H + (n_rows as f32 - 1.0) * 8.0;
            (
                h,
                Box::new(move |ui: &mut Ui<Action>, y: f32| {
                    let w = (slot_w - 8.0 * (per_row as f32 - 1.0)) / per_row as f32;
                    let cell = |n: usize| {
                        Rect::new(
                            inner_x + LABEL_W + 8.0 + (n % per_row) as f32 * (w + 8.0),
                            y + (n / per_row) as f32 * (SLOT_H + 8.0),
                            w,
                            SLOT_H,
                        )
                    };
                    for (n, slot) in options.iter().enumerate() {
                        let on = chosen == Some(slot.index);
                        slot_choice(ui, cell(n), slot, on, act(FilesAction::Slot(tool_n, slot.index)), enabled);
                    }
                    let ext = cell(options.len());
                    let on = chosen == Some(EXTERNAL_SLOT);
                    external_choice(ui, ext, &external, on, act(FilesAction::External), enabled);
                    if options.is_empty() {
                        let ink_3 = ui.theme.ink_3;
                        let msg = if kind.is_empty() {
                            ui.tr("No matching filament is loaded in the Box.").to_string()
                        } else {
                            match s.language() {
                                crate::data::i18n::Language::Hungarian => {
                                    format!("Nincs {kind} szál a Boxban.")
                                }
                                crate::data::i18n::Language::English => {
                                    format!("No {kind} filament is loaded in the Box.")
                                }
                                crate::data::i18n::Language::Russian => format!("В Box не загружен филамент {kind}."),
                                crate::data::i18n::Language::Chinese => {
                                    format!("Box 中没有加载 {kind} 耗材。")
                                }
                                crate::data::i18n::Language::Japanese => {
                                    format!("Box に {kind} のフィラメントがロードされていません。")
                                }
                            }
                        };
                        let r = cell(1);
                        let style = TextStyle::new(13.0, 400);
                        let lines = widgets::wrap(ui, &msg, &style, r.w, 2);
                        let mut ly = r.center_y() - lines.len() as f32 * lh(13.0) / 2.0;
                        for line in lines {
                            widgets::text(ui, r.x, ly, lh(13.0), &line, style, ink_3);
                            ly += lh(13.0);
                        }
                    }
                }),
            )
        };
        let label_h = h.min(SLOT_H);
        rows.push((
            h,
            Box::new(move |ui: &mut Ui<Action>, y: f32| {
                let ink = ui.theme.ink;
                let line_strong = ui.theme.line_strong;
                let cy = y + label_h / 2.0;
                let dot = color.unwrap_or(Color::TRANSPARENT);
                let ring = color.is_none().then(|| Ring::inset(line_strong, 1.0));
                ui.push(Step::Box { r: Rect::new(inner_x, cy - 6.0, 12.0, 12.0), radius: 6.0, fill: dot, ring });
                widgets::text_fit(
                    ui,
                    inner_x + 18.0,
                    cy - lh(14.0) / 2.0,
                    lh(14.0),
                    &label,
                    TextStyle::new(14.0, SEMIBOLD),
                    ink,
                    LABEL_W - 18.0,
                );
                body(ui, y);
            }),
        ));
    }
    let toolhead_empty =
        s.printer.get("filament_switch_sensor filament_switch_sensor", "filament_detected").as_bool() == Some(false);
    let mut notes: Vec<(&str, Tone)> = Vec::new();
    if !i.use_box {
        notes.push((
            crate::data::i18n::text(s.language(), "The QIDI Box is off. Turn it on from the Box tab."),
            Tone::Info,
        ));
    } else if !i.mapping_ok {
        notes.push((
            crate::data::i18n::text(s.language(), "Choose a Box slot or the external spool for every filament."),
            Tone::Warn,
        ));
    }
    if (!i.use_box || i.external) && toolhead_empty {
        notes.push((
            crate::data::i18n::text(
                s.language(),
                "No filament is detected at the toolhead. Load the external spool before printing.",
            ),
            Tone::Warn,
        ));
    }
    let mut h = 12.0 + TOGGLE_ROW;
    for (rh, _) in &rows {
        h += 10.0 + rh;
    }
    let note_h: Vec<f32> =
        notes.iter().map(|(text, tone)| note(ui, inner_x, 0.0, inner_w, text, *tone, false)).collect();
    for nh in &note_h {
        h += 10.0 + nh;
    }
    h += 12.0;
    widgets::card(ui, Rect::new(r.x, r.y, r.w, h));
    let top = r.y + 12.0;
    widgets::text(
        ui,
        inner_x,
        top + (TOGGLE_ROW - lh(16.0)) / 2.0,
        lh(16.0),
        ui.tr("Filament source"),
        TextStyle::new(16.0, BOLD),
        ink,
    );
    let mut y = top + TOGGLE_ROW;
    for (rh, row) in &rows {
        y += 10.0;
        row(ui, y);
        y += rh;
    }
    for ((text, tone), nh) in notes.iter().zip(note_h) {
        y += 10.0;
        note(ui, inner_x, y, inner_w, text, *tone, true);
        y += nh;
    }
    h
}

/// The external spool as a choice beside the Box slots: its spool, "External", and its filament when set.
fn external_choice(ui: &mut Ui<Action>, r: Rect, ext: &Slot, on: bool, action: Action, enabled: bool) {
    let shown = Slot {
        label: crate::data::i18n::text(ui.locale(), "External").into(),
        name: ext
            .name
            .clone()
            .or_else(|| ext.kind.clone())
            .or_else(|| Some(crate::data::i18n::text(ui.locale(), "Not set").into())),
        present: true,
        ..ext.clone()
    };
    slot_choice(ui, r, &shown, on, action, enabled);
}

/// The mockups' `SlotChoice`: the slot's spool, its label, and its filament's name.
fn slot_choice(ui: &mut Ui<Action>, r: Rect, slot: &Slot, on: bool, action: Action, enabled: bool) {
    let t = ui.theme;
    let kind = if on { ButtonKind::On } else { ButtonKind::Plain };
    widgets::button(ui, r, kind, Label::new(ui.tr(""), 15.0), action, enabled);
    let fade = |c: Color| if enabled { c } else { c.with_alpha(0.45) };
    let (label_ink, name_ink) = (fade(if on { t.accent_ink } else { t.ink }), fade(t.ink_2));
    widgets::spool(ui, r.x + 10.0 + 18.0, r.center_y(), 30.0, slot.color, slot.present, false);
    let tx = r.x + 10.0 + 36.0 + 8.0;
    // The mockup's names run into the right padding a little before they're cut.
    let tw = r.right() - 4.0 - tx;
    let top = r.center_y() - (15.0 * 1.25 + 12.0 * 1.25) / 2.0;
    widgets::text_fit(ui, tx, top, 15.0 * 1.25, &slot.label, TextStyle::new(15.0, BOLD), label_ink, tw);
    let name = slot.name.clone().or_else(|| slot.kind.clone()).unwrap_or_default();
    widgets::text_fit(ui, tx, top + 15.0 * 1.25, 12.0 * 1.25, &name, TextStyle::new(12.0, 400), name_ink, tw);
}

/// The bed mesh and the polar cooler.
fn options_card(ui: &mut Ui<Action>, s: &State, setup: &Setup, i: &Info, r: Rect) {
    let t = ui.theme;
    let (ink, inset, line, line_strong, hover) = (t.ink, t.inset, t.line, t.line_strong, t.hover_2);
    widgets::card(ui, r);
    let x = r.x + 12.0;
    let right = r.right() - 12.0;
    widgets::text(
        ui,
        x,
        r.y + (OPTION_ROW - lh(16.0)) / 2.0,
        lh(16.0),
        ui.tr("Bed mesh"),
        TextStyle::new(16.0, BOLD),
        ink,
    );
    let profiles = s.files.profiles.as_deref().unwrap_or(&[]);
    let mesh_label = if i.chosen.mesh.is_empty() {
        ui.tr("Measure the print’s area").to_string()
    } else if profiles.contains(&i.chosen.mesh) {
        match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Betöltés · {}", i.chosen.mesh),
            crate::data::i18n::Language::English => format!("Load {}", i.chosen.mesh),
            crate::data::i18n::Language::Russian => format!("Загрузить {}", i.chosen.mesh),
            crate::data::i18n::Language::Chinese => format!("加载 {}", i.chosen.mesh),
            crate::data::i18n::Language::Japanese => format!("{} を読み込む", i.chosen.mesh),
        }
    } else {
        match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Betöltés · {} (nincs mentve)", i.chosen.mesh),
            crate::data::i18n::Language::English => format!("Load {} (not saved)", i.chosen.mesh),
            crate::data::i18n::Language::Russian => format!("Загрузить {} (не сохранено)", i.chosen.mesh),
            crate::data::i18n::Language::Chinese => format!("加载 {}（未保存）", i.chosen.mesh),
            crate::data::i18n::Language::Japanese => format!("{} を読み込む（未保存）", i.chosen.mesh),
        }
    };
    let style = TextStyle::new(15.0, CONTROL);
    let label_room = right - x - ui.measure(ui.tr("Bed mesh"), &TextStyle::new(16.0, BOLD)) - 12.0;
    let w = (12.0 + ui.measure(&mesh_label, &style) + 7.0 + 18.0 + 12.0).clamp(240.0, label_room);
    let b = Rect::new(right - w, r.y + (OPTION_ROW - 48.0) / 2.0, w, 48.0);
    let action = act(FilesAction::MeshMenu);
    let enabled = !setup.starting;
    let fill = if enabled && ui.is_pressed(&action) { hover } else { inset };
    ui.push(Step::Box { r: b, radius: 10.0, fill, ring: Some(Ring::outset(line_strong, 1.0)) });
    let text = ui.fit(&mesh_label, &style, b.w - 12.0 - 7.0 - 18.0 - 12.0);
    widgets::text(ui, b.x + 12.0, b.center_y() - lh(15.0) / 2.0, lh(15.0), &text, style, ink);
    ui.push(Step::Icon {
        icon: Icon::ChevronDown,
        x: b.right() - 12.0 - 18.0,
        y: b.center_y() - 9.0,
        size: 18.0,
        color: ink,
    });
    if enabled {
        ui.hit(b, action);
    }
    if let Some(on) = i.chosen.polar_cooler {
        let row = Rect::new(r.x, r.y + OPTION_ROW, r.w, OPTION_ROW);
        ui.push(Step::Box { r: Rect::new(row.x, row.y, row.w, 1.0), radius: 0.0, fill: line, ring: None });
        let body_y = row.y + 1.0;
        let body_h = OPTION_ROW - 1.0;
        widgets::text(
            ui,
            x,
            body_y + (body_h - lh(16.0)) / 2.0,
            lh(16.0),
            ui.tr("Polar cooler"),
            TextStyle::new(16.0, BOLD),
            ink,
        );
        let ty = body_y + (body_h - TOGGLE_ROW) / 2.0;
        toggle::toggle(ui, right - toggle::WIDTH, ty, on, row, act(FilesAction::PolarCooler(!on)), enabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state() -> State {
        let mut s = State { connected: true, ..State::default() };
        s.printer.set_objects(&json!({"objects": ["webhooks", "print_stats", "save_variables", "output_pin polar_cooler", "box_stepper slot0", "box_stepper slot1"]}));
        s.printer.merge(&json!({
            "webhooks": {"state": "ready"},
            "print_stats": {"state": "standby"},
            "save_variables": {"variables": {"box_count": 1, "enable_box": 1, "vo_polar_cooler_attached": 1, "vo_start_bed_mesh_profile": "default"}},
            "box_stepper slot0": {"runout_button": 0},
            "box_stepper slot1": {"runout_button": 0},
            "box_extras": {"boxes": [{"filament_info": [
                {"index": 0, "filament_type": "PLA", "color_rgb_str": "#FFFFFF"},
                {"index": 1, "filament_type": "PETG", "color_rgb_str": "#F2803A"}
            ]}]}
        }));
        s.files.meta.insert(
            "a.gcode".into(),
            Some(FileMeta::parse("a.gcode", &json!({"slicer": "OrcaSlicer", "filament_type": "PLA;PETG", "used_extruders": [0, 1], "filament_colors": ["#FFFFFF", "#F2803A"]}))),
        );
        s
    }

    #[test]
    fn start_waits_for_every_tool_and_sends_what_vo_ui_sends() {
        let s = state();
        let mut setup = Setup::new("a.gcode");
        let i = info(&s, &setup);
        assert!(!i.can_start, "no slots chosen yet");
        assert_eq!(
            i.defaults,
            PrintChoice { mesh: "default".into(), polar_cooler: Some(false) },
            "off as the polar cooler setting is, even for an OrcaSlicer file"
        );
        let (tools, _) = i.tools.clone().unwrap();
        setup.mapping = crate::data::files::match_slots(&tools, &i.qbox.slots);
        assert!(info(&s, &setup).can_start);
        let (mapping, choice) = start_scripts(&s, &setup);
        assert_eq!(
            mapping.as_deref(),
            Some(
                "SAVE_VARIABLE VARIABLE=value_t0 VALUE=\"'slot0'\"\nSAVE_VARIABLE VARIABLE=value_t1 VALUE=\"'slot1'\""
            )
        );
        assert_eq!(choice, None, "nothing changed");
        setup.mesh = Some(String::new());
        setup.polar_cooler = Some(true);
        let (_, choice) = start_scripts(&s, &setup);
        assert_eq!(choice.as_deref(), Some("VO_PRINT_CHOICE FILE=\"a.gcode\" MESH_PROFILE=\"\" POLAR_COOLER=1"));
    }

    #[test]
    fn guards() {
        let mut s = state();
        let mut setup = Setup::new("a.gcode");
        setup.mapping.insert(0, 0);
        assert!(!info(&s, &setup).can_start, "a named tool without a slot");
        s.printer.merge(&json!({"save_variables": {"variables": {"box_count": 1, "enable_box": 0}}}));
        assert!(info(&s, &setup).can_start, "the external spool needs no slots");
        s.printer.merge(&json!({"filament_switch_sensor filament_switch_sensor": {"filament_detected": false}}));
        assert!(info(&s, &setup).can_start, "nothing at the toolhead warns, as VO UI does, and still starts");
        assert_eq!(start_scripts(&s, &setup).0, None, "no slots saved with the Box off");
        s.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        assert!(!info(&s, &setup).can_start, "a print is running");
        s.printer.merge(&json!({"print_stats": {"state": "standby"}, "webhooks": {"state": "shutdown"}}));
        assert!(!info(&s, &setup).can_start, "Klipper isn't ready");
        s.printer.merge(&json!({"webhooks": {"state": "ready"}}));
        setup.starting = true;
        assert!(!info(&s, &setup).can_start, "already starting");
        setup.starting = false;
        s.files.meta.clear();
        assert!(!info(&s, &setup).can_start, "metadata not read yet");
    }

    #[test]
    fn external_spool_is_every_tool_for_this_print() {
        let s = state();
        let mut setup = Setup::new("a.gcode");
        let i = info(&s, &setup);
        let (tools, _) = i.tools.clone().unwrap();
        let slots = i.qbox.slots.clone();
        setup.mapping = crate::data::files::match_slots(&tools, &slots);
        choose_external(&mut setup, &tools, &slots);
        assert!(external_chosen(&setup));
        assert_eq!(
            setup.mapping,
            BTreeMap::from([(0, EXTERNAL_SLOT), (1, EXTERNAL_SLOT)]),
            "one spool feeds every tool"
        );
        let i = info(&s, &setup);
        assert!(i.external && i.mapping_ok && i.can_start);
        let (mapping, _) = start_scripts(&s, &setup);
        assert_eq!(
            mapping.as_deref(),
            Some(
                "SAVE_VARIABLE VARIABLE=value_t0 VALUE=\"'slot16'\"\nSAVE_VARIABLE VARIABLE=value_t1 VALUE=\"'slot16'\""
            ),
            "slot 16 for every tool, and never enable_box"
        );
        // A Box slot takes every tool off the external spool; the others are matched again.
        choose_slot(&mut setup, &tools, &slots, 1, 1);
        assert!(!external_chosen(&setup));
        assert_eq!(setup.mapping, BTreeMap::from([(0, 0), (1, 1)]));
        // Touching the chosen external spool goes back to the matched slots.
        choose_external(&mut setup, &tools, &slots);
        choose_external(&mut setup, &tools, &slots);
        assert_eq!(setup.mapping, BTreeMap::from([(0, 0), (1, 1)]));
        // Off it, a slot touched twice is cleared, and the start waits for it.
        choose_slot(&mut setup, &tools, &slots, 0, 0);
        assert_eq!(setup.mapping, BTreeMap::from([(1, 1)]));
        assert!(!info(&s, &setup).can_start);
    }

    #[test]
    fn box_off_saves_no_source() {
        let mut s = state();
        s.printer.merge(&json!({"save_variables": {"variables": {"box_count": 1, "enable_box": 0}}}));
        let mut setup = Setup::new("a.gcode");
        let i = info(&s, &setup);
        assert!(!i.use_box && !i.external && i.can_start, "every filament on the external spool");
        assert_eq!(start_scripts(&s, &setup).0, None);
        // A source left from before the Box went off isn't saved either.
        setup.mapping = BTreeMap::from([(0, EXTERNAL_SLOT), (1, EXTERNAL_SLOT)]);
        assert_eq!(start_scripts(&s, &setup).0, None);
    }

    #[test]
    fn the_card_offers_the_external_spool_and_says_when_the_box_is_off() {
        use crate::gfx::color::Theme;
        use crate::gfx::text::Fonts;
        let fonts = Fonts::new();
        let theme = Theme::dark(None);
        let offered = |s: &State, setup: &Setup| -> Vec<Action> {
            let mut ui: Ui<Action> = Ui::new(&fonts, &theme, None);
            draw(&mut ui, s, setup);
            ui.finish().hits.into_iter().map(|(_, a)| a).collect()
        };
        let mut s = state();
        let setup = Setup::new("a.gcode");
        let hits = offered(&s, &setup);
        assert!(hits.contains(&act(FilesAction::External)));
        assert!(hits.contains(&act(FilesAction::Slot(0, 0))) && hits.contains(&act(FilesAction::Slot(1, 1))));
        s.printer.merge(&json!({"save_variables": {"variables": {"box_count": 1, "enable_box": 0}}}));
        let hits = offered(&s, &setup);
        assert!(!hits.iter().any(|a| matches!(a, Action::Files(FilesAction::External | FilesAction::Slot(..)))));
    }

    #[test]
    fn unnamed_tools_need_one_slot() {
        let mut s = state();
        s.files.meta.insert("b.gcode".into(), Some(FileMeta::parse("b.gcode", &json!({"filament_type": "PLA;PETG"}))));
        let mut setup = Setup::new("b.gcode");
        assert!(!info(&s, &setup).can_start);
        setup.mapping.insert(1, 1);
        assert!(info(&s, &setup).can_start);
    }

    #[test]
    fn polar_cooler_only_when_attached() {
        let mut s = state();
        s.printer.merge(&json!({"save_variables": {"variables": {"vo_polar_cooler_attached": 0}}}));
        assert_eq!(info(&s, &Setup::new("a.gcode")).defaults.polar_cooler, None);
    }
}
