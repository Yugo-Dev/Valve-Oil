//! Files (mockups `files-grid`, `files-list`, and `files-folders`): the gcodes root a folder at a time, as a grid of
//! slicer pictures or a list, switched in the corner and opening on the grid. The top bar has three tabs, as Control
//! has: Files, the files at the top of the gcodes root; Folders, the folders in it; and USB, the drive's files and
//! folders, shown only while a drive is in (QIDI mounts it as the `USB` folder). Sort and the grid/list switch sit at
//! the bar's right. Inside a folder the bar has a back button and the folder's path in place of the tabs. Each file
//! shows its picture, filament, the slicer's time, and its last result. Touching a file opens the print setup.
//!
//! The list scrolls with a finger. Only the files on the screen are drawn, have their metadata asked for, and keep a
//! decoded picture.

use super::frame::{CONTENT, RAIL};
use super::{scroll, Action};
use crate::data::files::{filament_summary, Entry, Outcome, PastPrint, Sort};
use crate::data::format;
use crate::data::state::State;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::hash::FxHashMap;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::picker::{self, Choice};
use crate::ui::segments::{self, Segment};
use crate::ui::step::{Ring, Step};
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, CONTROL};

const GAP: f32 = 12.0;
const COLS: usize = 4;
/// A grid card: 8 padding, the 150 picture, 6, the name's 18.75 line, 6, the 19.5 line under it, 8.
const CARD_H: f32 = 8.0 + 150.0 + 6.0 + 18.75 + 6.0 + 19.5 + 8.0;
const ROW_H: f32 = 66.0;
/// The size thumbnails are decoded at for the grid and the list.
pub const GRID_THUMB: u32 = 130;
pub const LIST_THUMB: u32 = 46;
/// The segmented grid/list switch: 3 padding around two 42 by 38 buttons 3 apart.
const SEG_W: f32 = 3.0 + 42.0 + 3.0 + 42.0 + 3.0;
/// The folder QIDI mounts a USB drive as.
pub const USB: &str = "USB";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Layout {
    #[default]
    Grid,
    List,
}

/// The top bar's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum FilesTab {
    #[default]
    Files,
    Folders,
    Usb,
}

/// What the operator is looking at on Files.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FilesView {
    pub tab: FilesTab,
    /// The folder, relative to the gcodes root.
    pub path: String,
    pub layout: Layout,
    pub sort: Sort,
    /// How far the files are scrolled, in pixels.
    pub scroll: f32,
    /// The sort picker is open.
    pub sorting: bool,
}

impl FilesView {
    /// The folder a tab opens on.
    pub fn tab_path(tab: FilesTab) -> &'static str {
        if tab == FilesTab::Usb {
            USB
        } else {
            ""
        }
    }

    /// At a tab's own folder, where the bar has the tabs; deeper, it has a back button.
    pub fn at_top(&self) -> bool {
        self.path == Self::tab_path(self.tab)
    }

    /// The folder above this one.
    pub fn parent(&self) -> String {
        self.path.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string())
    }
}

/// What a touch on Files or the print setup asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum FilesAction {
    /// A tab in the top bar.
    Tab(FilesTab),
    /// Open a folder ("" for the gcodes root).
    Folder(String),
    /// The top bar's back button inside a folder.
    Up,
    Layout(Layout),
    SortMenu,
    Sort(Sort),
    /// Close a picker.
    CloseMenu,
    /// Open a file's print setup.
    File(String),
    /// The print setup's back arrow.
    Back,
    /// Choose (or, when chosen, clear) a tool's Box slot; from the external spool, the other tools are matched again.
    Slot(u32, usize),
    /// Print every filament from the external spool, or, when chosen, go back to the matched Box slots.
    External,
    MeshMenu,
    Mesh(String),
    PolarCooler(bool),
    Start,
}

fn act(a: FilesAction) -> Action {
    Action::Files(a)
}

/// Something in the grid or list.
#[derive(Clone, Copy)]
enum Item<'a> {
    Folder(&'a Entry),
    File(&'a Entry),
}

const CHIP_STYLE: TextStyle = TextStyle::new(15.0, CONTROL);

fn folder_icon(path: &str) -> Icon {
    if path == USB {
        Icon::HardDrive
    } else {
        Icon::Folder
    }
}

/// Whether a USB drive is in: the gcodes root lists QIDI's `USB` folder, or the operator is in it.
pub fn usb_present(s: &State, view: &FilesView) -> bool {
    if view.path == USB || view.path.starts_with("USB/") {
        return true;
    }
    s.files.listing.as_ref().filter(|l| l.path.is_empty()).is_some_and(|l| l.dirs.iter().any(|d| d.path == USB))
}

/// What the grid or list holds: the root's files on Files, its folders but USB on Folders, and elsewhere the
/// folder's folders and then its files, the files in the chosen order.
/// Walked without collecting them, since each frame and each scroll counts them and takes the few on screen.
fn items<'a>(s: &'a State, view: &FilesView) -> impl Iterator<Item = Item<'a>> + Clone {
    let listing = s.files.listing.as_ref().filter(|l| l.path == view.path);
    let root = view.path.is_empty();
    let folders = listing.filter(|_| !root || view.tab == FilesTab::Folders);
    let files = listing.filter(|_| !root || view.tab == FilesTab::Files);
    let folders = folders.into_iter().flat_map(|l| l.dirs.iter()).filter(move |d| !(root && d.path == USB));
    let order = files.map_or(&[][..], |_| s.files.order.as_slice());
    let files = order.iter().filter_map(move |&i| listing.and_then(|l| l.files.get(i)));
    folders.map(Item::Folder).chain(files.map(Item::File))
}

/// The area the grid or list scrolls in.
pub fn viewport() -> Rect {
    CONTENT
}

fn grid_card_w() -> f32 {
    (CONTENT.w - GAP * (COLS as f32 - 1.0)) / COLS as f32
}

/// How far the files can scroll with `n` things in them.
pub fn max_scroll(layout: Layout, n: usize) -> f32 {
    let v = viewport();
    let content = match layout {
        Layout::Grid => {
            let rows = n.div_ceil(COLS) as f32;
            rows * (CARD_H + GAP) - GAP
        }
        Layout::List => n as f32 * ROW_H,
    };
    scroll::overflow(content, v.h)
}

/// Where the `i`th thing sits, scrolled.
fn item_rect(layout: Layout, i: usize, scroll: f32) -> Rect {
    let v = viewport();
    match layout {
        Layout::Grid => {
            let (row, col) = (i / COLS, i % COLS);
            let w = grid_card_w();
            Rect::new(v.x + col as f32 * (w + GAP), v.y + row as f32 * (CARD_H + GAP) - scroll, w, CARD_H)
        }
        Layout::List => Rect::new(v.x, v.y + i as f32 * ROW_H - scroll, v.w, ROW_H),
    }
}

fn visible_range(layout: Layout, n: usize, scroll: f32) -> std::ops::Range<usize> {
    let v = viewport();
    let (pitch, per_row) = match layout {
        Layout::Grid => (CARD_H + GAP, COLS),
        Layout::List => (ROW_H, 1),
    };
    let first_row = (scroll / pitch).floor().max(0.0) as usize;
    let last_row = ((scroll + v.h) / pitch).ceil().max(0.0) as usize;
    (first_row * per_row).min(n)..(last_row * per_row).min(n)
}

/// The files on the screen now, with the size their pictures are drawn at: what the app asks metadata and decodes
/// pictures for.
pub fn visible_files(s: &State, view: &FilesView) -> (Vec<String>, u32) {
    let all = items(s, view);
    let n = all.clone().count();
    let scroll = view.scroll.clamp(0.0, max_scroll(view.layout, n));
    let size = if view.layout == Layout::Grid { GRID_THUMB } else { LIST_THUMB };
    let range = visible_range(view.layout, n, scroll);
    let paths = all
        .skip(range.start)
        .take(range.len())
        .filter_map(|it| match it {
            Item::File(e) => Some(e.path.clone()),
            Item::Folder(_) => None,
        })
        .collect();
    (paths, size)
}

/// Each shown thing's last result (New for folders) from one walk over the history, as `files::outcome` gives
/// each file.
fn outcomes(history: &[PastPrint], shown: &[Item]) -> Vec<Outcome> {
    let index: FxHashMap<&str, usize> = shown
        .iter()
        .enumerate()
        .filter_map(|(i, it)| match it {
            Item::File(e) => Some((e.path.as_str(), i)),
            Item::Folder(_) => None,
        })
        .collect();
    let mut last: Vec<Option<&str>> = vec![None; shown.len()];
    let mut completed = vec![0usize; shown.len()];
    if !index.is_empty() {
        for j in history {
            let Some(&i) = index.get(j.filename.as_str()) else { continue };
            let Item::File(e) = shown[i] else { continue };
            if j.start_time < e.modified {
                continue;
            }
            last[i].get_or_insert(j.status.as_str());
            completed[i] += (j.status == "completed") as usize;
        }
    }
    last.iter()
        .zip(completed)
        .map(|(last, completed)| match *last {
            None => Outcome::New,
            Some("completed") => Outcome::Printed(completed),
            Some("cancelled") => Outcome::Cancelled,
            Some("in_progress") => Outcome::Printing,
            Some(_) => Outcome::Failed,
        })
        .collect()
}

/// How many things the grid or list holds, for the scroll limit.
pub fn item_count(s: &State, view: &FilesView) -> usize {
    items(s, view).count()
}

pub fn draw(ui: &mut Ui<Action>, s: &State, view: &FilesView) {
    let items = items(s, view);
    let n = items.clone().count();
    let v = viewport();
    let scroll = view.scroll.clamp(0.0, max_scroll(view.layout, n));
    let listing = s.files.listing.as_ref().filter(|l| l.path == view.path);

    // The files first, then the page over what scrolled out, then the top row over that.
    if n == 0 {
        let msg = if let Some(e) = &s.files.error {
            match s.language() {
                crate::data::i18n::Language::Hungarian => format!("A mappa nem nyílt meg. {e}"),
                crate::data::i18n::Language::English => format!("Couldn’t open this folder: {e}"),
                crate::data::i18n::Language::Russian => format!("Не удалось открыть папку: {e}"),
                crate::data::i18n::Language::Chinese => format!("打开此文件夹失败：{e}"),
                crate::data::i18n::Language::Japanese => format!("このフォルダーを開けませんでした：{e}"),
            }
        } else if listing.is_none() {
            ui.tr("Loading…").to_string()
        } else if view.path.is_empty() && view.tab == FilesTab::Folders {
            ui.tr("No folders yet.").to_string()
        } else if view.path.is_empty() {
            ui.tr("No files yet. Send one from your slicer.").to_string()
        } else {
            ui.tr("This folder is empty.").to_string()
        };
        let style = TextStyle::new(16.0, widgets::SEMIBOLD);
        let ink_3 = ui.theme.ink_3;
        let lines = widgets::wrap(ui, &msg, &style, v.w - 48.0, 3);
        let mut y = v.y + 48.0;
        for line in lines {
            let w = ui.measure(&line, &style);
            widgets::text(ui, v.center_x() - w / 2.0, y, lh(16.0), &line, style, ink_3);
            y += lh(16.0);
        }
    } else {
        let hits = ui.hit_count();
        match view.layout {
            Layout::Grid => {
                let range = visible_range(Layout::Grid, n, scroll);
                let shown: Vec<Item> = items.skip(range.start).take(range.len()).collect();
                let results = outcomes(&s.files.history, &shown);
                for (i, (&item, o)) in shown.iter().zip(results).enumerate() {
                    let i = range.start + i;
                    grid_card(ui, s, item, o, item_rect(Layout::Grid, i, scroll));
                }
                scroll::clip(ui, v, hits, RAIL);
            }
            Layout::List => {
                let t = ui.theme;
                let (surface, line) = (t.surface, t.line);
                // The card ends under its last row when the rows don't fill the screen.
                let v = Rect::new(v.x, v.y, v.w, (n as f32 * ROW_H).min(v.h));
                ui.push(Step::Box { r: v, radius: 14.0, fill: surface, ring: None });
                let range = visible_range(Layout::List, n, scroll);
                let shown: Vec<Item> = items.skip(range.start).take(range.len()).collect();
                let results = outcomes(&s.files.history, &shown);
                for (i, (&item, o)) in shown.iter().zip(results).enumerate() {
                    let i = range.start + i;
                    list_row(ui, s, item, o, item_rect(Layout::List, i, scroll), i > 0, v);
                }
                scroll::clip(ui, v, hits, RAIL);
                ui.push(Step::Box {
                    r: v,
                    radius: 14.0,
                    fill: Color::TRANSPARENT,
                    ring: Some(Ring::outset(line, 1.0)),
                });
            }
        }
    }
}

/// The top bar for Files: the tabs, or inside a folder a back button and its path; then Sort and the grid/list
/// switch at the right of `area`, the bar's title area.
pub fn title(ui: &mut Ui<Action>, s: &State, view: &FilesView, area: Rect) {
    let mid = area.center_y();
    let switch = Rect::new(area.right() - SEG_W, mid - 22.0, SEG_W, 44.0);
    segments_switch(ui, switch, view.layout);
    let sort_w = 12.0 + 18.0 + 7.0 + ui.measure(view.sort.label(s.language()), &CHIP_STYLE) + 12.0;
    let sort = Rect::new(switch.x - 8.0 - sort_w, mid - 20.0, sort_w, 40.0);
    widgets::button(
        ui,
        sort,
        ButtonKind::Plain,
        Label::new(view.sort.label(s.language()), 15.0).icon(Icon::ArrowDownWideNarrow, 18.0),
        act(FilesAction::SortMenu),
        true,
    );
    if view.at_top() {
        let tab = |text, t| Segment {
            label: Label::new(text, 15.0),
            on: view.tab == t,
            action: act(FilesAction::Tab(t)),
            enabled: true,
        };
        let mut options = vec![tab(ui.tr("Files"), FilesTab::Files), tab(ui.tr("Folders"), FilesTab::Folders)];
        if usb_present(s, view) {
            options.push(tab(ui.tr("USB"), FilesTab::Usb));
        }
        segments::segments(ui, area.x, mid - 22.0, 38.0, 16.0, options);
    } else {
        let back = Rect::new(area.x, mid - 19.0, 44.0, 38.0);
        let label = Label::new(ui.tr(""), 18.0).icon(Icon::ArrowLeft, 20.0);
        widgets::button(ui, back, ButtonKind::Plain, label, act(FilesAction::Up), true);
        let x = back.right() + 8.0;
        let path = view.path.replace('/', " / ");
        let ink = ui.theme.ink;
        widgets::text_fit(
            ui,
            x,
            mid - lh(18.0) / 2.0,
            lh(18.0),
            &path,
            TextStyle::new(18.0, BOLD),
            ink,
            sort.x - 12.0 - x,
        );
    }
}

/// What opens over Files: the sort picker.
pub fn over(ui: &mut Ui<Action>, view: &FilesView) {
    if view.sorting {
        let choices: Vec<Choice<Action>> = Sort::ALL
            .iter()
            .map(|o| Choice {
                label: o.label(ui.locale()),
                action: act(FilesAction::Sort(*o)),
                chosen: *o == view.sort,
            })
            .collect();
        picker::picker(
            ui,
            Rect::new(0.0, 0.0, 800.0, 480.0),
            ui.tr("Sort files"),
            &choices,
            act(FilesAction::CloseMenu),
        );
    }
}

/// `.seg` with the grid and list buttons.
fn segments_switch(ui: &mut Ui<Action>, r: Rect, layout: Layout) {
    let t = ui.theme;
    let (surface, line, ink_2, tint, accent, accent_ink, hover) =
        (t.surface, t.line, t.ink_2, t.accent_tint, t.accent, t.accent_ink, t.hover);
    ui.push(Step::Box { r, radius: 12.0, fill: surface, ring: Some(Ring::inset(line, 1.0)) });
    for (i, (l, icon)) in [(Layout::Grid, Icon::LayoutGrid), (Layout::List, Icon::List)].into_iter().enumerate() {
        let b = Rect::new(r.x + 3.0 + i as f32 * 45.0, r.y + 3.0, 42.0, 38.0);
        let action = act(FilesAction::Layout(l));
        let ink = if l == layout {
            ui.push(Step::Box { r: b, radius: 9.0, fill: tint, ring: Some(Ring::inset(accent, 1.5)) });
            accent_ink
        } else {
            if ui.is_pressed(&action) {
                ui.push(Step::Box { r: b, radius: 9.0, fill: hover, ring: None });
            }
            ink_2
        };
        ui.push(Step::Icon { icon, x: b.center_x() - 9.0, y: b.center_y() - 9.0, size: 18.0, color: ink });
        ui.hit(b, action);
    }
}

/// A file's result as a pill (`.pill` with the mockups' tones; Printed and Printing have none).
fn outcome_pill(ui: &mut Ui<Action>, x: f32, y: f32, size: f32, o: Outcome) -> f32 {
    let t = ui.theme;
    let (fill, ink) = match o {
        Outcome::New => (t.accent_tint, t.accent_ink),
        Outcome::Failed => (t.bad_tint, t.bad),
        Outcome::Cancelled => (t.warn_tint, t.warn),
        Outcome::Printed(_) | Outcome::Printing => (Color::TRANSPARENT, t.ink),
    };
    let label = o.label(ui.locale());
    let style = TextStyle::new(size, CONTROL);
    let w = 9.0 + ui.measure(&label, &style) + 11.0;
    let h = lh(size) + 8.0;
    if fill.a > 0 {
        ui.push(Step::Box { r: Rect::new(x, y, w, h), radius: h / 2.0, fill, ring: None });
    }
    widgets::text(ui, x + 9.0, y + 4.0, lh(size), &label, style, ink);
    w
}

fn pill_width(ui: &Ui<Action>, size: f32, o: Outcome) -> f32 {
    9.0 + ui.measure(&o.label(ui.locale()), &TextStyle::new(size, CONTROL)) + 11.0
}

/// The line under a file's name: the first filament's color, its types, and the slicer's time.
fn facts(s: &State, e: &Entry) -> (Option<Color>, String) {
    let Some(meta) = s.files.meta(&e.path) else { return (None, String::new()) };
    // The first tool's color, as `file_tools` gives it, without building every tool.
    let first = meta.tools.first().map_or(0, |&t| t as usize);
    let color =
        meta.filament_colors.get(first).and_then(|c| crate::data::qbox::color(&serde_json::Value::String(c.clone())));
    let parts: Vec<String> = [filament_summary(meta), meta.estimated_time.map(|t| format::duration(t, s.language()))]
        .into_iter()
        .flatten()
        .collect();
    (color, parts.join(" · "))
}

/// The dot and facts on one line at `top`, 13 px in a 19.5 line.
fn facts_line(ui: &mut Ui<Action>, x: f32, top: f32, width: f32, color: Option<Color>, text: &str) {
    let ink_2 = ui.theme.ink_2;
    let mut tx = x;
    if let Some(c) = color {
        ui.push(Step::Box {
            r: Rect::new(x, top + (lh(13.0) - 10.0) / 2.0, 10.0, 10.0),
            radius: 5.0,
            fill: c,
            ring: None,
        });
        tx += 16.0;
    }
    widgets::text_fit(ui, tx, top, lh(13.0), text, TextStyle::new(13.0, 400), ink_2, (x + width - tx).max(0.0));
}

/// The picture in `pic`, centered, or an icon where there is none.
fn picture(
    ui: &mut Ui<Action>,
    s: &State,
    pic: Rect,
    path: Option<&str>,
    size: u32,
    icon: Icon,
    icon_size: f32,
    icon_color: Color,
) {
    match path.and_then(|p| s.files.thumb(p, size)) {
        Some(img) => {
            let (x, y) =
                ((pic.center_x() - img.width as f32 / 2.0).round(), (pic.center_y() - img.height as f32 / 2.0).round());
            ui.push(Step::Image {
                image: img.clone(),
                x: x as i32,
                y: y as i32,
                clip: pic,
                radii: [0.0; 4],
                opacity: 1.0,
            });
        }
        None => ui.push(Step::Icon {
            icon,
            x: pic.center_x() - icon_size / 2.0,
            y: pic.center_y() - icon_size / 2.0,
            size: icon_size,
            color: icon_color,
        }),
    }
}

/// The line under a folder's name: "Folder", with when it last changed when the printer says.
fn folder_line(s: &State, e: &Entry) -> String {
    if e.modified > 0.0 {
        match s.language() {
            crate::data::i18n::Language::Hungarian => {
                format!("Mappa · módosítva {}", format::ago(e.modified, s.now, s.language()))
            }
            crate::data::i18n::Language::English => {
                format!("Folder · changed {}", format::ago(e.modified, s.now, s.language()))
            }
            crate::data::i18n::Language::Russian => {
                format!("Папка · изменена {}", format::ago(e.modified, s.now, s.language()))
            }
            crate::data::i18n::Language::Chinese => {
                format!("文件夹 · {}修改", format::ago(e.modified, s.now, s.language()))
            }
            crate::data::i18n::Language::Japanese => {
                format!("フォルダー · {}に変更", format::ago(e.modified, s.now, s.language()))
            }
        }
    } else {
        crate::data::i18n::text(s.language(), "Folder").to_string()
    }
}

/// The mockups' grid card.
fn grid_card(ui: &mut Ui<Action>, s: &State, item: Item, o: Outcome, r: Rect) {
    let t = ui.theme;
    let (surface, line, inset, ink, ink_3, accent_ink) = (t.surface, t.line, t.inset, t.ink, t.ink_3, t.accent_ink);
    let action = match item {
        Item::Folder(e) => act(FilesAction::Folder(e.path.clone())),
        Item::File(e) => act(FilesAction::File(e.path.clone())),
    };
    let fill = if ui.is_pressed(&action) { surface.mix(Color::WHITE, 0.05) } else { surface };
    ui.push(Step::Box { r, radius: 14.0, fill, ring: Some(Ring::outset(line, 1.0)) });
    let pic = Rect::new(r.x + 8.0, r.y + 8.0, r.w - 16.0, 150.0);
    ui.push(Step::Box { r: pic, radius: 12.0, fill: inset, ring: None });
    let name_top = pic.bottom() + 6.0;
    let facts_top = name_top + 18.75 + 6.0;
    let tx = r.x + 12.0;
    let tw = r.w - 24.0;
    match item {
        Item::Folder(e) => {
            picture(ui, s, pic, None, GRID_THUMB, folder_icon(&e.path), 40.0, accent_ink);
            widgets::text_fit(ui, tx, name_top, 18.75, &e.name, TextStyle::new(15.0, BOLD), ink, tw);
            facts_line(ui, tx, facts_top, tw, None, &folder_line(s, e));
        }
        Item::File(e) => {
            picture(ui, s, pic, Some(&e.path), GRID_THUMB, Icon::Layers, 26.0, ink_3);
            outcome_pill(ui, pic.x + 6.0, pic.y + 6.0, 12.0, o);
            widgets::text_fit(
                ui,
                tx,
                name_top,
                18.75,
                &format::display_name(&e.name),
                TextStyle::new(15.0, BOLD),
                ink,
                tw,
            );
            let (color, text) = facts(s, e);
            facts_line(ui, tx, facts_top, tw, color, &text);
        }
    }
    ui.hit(r, action);
}

/// How far a 14 px corner of `card` cuts into a line across it at `y`.
fn corner_cut(card: Rect, y: f32) -> f32 {
    let r = 14.0;
    let dy = if y < card.y + r {
        card.y + r - y
    } else if y > card.bottom() - r {
        y - (card.bottom() - r)
    } else {
        return 0.0;
    };
    r - (r * r - dy.min(r) * dy.min(r)).sqrt()
}

/// The mockups' list row.
fn list_row(ui: &mut Ui<Action>, s: &State, item: Item, o: Outcome, r: Rect, border: bool, v: Rect) {
    let t = ui.theme;
    let (line, inset, ink, ink_3, hover, accent_ink) = (t.line, t.inset, t.ink, t.ink_3, t.hover_2, t.accent_ink);
    let action = match item {
        Item::Folder(e) => act(FilesAction::Folder(e.path.clone())),
        Item::File(e) => act(FilesAction::File(e.path.clone())),
    };
    if ui.is_pressed(&action) {
        ui.push(Step::Box { r: r.inset_xy(3.0, 3.0), radius: 10.0, fill: hover, ring: None });
    }
    if border {
        let cut = corner_cut(v, r.y);
        ui.push(Step::Box { r: Rect::new(r.x + cut, r.y, r.w - 2.0 * cut, 1.0), radius: 0.0, fill: line, ring: None });
    }
    let cy = r.y + (if border { 1.0 } else { 0.0 }) + (r.h - if border { 1.0 } else { 0.0 }) / 2.0;
    let pic = Rect::new(r.x + 12.0, cy - 26.0, 52.0, 52.0);
    ui.push(Step::Box { r: pic, radius: 8.0, fill: inset, ring: None });
    let chevron_x = r.right() - 12.0 - 20.0;
    ui.push(Step::Icon { icon: Icon::ChevronRight, x: chevron_x, y: cy - 10.0, size: 20.0, color: ink_3 });
    let tx = pic.right() + 12.0;
    let top = cy - (lh(16.0) + lh(13.0)) / 2.0;
    let (name, right, color, text) = match item {
        Item::Folder(e) => {
            picture(ui, s, pic, None, LIST_THUMB, folder_icon(&e.path), 24.0, accent_ink);
            (e.name.clone(), chevron_x - 12.0, None, folder_line(s, e))
        }
        Item::File(e) => {
            picture(ui, s, pic, Some(&e.path), LIST_THUMB, Icon::Layers, 18.0, ink_3);
            let pw = pill_width(ui, 13.0, o);
            let px = chevron_x - 12.0 - pw;
            outcome_pill(ui, px, cy - (lh(13.0) + 8.0) / 2.0, 13.0, o);
            let (color, text) = facts(s, e);
            (format::display_name(&e.name), px - 12.0, color, text)
        }
    };
    widgets::text_fit(ui, tx, top, lh(16.0), &name, TextStyle::new(16.0, BOLD), ink, right - tx);
    facts_line(ui, tx, top + lh(16.0), right - tx, color, &text);
    ui.hit(r, action);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::files::Listing;

    fn state(n: usize) -> State {
        let mut s = State::default();
        let e = |i: usize| Entry { name: format!("f{i}.gcode"), path: format!("f{i}.gcode"), modified: i as f64 };
        s.files.listing = Some(Listing {
            path: String::new(),
            dirs: vec![
                Entry { name: "USB".into(), path: "USB".into(), modified: 0.0 },
                Entry { name: "Calibration".into(), path: "Calibration".into(), modified: 0.0 },
            ],
            files: (0..n).map(e).collect(),
        });
        s.files.sort(Sort::Newest);
        s
    }

    #[test]
    fn a_cards_color_is_its_first_tools() {
        use crate::data::files::file_tools;
        use crate::data::job::FileMeta;
        let colors = vec!["#112233".to_string(), "#445566".to_string(), "#778899".to_string()];
        for (tools, filament_colors) in
            [(vec![], colors.clone()), (vec![2, 0], colors.clone()), (vec![5], colors.clone()), (vec![], vec![])]
        {
            let mut s = state(1);
            let meta = FileMeta { tools, filament_colors, ..FileMeta::default() };
            s.files.meta.insert("f0.gcode".into(), Some(meta.clone()));
            let entry = s.files.listing.as_ref().unwrap().files[0].clone();
            assert_eq!(facts(&s, &entry).0, file_tools(&meta).0.first().and_then(|t| t.color), "{meta:?}");
        }
    }

    #[test]
    fn the_shown_results_are_each_files_own() {
        use crate::data::files::outcome;
        let job = |i: usize, start: f64, status: &str| PastPrint {
            job_id: String::new(),
            filename: format!("f{i}.gcode"),
            start_time: start,
            status: status.into(),
        };
        let statuses = ["completed", "cancelled", "in_progress", "error", "completed", "klippy_shutdown"];
        let history: Vec<PastPrint> =
            (0..120).rev().map(|k| job((k * 7) % 13, k as f64 / 10.0, statuses[(k * 5) % statuses.len()])).collect();
        let s = state(16);
        let view = FilesView { tab: FilesTab::Folders, ..FilesView::default() };
        let mut shown: Vec<Item> = items(&s, &view).collect();
        shown.extend(items(&s, &FilesView::default()));
        let expect: Vec<Outcome> = shown
            .iter()
            .map(|it| match it {
                Item::File(e) => outcome(&history, &e.path, e.modified),
                Item::Folder(_) => Outcome::New,
            })
            .collect();
        assert!(expect.iter().any(|o| matches!(o, Outcome::Printed(n) if *n > 1)));
        assert!(expect.contains(&Outcome::New) && expect.contains(&Outcome::Cancelled));
        assert_eq!(outcomes(&history, &shown), expect);
    }

    #[test]
    fn only_files_on_screen_are_visible() {
        let s = state(40);
        let mut view = FilesView::default();
        let (paths, size) = visible_files(&s, &view);
        assert_eq!(size, GRID_THUMB);
        assert_eq!(paths.len(), 8, "two rows of four, the second cut by the screen's bottom");
        assert_eq!(paths[0], "f39.gcode", "newest first, and no folders on Files");
        view.layout = Layout::List;
        let (paths, _) = visible_files(&s, &view);
        assert_eq!(paths.len(), 7);
        view.scroll = 66.0 * 10.0;
        assert_eq!(visible_files(&s, &view).0[0], "f29.gcode");
        assert_eq!(max_scroll(Layout::List, 40), 40.0 * 66.0 - viewport().h);
    }

    #[test]
    fn folders_tab_lists_the_roots_folders_but_usb() {
        let s = state(3);
        let view = FilesView { tab: FilesTab::Folders, ..FilesView::default() };
        let names: Vec<String> = items(&s, &view)
            .map(|it| match it {
                Item::Folder(e) => format!("dir {}", e.name),
                Item::File(e) => e.name.clone(),
            })
            .collect();
        assert_eq!(names, vec!["dir Calibration"]);
        assert!(usb_present(&s, &view));
        let mut no_usb = state(3);
        no_usb.files.listing.as_mut().unwrap().dirs.remove(0);
        assert!(!usb_present(&no_usb, &view), "USB hides with no drive in");
    }

    #[test]
    fn back_goes_up_a_folder_and_tabs_show_at_the_top() {
        let view = FilesView { tab: FilesTab::Usb, path: "USB/prints/old".into(), ..FilesView::default() };
        assert!(!view.at_top());
        assert_eq!(view.parent(), "USB/prints");
        let top = FilesView { tab: FilesTab::Usb, path: "USB".into(), ..FilesView::default() };
        assert!(top.at_top());
        let folder = FilesView { tab: FilesTab::Folders, path: "Calibration".into(), ..FilesView::default() };
        assert_eq!(folder.parent(), "");
    }
}
