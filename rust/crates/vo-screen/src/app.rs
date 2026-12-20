//! The event loop. Moonraker's thread, the touchscreen's thread, and short-lived workers (thumbnails, the status
//! service) send [`Event`]s; the loop applies each to the state, carries out what touches ask, and draws a frame when
//! something changed. Klipper's status comes once a second and takes the charts' sample with it, so each update makes
//! one frame ([`pace`]); a touch's shows at once, and a finger's drag at most once a frame of the panel. Only Control →
//! Lights' effect preview between prints, a calibration's measurements while shown, and the Clock screensaver animate,
//! each on a timer of its own; otherwise, with nothing changing, the loop sleeps until the next second's temperature
//! sample.

mod bed_screws;
mod dry;
mod pace;
mod power_loss;
mod print_flow;
mod probe;
mod probe_notice;
mod saver;
mod system;

use crate::data::box_model::TagFormat;
use crate::data::commands::{self, Call};
use crate::data::format;
use crate::data::job::{FileMeta, PastJob};
use crate::data::moonraker::{self, Incoming, Moonraker};
use crate::data::printer::{self as data_printer, Asleep, Klippy};
use crate::data::state::{Spool, SpoolList, State, Thumb};
use crate::data::thumbs::{self, Decoded};
use crate::gfx::geom::Rect;
use crate::panel::fb::Framebuffer;
use crate::panel::touch::{self, Gesture, Gestures, Touch};
use crate::screens::qbox::{self, BoxAction, Effect};
use crate::screens::{self, calibration, control, Action, Dialog, Look, Tab, View};
use crate::ui::frame::{Panel, Renderer};
use crate::ui::toast::Toast;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vo_common::{notify, paths};

mod files;

/// Exit status for a panel the VO screen can't draw on. The service doesn't restart it, and its fallback screen says
/// why.
pub const UNSUPPORTED_PANEL: u8 = 78;
/// How long the warning to wait for a move shows at most; it goes as soon as the move finishes.
const WAIT_SHOWN: Duration = Duration::from_millis(3500);
/// How often the printer's name, accent, and icon are read again, since Moonraker doesn't announce changes to them.
const IDENTITY_EVERY: Duration = Duration::from_secs(60);
/// How often the filament library's copy is looked at for a change, which `vo-services filaments` makes by writing a
/// new file.
const LIBRARY_EVERY: Duration = Duration::from_secs(5);
/// How long a subscription that would leave something out waits before it's sent, so leaving Move and coming back,
/// or a page that shows for a moment, doesn't make Klipper send every client's whole status twice.
const NARROW_AFTER: Duration = Duration::from_secs(1);
/// Frame step for the RGB effect previews while Control → Lights is open between prints.
const LIGHT_PREVIEW_STEP: Duration = Duration::from_millis(75);
/// The least time between frames a finger's drag draws: the panel shows at most 60 frames a second, and the
/// touchscreen reports a moving finger more often than that.
const DRAG_EVERY: Duration = Duration::from_millis(16);
/// How long a file whose metadata Moonraker refused waits before it's asked for again, unless Moonraker says the file
/// changed first.
const META_RETRY: Duration = Duration::from_secs(60);

pub enum Event {
    Moonraker(Incoming),
    Touch(Touch, Instant),
    Thumb(String, Option<Decoded>),
    /// The filament library's copy and its modified time: None when it couldn't be read or isn't JSON.
    FilamentDb(crate::data::filaments::LibraryRead, Option<std::time::SystemTime>),
    /// A line from the control file (`VO_SCREEN_CONTROL`), for measuring: `tap X Y`, or `standby`.
    Control(String),
    /// A Files picture decoded.
    Files(files::Decoded),
    /// A status-service answer for Settings or Klipper stopped.
    Status(system::Reply),
    /// A screensaver's picture or G-code, read.
    Saver(saver::Loaded),
}

/// What a request was for, so its reply goes to the right place.
enum Req {
    Info,
    Objects,
    Subscribe,
    /// The subscription changed for what's on screen; only the status is taken.
    Resubscribe,
    Settings,
    TempStore,
    Commands,
    History,
    Meta(String),
    /// Fluidd's `uiSettings.general`.
    Fluidd,
    /// Fluidd's `uiSettings.dashboard.tempPresets`.
    FluiddPresets,
    Identity,
    Screen,
    Roots,
    SpoolId,
    Spool,
    /// Spoolman's list, for the spool page.
    SpoolList,
    /// A slot's spool, read on its own.
    SlotSpool(u64),
    /// Fluidd's Spoolman settings: the list's sort order and the two warnings.
    SpoolmanSettings,
    /// The filament left set on a spool.
    SpoolWeight,
    Action,
    /// Dry's `VO_BED_DRY`, which answers once heating has started.
    BedDry,
    /// One full-calibration command, whose reply alone confirms the saved step.
    Calibration(u64),
    /// One of Bed screws' commands, by the page's command generation.
    BedScrews(u64),
    /// A home or a move without homing from Control, counted until Klipper finishes it.
    Move,
    /// A spool tag write, with its slot, filament, format, and the job number before it, for the toast when its card was
    /// closed.
    TagWrite(usize, String, crate::data::box_model::TagFormat, u64),
    /// The tag format last written, `box.tag_format`.
    TagFormat,
    Files(files::FilesReq),
    /// For the print's screens (`print_flow`).
    Print(print_flow::Reply),
    /// The Box heaters' configured limits.
    BoxSettings,
    /// Recent console lines.
    GcodeStore,
    /// For Settings, Klipper stopped, and standby.
    System(system::MrReq),
    /// For the screensavers.
    Saver(saver::SaverReq),
    /// The probe Z offset notice's "I understand".
    ProbeNotice,
    /// The power-loss resume's recorded layer, for the newest job.
    RecordedLayer(String),
    /// The power-loss resume's Resume, for the job.
    PowerLossResume(String),
    /// The power-loss resume's Discard, for the job.
    PowerLossDiscard(String),
    /// Moonraker timelapse settings.
    Timelapse,
    /// A timelapse setting saved from the Timelapse page.
    TimelapsePost,
    /// The webcams, for the timelapse's camera.
    Webcams,
    /// A light's persisted slept state, read on connect.
    LightSlept(system::SleepLight),
    /// Restoring a light after standby.
    LightRestore(system::SleepLight),
    /// Background light sleep command or DB persistence update.
    LightBg,
}

/// Runs the VO screen on the touchscreen until it's stopped.
pub fn run() -> ExitCode {
    let started = Instant::now();
    let fb_path = paths::host("/dev/fb0");
    let fb = match Framebuffer::open(&fb_path) {
        Ok(fb) => fb,
        Err(e) => {
            eprintln!("vo-screen: can't draw on {}: {e}", fb_path.display());
            return ExitCode::from(UNSUPPORTED_PANEL);
        }
    };
    let geometry = fb.geometry;
    let (tx, rx) = mpsc::channel();
    match touch::find(&paths::host("/sys/class/input")) {
        Some(device) => {
            if let Err(e) = touch::start(&device, geometry.width, geometry.height, fb.scale, tx.clone(), Event::Touch) {
                eprintln!("vo-screen: no touches: {e}");
            }
        }
        None => eprintln!("vo-screen: no touchscreen found"),
    }
    if let Some(path) = std::env::var_os("VO_SCREEN_CONTROL") {
        control_reader(PathBuf::from(path), tx.clone());
    }
    // The printer's model name comes with the first status-service answer (`system_tick`).
    let mr = Moonraker::start_for(moonraker::default_socket(), tx.clone(), Event::Moonraker, App::handles);
    let scale = fb.scale;
    let mut app = App::new(Box::new(fb), mr, tx, started);
    app.renderer.set_scale(scale);
    app.run(rx);
    ExitCode::SUCCESS
}

/// Reads lines from a FIFO (or file) and passes them to the loop, for scripted taps while measuring. A FIFO is read
/// again for each writer; a plain file once.
fn control_reader(path: PathBuf, tx: Sender<Event>) {
    std::thread::Builder::new()
        .name("control".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            for line in control_lines(&path) {
                if tx.send(Event::Control(line)).is_err() {
                    return;
                }
            }
        })
        .ok();
}

/// The control file's lines as they come: from a FIFO, each writer's in turn, until it can't be read; from a plain
/// file, its lines once.
fn control_lines(path: &std::path::Path) -> impl Iterator<Item = String> + '_ {
    use std::os::unix::fs::FileTypeExt;
    let fifo = std::fs::metadata(path).is_ok_and(|m| m.file_type().is_fifo());
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        done = !fifo;
        std::fs::read_to_string(path).ok()
    })
    .flat_map(|text| text.lines().map(String::from).collect::<Vec<_>>())
}

/// How long after leaving a screen, or after drawing every screen once, the program's unused pages are dropped.
const TRIM_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

pub struct App {
    state: State,
    view: View,
    look: Look,
    look_key: (Option<crate::gfx::color::Color>, Option<String>),
    renderer: Renderer,
    panel: Box<dyn Panel>,
    mr: Arc<Moonraker>,
    tx: Sender<Event>,
    pending: HashMap<u64, Req>,
    gestures: Gestures,
    pressed: Option<Action>,
    hits: Vec<(Rect, Action)>,
    /// Something changed that shows at once.
    dirty: bool,
    /// Klipper's status changes, drawn at most twice a second.
    pace: pace::Pace,
    /// When the charts take their sample.
    sampler: pace::Sampler,
    loading: HashSet<String>,
    roots: HashMap<String, PathBuf>,
    /// The modified time of the filament library's copy as last read, and when it's next looked at.
    library_read: Option<std::time::SystemTime>,
    /// Dry's `VO_BED_DRY` was sent and its dry hasn't been seen to start.
    dry_waiting: bool,
    library_at: Option<Instant>,
    /// When Settings' screensaver drawings are next checked, after new data for them or as they come into view.
    saver_previews_at: Option<Instant>,
    /// Next animation tick for Control → Lights RGB effect previews.
    light_preview_at: Option<Instant>,
    /// A drag not shown yet: from where the finger went down, to where it is now. Only the latest counts, since every
    /// drag is measured from where the finger went down.
    drag: Option<((f32, f32), (f32, f32))>,
    /// When the next drag may be shown.
    drag_at: Option<Instant>,
    clock_frame_at: Option<Instant>,
    /// The moment Settings' screensaver drawings show, from when it opened until it's left.
    previews_now: Option<f64>,
    /// The drawings left to check (screensaver, card, row), made one a pass.
    previews_todo: Vec<(crate::data::system::Saver, bool, bool)>,
    /// The Gallery's pictures last wanted, so they're read or dropped only when that changes.
    pictures_for: Option<Vec<String>>,
    /// A touch came in this pass of the loop, so its frame comes before other work.
    touched: bool,
    /// The file Klipper's job names, to notice when it changes.
    job_file: String,
    /// Files whose metadata Moonraker refused, and when: asked again after [`META_RETRY`], or sooner when Moonraker
    /// says the file changed, the job's file changes, or Moonraker reconnects.
    meta_refused: HashMap<String, Instant>,
    started: Instant,
    /// printer.objects.list is asked or answered on this connection.
    listing: bool,
    /// The listing was asked while Klipper was known to be ready, or its subscription answered that it is, so Klipper
    /// becoming ready again needs no new one.
    listing_ready: bool,
    /// The subscription Moonraker has from this screen, once Klipper's objects are subscribed.
    subscribed: Option<Value>,
    /// The subscription wanted, and what it was worked out from: Move, Calibration, the page's extras, and standby.
    want: Option<((bool, bool, usize, Option<Asleep>, usize), Value)>,
    /// When a subscription that leaves something out was first wanted ([`NARROW_AFTER`]).
    narrow_since: Option<Instant>,
    /// Fluidd's general settings and temperature presets as last read, each its own key.
    fluidd: (Value, Value),
    /// The warm-up's next screen and the time its screens took, until it's done ([`App::warm`]).
    warm: Option<(usize, Duration)>,
    /// When to drop the program's pages the screen on show doesn't run (`panel::memory`).
    trim_at: Option<Instant>,
    first_frame: bool,
    first_ready: bool,
    /// When the touch being answered was read, to log how long the panel took to show it.
    touch_at: Option<Instant>,
    /// The touch being answered, timed by stage for the log (`probe`); only while the log is open.
    tap: Option<probe::Tap>,
    /// When the program's pages were last dropped, for the log.
    trimmed_at: Option<Instant>,
    log: Option<std::fs::File>,
    files: files::Work,
    /// Settings', Klipper stopped's, and standby's timers and requests.
    sys: system::Local,
    /// The spools `vo_spoolman` last said the slots have, to notice when that changes.
    slot_spool_ids: std::collections::BTreeSet<u64>,
}

impl App {
    pub fn new(panel: Box<dyn Panel>, mr: Arc<Moonraker>, tx: Sender<Event>, started: Instant) -> App {
        let state = State { now: format::now(), ..State::default() };
        let look = Look::new(&state.identity);
        let log = std::env::var_os("VO_SCREEN_LOG")
            .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        App {
            state,
            view: View::default(),
            look,
            look_key: (None, None),
            renderer: Renderer::new(),
            panel,
            mr,
            tx,
            pending: HashMap::new(),
            gestures: Gestures::default(),
            pressed: None,
            hits: Vec::new(),
            dirty: true,
            pace: pace::Pace::default(),
            sampler: pace::Sampler::new(started),
            loading: HashSet::new(),
            roots: HashMap::new(),
            library_read: None,
            dry_waiting: false,
            library_at: None,
            saver_previews_at: None,
            light_preview_at: None,
            drag: None,
            drag_at: None,
            clock_frame_at: None,
            previews_now: None,
            previews_todo: Vec::new(),
            pictures_for: None,
            touched: false,
            job_file: String::new(),
            meta_refused: HashMap::new(),
            started,
            listing: false,
            listing_ready: false,
            subscribed: None,
            want: None,
            narrow_since: None,
            fluidd: (Value::Null, Value::Null),
            warm: Some((0, Duration::ZERO)),
            trim_at: None,
            first_frame: true,
            first_ready: true,
            touch_at: None,
            tap: None,
            trimmed_at: None,
            log,
            files: files::Work::default(),
            sys: system::Local::new(),
            slot_spool_ids: Default::default(),
        }
    }

    fn note(&mut self, line: std::fmt::Arguments) {
        if let Some(log) = self.log.as_mut() {
            // Formatted first and written once: the file isn't buffered, and a write per piece is what got measured.
            let text = format!("{:.3} {line}\n", self.started.elapsed().as_secs_f64());
            let _ = log.write_all(text.as_bytes());
        }
    }

    /// Drops the program's pages the screen on show doesn't run (`panel::memory`). Returns the kilobytes dropped, which
    /// are counted only for the log.
    fn trim(&mut self) -> u64 {
        self.trimmed_at = Some(Instant::now());
        crate::panel::memory::trim_program(self.log.is_some())
    }

    pub fn run(&mut self, rx: Receiver<Event>) {
        let mut next_identity = Instant::now() + IDENTITY_EVERY;
        loop {
            self.draw_if_due(Instant::now());
            self.touched = false;
            let wake = self.wake_at();
            match rx.recv_timeout(wake.saturating_duration_since(Instant::now())) {
                Ok(event) => {
                    self.handle(event);
                    // Everything that arrived meanwhile goes into the same frame.
                    while let Ok(event) = rx.try_recv() {
                        self.handle(event);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if !self.first_ready && !self.dirty {
                self.warm();
            }
            let now = Instant::now();
            if let Some(g) = self.gestures.poll(now) {
                self.gesture(g);
            }
            self.print_tick(now);
            self.probe_notice_tick(now);
            if self.trim_at.is_some_and(|at| now >= at) {
                // A screen left behind, or every screen drawn once: what it ran no longer needs to stay mapped.
                self.trim_at = None;
                let kb = self.trim();
                self.note(format_args!("dropped {kb} kB of the program's pages"));
            }
            if self.view.toast.as_ref().is_some_and(|t| now >= t.until) {
                self.view.toast = None;
                self.dirty = true;
            }
            let (calls, changed) = self.view.control.flush(&self.state.printer, now);
            self.dirty |= changed;
            for call in calls {
                self.send(call);
            }
            self.sample_if_due(now);
            if now >= next_identity {
                next_identity = now + IDENTITY_EVERY;
                // Read again at each connect, so nothing is asked of a Moonraker that isn't there.
                if self.state.connected {
                    self.request_identity();
                }
            }
            self.timers(now);
            self.system_tick(now);
            self.clock_tick(now);
            self.subscription_tick(now);
            self.library_tick(now);
        }
    }

    /// Sends the calibration page's next command. Its measurement drawing starts over with each command.
    fn calibration_request(&mut self, call: crate::data::commands::Call, id: u64) {
        let settings = &mut self.view.settings;
        settings.motion = match settings.calibration.running() {
            Some(calibration::Step::Bed) => calibration::Motion::bed(&self.state.printer),
            _ => calibration::Motion::default(),
        };
        self.request(call.method, call.params, Req::Calibration(id));
    }

    /// The loop's own timers: a drag waiting for its frame, the calibration page's measurement drawing, and Control →
    /// Lights' effect preview.
    fn timers(&mut self, now: Instant) {
        self.drag_now(now);
        let visible = self.view.tab == Tab::Settings
            && self.view.settings.pane == screens::settings::Pane::Calibration
            && !self.view.standby
            && !self.view.settings.picker
            && self.view.dialog.is_none()
            && !self.state.printer.job_active()
            && self.view.settings.calibration.running().is_some();
        self.dirty |= self.view.settings.motion.tick(now, visible);
        if self.light_animating() {
            if self.light_preview_at.is_none_or(|at| now >= at) {
                self.state.now = format::now();
                self.dirty = true;
                self.light_preview_at = Some(now + LIGHT_PREVIEW_STEP);
            }
        } else {
            self.light_preview_at = None;
        }
    }

    /// Whether Control → Lights shows an RGB preview that moves: the effect picker, or an effect other than Solid,
    /// between prints. During a print every preview holds still (the strips draw one moment, `control::led_time`), and
    /// Printer status shows the print's progress; the printer's own lights are untouched.
    fn light_animating(&self) -> bool {
        if self.view.standby
            || self.view.tab != Tab::Control
            || self.view.control.sub != control::Sub::Lights
            || !crate::data::lights::has_rgb(&self.state.printer)
            || control::print_progress(&self.state).is_some()
        {
            return false;
        }
        if self.view.control.light_picker {
            return true;
        }
        match crate::data::lights::LightState::read(&self.state.printer).effect {
            Some(crate::data::lights::Effect::Status) => true,
            Some(e) => e.has_period(),
            None => false,
        }
    }

    /// Draws a frame when something changed that shows at once, or when Klipper's status changed and its frame is
    /// due. True when it drew.
    fn draw_if_due(&mut self, now: Instant) -> bool {
        if !self.dirty && !self.pace.ready(now) {
            return false;
        }
        self.draw(now);
        true
    }

    /// Takes the charts' sample when it is due, or with a status update that comes near its time, which then draws in
    /// the same frame.
    fn sample_if_due(&mut self, now: Instant) {
        if self.sampler.take(now, self.pace.waiting()) {
            self.state.printer.sample();
            self.state.now = format::now();
            self.dirty = true;
            // The Clock screensaver's frame is drawn with the sample: its next one is a step after, so the second's
            // update wakes the loop for one of the Clock's frames rather than between them.
            if self.clock_frame_at.is_some() {
                self.clock_frame_at = Some(now + Duration::from_secs_f64(1.0 / screens::saver::CLOCK_FPS));
            }
        }
    }

    /// When the loop wakes if no event comes first: the next second's sample, or anything timed before it.
    fn wake_at(&self) -> Instant {
        [
            self.view.settings.motion.due(),
            self.gestures.hold_due(),
            self.view.print.due(),
            self.view.control.due(),
            self.view.toast.as_ref().map(|t| t.until),
            self.trim_at,
            self.pace.due(),
            self.saver_previews_at,
            self.light_preview_at,
            self.drag.and(self.drag_at),
            self.clock_frame_at,
            self.probe_notice_due(),
            (self.warm.is_some() && !self.first_ready).then(Instant::now),
        ]
        .into_iter()
        .flatten()
        .fold(self.sampler.due(), Instant::min)
    }

    fn draw(&mut self, now: Instant) {
        self.files_fetch();
        self.dirty = false;
        // The frame shows Klipper's status as it is now, whatever it's drawn for.
        self.pace.drew(now);
        // Compared in place: the icon can be an SVG of tens of kilobytes, copied only when it changed.
        let id = &self.state.identity;
        if self.look_key.0 != id.accent || self.look_key.1 != id.icon {
            self.look = Look::new(id);
            self.look_key = (id.accent, id.icon.clone());
        }
        if self.standby_unchanged() {
            return;
        }
        let built = Instant::now();
        let prep = built.saturating_duration_since(now);
        // Recorded into the lists of frames finished with, so a frame doesn't allocate them again.
        let spare = crate::ui::frame::Frame { items: self.renderer.spare(), hits: std::mem::take(&mut self.hits) };
        let ui = crate::ui::frame::Ui::reusing(&self.renderer.fonts, &self.look.theme, self.pressed.clone(), spare)
            .language(self.state.system.prefs.language);
        let frame = screens::build_in(ui, &self.state, &self.look, &self.view);
        let recorded = built.elapsed();
        self.hits = frame.hits;
        let stats = self.renderer.draw(frame.items, self.look.theme.page, self.panel.as_mut());
        if stats.areas == 0 {
            return;
        }
        let done = Instant::now();
        let since = self.started.elapsed().as_secs_f64() * 1000.0;
        let touch = self.touch_at.take().map(|at| at.elapsed().as_secs_f64() * 1000.0);
        let ready = self.state.printer.klippy == Klippy::Ready && self.state.printer.status.contains_key("print_stats");
        let mark = if self.first_frame {
            self.first_frame = false;
            // The display shows the framebuffer, not the bootloader's logo, even when the boot animation didn't play.
            if let Err(e) = self.panel.show() {
                eprintln!("vo-screen: the display may still show the boot logo: {e}");
                self.note(format_args!("show failed: {e}"));
            }
            // The panel shows the VO screen: a notify unit is started.
            notify::ready();
            " first-frame"
        } else if ready && self.first_ready {
            self.first_ready = false;
            " first-ready-frame"
        } else {
            ""
        };
        let touch_note = touch.map_or(String::new(), |ms| format!(" touch-to-panel {ms:.1} ms"));
        self.note(format_args!(
            "frame{mark} at {since:.0} ms: record {:.2} ms, draw {} areas {} px {:.2} ms (panel {:.2} ms){touch_note}",
            recorded.as_secs_f64() * 1000.0,
            stats.areas,
            stats.pixels,
            stats.micros as f64 / 1000.0,
            stats.panel_micros as f64 / 1000.0
        ));
        if let Some(tap) = self.tap.take() {
            let stages = probe::Stages {
                prep: prep.as_micros() as u64,
                build: recorded.as_micros() as u64,
                damage: stats.damage_micros,
                raster: stats.micros.saturating_sub(stats.damage_micros + stats.panel_micros),
                panel: stats.panel_micros,
            };
            let since_trim = self.trimmed_at.map(|at| done.saturating_duration_since(at).as_secs_f64() * 1000.0);
            let line = probe::line(&tap, now, done, stages, since_trim);
            let tab = self.view.tab;
            self.note(format_args!("{line} on {tab:?}"));
        }
        if !mark.is_empty() {
            // Starting maps most of the program, the other services' code too; only what drawing runs stays.
            self.trim();
        }
    }

    /// Draws every tab and dialog once, unseen, after the first frame with Klipper's status, so a tap's first visit
    /// to a screen doesn't wait for its glyphs and icons to be rasterized. One screen a pass of the loop, so a touch
    /// meanwhile waits for one screen at most.
    fn warm(&mut self) {
        let Some((part, took)) = self.warm else { return };
        let started = Instant::now();
        use control::Sub::{Fans, Heat, Lights, Move};
        let tabs = [
            (Tab::Home, Move),
            (Tab::Files, Move),
            (Tab::Box, Move),
            (Tab::Control, Move),
            (Tab::Control, Heat),
            (Tab::Control, Fans),
            (Tab::Control, Lights),
            (Tab::Settings, Move),
        ];
        let settings = system::warm_views();
        if let Some(&(tab, sub)) = tabs.get(part) {
            let control = control::ControlView { sub, ..control::ControlView::default() };
            // The dialogs and a pressed rail item look the same over any screen, so they're drawn over the first.
            let extras: &[(Option<Dialog>, Option<Action>)] = if tab == Tab::Home {
                &[
                    (None, None),
                    (Some(Dialog::Estop), None),
                    (Some(Dialog::Cancel), None),
                    (None, Some(Action::Tab(tab))),
                ]
            } else {
                &[(None, None)]
            };
            for (dialog, pressed) in extras.iter().cloned() {
                let view = View { tab, dialog, control: control.clone(), ..View::default() };
                let frame = screens::build(&self.state, &self.look, &view, &self.renderer.fonts, pressed);
                self.renderer.warm(&frame.items, self.look.theme.page);
            }
            // Each screen's code is mapped as it is drawn; dropped again before the next, so the warm-up never holds
            // every screen's pages at once (panel::memory).
            self.trim();
        } else if part == tabs.len() {
            let mut ui =
                crate::ui::frame::Ui::new(&self.renderer.fonts, &self.look.theme, None).language(self.state.language());
            screens::print_flow::warm(&mut ui, &self.state);
            let frame = ui.finish();
            self.renderer.warm(&frame.items, self.look.theme.page);
        } else if let Some(view) = settings.get(part - tabs.len() - 1) {
            let frame = screens::build(&self.state, &self.look, view, &self.renderer.fonts, None);
            self.renderer.warm(&frame.items, self.look.theme.page);
            self.trim();
        } else {
            self.warm = None;
            self.note(format_args!("warmed in {:.1} ms", took.as_secs_f64() * 1000.0));
            self.trim_at = Some(Instant::now() + TRIM_AFTER);
            return;
        }
        self.warm = Some((part + 1, took + started.elapsed()));
    }

    fn request(&mut self, method: &str, params: Value, why: Req) {
        let id = self.mr.request(method, params);
        self.pending.insert(id, why);
    }

    /// Shows a message at the top of the content area for a few seconds, in place of any before it.
    pub(crate) fn toast(&mut self, toast: Toast) {
        self.view.toast = Some(toast);
        self.dirty = true;
    }

    fn send(&mut self, call: Call) {
        self.request(call.method, call.params, Req::Action);
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Moonraker(m) => self.moonraker(m),
            Event::Touch(t, at) => {
                self.touched = true;
                let tap = self.log.is_some().then(|| probe::Tap::start(at));
                if self.wake(&t, at) {
                    return;
                }
                if let Some(g) = self.gestures.touch(t, at) {
                    self.touch_at = Some(at);
                    self.gesture(g);
                    self.tap = tap.map(|tap| probe::Tap { handled: Some(Instant::now()), ..tap });
                }
            }
            Event::Thumb(name, decoded) => {
                self.loading.remove(&format!("thumb:{name}"));
                if let Some(d) = decoded {
                    self.state.thumbs.insert(name, Thumb::from(d));
                    self.keep_job_files();
                    self.dirty = true;
                }
            }
            Event::Files(decoded) => self.files_done(decoded),
            Event::FilamentDb(read, modified) => {
                self.loading.remove("filament-db");
                self.library_read = modified;
                self.state.filament_library_read(read);
                self.dry_library_read();
                self.dirty = true;
            }
            Event::Status(reply) => self.status_reply(reply),
            Event::Saver(loaded) => self.saver_loaded(loaded),
            Event::Control(line) => {
                let words: Vec<&str> = line.split_whitespace().collect();
                if words[..] == ["standby"] {
                    // As the sleep time running out would, for measuring standby, whatever the sleep time is.
                    self.sys.held_standby = true;
                    self.view.standby = true;
                    self.trim_at = Some(Instant::now() + TRIM_AFTER);
                    self.dirty = true;
                    self.saver_load(false);
                } else if let ["tap", x, y] = words[..] {
                    if let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) {
                        let at = Instant::now();
                        self.handle(Event::Touch(Touch::Down(x, y), at));
                        self.draw(Instant::now());
                        self.handle(Event::Touch(Touch::Up(x, y), Instant::now()));
                    }
                }
            }
        }
    }

    /// Acts on what a finger did.
    fn gesture(&mut self, g: Gesture) {
        if let Gesture::Drag { from, to } = g {
            // Shown by the loop once the events waiting are taken, so the frame has the finger's latest place, and a
            // later drag takes its place.
            self.drag = Some((from, to));
            return;
        }
        // A drag waiting to be shown comes first, so the finger's last place counts before it lifts or presses.
        if let Some((from, to)) = self.drag.take() {
            self.gestured(Gesture::Drag { from, to });
        }
        self.drag_at = None;
        self.gestured(g);
    }

    /// Shows the drag waiting, if any, unless one was shown less than DRAG_EVERY before `now`.
    fn drag_now(&mut self, now: Instant) {
        if self.drag_at.is_some_and(|at| now < at) {
            return;
        }
        if let Some((from, to)) = self.drag.take() {
            self.drag_at = Some(now + DRAG_EVERY);
            self.gestured(Gesture::Drag { from, to });
        }
    }

    fn gestured(&mut self, g: Gesture) {
        if self.probe_notice_shown() {
            return self.probe_notice_gesture(g);
        }
        let hit = |hits: &[(Rect, Action)], x: f32, y: f32| {
            hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a.clone())
        };
        match g {
            Gesture::Press(x, y) => {
                self.pressed = hit(&self.hits, x, y);
                self.print_press();
                self.time_zone_press();
                self.timelapse_press();
                self.screen_press();
                qbox::press(&mut self.view, &self.state, x, y);
                self.dry_press(x, y);
                self.dirty = true;
                self.files_drag_end();
            }
            Gesture::Tap(x, y) => {
                self.pressed = None;
                self.dirty = true;
                if self.slide((x, y), (x, y), true) {
                    return;
                }
                if let Some(action) = hit(&self.hits, x, y) {
                    self.act(action);
                }
            }
            Gesture::Hold(x, y) => {
                if let Some(action) = hit(&self.hits, x, y) {
                    self.held(action);
                }
            }
            Gesture::Drag { from, to } if self.slide(from, to, false) => {}
            Gesture::Drag { from, to } => {
                if let Some(Action::Control(a)) = hit(&self.hits, from.0, from.1) {
                    self.dirty |= control::drag(&mut self.view.control, &self.state, &a, from, to);
                }
                self.view.print.cancel_hold = None;
                self.print_drag(from, to);
                self.time_zone_drag(from, to);
                self.timelapse_drag(from, to);
                self.screen_drag(from, to);
                self.box_drag(from, to);
                self.dry_drag(from, to);
                if self.pressed.take().is_some() {
                    self.dirty = true;
                }
                self.files_drag(from, to);
            }
            Gesture::Release => {
                self.slide_released();
                // Let go of Cancel before the hold finished: a tap, which asks (VO UI's hold button).
                if self.view.print.cancel_hold.take().is_some() {
                    self.view.dialog = Some(Dialog::Cancel);
                }
                for call in control::release(&mut self.view.control, &self.state, Instant::now()) {
                    self.send(call);
                }
                if self.pressed.take().is_some() {
                    self.dirty = true;
                }
                self.files_drag_end();
            }
        }
    }

    /// The press decides which Box list, strip or backup handle owns a drag.
    fn box_drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        let ui =
            crate::ui::frame::Ui::new(&self.renderer.fonts, &self.look.theme, None).language(self.state.language());
        self.dirty |= qbox::drag(&mut self.view, &ui, &self.state, from, to);
    }

    /// Carries out what a touch asked for, with VO UI's commands and confirmations.
    fn act(&mut self, action: Action) {
        self.dirty = true;
        match action {
            Action::Tab(tab) => {
                if tab != self.view.tab {
                    self.trim_at = Some(Instant::now() + TRIM_AFTER);
                    self.view.control.leave_move();
                }
                self.view.tab = tab;
                self.view.dialog = None;
                self.view.preheat = None;
                self.view.dry = None;
                self.files_tab();
                self.leave_print_pages();
                if tab == Tab::Box {
                    // The rail opens the Box tab on its slots, never on a page left open earlier.
                    self.view.qbox.page = qbox::Page::Slots;
                    let effects = qbox::on_show(&self.state);
                    self.box_effects(effects);
                }
                self.view.control.close();
            }
            Action::Stop if self.state.confirm_estop => self.view.dialog = Some(Dialog::Estop),
            Action::Stop | Action::StopNow => {
                self.view.dialog = None;
                self.send(commands::emergency_stop());
            }
            Action::Dismiss => self.view.dialog = None,
            Action::DismissToast => self.view.toast = None,
            Action::Pause => self.send(commands::print("pause")),
            Action::Resume => self.resume(),
            Action::Cancel => self.view.dialog = Some(Dialog::Cancel),
            Action::CancelNow => {
                self.view.dialog = None;
                self.send(commands::print("cancel"));
            }
            // Home's Load, Unload, and Eject act as the Box tab's do, then show it there, where the Box's progress and
            // any failure are.
            Action::Slot(a) => {
                let slot = match a {
                    BoxAction::Load(i) | BoxAction::Unload(i) | BoxAction::Eject(i) => Some(i),
                    _ => None,
                };
                let mut effects = qbox::act(&mut self.view, &mut self.state, a);
                effects.extend(qbox::act(&mut self.view, &mut self.state, BoxAction::Open(slot)));
                self.box_effects(effects);
            }
            Action::ControlTab(sub) => {
                self.act(Action::Tab(Tab::Control));
                if sub != self.view.control.sub {
                    self.view.control.leave_move();
                }
                self.view.control.sub = sub;
            }
            Action::Preheat(a) => {
                for call in crate::screens::preheat::act(&mut self.view.preheat, &self.state, a) {
                    self.send(call);
                }
                if self.view.preheat.is_some() {
                    self.view.dry = None;
                }
            }
            Action::Dry(a) => self.dry_act(a),
            Action::Box(a) => {
                let effects = qbox::act(&mut self.view, &mut self.state, a);
                self.box_effects(effects);
            }
            Action::PrintAgain(name) => {
                self.leave_print_pages();
                self.open_setup(&name, Tab::Home);
            }
            Action::Files(a) => self.files_act(a),
            Action::Tune => self.open_tune(),
            Action::Temps => self.open_temps(),
            Action::Print(a) => self.print_act(a),
            Action::Control(control::Act::CaselightSleep(enabled)) => {
                self.settings_act(crate::screens::settings::Act::CaselightSleep(enabled));
            }
            Action::Control(control::Act::RgbSleep(enabled)) => {
                self.settings_act(crate::screens::settings::Act::RgbSleep(enabled));
            }
            Action::Control(a) => {
                for call in control::act(&mut self.view.control, &self.state, a, Instant::now()) {
                    if control::waits_for(&call) {
                        self.view.control.inflight += 1;
                        self.request(call.method, call.params, Req::Move);
                    } else {
                        self.send(call);
                    }
                }
                if let Some(said) = self.view.control.say.take() {
                    let now = Instant::now();
                    let mut toast = Toast::error(said, now);
                    // Waiting for a move is over within seconds, so its warning doesn't stay as long as an error.
                    if toast.text == control::WAIT {
                        toast.until = now + WAIT_SHOWN;
                    }
                    self.toast(toast);
                }
            }
            Action::Calibration(calibration::Act::Run) => {
                let step = calibration::step(&self.state, &self.view.settings.calibration);
                if calibration::can_run(&self.state, &self.view.settings.calibration, step) {
                    self.view.dialog = Some(Dialog::Calibration(step));
                }
            }
            Action::Calibration(calibration::Act::Again(step)) => {
                if calibration::can_run(&self.state, &self.view.settings.calibration, step) {
                    self.view.dialog = Some(Dialog::Calibration(step));
                }
            }
            Action::Calibration(calibration::Act::ConfirmRun) => {
                let Some(Dialog::Calibration(step)) = self.view.dialog.take() else { return };
                if let Some(call) = calibration::run(&self.state, &mut self.view.settings.calibration, step) {
                    let id = self.view.settings.calibration.command_id;
                    self.calibration_request(call, id);
                }
            }
            Action::Calibration(calibration::Act::ConfirmBed) => {
                if self.state.connected && self.state.printer.ready() {
                    calibration::confirm_bed(&mut self.view.settings.calibration);
                }
            }
            Action::Calibration(calibration::Act::OpenPrintTune) if self.state.printer.job_active() => self.open_tune(),
            Action::Calibration(_) => {}
            Action::BedScrews(a) => self.bed_screws_act(a),
            Action::Klipper(a) => self.klipper_act(a),
            Action::Settings(a) => self.settings_act(a),
            Action::ProbeNotice(a) => self.probe_notice_act(a),
            Action::PowerLoss(a) => self.power_loss_act(a),
        }
        self.spool_page_left();
    }

    /// Keeps Klipper's subscription to what shows: the toolhead while Control's Move tab or the print's Objects page
    /// shows it, and while the screen sleeps, only what the sleeping screen reads. More is subscribed at once; less
    /// after [`NARROW_AFTER`], and twice ([`data_printer::narrows`]).
    pub(super) fn subscription_tick(&mut self, now: Instant) {
        let standby = self.view.standby;
        let printer = &mut self.state.printer;
        // Move is hidden while the bed dries.
        let control = self.view.tab == Tab::Control && !crate::data::bed_dry::drying(printer);
        printer.watch_moves = !standby && self.view.control.watching_moves(control);
        printer.watch_calibration = !standby
            && self.view.tab == Tab::Settings
            && self.view.settings.pane == crate::screens::settings::Pane::Calibration;
        printer.asleep = standby.then_some(match self.state.system.prefs.screensaver {
            crate::data::system::Saver::Logo => Asleep::Status,
            crate::data::system::Saver::Spools => Asleep::Boxes,
            _ => Asleep::Readings,
        });
        let ready = self.state.connected && self.listing && printer.klippy == Klippy::Ready;
        let Some(sent) = self.subscribed.as_ref().filter(|_| ready && !printer.objects.is_empty()) else {
            self.narrow_since = None;
            return;
        };
        let inputs = (
            printer.watch_moves,
            printer.watch_calibration,
            printer.extra.len(),
            printer.asleep,
            printer.objects.len(),
        );
        if self.want.as_ref().is_none_or(|(had, _)| *had != inputs) {
            self.want = Some((inputs, printer.subscription()));
        }
        let Some((_, want)) = &self.want else { return };
        if want == sent {
            self.narrow_since = None;
            return;
        }
        let narrowing = data_printer::narrows(sent, want);
        if narrowing && now.duration_since(*self.narrow_since.get_or_insert(now)) < NARROW_AFTER {
            return;
        }
        self.narrow_since = None;
        let want = want.clone();
        for _ in 0..if narrowing { 2 } else { 1 } {
            self.request("printer.objects.subscribe", want.clone(), Req::Resubscribe);
        }
        self.subscribed = Some(want);
    }

    fn box_effects(&mut self, effects: Vec<Effect>) {
        for e in effects {
            match e {
                Effect::Send(call) => self.send(call),
                Effect::TagWrite(call) => {
                    let run = match &self.view.qbox.page {
                        qbox::Page::Edit(e) => e
                            .tag
                            .as_ref()
                            .map(|r| (r.slot, r.filament.clone(), r.format(self.state.tag_format), r.after)),
                        _ => None,
                    };
                    if let Some((slot, filament, format, after)) = run {
                        self.request(call.method, call.params, Req::TagWrite(slot, filament, format, after));
                    }
                }
                Effect::ReadTagFormat => {
                    let key = json!({"namespace": "valve_oil_ui", "key": "box.tag_format"});
                    self.request("server.database.get_item", key, Req::TagFormat);
                }
                Effect::SaveTagFormat(format) => {
                    self.state.tag_format = format;
                    self.send(commands::tag_format(format));
                }
                Effect::HeaterSettings => {
                    if self.loading.insert("box-settings".into()) {
                        self.request(
                            "printer.objects.query",
                            json!({"objects": {"configfile": ["settings"]}}),
                            Req::BoxSettings,
                        );
                    }
                }
                Effect::SpoolPage => self.spool_page_opened(),
                Effect::SpoolRows => self.read_slot_spools(true),
                Effect::SpoolWeight(id, grams) => {
                    let call = commands::spool_weight(id, grams);
                    self.request(call.method, call.params, Req::SpoolWeight);
                }
                Effect::Sort(order) => {
                    self.send(commands::spool_sort(&order));
                    self.state.spool_sort = order;
                }
            }
        }
    }

    /// The spool page opened: Spoolman's list, Fluidd's Spoolman settings, and the slots' spools.
    fn spool_page_opened(&mut self) {
        if !self.state.spoolman {
            return;
        }
        self.state.spool_list = SpoolList::Loading;
        let list = crate::data::spoolman::proxy("GET", "/v1/spool", None);
        self.request("server.spoolman.proxy", list, Req::SpoolList);
        let settings = json!({"namespace": "fluidd", "key": "uiSettings.spoolman"});
        self.request("server.database.get_item", settings, Req::SpoolmanSettings);
        self.read_slot_spools(true);
    }

    /// Reads the slots' spools through Moonraker's Spoolman proxy, one at a time: every one with `all`, else those not
    /// read yet. Spools no slot has any more are let go.
    fn read_slot_spools(&mut self, all: bool) {
        let ids: std::collections::BTreeSet<u64> = match crate::data::spoolman::slot_spools(&self.state.printer) {
            Some(ss) if self.state.spoolman && self.state.connected => ss.spools.values().copied().collect(),
            _ => Default::default(),
        };
        self.state.slot_spools.retain(|id, _| ids.contains(id));
        self.slot_spool_ids = ids.clone();
        for id in ids {
            if (all || !self.state.slot_spools.contains_key(&id)) && self.loading.insert(format!("spool:{id}")) {
                let call = crate::data::spoolman::proxy("GET", &format!("/v1/spool/{id}"), None);
                self.request("server.spoolman.proxy", call, Req::SlotSpool(id));
            }
        }
    }

    /// A spool Spoolman sent, wherever it shows: the slots', the active one, and the page's list.
    fn spool_read(&mut self, spool: Spool) {
        if self.slot_spool_ids.contains(&spool.id) {
            self.state.slot_spools.insert(spool.id, spool.clone());
        }
        if self.state.spool.as_ref().is_some_and(|a| a.id == spool.id) {
            self.state.spool = Some(spool.clone());
        }
        if let SpoolList::Loaded(list) = &mut self.state.spool_list {
            if let Some(row) = list.iter_mut().find(|r| r.id == spool.id) {
                *row = spool;
            }
        }
        self.dirty = true;
    }

    /// The spool page was left: its list goes.
    fn spool_page_left(&mut self) {
        let showing = self.view.tab == Tab::Box && matches!(self.view.qbox.page, qbox::Page::Spool(_));
        if !showing && self.state.spool_list != SpoolList::Closed {
            self.state.spool_list = SpoolList::Closed;
        }
    }

    /// A tag write's command ended: its card says how, or a toast does when the card was closed.
    fn tag_ended(&mut self, (slot, filament, format, after): (usize, String, TagFormat, u64), error: Option<String>) {
        let ok = error.is_none();
        if let qbox::Page::Edit(e) = &mut self.view.qbox.page {
            if let Some(run) = e.tag.as_mut().filter(|r| r.slot == slot && r.phase == qbox::tag::Phase::Running) {
                run.phase = if ok { qbox::tag::Phase::Done } else { qbox::tag::Phase::Failed(error) };
                self.dirty = true;
                return;
            }
        }
        let sets = qbox::tag::sets(&self.state.printer, format, &filament, after);
        let text = qbox::tag::ended_toast(slot, sets.as_deref(), ok, self.state.language());
        let toast = if ok { Toast::ok(text, Instant::now()) } else { Toast::error(text, Instant::now()) };
        self.toast(toast);
    }

    /// A home or a move without homing from Control finished; the warning to wait for it goes with it.
    fn move_done(&mut self) {
        let now = Instant::now();
        if self.view.control.move_done(now) && self.view.toast.as_ref().is_some_and(|t| t.text == control::WAIT) {
            self.view.toast = None;
        }
        self.dirty |= self.view.control.settle(&self.state.printer, now);
    }

    fn moonraker(&mut self, m: Incoming) {
        match m {
            Incoming::Connected => {
                self.state.connected = true;
                self.pending.clear();
                self.forget_requests();
                self.meta_refused.clear();
                self.view.control.inflight = 0;
                self.view.control.forced = None;
                self.files_reset();
                // Klipper's objects first: the subscription is what the first real frame waits for. When Klipper
                // isn't ready the request fails, and notify_klippy_ready asks again.
                self.klippy_ready(false);
                self.request("server.info", Value::Null, Req::Info);
                self.request("server.files.roots", Value::Null, Req::Roots);
                self.request_identity();
                // Only the screen writes them, so they're read once, for a restart while the screen slept.
                for (key, light) in [
                    ("vo_screen_caselight_slept", system::SleepLight::Case),
                    ("vo_screen_rgb_slept", system::SleepLight::Rgb),
                ] {
                    self.request(
                        "server.database.get_item",
                        json!({"namespace": "valve_oil_ui", "key": key}),
                        Req::LightSlept(light),
                    );
                }
                self.dirty = true;
            }
            Incoming::Disconnected => {
                self.state.connected = false;
                calibration::interrupted(&mut self.view.settings.calibration);
                crate::screens::bed_screws::interrupted(&mut self.view.settings.bed_screws);
                self.klippy_lost();
                self.pending.clear();
                self.forget_requests();
                self.view.control.inflight = 0;
                self.view.control.forced = None;
                self.files_reset();
                self.lights_disconnected();
                self.spools_lost();
                self.dry_lost();
                self.dirty = true;
            }
            Incoming::Notify { method, params } => self.notify(&method, params),
            Incoming::Reply { id, result } => {
                if let Some(why) = self.pending.remove(&id) {
                    match result {
                        Ok(v) => self.reply(why, v),
                        Err((code, message)) => self.refused(why, code, &message),
                    }
                }
            }
        }
    }

    /// Requests in flight are lost with the connection: the marks that stop each being asked twice go with them.
    fn forget_requests(&mut self) {
        self.loading.retain(|k| !k.starts_with("meta:") && !k.starts_with("spool:") && k != "box-settings");
        self.state.power_loss.sending = false;
        self.saver_requests_lost();
    }

    /// Moonraker went away: the spools read through it go, and an open spool page says Spoolman isn't available until
    /// it's read again.
    fn spools_lost(&mut self) {
        self.state.slot_spools.clear();
        self.slot_spool_ids.clear();
        if self.state.spool_list != SpoolList::Closed {
            self.state.spool_list = SpoolList::Failed(String::new());
        }
    }

    /// Klipper went away (or Moonraker did): its objects are listed and subscribed again once it's ready.
    fn klippy_lost(&mut self) {
        self.state.printer.unanswered = true;
        self.view.print.recovery.disconnected = true;
        self.view.print.recovery.frame_at = None;
        self.listing = false;
        self.listing_ready = false;
        self.subscribed = None;
        self.want = None;
    }

    fn request_identity(&mut self) {
        // Only the parts of Fluidd's settings the screen reads, not its whole settings tree.
        let general = json!({"namespace": "fluidd", "key": "uiSettings.general"});
        self.request("server.database.get_item", general, Req::Fluidd);
        let presets = json!({"namespace": "fluidd", "key": "uiSettings.dashboard.tempPresets"});
        self.request("server.database.get_item", presets, Req::FluiddPresets);
        self.request(
            "server.database.get_item",
            json!({"namespace": "valve_oil_ui", "key": "identity"}),
            Req::Identity,
        );
        // The VO screen's brightness and sleep, which VO UI may change too.
        self.request("server.database.get_item", json!({"namespace": "valve_oil_ui", "key": "vo_screen"}), Req::Screen);
    }

    /// Fluidd's settings from the two keys read.
    fn fluidd_settings(&mut self) {
        let (general, presets) = &self.fluidd;
        let v = json!({"general": general, "dashboard": {"tempPresets": presets}});
        self.dirty |= self.state.set_fluidd_settings(&v);
    }

    /// Klipper is ready, or may be (`known` says it is): learn its objects and subscribe; the rest is read once the
    /// subscription is answered.
    fn klippy_ready(&mut self, known: bool) {
        self.state.printer.unanswered = true;
        self.listing = true;
        self.listing_ready = known;
        self.subscribed = None;
        self.want = None;
        self.lights_klippy_lost();
        self.request("printer.objects.list", Value::Null, Req::Objects);
    }

    /// Moonraker says Klipper is ready: its objects are listed unless they were listed while it was.
    pub(super) fn klippy_said_ready(&mut self) {
        if !self.listing || !self.listing_ready {
            self.klippy_ready(true);
        }
    }

    fn reply(&mut self, why: Req, mut v: Value) {
        // The printer's name, accent, icon, and the screen's settings are asked for every minute and seldom change:
        // a frame only when they did.
        match why {
            Req::Fluidd | Req::FluiddPresets => {
                let value = v.get_mut("value").map(Value::take).unwrap_or_default();
                match why {
                    Req::Fluidd => self.fluidd.0 = value,
                    _ => self.fluidd.1 = value,
                }
                self.fluidd_settings();
                return;
            }
            Req::Identity => {
                self.dirty |= self.state.set_identity(&v["value"]);
                return;
            }
            Req::Screen => {
                self.screen_prefs(Some(&v["value"]));
                return;
            }
            // A frame only for a file on the screen, or a new order (`files::meta_answered`).
            Req::Files(r @ files::FilesReq::Meta(..)) => {
                self.files_reply(r, v);
                return;
            }
            _ => {}
        }
        // A command's answer and the case light's background writes change nothing on screen; a refused one says so
        // with a toast, which draws.
        if !matches!(why, Req::Action | Req::LightBg) {
            self.dirty = true;
        }
        match why {
            Req::Info => {
                let state = v["klippy_state"].as_str().unwrap_or("");
                self.state.printer.klippy = Klippy::parse(state);
                let components = v["components"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>())
                    .unwrap_or_default();
                self.state.spoolman = components.iter().any(|c| c == "spoolman");
                if self.state.spoolman {
                    self.request("server.spoolman.get_spool_id", Value::Null, Req::SpoolId);
                    // A spool page left open through a reconnect reads its list again.
                    if matches!(self.state.spool_list, SpoolList::Failed(_)) {
                        self.spool_page_opened();
                    }
                }
                self.timelapse_component(components.iter().any(|c| c == "timelapse"));
                // A listing asked as the connection came is judged by its subscription's answer, which says whether
                // Klipper was ready for it.
                if self.state.printer.klippy == Klippy::Ready && !self.listing {
                    self.klippy_ready(true);
                }
            }
            Req::Objects => {
                self.state.printer.set_objects(&v);
                // Awake's, whatever shows: Klipper's start reads the Box and the saved variables from it. A sleeping
                // screen narrows it after.
                let sub = self.state.printer.awake_subscription();
                self.subscribed = Some(sub.clone());
                self.want = None;
                self.request("printer.objects.subscribe", sub, Req::Subscribe);
            }
            Req::Subscribe => {
                if self.view.print.recovery.disconnected {
                    // A request still waiting on Moonraker keeps blocking another. A refused resubscribe drops
                    // nothing Klipper is running.
                    let sent = self.view.print.recovery.pending.filter(|q| {
                        q.answered.is_some()
                            || self
                                .pending
                                .values()
                                .any(|r| matches!(r, Req::Print(print_flow::Reply::Runout(at)) if *at == q.at))
                    });
                    self.view.print.recovery =
                        crate::screens::print_flow::runout::Recovery { pending: sent, ..Default::default() };
                    self.state.printer.status.remove("vo_box_runout_continue");
                    self.state.printer.status.remove("vo_pause_timeout");
                }
                let status = v.get_mut("status").map(Value::take).unwrap_or_default();
                // Klipper's state is in the answer: a subscription Moonraker answered while Klipper starts doesn't
                // make it ready.
                let told = status.get("webhooks").is_some_and(|w| w.get("state").is_some());
                self.state.printer.merge_owned(status);
                if !told {
                    self.state.printer.klippy = Klippy::Ready;
                }
                // The status is this connection's now: what Klipper reported before it no longer stands in.
                self.state.printer.unanswered = false;
                self.listing_ready = self.state.printer.klippy == Klippy::Ready;
                self.request("printer.gcode.help", Value::Null, Req::Commands);
                self.request("server.history.list", json!({"limit": 1, "order": "desc"}), Req::History);
                self.request("server.temperature_store", json!({"include_monitors": false}), Req::TempStore);
                self.request("printer.objects.query", json!({"objects": {"configfile": ["settings"]}}), Req::Settings);
                self.after_status();
                self.load_filament_list();
                if self.box_or_controller() {
                    self.request(
                        "server.gcode_store",
                        json!({"count": crate::data::box_model::CONSOLE_LINES}),
                        Req::GcodeStore,
                    );
                }
            }
            Req::Resubscribe => {
                self.state.printer.merge_owned(v.get_mut("status").map(Value::take).unwrap_or_default())
            }
            Req::Settings => {
                self.state.printer.set_settings(&v["status"]["configfile"]["settings"]);
                // The extruder's max_temp decides which filaments the pickers offer.
                self.state.offer_filaments();
                self.lights_settings_ready();
            }
            Req::TempStore => self.state.printer.load_temperature_store(&v),
            Req::Commands => {
                self.state.commands =
                    v.as_object().map(|o| o.keys().map(|k| k.to_uppercase()).collect()).unwrap_or_default()
            }
            Req::History => self.last_job(PastJob::from_history(&v)),
            Req::Meta(name) => {
                self.loading.remove(&format!("meta:{name}"));
                self.meta_refused.remove(&name);
                let meta = FileMeta::parse(&name, &v);
                self.load_thumbnail(&name, &meta);
                self.state.meta.insert(name, meta);
                self.keep_job_files();
            }
            Req::Fluidd | Req::FluiddPresets | Req::Identity | Req::Screen => {}
            Req::System(r) => self.system_reply(r, v),
            Req::Saver(r) => self.saver_reply(r, v),
            Req::Timelapse => self.timelapse_reply(Some(&v)),
            Req::TimelapsePost => self.timelapse_saved(Some(&v)),
            Req::Webcams => self.state.timelapse.set_cameras(&v),
            Req::LightSlept(light) => self.light_slept_loaded(light, v["value"].as_bool().unwrap_or(false)),
            Req::LightRestore(light) => self.light_restore_done(light, true, None),
            Req::LightBg => {}
            Req::Roots => {
                for root in v.as_array().into_iter().flatten() {
                    if let (Some(name), Some(path)) = (root["name"].as_str(), root["path"].as_str()) {
                        self.roots.insert(name.to_string(), paths::host(path));
                    }
                }
                if let Some(job) = self.state.last_job.clone() {
                    self.load_thumbnail(&job.filename, &job.meta);
                }
                let current: Vec<(String, FileMeta)> =
                    self.state.meta.iter().map(|(k, m)| (k.clone(), m.clone())).collect();
                for (name, meta) in current {
                    self.load_thumbnail(&name, &meta);
                }
            }
            Req::SpoolId => match v["spool_id"].as_u64() {
                Some(id) => self.request(
                    "server.spoolman.proxy",
                    json!({"request_method": "GET", "path": format!("/v1/spool/{id}"), "use_v2_response": true}),
                    Req::Spool,
                ),
                None => self.state.spool = None,
            },
            Req::Spool => {
                self.state.spool = Spool::parse(&v["response"]);
            }
            Req::SpoolList => {
                self.state.spool_list = match crate::data::spoolman::unwrap_proxy(&v) {
                    Ok(list) => SpoolList::Loaded(
                        list.as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Spool::parse)
                            .filter(|s| !s.archived)
                            .collect(),
                    ),
                    Err(e) => SpoolList::Failed(e),
                };
                // The page's list is the newest word on the slots' spools too.
                let rows: Vec<Spool> = self.state.spool_list.spools().to_vec();
                for row in rows {
                    if self.slot_spool_ids.contains(&row.id) {
                        self.state.slot_spools.insert(row.id, row);
                    }
                }
                self.spool_page_left();
            }
            Req::SlotSpool(id) => {
                self.loading.remove(&format!("spool:{id}"));
                if let Some(spool) = crate::data::spoolman::unwrap_proxy(&v).ok().and_then(Spool::parse) {
                    self.spool_read(spool);
                }
            }
            Req::SpoolmanSettings => {
                self.state.spool_sort =
                    crate::data::spoolman::SortOrder::from_value(&v["value"]["selectionDialogSortOrder"]);
                self.state.spool_warn = crate::data::spoolman::Warn::from_value(&v["value"]);
            }
            Req::SpoolWeight => match crate::data::spoolman::unwrap_proxy(&v) {
                Ok(r) => {
                    if let Some(spool) = Spool::parse(r) {
                        self.spool_read(spool);
                    }
                }
                Err(e) => {
                    self.note(format_args!("refused: {e}"));
                    self.toast(Toast::error(e, Instant::now()));
                }
            },
            Req::Action => {}
            Req::BedDry => self.dry_started(),
            Req::Calibration(id) if id == self.view.settings.calibration.command_id => {
                // After the page's own G28, the step's command follows under the same id.
                if let Some(call) = calibration::completed(&self.state, &mut self.view.settings.calibration) {
                    self.calibration_request(call, id);
                }
                self.dirty = true;
            }
            Req::Calibration(_) => {}
            Req::BedScrews(id) => self.bed_screws_answered(id, None),
            Req::TagWrite(slot, filament, format, after) => self.tag_ended((slot, filament, format, after), None),
            Req::TagFormat => {
                self.state.tag_format = TagFormat::from_value(&v["value"]);
            }
            Req::Files(r) => self.files_reply(r, v),
            Req::Print(why) => self.print_reply(why, None),
            Req::Move => self.move_done(),
            Req::ProbeNotice => self.probe_notice_answered(None),
            Req::RecordedLayer(job) => self.power_loss_layer(job, Some(&v)),
            Req::PowerLossResume(job) => self.power_loss_resumed(job, None),
            Req::PowerLossDiscard(job) => self.power_loss_discarded(job, Ok(&v)),
            Req::BoxSettings => {
                self.loading.remove("box-settings");
                qbox::take_settings(&mut self.state, &v);
            }
            Req::GcodeStore => {
                let lines: Vec<String> = v["gcode_store"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|l| l["type"].as_str() != Some("command"))
                    .filter_map(|l| l["message"].as_str().map(String::from))
                    .collect();
                self.state.console = lines;
                self.trim_console();
            }
        }
    }

    /// The last print, for Home and the screensavers.
    fn last_job(&mut self, job: Option<PastJob>) {
        self.state.last_job = job;
        self.power_loss_check();
        self.keep_job_files();
        if let Some(job) = self.state.last_job.clone() {
            self.load_thumbnail(&job.filename, &job.meta);
        }
        self.dirty = true;
    }

    fn trim_console(&mut self) {
        let n = self.state.console.len();
        if n > crate::data::box_model::CONSOLE_LINES {
            self.state.console.drain(..n - crate::data::box_model::CONSOLE_LINES);
        }
    }

    /// A Box is connected or QIDI's controller is there (the external spool without a Box).
    fn box_or_controller(&self) -> bool {
        let count = self.state.printer.variable("box_count");
        let count = count.as_f64().or_else(|| count.as_str().and_then(|v| v.parse().ok())).unwrap_or(0.0);
        count > 0.0 || self.state.printer.has("multi_color_controller")
    }

    fn refused(&mut self, why: Req, code: i64, message: &str) {
        match why {
            // A key that was never saved means the default (Moonraker answers -32601 over its socket, 404 over HTTP).
            Req::Fluidd | Req::FluiddPresets => {
                match why {
                    Req::Fluidd => self.fluidd.0 = Value::Null,
                    _ => self.fluidd.1 = Value::Null,
                }
                self.fluidd_settings();
            }
            Req::Identity => {}
            Req::Screen => self.screen_prefs(None),
            Req::LightSlept(_) | Req::LightBg => {}
            Req::Settings => {
                self.note(format_args!("request failed ({code}): {message}"));
                self.lights_settings_ready();
            }
            Req::Timelapse => self.timelapse_reply(None),
            Req::TimelapsePost => {
                self.dirty = true;
                self.timelapse_saved(None);
            }
            Req::LightRestore(light) => self.light_restore_done(light, false, Some(message)),
            // Klipper isn't ready, or is restarting: asked again in 2 seconds.
            Req::System(_) => {}
            // Without Moonraker's history, the screensavers that need it show the clock until it's asked again.
            Req::Saver(r) => self.saver_refused(r),
            Req::Meta(name) => {
                self.loading.remove(&format!("meta:{name}"));
                self.meta_refused.insert(name, Instant::now());
            }
            Req::Objects | Req::Subscribe | Req::Resubscribe => self.klippy_lost(),
            Req::BoxSettings => {
                self.loading.remove("box-settings");
            }
            Req::TagWrite(slot, filament, format, after) => {
                self.tag_ended((slot, filament, format, after), Some(message.to_string()))
            }
            // A format never saved means QIDI.
            Req::TagFormat => {
                self.state.tag_format = TagFormat::default();
                self.dirty = true;
            }
            Req::SpoolList => {
                self.state.spool_list = SpoolList::Failed(message.to_string());
                self.spool_page_left();
            }
            Req::SlotSpool(id) => {
                self.loading.remove(&format!("spool:{id}"));
            }
            // Never saved: Fluidd's defaults.
            Req::SpoolmanSettings => {
                self.state.spool_sort = Default::default();
                self.state.spool_warn = Default::default();
            }
            Req::SpoolWeight => {
                self.note(format_args!("refused: {message}"));
                self.toast(Toast::error(message, Instant::now()));
            }
            Req::BedDry => self.dry_refused(message),
            Req::Action | Req::Move => {
                if matches!(why, Req::Move) {
                    self.move_done();
                }
                // As VO UI's `attempt` reports a command that failed.
                self.note(format_args!("refused: {message}"));
                self.toast(Toast::error(message, Instant::now()));
            }
            Req::Calibration(id) if id == self.view.settings.calibration.command_id => {
                self.note(format_args!("calibration refused: {message}"));
                calibration::failed(&mut self.view.settings.calibration, message);
                self.dirty = true;
            }
            Req::Calibration(_) => {}
            Req::BedScrews(id) => self.bed_screws_answered(id, Some(message)),
            Req::Files(r) => self.files_refused(r, message),
            Req::ProbeNotice => {
                self.note(format_args!("refused: {message}"));
                self.probe_notice_answered(Some(message));
            }
            Req::Print(why) => {
                self.note(format_args!("refused: {message}"));
                self.print_reply(why, Some(message));
            }
            Req::RecordedLayer(job) => self.power_loss_layer(job, None),
            Req::PowerLossResume(job) => {
                self.note(format_args!("refused: {message}"));
                self.power_loss_resumed(job, Some(message));
            }
            Req::PowerLossDiscard(job) => self.power_loss_discarded(job, Err(message)),
            _ => self.note(format_args!("request failed ({code}): {message}")),
        }
    }

    /// The notifications [`App::notify`] acts on. Moonraker's thread passes on only these, so the others, such as
    /// the system's load each second, don't wake the loop.
    pub fn handles(method: &str) -> bool {
        matches!(
            method,
            "notify_status_update"
                | "notify_klippy_ready"
                | "notify_klippy_shutdown"
                | "notify_klippy_disconnected"
                | "notify_history_changed"
                | "notify_filelist_changed"
                | "notify_active_spool_set"
                | "notify_gcode_response"
                | "notify_timelapse_event"
        )
    }

    fn notify(&mut self, method: &str, mut params: Value) {
        if method == "notify_status_update" {
            let status = params.get_mut(0).map(Value::take).unwrap_or_default();
            let caselight =
                status.get(crate::data::lights::CASELIGHT_PIN).and_then(|o| o.get("value")).and_then(Value::as_f64);
            let rgb =
                status.get(crate::data::lights::LIGHT_MACRO).and_then(|o| o.get("effect")).and_then(Value::as_str);
            let rgb_on = rgb.map(|effect| effect != "off");
            self.state.printer.merge_owned(status);
            if let Some(v) = caselight {
                self.light_status_changed(system::SleepLight::Case, v > 0.0);
            }
            if let Some(on) = rgb_on {
                self.light_status_changed(system::SleepLight::Rgb, on);
            }
            self.after_status();
            self.pace.status();
            return;
        }
        let params = &params;
        match method {
            "notify_klippy_ready" => {
                self.state.printer.klippy = Klippy::Ready;
                // Unless the 2-second poll saw it ready first and listed its objects.
                self.klippy_said_ready();
                self.dirty = true;
            }
            "notify_klippy_shutdown" | "notify_klippy_disconnected" => {
                self.state.printer.klippy =
                    if method == "notify_klippy_shutdown" { Klippy::Shutdown } else { Klippy::Disconnected };
                self.klippy_lost();
                calibration::interrupted(&mut self.view.settings.calibration);
                crate::screens::bed_screws::interrupted(&mut self.view.settings.bed_screws);
                self.lights_klippy_lost();
                self.klippy_changed();
                self.dirty = true;
            }
            "notify_history_changed" => {
                self.files_history(params);
                // A job added or finished comes with the notification, metadata and all; anything else is read.
                let change = &params[0];
                let job = matches!(change["action"].as_str(), Some("added" | "finished"))
                    .then(|| &change["job"])
                    .filter(|j| j.get("metadata").is_some_and(Value::is_object))
                    .and_then(PastJob::from_job);
                match job {
                    Some(job) => self.last_job(Some(job)),
                    None => self.request("server.history.list", json!({"limit": 1, "order": "desc"}), Req::History),
                }
            }
            "notify_filelist_changed" => {
                // A file whose metadata was refused is asked for again once Moonraker says it changed.
                for key in ["item", "source_item"] {
                    if let Some(path) = params[0][key]["path"].as_str() {
                        self.meta_refused.remove(path);
                    }
                }
                // The last print's file, or a folder it's in, changed: history says again whether it's still there.
                let last = self.state.last_job.as_ref().map(|j| j.filename.as_str()).unwrap_or("");
                let touched = ["item", "source_item"].iter().any(|key| {
                    let item = &params[0][key];
                    let path = item["path"].as_str().unwrap_or("");
                    item["root"].as_str() == Some("gcodes")
                        && !last.is_empty()
                        && (path.is_empty() || last == path || last.starts_with(&format!("{path}/")))
                });
                if touched {
                    self.request("server.history.list", json!({"limit": 1, "order": "desc"}), Req::History);
                }
                // VO UI saved the Image screensaver's picture, or it went.
                let image = ["item", "source_item"].iter().any(|key| {
                    let item = &params[0][key];
                    item["root"].as_str() == Some("config")
                        && item["path"].as_str().is_some_and(|p| p.is_empty() || p == crate::data::saver::IMAGE_FILE)
                });
                if image {
                    self.saver_image_look();
                }
                self.files_changed(params)
            }
            "notify_active_spool_set" => self.request("server.spoolman.get_spool_id", Value::Null, Req::SpoolId),
            // A timelapse setting changed in VO UI or Fluidd. Its frames and renders come here too, and change nothing.
            "notify_timelapse_event" => self.dirty |= self.state.timelapse.changed(&params[0]),
            // Console lines, for a failed Box step's error; the next frame shows it.
            "notify_gcode_response" => {
                if let Some(line) = params[0].as_str() {
                    let settings = &mut self.view.settings;
                    if let Some(step) = settings.calibration.running() {
                        settings.motion.report(step, line, Instant::now());
                    }
                    self.dirty |= crate::screens::bed_screws::report(&self.state, &mut settings.bed_screws, line);
                    self.state.console.push(line.to_string());
                    self.trim_console();
                }
            }
            _ => {}
        }
    }

    /// Reads what a status change makes necessary: the printing file's metadata, unless Moonraker refused it lately.
    fn after_status(&mut self) {
        self.dry_status();
        self.bed_screws_status();
        let now = Instant::now();
        if self.state.spoolman {
            let ids: std::collections::BTreeSet<u64> = crate::data::spoolman::slot_spools(&self.state.printer)
                .map(|ss| ss.spools.into_values().collect())
                .unwrap_or_default();
            if ids != self.slot_spool_ids {
                self.read_slot_spools(false);
            }
        }
        self.dirty |= self.view.control.settle(&self.state.printer, now);
        let name = self.state.printer.text("print_stats", "filename");
        if name != self.job_file {
            self.view.print.recovery = Default::default();
            self.job_file = name.to_string();
            self.meta_refused.clear();
            self.keep_job_files();
        }
        self.view.print.recovery.reported(&self.state.printer);
        let name = &self.job_file;
        if name.is_empty()
            || self.state.meta.contains_key(name)
            || self.meta_refused.get(name).is_some_and(|at| now.duration_since(*at) < META_RETRY)
            || !self.loading.insert(format!("meta:{name}"))
        {
            return;
        }
        let name = name.clone();
        self.request("server.files.metadata", json!({ "filename": name }), Req::Meta(name));
    }

    /// Thumbnails and metadata are kept for the job's file and the last print's only, the two Home and the print's
    /// screens show, so they don't pile up with every file printed.
    fn keep_job_files(&mut self) {
        let job = self.state.printer.text("print_stats", "filename");
        let last = self.state.last_job.as_ref().map(|j| j.filename.as_str());
        let keep = |name: &String| name == job || Some(name.as_str()) == last;
        self.state.thumbs.retain(|name, _| keep(name));
        self.state.meta.retain(|name, _| keep(name));
    }

    fn load_thumbnail(&mut self, name: &str, meta: &FileMeta) {
        if self.state.thumbs.contains_key(name) {
            return;
        }
        let (Some(root), Some(thumb)) = (self.roots.get("gcodes"), meta.thumbnail_for(thumbs::SIZE as u32)) else {
            return;
        };
        if !self.loading.insert(format!("thumb:{name}")) {
            return;
        }
        let path = root.join(meta.thumbnail_path(thumb));
        let (tx, name) = (self.tx.clone(), name.to_string());
        std::thread::Builder::new()
            .name("thumbnail".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let _ = tx.send(Event::Thumb(name, thumbs::decode_file(&path)));
            })
            .ok();
    }

    /// The filament library's copy, which a slot's filament page offers. Read after every Klipper start, as Klipper
    /// reads its filaments then, and again whenever the copy changes.
    fn load_filament_list(&mut self) {
        if self.box_or_controller() {
            self.load_library();
        }
    }

    fn load_library(&mut self) {
        // Every Box slot's picker reads it, and Dry's on any printer that dries on the bed.
        let reads = ["multi_color_controller", crate::data::bed_dry::OBJECT].iter().any(|o| self.state.printer.has(o));
        if !reads || !self.loading.insert("filament-db".into()) {
            return;
        }
        self.library_at = Some(Instant::now() + LIBRARY_EVERY);
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("filament-db".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                // Streamed from the file: a few fields of each filament are kept.
                let path = paths::host(crate::data::filaments::DATABASE_PATH);
                let (read, modified) = crate::data::filaments::read_library(&path);
                let _ = tx.send(Event::FilamentDb(read, modified));
            })
            .ok();
    }

    /// Reads the filament library again when its copy's modified time isn't the one read, once it has been read.
    fn library_tick(&mut self, now: Instant) {
        if self.library_at.is_none_or(|at| now < at) {
            return;
        }
        self.library_at = Some(now + LIBRARY_EVERY);
        let modified =
            std::fs::metadata(paths::host(crate::data::filaments::DATABASE_PATH)).and_then(|m| m.modified()).ok();
        if modified != self.library_read {
            self.load_library();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::frame::MemoryPanel;
    use std::path::Path;

    pub(super) fn app() -> App {
        let (tx, _rx) = mpsc::channel();
        let mr = Moonraker::start(PathBuf::from("/nonexistent/vo-screen-app-test.sock"), tx.clone(), Event::Moonraker);
        let mut app = App::new(Box::new(MemoryPanel::new(800, 480)), mr, tx, Instant::now());
        let (state, view) = crate::fixture::load(Path::new("tests/fixtures/home.json")).unwrap();
        app.state = state;
        app.view = view;
        app
    }

    fn thumb() -> Decoded {
        let img = || crate::gfx::image::Image::from_bgra(1, 1, 1, vec![0, 0, 0, 255]);
        Decoded { image: img(), faded: img(), part: (0.0, 1.0) }
    }

    fn metadata_asked(app: &App) -> usize {
        app.pending.values().filter(|r| matches!(r, Req::Meta(_))).count()
    }

    #[test]
    fn only_the_jobs_and_the_last_prints_pictures_are_kept() {
        let mut app = app();
        let last = app.state.last_job.as_ref().map(|j| j.filename.clone()).expect("the fixture's last print");
        for i in 0..20 {
            let name = format!("part{i}.gcode");
            app.notify("notify_status_update", json!([{"print_stats": {"filename": name}}]));
            app.handle(Event::Thumb(name.clone(), Some(thumb())));
            app.reply(Req::Meta(name.clone()), json!({"estimated_time": 60}));
        }
        let mut kept: Vec<&String> = app.state.thumbs.keys().chain(app.state.meta.keys()).collect();
        kept.sort();
        kept.dedup();
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert!(kept.contains(&&"part19.gcode".to_string()) && kept.contains(&&last));
    }

    #[test]
    fn a_change_to_the_last_prints_file_reads_history_again() {
        let mut app = app();
        let last = app.state.last_job.as_ref().map(|j| j.filename.clone()).expect("the fixture's last print");
        let history = |app: &App| app.pending.values().filter(|r| matches!(r, Req::History)).count();
        let change = |path: &str| json!([{"action": "delete_file", "item": {"root": "gcodes", "path": path}}]);
        app.notify("notify_filelist_changed", change("other.gcode"));
        assert_eq!(history(&app), 0, "another file's change says nothing about the last print's");
        app.notify("notify_filelist_changed", change(&last));
        assert_eq!(history(&app), 1);
        let id = *app.pending.iter().find(|(_, r)| matches!(r, Req::History)).unwrap().0;
        let gone = json!({"jobs": [{"filename": last, "status": "completed", "exists": false}]});
        app.moonraker(Incoming::Reply { id, result: Ok(gone) });
        assert!(!app.state.last_job.as_ref().unwrap().exists);
    }

    #[test]
    fn metadata_moonraker_refused_waits_for_a_change() {
        let mut app = app();
        let update = json!([{"print_stats": {"filename": "gone.gcode"}}]);
        app.notify("notify_status_update", update.clone());
        assert_eq!(metadata_asked(&app), 1);
        let id = *app.pending.iter().find(|(_, r)| matches!(r, Req::Meta(_))).unwrap().0;
        app.moonraker(Incoming::Reply { id, result: Err((404, "File not found".into())) });
        for _ in 0..10 {
            app.notify("notify_status_update", update.clone());
        }
        assert_eq!(metadata_asked(&app), 0, "not asked again with each update");
        app.notify(
            "notify_filelist_changed",
            json!([{"action": "create_file", "item": {"root": "gcodes", "path": "gone.gcode"}}]),
        );
        app.notify("notify_status_update", update.clone());
        assert_eq!(metadata_asked(&app), 1, "asked again once Moonraker says the file changed");
        let id = *app.pending.iter().find(|(_, r)| matches!(r, Req::Meta(_))).unwrap().0;
        app.moonraker(Incoming::Reply { id, result: Err((404, "File not found".into())) });
        app.meta_refused.values_mut().for_each(|at| *at -= META_RETRY);
        app.notify("notify_status_update", update);
        assert_eq!(metadata_asked(&app), 1, "and after a minute");
    }

    #[test]
    fn settings_left_open_stops_asking_valve_oils_status_after_the_sleep_time() {
        let mut app = app();
        app.state.connected = true;
        app.state.system.prefs.sleep_minutes = 5;
        app.act(Action::Tab(Tab::Settings));
        let start = Instant::now();
        app.system_tick(start);
        assert!(app.sys_status_wanted(), "Settings → Screen asks");
        // A print keeps the screen lit, so it never sleeps; ten minutes without a touch.
        app.state.printer.merge(&json!({"print_stats": {"state": "printing"}}));
        app.sys_touched_at(start - Duration::from_secs(600));
        app.system_tick(start);
        assert!(!app.sys_status_wanted(), "not asked while nobody has touched it for the sleep time");
        app.wake(&Touch::Down(10.0, 10.0), start);
        app.system_tick(start);
        assert!(app.sys_status_wanted(), "a touch asks again at once");
    }

    #[test]
    fn settings_left_open_with_never_sleep_stops_asking_after_ten_minutes() {
        let mut app = app();
        app.state.connected = true;
        app.state.system.prefs.sleep_minutes = 0;
        app.act(Action::Tab(Tab::Settings));
        let start = Instant::now();
        app.sys_touched_at(start - Duration::from_secs(9 * 60));
        app.system_tick(start);
        assert!(app.sys_status_wanted());
        app.sys_touched_at(start - Duration::from_secs(10 * 60));
        app.system_tick(start);
        assert!(!app.sys_status_wanted());
    }

    #[test]
    fn klipper_is_asked_every_2_seconds_while_it_starts_and_seldom_while_its_stopped() {
        let klippy_asked = |app: &App| asked(app, |r| matches!(r, Req::System(system::MrReq::KlippyState)));
        let mut app = app();
        app.state.connected = true;
        app.state.printer.klippy = Klippy::Startup;
        app.klippy_changed();
        let start = Instant::now();
        app.system_tick(start);
        app.system_tick(start + Duration::from_secs(2));
        assert_eq!(klippy_asked(&app), 2);
        app.pending.clear();
        app.state.printer.klippy = Klippy::Shutdown;
        app.klippy_changed();
        app.system_tick(start + Duration::from_secs(2));
        app.system_tick(start + Duration::from_secs(10));
        assert_eq!(klippy_asked(&app), 1);
        app.system_tick(start + Duration::from_secs(32));
        assert_eq!(klippy_asked(&app), 2);
    }

    fn asked(app: &App, which: fn(&Req) -> bool) -> usize {
        app.pending.values().filter(|r| which(r)).count()
    }

    fn listed(app: &App) -> usize {
        asked(app, |r| matches!(r, Req::Objects))
    }

    #[test]
    fn a_ready_klipper_is_listed_once_however_moonraker_says_so() {
        let mut app = app();
        app.moonraker(Incoming::Connected);
        assert_eq!(listed(&app), 1);
        app.reply(Req::Info, json!({"klippy_state": "ready", "components": []}));
        assert_eq!(listed(&app), 1, "the server.info poll after the listing doesn't list again");
        app.pending.clear();
        app.reply(Req::Objects, json!({"objects": ["webhooks", "print_stats", "extruder"]}));
        app.reply(Req::Subscribe, json!({"status": {"webhooks": {"state": "ready"}}}));
        app.pending.clear();
        app.notify("notify_klippy_ready", json!([]));
        assert_eq!(listed(&app), 0, "nor does notify_klippy_ready once the subscription said ready");
    }

    #[test]
    fn a_subscription_answered_while_klipper_starts_doesnt_make_it_ready() {
        let mut app = app();
        app.moonraker(Incoming::Connected);
        app.reply(Req::Objects, json!({"objects": ["webhooks", "print_stats"]}));
        app.reply(Req::Subscribe, json!({"status": {"webhooks": {"state": "startup"}}}));
        assert_eq!(app.state.printer.klippy, Klippy::Startup);
        app.pending.clear();
        app.notify("notify_klippy_ready", json!([]));
        assert_eq!(listed(&app), 1, "listed again once ready, since the start's objects can be partial");
    }

    #[test]
    fn control_waits_for_the_subscription_after_a_reconnect_or_a_klipper_restart() {
        let mut app = app();
        let (state, view) = crate::fixture::load(Path::new("tests/fixtures/control-move.json")).unwrap();
        app.state = state;
        app.view = view;
        let jog = Action::Control(control::Act::Jog('X', 1));
        let hits = |app: &mut App| -> Vec<Action> {
            app.draw(Instant::now());
            app.hits.iter().map(|(_, a)| a.clone()).collect()
        };
        let sent = |app: &mut App| {
            app.pending.clear();
            app.act(Action::Control(control::Act::Jog('X', 1)));
            app.act(Action::Control(control::Act::Home("G28")));
            app.act(Action::Control(control::Act::FansOff));
            asked(app, |r| matches!(r, Req::Action))
        };
        let answered = |app: &mut App| {
            let objects: Vec<String> = app.state.printer.objects.clone();
            app.reply(Req::Objects, json!({ "objects": objects }));
            app.reply(Req::Subscribe, json!({"status": {"webhooks": {"state": "ready"}}}));
        };
        assert!(app.state.printer.ready() && hits(&mut app).contains(&jog));
        assert!(sent(&mut app) >= 3);

        // Moonraker comes back and says Klipper is ready before the subscription answers: the page keeps the last
        // status, with its controls off.
        app.moonraker(Incoming::Disconnected);
        app.moonraker(Incoming::Connected);
        app.reply(Req::Info, json!({"klippy_state": "ready", "components": []}));
        assert_eq!(app.state.printer.klippy, Klippy::Ready);
        assert!(!app.state.printer.ready());
        assert!(!hits(&mut app).contains(&jog), "Move's jogs are off");
        assert_eq!(sent(&mut app), 0);
        assert!(crate::screens::status_line(&app.state) != "Loading…", "the page still shows the last status");
        answered(&mut app);
        assert!(app.state.printer.ready() && hits(&mut app).contains(&jog));
        assert!(sent(&mut app) >= 3);

        // Klipper restarts while Moonraker stays: notify_klippy_ready comes before the subscription's answer.
        app.notify("notify_klippy_disconnected", json!([]));
        app.notify("notify_klippy_ready", json!([]));
        assert!(!app.state.printer.ready());
        assert!(!hits(&mut app).contains(&jog));
        assert_eq!(sent(&mut app), 0);
        answered(&mut app);
        assert!(app.state.printer.ready());
        assert!(sent(&mut app) >= 3);
    }

    #[test]
    fn a_refused_listing_while_klipper_is_ready_is_asked_again() {
        let mut app = app();
        app.moonraker(Incoming::Connected);
        app.reply(Req::Info, json!({"klippy_state": "ready", "components": []}));
        app.refused(Req::Objects, -32601, "Moonraker busy");
        assert!(!app.state.printer.ready());
        app.pending.clear();
        app.system_tick(Instant::now() + Duration::from_secs(5));
        let polled = asked(&app, |r| matches!(r, Req::System(system::MrReq::KlippyState)));
        assert_eq!(polled, 1, "Klipper's state is asked for again");
        app.system_reply(system::MrReq::KlippyState, json!({"klippy_state": "ready"}));
        assert_eq!(listed(&app), 1, "and its objects listed");
    }

    #[test]
    fn requests_lost_with_moonraker_are_asked_again() {
        let mut app = app();
        app.loading.insert("meta:part.gcode".into());
        app.loading.insert("box-settings".into());
        app.moonraker(Incoming::Disconnected);
        assert!(!app.loading.contains("meta:part.gcode") && !app.loading.contains("box-settings"));
    }

    #[test]
    fn the_lights_saved_sleep_is_read_at_connect_only() {
        let mut app = app();
        app.moonraker(Incoming::Connected);
        app.request_identity();
        app.request_identity();
        assert_eq!(asked(&app, |r| matches!(r, Req::LightSlept(system::SleepLight::Case))), 1);
        assert_eq!(asked(&app, |r| matches!(r, Req::LightSlept(system::SleepLight::Rgb))), 1);
    }

    /// Klipper ready with the fixture's objects and the awake subscription answered.
    fn subscribed(app: &mut App) {
        app.state.connected = true;
        app.moonraker(Incoming::Connected);
        let objects: Vec<String> = app.state.printer.status.keys().cloned().collect();
        app.reply(Req::Objects, json!({ "objects": objects }));
        app.reply(Req::Subscribe, json!({"status": {"webhooks": {"state": "ready"}}}));
        app.pending.clear();
    }

    fn resubscribed(app: &App) -> usize {
        asked(app, |r| matches!(r, Req::Resubscribe))
    }

    #[test]
    fn sleep_narrows_the_subscription_after_a_second_and_twice_and_waking_widens_it_at_once() {
        let mut app = app();
        subscribed(&mut app);
        let start = Instant::now();
        app.subscription_tick(start);
        assert_eq!(resubscribed(&app), 0, "nothing changed");
        app.view.standby = true;
        app.subscription_tick(start);
        assert_eq!(resubscribed(&app), 0, "a narrowing waits");
        app.subscription_tick(start + NARROW_AFTER);
        assert_eq!(resubscribed(&app), 2, "sent twice for QIDI's Moonraker to drop the rest");
        let asleep = app.subscribed.clone().unwrap();
        assert!(data_printer::narrows(&app.state.printer.awake_subscription(), &asleep));
        assert!(asleep["objects"].get("print_stats").is_some() && asleep["objects"].get("toolhead").is_none());
        app.view.standby = false;
        app.subscription_tick(start + NARROW_AFTER);
        assert_eq!(resubscribed(&app), 3, "a widening goes at once, once");
        assert_eq!(app.subscribed, Some(app.state.printer.awake_subscription()));
    }

    #[test]
    fn a_narrowing_undone_within_the_second_sends_nothing() {
        let mut app = app();
        subscribed(&mut app);
        let start = Instant::now();
        app.view.standby = true;
        app.subscription_tick(start);
        app.view.standby = false;
        app.subscription_tick(start + NARROW_AFTER);
        assert_eq!(resubscribed(&app), 0);
    }

    #[test]
    fn the_control_file_is_read_once_when_its_a_plain_file() {
        let dir = std::env::temp_dir().join(format!("vo-screen-control-{}", std::process::id()));
        std::fs::write(&dir, "standby\ntap 1 2\n").unwrap();
        let lines: Vec<String> = control_lines(&dir).take(10).collect();
        std::fs::remove_file(&dir).unwrap();
        assert_eq!(lines, ["standby", "tap 1 2"]);
    }

    #[test]
    fn the_control_fifo_blocks_and_reopens_for_each_writer() {
        let path = std::env::temp_dir().join(format!("vo-screen-control-fifo-{}", std::process::id()));
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        let (tx, rx) = mpsc::channel();
        control_reader(path.clone(), tx);
        for expected in ["tap 1 2", "tap 3 4"] {
            std::fs::write(&path, format!("{expected}\n")).unwrap();
            assert_eq!(
                match rx.recv_timeout(Duration::from_secs(1)).unwrap() {
                    Event::Control(line) => line,
                    _ => unreachable!(),
                },
                expected
            );
            assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        }
        std::fs::remove_file(path).unwrap();
    }

    fn box_app(fixture: &str) -> App {
        let mut app = app();
        let (state, view) = crate::fixture::load(&Path::new("tests/fixtures").join(fixture)).unwrap();
        app.state = state;
        app.view = view;
        app
    }

    fn box_edit(app: &App) -> &qbox::Edit {
        match &app.view.qbox.page {
            qbox::Page::Edit(e) => e,
            page => panic!("no filament page: {page:?}"),
        }
    }

    fn box_drag(app: &mut App, from: (f32, f32), to: (f32, f32)) {
        app.draw(Instant::now());
        app.gesture(Gesture::Press(from.0, from.1));
        app.gesture(Gesture::Drag { from, to });
        app.gesture(Gesture::Release);
        app.draw(Instant::now());
    }

    #[test]
    fn a_drag_shows_the_fingers_latest_place_at_most_every_drag_every() {
        let mut app = app();
        (app.state, app.view) = crate::fixture::load(Path::new("tests/fixtures/files-grid.json")).unwrap();
        let from = (400.0, 300.0);
        app.gesture(Gesture::Press(from.0, from.1));
        app.gesture(Gesture::Drag { from, to: (400.0, 290.0) });
        let shown = Instant::now();
        app.timers(shown);
        assert_eq!(app.view.files.scroll, 10.0);
        // Drags that come while that frame is drawn wait for DRAG_EVERY after it, and the latest is shown.
        app.gesture(Gesture::Drag { from, to: (400.0, 280.0) });
        app.gesture(Gesture::Drag { from, to: (400.0, 270.0) });
        app.timers(shown + DRAG_EVERY / 2);
        assert_eq!(app.view.files.scroll, 10.0);
        app.timers(shown + DRAG_EVERY);
        assert_eq!(app.view.files.scroll, 30.0);
        // Lifting the finger shows a drag still waiting first.
        app.gesture(Gesture::Drag { from, to: (400.0, 260.0) });
        app.gesture(Gesture::Release);
        assert_eq!(app.view.files.scroll, 40.0);
    }

    fn offered(app: &App, action: BoxAction) -> Option<Rect> {
        let action = Action::Box(action);
        app.hits.iter().find(|(_, a)| *a == action).map(|(r, _)| *r)
    }

    #[test]
    fn box_same_as_drags_sideways_and_picks_nothing() {
        let mut app = box_app("box-slot-edit-four-boxes.json");
        if let qbox::Page::Edit(e) = &mut app.view.qbox.page {
            e.same_as_x = 0.0;
        }
        let picked = box_edit(&app).picked.clone();
        box_drag(&mut app, (300.0, 118.0), (100.0, 130.0));
        assert_eq!(box_edit(&app).same_as_x, 200.0);
        assert_eq!(box_edit(&app).picked, picked, "a drag picks no slot");
        // It stops at the last card, the external spool, with all of it in view.
        assert!(offered(&app, BoxAction::SameAs(crate::data::qbox::EXTERNAL_SLOT)).is_none());
        box_drag(&mut app, (300.0, 118.0), (-3000.0, 118.0));
        assert_eq!(box_edit(&app).same_as_x, 24.0 + 15.0 * 164.0 + 14.0 * 8.0 - 716.0);
        let ext = offered(&app, BoxAction::SameAs(crate::data::qbox::EXTERNAL_SLOT)).expect("the external spool");
        assert!(ext.right() <= 800.0 - 12.0 + 0.01 && ext.w == 164.0, "{ext:?}");
        // The cards scrolled under the rail can't be tapped there.
        assert!(app.hits.iter().all(|(r, a)| !matches!(a, Action::Box(BoxAction::SameAs(_))) || r.x >= 84.0));
        // A drag that starts on the rows below scrolls nothing and opens nothing.
        let x = box_edit(&app).same_as_x;
        box_drag(&mut app, (400.0, 250.0), (100.0, 250.0));
        assert_eq!((box_edit(&app).same_as_x, box_edit(&app).step), (x, None));
        assert_eq!(box_edit(&app).picked, picked);
    }

    #[test]
    fn box_in_use_drags_sideways_and_the_palette_stays() {
        let mut app = box_app("box-slot-edit-color.json");
        let color = box_edit(&app).picked.color;
        box_drag(&mut app, (300.0, 112.0), (100.0, 112.0));
        assert_eq!(box_edit(&app).in_use_x, 200.0);
        assert_eq!(box_edit(&app).picked.color, color, "a drag picks no color");
        // A drag over the palette moves nothing.
        let black = offered(&app, BoxAction::Color(crate::gfx::color::Color::hex(0))).unwrap();
        box_drag(&mut app, (400.0, 300.0), (100.0, 200.0));
        assert_eq!(box_edit(&app).in_use_x, 200.0);
        assert_eq!(offered(&app, BoxAction::Color(crate::gfx::color::Color::hex(0))), Some(black));
        assert_eq!((box_edit(&app).step, box_edit(&app).picked.color), (Some(qbox::Step::Color), color));
    }

    #[test]
    fn box_filament_list_scrolls_to_its_last_choice() {
        // Every Bambu PLA fits the page.
        let mut app = box_app("box-slot-edit-filament.json");
        app.draw(Instant::now());
        let wood = offered(&app, BoxAction::Filament("QFZ33".into())).expect("Bambu PLA Wood, the last");
        assert!(wood.bottom() <= 468.0, "{wood:?}");
        // With more than fit, the last one is reached by dragging the list up.
        let db = app.state.filament_db.as_mut().unwrap();
        for i in 0..30 {
            db.push(crate::data::filaments::Filament {
                id: format!("QFZ9{i:02}"),
                name: format!("Bambu PLA Extra {i}"),
                kind: "PLA".into(),
                vendor: "Bambu".into(),
                nozzle_max: Some(230),
                bed_dry: None,
                bed_dry_hours: None,
            });
        }
        app.state.offer_filaments();
        app.draw(Instant::now());
        assert!(offered(&app, BoxAction::Filament("QFZ929".into())).is_none());
        let picked = box_edit(&app).picked.clone();
        box_drag(&mut app, (400.0, 400.0), (400.0, -2000.0));
        let last = offered(&app, BoxAction::Filament("QFZ929".into())).expect("the last filament, scrolled to");
        assert!(last.bottom() <= 472.0 && last.h == 48.0, "{last:?}");
        assert!(box_edit(&app).list_y > 0.0);
        assert_eq!(box_edit(&app).picked, picked, "a drag picks no filament");
        // The chips scrolled under the label can't be tapped there.
        assert!(app.hits.iter().all(|(r, a)| !matches!(a, Action::Box(BoxAction::Filament(_))) || r.y >= 86.0));
        // A sideways drag on the list leaves it where it is.
        let y = box_edit(&app).list_y;
        box_drag(&mut app, (400.0, 300.0), (100.0, 300.0));
        assert_eq!(box_edit(&app).list_y, y);
    }

    fn spool_app(fixture: &str) -> App {
        let mut app = app();
        let (state, view) = crate::fixture::load(&Path::new("tests/fixtures").join(fixture)).unwrap();
        app.state = state;
        app.view = view;
        app.state.connected = true;
        app
    }

    fn spool_json(id: u64, left: f64) -> Value {
        json!({"id": id, "remaining_weight": left, "initial_weight": 1000, "archived": false,
               "filament": {"id": 1, "name": "PLA Matte White", "material": "PLA", "vendor": {"name": "QIDI"}}})
    }

    #[test]
    fn the_spool_page_reads_spoolman_on_opening_and_drops_the_list_on_leaving() {
        let mut app = spool_app("spoolman-box.json");
        app.pending.clear();
        app.act(qbox::BoxAction::OpenSpool(1).into());
        assert_eq!(app.state.spool_list, SpoolList::Loading);
        assert_eq!(asked(&app, |r| matches!(r, Req::SpoolList)), 1);
        assert_eq!(asked(&app, |r| matches!(r, Req::SpoolmanSettings)), 1);
        // Every slot's spool, once each.
        assert_eq!(asked(&app, |r| matches!(r, Req::SlotSpool(_))), 4);
        let archived = json!({"id": 30, "archived": true, "filament": {"id": 1}});
        app.reply(Req::SpoolList, json!({"response": [spool_json(3, 380.0), archived], "error": null}));
        let ids: Vec<u64> = app.state.spool_list.spools().iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![3], "archived spools aren't offered");
        assert_eq!(app.state.slot_spools.get(&3).and_then(|s| s.remaining_weight), Some(380.0));
        app.reply(Req::SpoolmanSettings, json!({"value": {"selectionDialogSortOrder": {"key": "id", "desc": true}}}));
        assert_eq!(app.state.spool_sort, crate::data::spoolman::SortOrder { key: "id".into(), desc: true });
        app.act(qbox::BoxAction::Back.into());
        assert_eq!(app.state.spool_list, SpoolList::Closed);
        // A list that arrives after the page was left isn't kept.
        app.reply(Req::SpoolList, json!({"response": [spool_json(3, 380.0)], "error": null}));
        assert_eq!(app.state.spool_list, SpoolList::Closed);
    }

    #[test]
    fn spoolman_unreachable_says_so_and_a_lost_connection_does_too() {
        let mut app = spool_app("spoolman-box.json");
        app.act(qbox::BoxAction::OpenSpool(1).into());
        app.reply(Req::SpoolList, json!({"response": null, "error": {"message": "Spoolman server not available"}}));
        assert!(matches!(app.state.spool_list, SpoolList::Failed(_)), "{:?}", app.state.spool_list);
        app.act(qbox::BoxAction::OpenSpool(1).into());
        app.reply(Req::SpoolList, json!({"response": [spool_json(3, 380.0)], "error": null}));
        app.spools_lost();
        assert!(matches!(app.state.spool_list, SpoolList::Failed(_)));
        assert!(app.state.slot_spools.is_empty());
    }

    #[test]
    fn the_filament_left_is_patched_and_a_refusal_shows() {
        let mut app = spool_app("spoolman-pick.json");
        app.reply(Req::SpoolList, json!({"response": [spool_json(3, 412.0)], "error": null}));
        app.pending.clear();
        app.box_effects(vec![qbox::Effect::SpoolWeight(3, 380)]);
        let (method, params) = {
            let call = commands::spool_weight(3, 380);
            (call.method, call.params)
        };
        assert_eq!(method, "server.spoolman.proxy");
        assert_eq!(params["request_method"], "PATCH");
        assert_eq!(params["path"], "/v1/spool/3");
        assert_eq!(params["body"], json!({"remaining_weight": 380}));
        assert_eq!(asked(&app, |r| matches!(r, Req::SpoolWeight)), 1);
        app.reply(Req::SpoolWeight, json!({"response": spool_json(3, 380.0), "error": null}));
        assert_eq!(app.state.spool_list.spools()[0].remaining_weight, Some(380.0), "the row shows the new weight");
        assert!(app.view.toast.is_none());
        app.reply(Req::SpoolWeight, json!({"response": null, "error": {"message": "No initial weight"}}));
        assert!(app.view.toast.as_ref().is_some_and(|t| t.text.contains("No initial weight")));
    }

    #[test]
    fn a_changed_slot_spool_is_read_once_and_a_freed_one_let_go() {
        let mut app = spool_app("spoolman-box.json");
        app.read_slot_spools(true);
        app.reply(Req::SlotSpool(3), json!({"response": spool_json(3, 412.0), "error": null}));
        assert!(app.state.slot_spools.contains_key(&3));
        app.pending.clear();
        app.loading.clear();
        app.state
            .printer
            .merge(&json!({"vo_spoolman": {"spools": {"slot0": 7, "slot1": 18, "slot2": 12, "slot4": 15}}}));
        app.read_slot_spools(false);
        assert!(!app.state.slot_spools.contains_key(&3), "no slot has #3 any more");
        assert_eq!(asked(&app, |r| matches!(r, Req::SlotSpool(18))), 1);
    }
}
