//! What Files and the print setup ask of Moonraker and the file system, with the calls VO UI makes for them: the
//! folder (`server.files.get_directory`), print history (`server.history.list`), each file's metadata
//! (`server.files.metadata`, and `server.files.metascan` once for a file that doesn't name its tools), the bed mesh
//! profiles, each tool's source, and Start print. Metadata is asked for only for files on the screen (or every file
//! of the folder while sorting by time, whose times are kept until each file changes), a few at a time and one at a
//! time while a print runs; pictures are decoded one at a time and only for files on the screen, and a screen's worth
//! more are kept for scrolling back. Leaving Files keeps the print history, the files' times, the metadata of the
//! files on the screen, and a small folder's listing; answers that come after are dropped.

use super::{App, Event, Req};
use crate::data::commands::{self, Call};
use crate::data::files::{self, match_slots, parse_listing, PastPrint, Sort, HISTORY_JOBS, HISTORY_PAGE};
use crate::data::job::FileMeta;
use crate::data::qbox;
use crate::gfx::image::Image;
use crate::screens::files::{self as screen, FilesAction};
use crate::screens::print_setup::{self, Setup};
use crate::screens::{scroll, Tab};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;

/// Metadata requests in flight at once.
const META_AT_ONCE: usize = 4;
/// While a print runs, so Moonraker keeps its time for the print.
const META_AT_ONCE_PRINTING: usize = 1;
/// Files' metadata kept while Files shows, the files on the screen and the latest answered (about 0.5 kB each).
const META_KEPT: usize = 48;
/// The most files and folders a listing may hold to be kept when the operator leaves Files (about 150 B each).
const LISTING_KEPT: usize = 300;
/// Pictures kept off the screen, at least, for scrolling back; at most a screen's worth more.
const THUMBS_SPARE: usize = 6;
/// While sorting by time, the order is redone after this many answers, and when the last arrives.
const RESORT_EVERY: usize = 25;

/// What a Files request was for.
pub enum FilesReq {
    Listing(String),
    History(usize),
    /// A file's metadata, for its card and its time; the file's modified time in the listing it was asked from.
    Meta(String, f64),
    /// The print setup's metadata, read again whatever is cached, as VO UI's dialog does.
    SetupMeta(String),
    Rescan(String),
    Profiles,
    Start(StartStep),
}

/// The steps of Start print, in the order VO UI sends them.
#[derive(Clone, Debug, PartialEq)]
pub enum StartStep {
    Slots(String),
    Choice(String),
    Print,
}

/// A picture decoded on a worker.
pub struct Decoded {
    path: String,
    size: u32,
    image: Option<Image>,
    /// [`Work::decodes`] when it was started: a picture decoded for a Files that was left since is dropped.
    run: u32,
}

/// A change Moonraker announced to the print history.
#[derive(Clone, Debug)]
enum HistoryChange {
    /// A job added or finished: it replaces the job with its ID, else comes first.
    Put(PastPrint),
    /// A job deleted, by its ID.
    Delete(String),
}

impl HistoryChange {
    fn apply(&self, jobs: &mut Vec<PastPrint>) {
        match self {
            HistoryChange::Put(job) => match jobs.iter_mut().find(|j| j.job_id == job.job_id && !job.job_id.is_empty())
            {
                Some(old) => *old = job.clone(),
                None => jobs.insert(0, job.clone()),
            },
            HistoryChange::Delete(id) => jobs.retain(|j| j.job_id != *id),
        }
    }
}

/// Files' requests and workers under way.
#[derive(Default)]
pub struct Work {
    /// The folder being listed.
    listing: Option<String>,
    /// The folder shown changed and is read again, at most once a second as VO UI does.
    relist: bool,
    listed_at: Option<std::time::Instant>,
    /// History is being read.
    history: bool,
    history_read: bool,
    /// Jobs Moonraker announced added, finished, or deleted while history is being read, applied again to each page
    /// that comes, which may be from before them (VO UI's `changeJobs`).
    history_changes: Vec<HistoryChange>,
    metas: HashSet<String>,
    answered: usize,
    /// Pictures wanted: path, size, file.
    thumbs: Vec<(String, u32, PathBuf)>,
    decoding: bool,
    /// Counts the times Files was left or Moonraker reconnected, which forget a decode under way: one that never ends,
    /// as on a pulled USB stick, doesn't hold back the next visit's pictures.
    decodes: u32,
    start: Vec<StartStep>,
    choice_sent: bool,
    /// The file Start print is starting, kept should the operator leave the print setup meanwhile.
    start_file: String,
    /// The scroll when a drag began.
    drag: Option<f32>,
    rescanned: HashSet<String>,
    /// Pictures that couldn't be decoded, not tried again while Files is shown.
    failed: HashSet<(String, u32)>,
    /// The files on the screen at the last frame, with the size their pictures are drawn at.
    visible: Vec<(String, u32)>,
    /// How far through the listing's files the time sort's requests have gone.
    cursor: usize,
    /// Files whose metadata was answered, oldest first, for keeping the latest [`META_KEPT`].
    meta_seen: VecDeque<String>,
    /// Pictures decoded or shown, least recently first.
    thumb_seen: VecDeque<(String, u32)>,
}

impl App {
    /// Back to nothing in flight, as after Moonraker reconnects.
    pub(super) fn files_reset(&mut self) {
        let rescanned = std::mem::take(&mut self.files.rescanned);
        let decodes = self.files.decodes.wrapping_add(1);
        // A kept listing is read again, and metadata asked again, since files may have changed meanwhile. Times are
        // kept by each file's modified time.
        self.files = Work { rescanned, decodes, relist: true, ..Work::default() };
        let setup = self.view.setup.as_ref().map(|s| s.filename.as_str());
        self.state.files.meta.retain(|k, _| Some(k.as_str()) == setup);
        if let Some(setup) = self.view.setup.as_mut() {
            setup.starting = false;
        }
    }

    /// Drops what Files held, when the operator leaves it. The print history stays, kept current by Moonraker's
    /// history notices, so the next visit doesn't read it again.
    fn files_drop(&mut self) {
        let shown: Vec<String> = self.files.visible.iter().map(|(p, _)| p.clone()).collect();
        self.state.files.leave(&shown, LISTING_KEPT);
        self.files.thumbs.clear();
        self.files.failed.clear();
        self.files.thumb_seen.clear();
        self.files.meta_seen.clear();
        self.files.decoding = false;
        self.files.decodes = self.files.decodes.wrapping_add(1);
    }

    /// After the rail changes screens.
    pub(super) fn files_tab(&mut self) {
        self.view.setup = None;
        self.view.files.sorting = false;
        if self.view.tab != Tab::Files {
            self.files_drop();
        }
    }

    /// Opens the print setup for `name`, coming back to `from`.
    pub(super) fn open_setup(&mut self, name: &str, from: Tab) {
        self.view.dialog = None;
        self.view.tab = Tab::Files;
        self.view.setup = Some(Setup { from, ..Setup::new(name) });
        self.request(
            "server.files.metadata",
            json!({ "filename": name }),
            Req::Files(FilesReq::SetupMeta(name.into())),
        );
        self.request(
            "printer.objects.query",
            json!({"objects": {"bed_mesh": ["profiles"]}}),
            Req::Files(FilesReq::Profiles),
        );
    }

    pub(super) fn files_act(&mut self, a: FilesAction) {
        let view = &mut self.view.files;
        match a {
            FilesAction::Tab(tab) => {
                view.tab = tab;
                view.scroll = 0.0;
                let path = screen::FilesView::tab_path(tab).to_string();
                self.files_act(FilesAction::Folder(path))
            }
            FilesAction::Up => {
                let parent = view.parent();
                self.files_act(FilesAction::Folder(parent))
            }
            FilesAction::Folder(path) => {
                if path != view.path {
                    view.path = path;
                    view.scroll = 0.0;
                    self.state.files.listing = None;
                    self.state.files.error = None;
                    self.state.files.order.clear();
                    self.state.files.meta.clear();
                    self.state.files.thumbs.clear();
                    self.files.thumbs.clear();
                }
                // Touching the folder shown reads it again after it couldn't be read.
                self.state.files.error = None;
            }
            FilesAction::Layout(l) => {
                view.layout = l;
                view.scroll = 0.0;
            }
            FilesAction::SortMenu => view.sorting = true,
            FilesAction::Sort(o) => {
                view.sort = o;
                view.sorting = false;
                view.scroll = 0.0;
                self.state.files.sort(o);
            }
            FilesAction::CloseMenu => {
                view.sorting = false;
                if let Some(setup) = self.view.setup.as_mut() {
                    setup.choosing_mesh = false;
                }
            }
            FilesAction::File(path) => self.open_setup(&path, Tab::Files),
            FilesAction::Back => {
                let from = self.view.setup.take().map_or(Tab::Files, |s| s.from);
                self.view.tab = from;
                if from != Tab::Files {
                    self.files_drop();
                }
            }
            FilesAction::Slot(_, _) | FilesAction::External => self.choose_source(a),
            FilesAction::MeshMenu => {
                if let Some(setup) = self.view.setup.as_mut() {
                    setup.choosing_mesh = true;
                }
            }
            FilesAction::Mesh(value) => {
                if let Some(setup) = self.view.setup.as_mut() {
                    setup.mesh = Some(value);
                    setup.choosing_mesh = false;
                }
            }
            FilesAction::PolarCooler(on) => {
                if let Some(setup) = self.view.setup.as_mut() {
                    setup.polar_cooler = Some(on);
                }
            }
            FilesAction::Start => self.start_print(),
        }
    }

    /// A tool's Box slot or the external spool chosen in the print setup, while Use QIDI Box is on.
    fn choose_source(&mut self, a: FilesAction) {
        let Some(setup) = self.view.setup.as_ref() else { return };
        let i = print_setup::info(&self.state, setup);
        let (Some((tools, _)), true, true) = (i.tools.clone(), i.has_box, i.use_box) else { return };
        let slots = i.qbox.slots.clone();
        let Some(setup) = self.view.setup.as_mut() else { return };
        match a {
            FilesAction::Slot(tool, slot) => print_setup::choose_slot(setup, &tools, &slots, tool, slot),
            FilesAction::External => print_setup::choose_external(setup, &tools, &slots),
            _ => {}
        }
    }

    /// Start print: each tool's source, the print's choices, then the print, each after the last succeeded.
    fn start_print(&mut self) {
        let Some(setup) = self.view.setup.as_ref() else { return };
        if !print_setup::info(&self.state, setup).can_start {
            return;
        }
        let (slots, choice) = print_setup::start_scripts(&self.state, setup);
        self.files.start = [slots.map(StartStep::Slots), choice.map(StartStep::Choice), Some(StartStep::Print)]
            .into_iter()
            .flatten()
            .collect();
        self.files.choice_sent = false;
        self.files.start_file = setup.filename.clone();
        if let Some(setup) = self.view.setup.as_mut() {
            setup.starting = true;
            setup.error = None;
        }
        self.next_start_step();
    }

    fn next_start_step(&mut self) {
        if self.files.start.is_empty() {
            // Started: Home shows the print, as VO UI goes home and says what it started.
            let name = crate::data::format::display_name(&self.files.start_file);
            let text = match self.state.language() {
                crate::data::i18n::Language::Hungarian => format!("Nyomtatás · {name}"),
                crate::data::i18n::Language::Chinese => format!("正在打印 {name}"),
                crate::data::i18n::Language::Japanese => format!("{name} を印刷中"),
                crate::data::i18n::Language::English => format!("Printing {name}"),
                crate::data::i18n::Language::Russian => format!("Печать: {name}"),
            };
            self.toast(crate::ui::toast::Toast::ok(text, std::time::Instant::now()));
            self.view.setup = None;
            self.view.tab = Tab::Home;
            self.files_drop();
            return;
        }
        let step = self.files.start.remove(0);
        let filename = self.files.start_file.clone();
        let call = match &step {
            StartStep::Slots(script) => Call::gcode(script.clone()),
            StartStep::Choice(script) => {
                self.files.choice_sent = true;
                Call::gcode(script.clone())
            }
            StartStep::Print => commands::print_start(&filename),
        };
        self.request(call.method, call.params, Req::Files(FilesReq::Start(step)));
    }

    pub(super) fn files_reply(&mut self, r: FilesReq, v: Value) {
        match r {
            FilesReq::Listing(path) => {
                self.files.listing = None;
                if self.view.tab != Tab::Files {
                    // Left meanwhile: read again the next visit.
                    self.files.relist = true;
                } else if path == self.view.files.path {
                    self.state.files.set_listing(parse_listing(&path, &v));
                    self.state.files.error = None;
                    self.state.files.sort(self.view.files.sort);
                    self.files.cursor = 0;
                }
            }
            FilesReq::History(start) => {
                let jobs = v["jobs"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                let history = &mut self.state.files.history;
                if start == 0 {
                    history.clear();
                }
                // A job added since the last page moved the pages along by one, so one may come again.
                for job in jobs.iter().filter_map(PastPrint::parse) {
                    if job.job_id.is_empty() || !history.iter().any(|j| j.job_id == job.job_id) {
                        history.push(job);
                    }
                }
                for change in &self.files.history_changes {
                    change.apply(history);
                }
                history.truncate(HISTORY_JOBS);
                let next = start + HISTORY_PAGE;
                let more = jobs.len() == HISTORY_PAGE && next < HISTORY_JOBS;
                if more && self.view.tab == Tab::Files {
                    self.request(
                        "server.history.list",
                        json!({"limit": HISTORY_PAGE, "start": next, "order": "desc"}),
                        Req::Files(FilesReq::History(next)),
                    );
                } else {
                    self.files.history = false;
                    self.files.history_changes.clear();
                    // Left before the last page: read whole the next visit.
                    if more {
                        self.files.history_read = false;
                    }
                }
            }
            FilesReq::Meta(path, modified) => {
                let meta = FileMeta::parse(&path, &v);
                let timed = files::Timed { modified, estimated: meta.estimated_time };
                self.state.files.times.insert(path.clone(), timed);
                self.meta_answered(path, Some(meta));
            }
            FilesReq::SetupMeta(path) | FilesReq::Rescan(path) => {
                if self.view.tab != Tab::Files {
                    return;
                }
                let meta = FileMeta::parse(&path, &v);
                let named = !meta.tools.is_empty();
                self.state.files.meta.insert(path.clone(), Some(meta));
                let has_box = qbox::box_count(&self.state.printer) > 0;
                if let Some(setup) = self.view.setup.as_mut().filter(|s| s.filename == path) {
                    // Matched again for what the file now says, as VO UI matches once per file's tools.
                    setup.matched = false;
                }
                // Moonraker's extractor runs as a process of its own: not while a print runs, and not for a file
                // whose metadata says the extractor already looked for its tools.
                let looked = v.get("referenced_tools").is_some();
                let printing = self.state.printer.job_active();
                if has_box && !named && !looked && !printing && self.files.rescanned.insert(path.clone()) {
                    self.request(
                        "server.files.metascan",
                        json!({ "filename": path }),
                        Req::Files(FilesReq::Rescan(path)),
                    );
                }
            }
            FilesReq::Profiles => {
                let profiles = v["status"]["bed_mesh"]["profiles"]
                    .as_object()
                    .map(|o| o.keys().cloned().collect())
                    .unwrap_or_default();
                self.state.files.profiles = Some(profiles);
            }
            FilesReq::Start(_) => self.next_start_step(),
        }
    }

    pub(super) fn files_refused(&mut self, r: FilesReq, message: &str) {
        match r {
            FilesReq::Listing(path) => {
                self.files.listing = None;
                if path == self.view.files.path {
                    self.state.files.listing = None;
                    self.state.files.error = Some(message.to_string());
                }
            }
            FilesReq::History(_) => {
                self.files.history = false;
                self.files.history_changes.clear();
            }
            // Not kept as the file's time: asked again the next visit.
            FilesReq::Meta(path, _) => self.meta_answered(path, None),
            FilesReq::SetupMeta(path) => {
                self.state.files.meta.entry(path).or_insert(None);
            }
            FilesReq::Rescan(_) => {}
            FilesReq::Profiles => self.state.files.profiles = Some(Vec::new()),
            FilesReq::Start(step) => {
                self.files.start.clear();
                if step == StartStep::Print && self.files.choice_sent {
                    self.send(Call::gcode(commands::PRINT_CHOICE_CLEAR.into()));
                }
                if let Some(setup) = self.view.setup.as_mut() {
                    setup.starting = false;
                    setup.error = Some(message.to_string());
                }
            }
        }
    }

    /// A file's metadata was answered, or refused (None). A frame is drawn only when the file is on the screen or
    /// the order changed; otherwise the next requests go at once.
    fn meta_answered(&mut self, path: String, meta: Option<FileMeta>) {
        self.files.metas.remove(&path);
        self.files.answered += 1;
        if self.view.tab != Tab::Files {
            return;
        }
        let shown = self.files.visible.iter().any(|(p, _)| *p == path);
        self.state.files.meta.insert(path.clone(), meta);
        self.files.meta_seen.push_back(path);
        if shown | self.resort_by_time() {
            self.dirty = true;
        } else {
            self.files_ask();
        }
    }

    /// Redoes the time order every [`RESORT_EVERY`] answers and with the last; true when it did. The last is the
    /// answer that leaves nothing asked with every file of the folder asked: while a print runs only one request is
    /// out at a time, so nothing asked alone holds after every answer.
    fn resort_by_time(&mut self) -> bool {
        let listed = self.state.files.listing.as_ref().map_or(0, |l| l.files.len());
        let last = self.files.metas.is_empty() && self.files.cursor >= listed;
        let due = last || self.files.answered.is_multiple_of(RESORT_EVERY);
        if self.view.files.sort == Sort::Time && due {
            let before = std::mem::take(&mut self.state.files.order);
            self.state.files.sort(Sort::Time);
            return self.state.files.order != before;
        }
        false
    }

    pub(super) fn files_done(&mut self, d: Decoded) {
        if d.run != self.files.decodes {
            return;
        }
        self.files.decoding = false;
        let key = (d.path, d.size);
        match d.image {
            Some(image) => {
                self.state.files.thumbs.insert(key.clone(), std::rc::Rc::new(image));
                self.files.thumb_seen.push_back(key);
            }
            None => {
                self.files.failed.insert(key);
            }
        }
        self.dirty = true;
    }

    /// Moonraker says a file changed: what Files shows of it is read again.
    pub(super) fn files_changed(&mut self, params: &Value) {
        let parent = |p: &str| p.rsplit_once('/').map_or("", |(dir, _)| dir).to_string();
        let shown = self.view.files.path.clone();
        for key in ["item", "source_item"] {
            let item = &params[0][key];
            let Some(path) = item["path"].as_str().filter(|_| item["root"].as_str() == Some("gcodes")) else {
                continue;
            };
            self.state.files.meta.remove(path);
            let inside = format!("{path}/");
            self.state.files.times.retain(|p, _| p != path && !p.starts_with(&inside));
            self.state.files.thumbs.retain(|(p, _), _| p != path);
            // Only a change in the folder shown, or to the folder itself, reads it again.
            if parent(path) == shown || path == shown || shown.starts_with(&format!("{path}/")) {
                self.files.relist = true;
                self.dirty = true;
            }
        }
    }

    /// Moonraker says print history changed: a job added, finished, or deleted is taken in place, and also into the
    /// pages of a read under way; anything else is read again.
    pub(super) fn files_history(&mut self, params: &Value) {
        if !self.files.history_read {
            return;
        }
        let change = &params[0];
        let change = match (change["action"].as_str(), PastPrint::parse(&change["job"])) {
            (Some("added" | "finished"), Some(job)) => HistoryChange::Put(job),
            (Some("deleted"), Some(job)) if !job.job_id.is_empty() => HistoryChange::Delete(job.job_id),
            _ => {
                self.files.history_read = false;
                return;
            }
        };
        change.apply(&mut self.state.files.history);
        self.state.files.history.truncate(HISTORY_JOBS);
        // A job without an ID can't be told from the pages' own, so it isn't put in them again.
        if self.files.history && !matches!(&change, HistoryChange::Put(j) if j.job_id.is_empty()) {
            self.files.history_changes.push(change);
        }
    }

    fn request_listing(&mut self) {
        let path = self.view.files.path.clone();
        let rooted = if path.is_empty() { "gcodes".to_string() } else { format!("gcodes/{path}") };
        self.files.listing = Some(path.clone());
        self.files.relist = false;
        self.files.listed_at = Some(std::time::Instant::now());
        self.request(
            "server.files.get_directory",
            json!({"path": rooted, "extended": false}),
            Req::Files(FilesReq::Listing(path)),
        );
    }

    /// A finger dragging on Files or the print setup scrolls it.
    pub(super) fn files_drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        if self.view.tab != Tab::Files || self.view.dialog.is_some() {
            return;
        }
        let target = match self.view.setup.as_mut() {
            Some(setup) if !setup.choosing_mesh => {
                let max = setup.most.get();
                Some((&mut setup.scroll, max))
            }
            None if !self.view.files.sorting => {
                let n = screen::item_count(&self.state, &self.view.files);
                let max = screen::max_scroll(self.view.files.layout, n);
                Some((&mut self.view.files.scroll, max))
            }
            _ => None,
        };
        let Some((scroll, max)) = target else { return };
        let base = *self.files.drag.get_or_insert(*scroll);
        self.dirty |= scroll::pixels(scroll, base, from.1, to.1, max);
    }

    pub(super) fn files_drag_end(&mut self) {
        self.files.drag = None;
    }

    /// Before a frame: reads what Files or the print setup is about to show and doesn't have yet, and lets go of
    /// pictures no longer on the screen.
    pub(super) fn files_fetch(&mut self) {
        if self.view.tab != Tab::Files || !self.state.connected {
            return;
        }
        let mut keep: Vec<(String, u32)> = Vec::new();
        let mut want: Vec<(String, u32)> = Vec::new();
        if let Some(setup) = self.view.setup.clone() {
            keep.push((setup.filename.clone(), print_setup::THUMB));
            want.push((setup.filename.clone(), print_setup::THUMB));
            let meta = self.state.files.meta(&setup.filename).cloned();
            if let (false, Some(meta)) = (setup.matched, meta) {
                if !self.loading.contains("filament-list") {
                    let b = qbox::derive(&self.state.printer);
                    let mapping = if b.box_count > 0 {
                        match_slots(&files::file_tools(&meta).0, &b.slots)
                    } else {
                        Default::default()
                    };
                    if let Some(s) = self.view.setup.as_mut() {
                        s.mapping = mapping;
                        s.matched = true;
                    }
                }
            }
        } else {
            let listed = self.state.files.listing.as_ref().is_some_and(|l| l.path == self.view.files.path);
            let rested = self.files.listed_at.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(1));
            let again = listed && self.files.relist && rested;
            if self.files.listing.is_none() && ((!listed && self.state.files.error.is_none()) || again) {
                self.request_listing();
            }
            if !self.files.history_read && !self.files.history {
                self.files.history_read = true;
                self.files.history = true;
                self.files.history_changes.clear();
                self.request(
                    "server.history.list",
                    json!({"limit": HISTORY_PAGE, "start": 0, "order": "desc"}),
                    Req::Files(FilesReq::History(0)),
                );
            }
            if self.state.files.sorted_by != Some(self.view.files.sort) {
                self.state.files.sort(self.view.files.sort);
            }
            let (paths, size) = screen::visible_files(&self.state, &self.view.files);
            self.files.visible = paths.iter().map(|p| (p.clone(), size)).collect();
            self.files_ask();
            self.prune_meta();
            for p in paths {
                keep.push((p.clone(), size));
                want.push((p, size));
            }
        }
        self.prune_thumbs(&keep);
        // The pictures on the screen are decoded, one at a time.
        let root = self.roots.get("gcodes").cloned();
        self.files.thumbs = want
            .into_iter()
            .filter(|k| !self.state.files.thumbs.contains_key(k) && !self.files.failed.contains(k))
            .filter_map(|(path, size)| {
                let meta = self.state.files.meta(&path)?;
                let thumb = meta.thumbnail_for(size)?;
                Some((path.clone(), size, root.as_ref()?.join(meta.thumbnail_path(thumb))))
            })
            .collect();
        self.decode_next();
    }

    /// Asks the metadata of the files on the screen, then while sorting by time the times of the folder's files not
    /// known yet, from where the last ask stopped, a few at a time (one while a print runs).
    fn files_ask(&mut self) {
        if !self.state.connected || self.view.setup.is_some() {
            return;
        }
        let at_once = if self.state.printer.job_active() { META_AT_ONCE_PRINTING } else { META_AT_ONCE };
        let mut room = at_once.saturating_sub(self.files.metas.len());
        let mut ask: Vec<(String, f64)> = Vec::new();
        let f = &self.state.files;
        let listing = f.listing.as_ref().filter(|l| l.path == self.view.files.path);
        for (path, _) in &self.files.visible {
            if room == 0 {
                break;
            }
            if !f.meta.contains_key(path) && !self.files.metas.contains(path) && !ask.iter().any(|(p, _)| p == path) {
                let modified =
                    listing.and_then(|l| l.files.iter().find(|e| e.path == *path)).map_or(0.0, |e| e.modified);
                ask.push((path.clone(), modified));
                room -= 1;
            }
        }
        if self.view.files.sort == Sort::Time {
            if let Some(listing) = listing {
                while room > 0 && self.files.cursor < listing.files.len() {
                    let e = &listing.files[self.files.cursor];
                    self.files.cursor += 1;
                    let known = f.time(e).is_some() || self.files.metas.contains(&e.path);
                    if !known && !ask.iter().any(|(p, _)| *p == e.path) {
                        ask.push((e.path.clone(), e.modified));
                        room -= 1;
                    }
                }
            }
        }
        for (path, modified) in ask {
            self.files.metas.insert(path.clone());
            let req = Req::Files(FilesReq::Meta(path.clone(), modified));
            self.request("server.files.metadata", json!({ "filename": path }), req);
        }
    }

    /// Keeps the metadata of the files on the screen and of the latest answered, [`META_KEPT`] in all, once the time
    /// sort's requests are done (until then, each new order can bring any file onto the screen).
    fn prune_meta(&mut self) {
        let listed = self.state.files.listing.as_ref().map_or(0, |l| l.files.len());
        let sweeping =
            self.view.files.sort == Sort::Time && (self.files.cursor < listed || !self.files.metas.is_empty());
        if sweeping {
            return;
        }
        let meta = &mut self.state.files.meta;
        let mut turns = self.files.meta_seen.len();
        while meta.len() > META_KEPT && turns > 0 {
            turns -= 1;
            let Some(path) = self.files.meta_seen.pop_front() else { break };
            if self.files.visible.iter().any(|(p, _)| *p == path) {
                self.files.meta_seen.push_back(path);
            } else {
                meta.remove(&path);
            }
        }
    }

    /// Keeps the pictures in `keep`, on the screen, and the latest others, as many as on the screen and at least
    /// [`THUMBS_SPARE`], for scrolling back without decoding them again.
    fn prune_thumbs(&mut self, keep: &[(String, u32)]) {
        let seen = &mut self.files.thumb_seen;
        let thumbs = &mut self.state.files.thumbs;
        seen.retain(|k| thumbs.contains_key(k) && !keep.contains(k));
        seen.extend(keep.iter().filter(|k| thumbs.contains_key(*k)).cloned());
        let most = keep.len() + keep.len().max(THUMBS_SPARE);
        while thumbs.len() > most {
            let Some(k) = seen.pop_front() else { break };
            if keep.contains(&k) {
                seen.push_back(k);
                break;
            }
            thumbs.remove(&k);
        }
        // Pictures not in the record (none, unless something else put them in) go with the rest off the screen.
        if thumbs.len() > most {
            thumbs.retain(|k, _| keep.contains(k));
        }
    }

    fn decode_next(&mut self) {
        if self.files.decoding || self.files.thumbs.is_empty() {
            return;
        }
        let (path, size, file) = self.files.thumbs.remove(0);
        self.files.decoding = true;
        let (tx, run) = (self.tx.clone(), self.files.decodes);
        let started = std::thread::Builder::new().name("thumbnail".into()).stack_size(256 * 1024).spawn(move || {
            let image = files::decode_thumb(&file, size);
            let _ = tx.send(Event::Files(Decoded { path, size, image, run }));
        });
        if started.is_err() {
            self.files.decoding = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::moonraker::{Incoming, Moonraker};
    use crate::screens::Action;
    use crate::ui::frame::MemoryPanel;
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::Instant;

    fn app() -> App {
        let (tx, _rx) = mpsc::channel();
        let mr =
            Moonraker::start(PathBuf::from("/nonexistent/vo-screen-files-test.sock"), tx.clone(), Event::Moonraker);
        let mut app = App::new(Box::new(MemoryPanel::new(800, 480)), mr, tx, Instant::now());
        let (state, view) = crate::fixture::load(Path::new("tests/fixtures/print-setup.json")).unwrap();
        app.state = state;
        app.view = view;
        app
    }

    /// The Start step waiting for its answer, and its request id.
    fn waiting(app: &App) -> Option<(u64, StartStep)> {
        app.pending.iter().find_map(|(id, r)| match r {
            Req::Files(FilesReq::Start(step)) => Some((*id, step.clone())),
            _ => None,
        })
    }

    fn answer(app: &mut App, id: u64, result: Result<Value, (i64, String)>) {
        app.moonraker(Incoming::Reply { id, result });
    }

    #[test]
    fn start_sends_slots_then_the_print_and_goes_home() {
        let mut app = app();
        app.act(Action::Files(FilesAction::Start));
        let (id, step) = waiting(&app).expect("the slots are saved first");
        assert_eq!(
            step,
            StartStep::Slots(
                "SAVE_VARIABLE VARIABLE=value_t0 VALUE=\"'slot1'\"\nSAVE_VARIABLE VARIABLE=value_t1 VALUE=\"'slot2'\""
                    .into()
            )
        );
        assert!(app.view.setup.as_ref().unwrap().starting);
        answer(&mut app, id, Ok(json!("ok")));
        let (id, step) = waiting(&app).unwrap();
        assert_eq!(step, StartStep::Print, "no choice sent when nothing changed");
        answer(&mut app, id, Ok(json!("ok")));
        assert!(waiting(&app).is_none());
        assert_eq!(app.view.tab, Tab::Home);
        assert!(app.view.setup.is_none());
    }

    #[test]
    fn external_spool_saves_slot16_for_every_tool_and_leaves_use_box() {
        let mut app = app();
        app.act(Action::Files(FilesAction::External));
        app.act(Action::Files(FilesAction::Start));
        let (id, step) = waiting(&app).expect("the sources are saved first");
        assert_eq!(
            step,
            StartStep::Slots(
                "SAVE_VARIABLE VARIABLE=value_t0 VALUE=\"'slot16'\"\nSAVE_VARIABLE VARIABLE=value_t1 VALUE=\"'slot16'\""
                    .into()
            )
        );
        assert!(!app.pending.values().any(|r| matches!(r, Req::Action)), "enable_box isn't saved");
        answer(&mut app, id, Ok(json!("ok")));
        let (_, step) = waiting(&app).unwrap();
        assert_eq!(step, StartStep::Print);
    }

    #[test]
    fn box_off_starts_without_sources() {
        let mut app = app();
        app.state.printer.merge(&json!({"save_variables": {"variables": {"box_count": 1, "enable_box": 0}}}));
        app.act(Action::Files(FilesAction::External));
        app.act(Action::Files(FilesAction::Slot(0, 0)));
        assert_eq!(app.view.setup.as_ref().unwrap().mapping.get(&0), Some(&1), "nothing to choose with the Box off");
        app.act(Action::Files(FilesAction::Start));
        let (_, step) = waiting(&app).unwrap();
        assert_eq!(step, StartStep::Print, "no source saved");
    }

    #[test]
    fn a_failed_start_drops_the_choice_and_says_why() {
        let mut app = app();
        app.act(Action::Files(FilesAction::Mesh("default".into())));
        app.act(Action::Files(FilesAction::Start));
        let (id, _) = waiting(&app).unwrap();
        answer(&mut app, id, Ok(json!("ok")));
        let (id, step) = waiting(&app).unwrap();
        assert_eq!(
            step,
            StartStep::Choice("VO_PRINT_CHOICE FILE=\"headphone_stand.gcode\" MESH_PROFILE=\"default\"".into())
        );
        answer(&mut app, id, Ok(json!("ok")));
        let (id, step) = waiting(&app).unwrap();
        assert_eq!(step, StartStep::Print);
        let before = app.pending.values().filter(|r| matches!(r, Req::Action)).count();
        answer(&mut app, id, Err((400, "Klipper busy".into())));
        let after = app.pending.values().filter(|r| matches!(r, Req::Action)).count();
        assert_eq!(after, before + 1, "VO_PRINT_CHOICE CLEAR=1 sent");
        let setup = app.view.setup.as_ref().unwrap();
        assert!(!setup.starting);
        assert_eq!(setup.error.as_deref(), Some("Klipper busy"));
        assert_eq!(app.view.tab, Tab::Files);
    }

    #[test]
    fn slots_toggle_and_back_returns_where_it_came_from() {
        let mut app = app();
        app.act(Action::Files(FilesAction::Slot(0, 1)));
        assert_eq!(app.view.setup.as_ref().unwrap().mapping.get(&0), None, "touching the chosen slot clears it");
        app.act(Action::Files(FilesAction::Slot(0, 0)));
        assert_eq!(app.view.setup.as_ref().unwrap().mapping.get(&0), Some(&0));
        app.act(Action::Files(FilesAction::Back));
        assert_eq!(app.view.tab, Tab::Files);
        assert!(app.view.setup.is_none());
        app.act(Action::PrintAgain("planter_ribbed.gcode".into()));
        assert_eq!(app.view.setup.as_ref().unwrap().from, Tab::Home);
        app.act(Action::Files(FilesAction::Back));
        assert_eq!(app.view.tab, Tab::Home);
        let f = &app.state.files;
        assert!(
            f.thumbs.is_empty() && f.meta("planter_ribbed.gcode").is_none(),
            "leaving Files lets go of what it held"
        );
    }

    #[test]
    fn leaving_files_forgets_a_decode_that_never_ends() {
        let mut app = app();
        app.files.decoding = true;
        let stuck = app.files.decodes;
        app.view.tab = Tab::Home;
        app.files_tab();
        assert!(!app.files.decoding, "the next visit's pictures aren't held back");
        let late = Decoded { path: "a.gcode".into(), size: 64, image: None, run: stuck };
        app.files.decoding = true;
        app.files_done(late);
        assert!(app.files.decoding && app.files.failed.is_empty(), "the old decode's answer is dropped");
    }

    #[test]
    fn print_history_is_kept_across_visits() {
        let mut app = app();
        app.files.history_read = true;
        let job = json!({"job_id": "1", "filename": "a.gcode", "status": "completed", "start_time": 1.0});
        app.state.files.history = PastPrint::parse(&job).into_iter().collect();
        app.view.tab = Tab::Home;
        app.files_tab();
        assert!(app.files.history_read && app.state.files.history.len() == 1);
        app.files_history(&json!([{"action": "added", "job": {"job_id": "2", "filename": "b.gcode", "status": "in_progress", "start_time": 2.0}}]));
        assert_eq!(app.state.files.history.len(), 2, "kept current while away");
    }

    #[test]
    fn jobs_announced_while_history_is_read_are_kept() {
        let mut app = time_sorted(0);
        app.files.history_read = false;
        app.files_fetch();
        assert!(app.files.history && app.files.history_read, "the first page is asked");
        let job = |id: &str, status: &str| json!({"job_id": id, "filename": format!("{id}.gcode"), "status": status, "start_time": 1.0});
        // Moonraker answers the first page with what it held before these.
        app.files_history(&json!([{"action": "added", "job": job("new", "in_progress")}]));
        app.files_history(&json!([{"action": "finished", "job": job("2", "completed")}]));
        app.files_history(&json!([{"action": "deleted", "job": job("3", "completed")}]));
        let page = json!({"jobs": [job("2", "in_progress"), job("3", "completed"), job("1", "completed")]});
        app.files_reply(FilesReq::History(0), page);
        let ids = |app: &App| -> Vec<(String, String)> {
            app.state.files.history.iter().map(|j| (j.job_id.clone(), j.status.clone())).collect()
        };
        let pair = |id: &str, status: &str| (id.to_string(), status.to_string());
        assert_eq!(ids(&app), [pair("new", "in_progress"), pair("2", "completed"), pair("1", "completed")]);
        assert!(!app.files.history && app.files.history_changes.is_empty());
        // Once read, a change is taken in place.
        app.files_history(&json!([{"action": "deleted", "job": job("new", "cancelled")}]));
        assert_eq!(ids(&app), [pair("2", "completed"), pair("1", "completed")]);
    }

    /// Files showing a root folder of `n` files sorted by print time, connected.
    fn time_sorted(n: usize) -> App {
        let (tx, _rx) = mpsc::channel();
        let mr =
            Moonraker::start(PathBuf::from("/nonexistent/vo-screen-files-test.sock"), tx.clone(), Event::Moonraker);
        let mut app = App::new(Box::new(MemoryPanel::new(800, 480)), mr, tx, Instant::now());
        let (state, view) = crate::fixture::load(Path::new("tests/fixtures/files-grid.json")).unwrap();
        app.state = state;
        app.view = view;
        app.state.connected = true;
        app.state.files = files::Files::default();
        app.view.tab = Tab::Files;
        app.view.setup = None;
        app.view.files.path = String::new();
        app.view.files.sort = Sort::Time;
        app.files_reply(FilesReq::Listing(String::new()), listing(n, 1.0));
        app.files.history_read = true;
        app
    }

    fn listing(n: usize, modified: f64) -> Value {
        let files: Vec<Value> =
            (0..n).map(|i| json!({"filename": format!("part{i}.gcode"), "modified": modified + i as f64})).collect();
        json!({ "dirs": [], "files": files })
    }

    fn asked_meta(app: &App) -> Vec<(u64, String)> {
        app.pending
            .iter()
            .filter_map(|(id, r)| match r {
                Req::Files(FilesReq::Meta(p, _)) => Some((*id, p.clone())),
                _ => None,
            })
            .collect()
    }

    /// Frames until no metadata is asked, each answered with a time from the file's number; how many were asked.
    fn sweep(app: &mut App) -> usize {
        let mut asked = 0;
        loop {
            app.files_fetch();
            let pending = asked_meta(app);
            if pending.is_empty() {
                return asked;
            }
            for (id, path) in pending {
                asked += 1;
                let n: f64 = path.trim_start_matches("part").trim_end_matches(".gcode").parse().unwrap();
                app.moonraker(Incoming::Reply { id, result: Ok(json!({"estimated_time": 1000.0 - n})) });
            }
        }
    }

    fn listings_asked(app: &App) -> usize {
        app.pending.values().filter(|r| matches!(r, Req::Files(FilesReq::Listing(_)))).count()
    }

    #[test]
    fn sorting_by_time_asks_each_file_once_across_visits() {
        let mut app = time_sorted(120);
        assert_eq!(sweep(&mut app), 120);
        assert_eq!(app.state.files.order[0], 119, "the shortest first");
        assert!(app.state.files.meta.len() <= META_KEPT, "only the latest files' metadata is held");
        app.view.tab = Tab::Home;
        app.files_tab();
        app.view.tab = Tab::Files;
        app.pending.clear();
        assert_eq!(sweep(&mut app), 0, "the next visit asks nothing");
        assert_eq!(listings_asked(&app), 0, "a small folder's listing is kept");
        assert_eq!(app.state.files.order[0], 119);
    }

    #[test]
    fn a_changed_file_is_asked_again_alone() {
        let mut app = time_sorted(40);
        sweep(&mut app);
        app.pending.clear();
        let change = json!([{"action": "modify_file", "item": {"root": "gcodes", "path": "part7.gcode"}}]);
        app.files_changed(&change);
        app.files.listed_at = None;
        app.files_fetch();
        assert_eq!(listings_asked(&app), 1, "the folder is read again");
        app.pending.clear();
        let mut changed = listing(40, 1.0);
        changed["files"][7]["modified"] = json!(500.0);
        app.files_reply(FilesReq::Listing(String::new()), changed);
        let asked: Vec<String> = {
            sweep(&mut app);
            app.state.files.times.iter().filter(|(_, t)| t.modified == 500.0).map(|(p, _)| p.clone()).collect()
        };
        assert_eq!(asked, ["part7.gcode"]);
    }

    #[test]
    fn a_running_print_asks_one_file_at_a_time() {
        let mut app = time_sorted(20);
        app.state.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        app.files_fetch();
        assert_eq!(asked_meta(&app).len(), 1);
    }

    #[test]
    fn a_running_print_redoes_the_time_order_every_25_answers_and_with_the_last() {
        let mut app = time_sorted(120);
        app.state.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        let mut orders = 0;
        let mut order = app.state.files.order.clone();
        loop {
            app.files_fetch();
            let pending = asked_meta(&app);
            if pending.is_empty() {
                break;
            }
            assert_eq!(pending.len(), 1);
            for (id, path) in pending {
                let n: f64 = path.trim_start_matches("part").trim_end_matches(".gcode").parse().unwrap();
                app.moonraker(Incoming::Reply { id, result: Ok(json!({"estimated_time": 1000.0 - n})) });
            }
            if app.state.files.order != order {
                orders += 1;
                order = app.state.files.order.clone();
            }
        }
        assert!(orders <= 120usize.div_ceil(RESORT_EVERY) + 1, "the order was redone {orders} times");
        assert_eq!(app.state.files.order[0], 119, "the shortest first");
        assert_eq!(app.state.files.order[119], 0);
    }

    #[test]
    fn answers_after_leaving_files_are_dropped() {
        let mut app = time_sorted(20);
        app.files_fetch();
        let (id, path) = asked_meta(&app).pop().unwrap();
        app.view.tab = Tab::Home;
        app.files_tab();
        app.moonraker(Incoming::Reply { id, result: Ok(json!({"estimated_time": 5.0})) });
        assert!(app.state.files.meta(&path).is_none(), "no card metadata kept");
        assert!(app.state.files.times.contains_key(&path), "the time is, for the next visit's order");
        app.files.listing = Some(String::new());
        app.files_reply(FilesReq::Listing(String::new()), listing(3, 1.0));
        assert_eq!(app.state.files.listing.as_ref().unwrap().files.len(), 20, "a late listing isn't taken");
        assert!(app.files.relist);
    }

    #[test]
    fn no_metadata_rescan_while_printing_or_for_a_file_already_scanned_for_tools() {
        let mut app = app();
        app.state.printer.merge(&json!({"save_variables": {"variables": {"box_count": 1}}}));
        let rescans = |app: &App| app.pending.values().filter(|r| matches!(r, Req::Files(FilesReq::Rescan(_)))).count();
        app.files_reply(FilesReq::SetupMeta("a.gcode".into()), json!({"referenced_tools": []}));
        assert_eq!(rescans(&app), 0);
        app.state.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        app.files_reply(FilesReq::SetupMeta("b.gcode".into()), json!({}));
        assert_eq!(rescans(&app), 0);
        app.state.printer.merge(&json!({"print_stats": {"state": "standby"}}));
        app.files_reply(FilesReq::SetupMeta("b.gcode".into()), json!({}));
        assert_eq!(rescans(&app), 1);
    }

    #[test]
    fn a_screen_of_pictures_is_kept_for_scrolling_back() {
        let mut app = time_sorted(4);
        let img = || std::rc::Rc::new(Image::from_bgra(1, 1, 1, vec![0, 0, 0, 255]));
        for i in 0..20 {
            let key = (format!("old{i}.gcode"), 64);
            app.state.files.thumbs.insert(key.clone(), img());
            app.files.thumb_seen.push_back(key);
        }
        let keep: Vec<(String, u32)> = (0..2).map(|i| (format!("part{i}.gcode"), 64)).collect();
        for k in &keep {
            app.state.files.thumbs.insert(k.clone(), img());
        }
        app.prune_thumbs(&keep);
        let thumbs = &app.state.files.thumbs;
        assert_eq!(thumbs.len(), 2 + THUMBS_SPARE);
        assert!(keep.iter().all(|k| thumbs.contains_key(k)));
        assert!(
            thumbs.contains_key(&("old19.gcode".to_string(), 64))
                && !thumbs.contains_key(&("old0.gcode".to_string(), 64))
        );
    }
}
