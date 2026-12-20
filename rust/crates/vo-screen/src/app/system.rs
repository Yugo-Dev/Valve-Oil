//! The app's side of Settings, Klipper stopped, and standby: status-service requests on short-lived threads and what
//! their answers change (as VO UI's `state/valve-oil.ts`, `state/uninstall.ts`, Settings → Network, and Settings →
//! General's time zone handle them),
//! polling only while a screen shows what's polled, Klipper's state while it isn't ready, the backlight, and when the
//! screen goes to standby and wakes.

use super::{App, Event, Req};
use crate::data::commands;
use crate::data::lights;
use crate::data::mesh_grid;

use crate::data::printer::{Klippy, Printer};
use crate::data::status_service::{self, Answer};
use crate::data::system::{ScreenPrefs, Versions};
use crate::data::time_zone;
use crate::data::timelapse;
use crate::data::vo_status::{self, parse_job};
use crate::data::wifi;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::panel::backlight;
use crate::panel::touch::Touch;
use crate::screens::settings::{
    self, screen, Act, Ask, Edit, Editing, Local as SettingsView, Pane, TimeZonePage, TimelapsePage,
};
use crate::screens::{klipper, scroll, Action, Tab, View};
use crate::ui::keyboard::Keys;
use crate::ui::keypad;
use crate::ui::slider;
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

/// How often Klipper's state is asked for while it starts or Moonraker isn't connected to it, as VO UI asks.
const KLIPPY_POLL: Duration = Duration::from_secs(2);
/// How often Klipper's state is asked for while it is shut down or in error. It leaves those only through a restart,
/// which Moonraker announces, and its message doesn't change meanwhile.
const KLIPPY_STOPPED_POLL: Duration = Duration::from_secs(30);
/// How often Valve Oil's status is asked for on Klipper stopped while Klipper is shut down or in error and nothing
/// says an update runs: an update that starts meanwhile is noticed within this.
const STOPPED_STATUS_POLL: Duration = Duration::from_secs(60);
/// With sleep set to Never, Settings stops asking Valve Oil's status after this long without a touch, as it does
/// after the sleep time otherwise.
const NEVER_DOZE: Duration = Duration::from_secs(10 * 60);
/// How long the Network page waits for Wi-Fi, turned on, to connect before it scans anyway.
const CONNECT_SECS: f64 = 45.0;
/// The longest a name or password typed on the keyboard may be.
const TEXT_LIMIT: usize = wifi::MAX_PASSWORD;

/// A status-service request.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Status,
    CheckNow,
    UpdateNow,
    AutoUpdate,
    Uninstall,
    UsbInstall,
    Wifi,
    WifiScan,
    WifiJoin,
    WifiPower,
    TimeZone,
    SetTimeZone,
    SetClock,
}

/// A status-service answer, from its thread.
pub struct Reply {
    pub call: Call,
    pub result: Result<Answer, String>,
    /// The request's number ([`Local::asked`]), which tells an answer from before a change from one after it.
    pub read: u64,
}

/// A Moonraker request for these screens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MrReq {
    /// `server.info` while Klipper isn't ready.
    KlippyState,
    /// `printer.info`: Klipper's message, version, and the host name.
    PrinterInfo,
    /// `server.info` for Moonraker's version.
    ServerInfo,
}

/// What the app keeps for these screens between events.
pub struct Local {
    next_status: Option<Instant>,
    status_busy: bool,
    wifi_busy: bool,
    time_zone_busy: bool,
    /// How many status-service requests were made, each one's number.
    asked: u64,
    /// The first request whose answer to a read of the status, Wi-Fi, or time zone counts. A change asked of the
    /// service moves it past the reads already on their way, whose answers, from before the change, would undo what
    /// its answer shows (VO UI's `stop()` before each action).
    status_from: u64,
    wifi_from: u64,
    zone_from: u64,
    next_wifi: Option<Instant>,
    /// Until when the Network page waits for Wi-Fi, turned on, to connect before it scans anyway.
    connecting_until: Option<Instant>,
    next_klippy: Instant,
    /// Whether the status was wanted at the last tick, to ask at once when it starts being wanted.
    status_wanted: bool,
    /// The Settings tab shown at the last tick.
    shown_pane: Option<Pane>,
    /// The last touch, or the last moment a print ran or Klipper wasn't ready.
    active_at: Instant,
    /// The last touch.
    touch_at: Instant,
    standby_key: Option<u64>,
    /// Standby asked for through the control file, kept whatever the sleep time is until a touch.
    pub(super) held_standby: bool,
    sliding: bool,
    /// The brightness the backlight was last set to.
    backlight: Option<f64>,
    /// Each light's standby lifecycle, by [`SleepLight::i`]: tracks sleep turn-off, external overrides, and pending
    /// restore retries.
    light_sleep: [LightSleep; 2],
    /// True while a light's restore command is in flight to Moonraker.
    light_restore_inflight: [bool; 2],
    /// Waiting for a fresh `machine.timelapse.get_settings` reply before deciding whether standby turns the light off.
    caselight_sleep_pending: bool,
    /// True once `configfile.settings` has been loaded for the current Klipper session.
    settings_ready: bool,
    /// True while `machine.timelapse.get_settings` is in flight.
    timelapse_inflight: bool,
    /// Whether a print was running at the previous tick, to refresh timelapse settings on print start.
    was_printing: bool,
    /// Valve Oil's status was asked for once at start, to say why a USB installer this screen started didn't take the
    /// touchscreen over (the launcher starts the VO screen again when it fails), and its answer came.
    start_asked: bool,
    start_answered: bool,
}

/// A light standby turns off: the case light (`output_pin caselight`) or the RGB light (`VO_LIGHT_EFFECT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SleepLight {
    Case,
    Rgb,
}

impl SleepLight {
    const ALL: [SleepLight; 2] = [SleepLight::Case, SleepLight::Rgb];

    fn i(self) -> usize {
        self as usize
    }

    fn enabled(self, prefs: &ScreenPrefs) -> bool {
        match self {
            SleepLight::Case => prefs.caselight_sleep,
            SleepLight::Rgb => prefs.rgb_sleep,
        }
    }

    fn present(self, p: &Printer) -> bool {
        match self {
            SleepLight::Case => lights::has_caselight(p),
            SleepLight::Rgb => lights::has_rgb(p),
        }
    }

    fn on(self, p: &Printer) -> bool {
        match self {
            SleepLight::Case => lights::caselight_on(p),
            SleepLight::Rgb => lights::LightState::read(p).is_on(),
        }
    }

    fn off(self) -> commands::Call {
        match self {
            SleepLight::Case => lights::set_caselight(0.0),
            SleepLight::Rgb => lights::rgb_power(false),
        }
    }

    /// The command that turns the light back on: the case light to its scale, the RGB light to its last effect.
    fn restore(self, p: &Printer) -> commands::Call {
        match self {
            SleepLight::Case => lights::set_caselight(lights::caselight_scale(p)),
            SleepLight::Rgb => lights::rgb_power(true),
        }
    }

    fn slept(self, slept: bool) -> commands::Call {
        match self {
            SleepLight::Case => commands::caselight_slept(slept),
            SleepLight::Rgb => commands::rgb_slept(slept),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LightSleep {
    /// Standby did not turn the light off (or it was already restored or changed externally).
    Idle,
    /// Standby turned the light off and is waiting for Klipper to report it off.
    TurningOff,
    /// Klipper confirmed the light off after standby turned it off.
    Off,
    /// Wake or startup requested restoring the light, waiting until Moonraker, Klipper, and settings are ready.
    PendingRestore,
}

impl LightSleep {
    fn is_slept(self) -> bool {
        matches!(self, LightSleep::TurningOff | LightSleep::Off)
    }

    fn needs_restore(self) -> bool {
        self != LightSleep::Idle
    }

    /// Updates sleep state from a live status notification of the light while asleep.
    /// Returns `true` if an external change cancelled the pending wake restore.
    fn on_status_while_asleep(&mut self, on: bool) -> bool {
        match (*self, on) {
            (LightSleep::TurningOff, false) => {
                *self = LightSleep::Off;
                false
            }
            (LightSleep::Off, true) => {
                *self = LightSleep::Idle;
                true
            }
            _ => false,
        }
    }
}

impl Local {
    pub fn new() -> Local {
        let now = Instant::now();
        Local {
            next_status: None,
            status_busy: false,
            wifi_busy: false,
            time_zone_busy: false,
            asked: 0,
            status_from: 0,
            wifi_from: 0,
            zone_from: 0,
            next_wifi: None,
            connecting_until: None,
            next_klippy: now,
            status_wanted: false,
            shown_pane: None,
            active_at: now,
            touch_at: now,
            standby_key: None,
            held_standby: false,
            sliding: false,
            backlight: None,
            light_sleep: [LightSleep::Idle; 2],
            light_restore_inflight: [false; 2],
            caselight_sleep_pending: false,
            settings_ready: false,
            timelapse_inflight: false,
            was_printing: false,
            start_asked: false,
            start_answered: false,
        }
    }
}

/// Settings' tabs and the keyboard, drawn unseen once at startup so their first visit doesn't wait for glyphs.
pub fn warm_views() -> Vec<View> {
    let panes = [Pane::Screen, Pane::Updates, Pane::Network, Pane::About];
    let mut views: Vec<View> = panes
        .into_iter()
        .map(|pane| View {
            tab: Tab::Settings,
            settings: SettingsView { pane, ..Default::default() },
            ..View::default()
        })
        .collect();
    let edit = Edit { what: Editing::Name, keys: Keys::new("", TEXT_LIMIT), show: false, message: String::new() };
    let settings = SettingsView { edit: Some(edit), ..Default::default() };
    views.push(View { tab: Tab::Settings, settings, ..View::default() });
    views
}

/// The status-service request a confirmed question sends, as VO UI sends it: Update now (`state/valve-oil.ts`
/// `updateNow`), Uninstall (`state/uninstall.ts` `startUninstall`, keeping the OS optimizations unless they're to be
/// undone), and the USB installer's start.
pub fn answer(ask: &Ask, undo_os: bool) -> (Call, &'static str, Value) {
    match ask {
        Ask::UpdateNow => (Call::UpdateNow, "update-now", json!({})),
        Ask::Uninstall => (Call::Uninstall, "uninstall", json!({ "keep_system_optimizations": !undo_os })),
        Ask::UsbInstall(zip) => (Call::UsbInstall, "usb-install", json!({ "zip": zip })),
    }
}

fn ok(a: &Answer) -> bool {
    (200..300).contains(&a.status)
}

/// A refusal's text and the printer's reasons, from a failed request.
fn refusal(result: &Result<Answer, String>) -> (String, Vec<vo_status::Blocker>) {
    match result {
        Ok(a) => (
            vo_status::error_text(a.status, &a.body),
            if a.status == 409 { vo_status::blockers(&a.body["blocked_by"]) } else { Vec::new() },
        ),
        Err(e) => (e.clone(), Vec::new()),
    }
}

impl App {
    /// Calls the status service off the drawing thread; the answer comes back as [`Event::Status`].
    fn status_call(&mut self, call: Call, route: &'static str, body: Option<Value>) {
        // A change lets go of the reads of what it changes that are on their way; the next read asks again.
        match call {
            Call::CheckNow | Call::UpdateNow | Call::AutoUpdate | Call::Uninstall | Call::UsbInstall => {
                self.stop_status_read()
            }
            // The status carries the clock's format too.
            Call::SetClock => self.stop_status_read(),
            Call::WifiScan | Call::WifiJoin | Call::WifiPower => {
                self.sys.wifi_from = self.sys.asked + 1;
                self.sys.wifi_busy = false;
            }
            Call::SetTimeZone => {
                self.sys.zone_from = self.sys.asked + 1;
                self.sys.time_zone_busy = false;
            }
            Call::Status | Call::Wifi | Call::TimeZone => {}
        }
        self.sys.asked += 1;
        let read = self.sys.asked;
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("status".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                let result = match &body {
                    Some(b) => status_service::post(route, b),
                    None => status_service::get(route),
                };
                let _ = tx.send(Event::Status(Reply { call, result, read }));
            })
            .ok();
    }

    /// Lets go of a status read on its way, whose answer would put back what a change replaces.
    fn stop_status_read(&mut self) {
        self.sys.status_from = self.sys.asked + 1;
        if self.sys.status_busy {
            // Its answer would have set when to ask next.
            self.sys.status_busy = false;
            self.sys.next_status.get_or_insert_with(Instant::now);
        }
    }

    fn poll_status(&mut self) {
        if !self.sys.status_busy {
            self.sys.status_busy = true;
            self.status_call(Call::Status, "status", None);
        }
    }

    fn load_wifi(&mut self) {
        if !self.sys.wifi_busy {
            self.sys.wifi_busy = true;
            self.status_call(Call::Wifi, "wifi", None);
        }
    }

    fn load_time_zone(&mut self) {
        if !self.sys.time_zone_busy {
            self.sys.time_zone_busy = true;
            self.status_call(Call::TimeZone, "time-zone", None);
        }
    }

    fn print_paused(&self) -> bool {
        self.state.printer.text("print_stats", "state") == "paused"
    }

    fn print_running(&self) -> bool {
        let p = &self.state.printer;
        let state = p.text("print_stats", "state");
        state == "printing" || (state != "paused" && p.get("virtual_sdcard", "is_active").as_bool() == Some(true))
    }

    fn visible_pane(&self) -> Option<Pane> {
        let v = &self.view;
        (v.tab == Tab::Settings && v.settings.edit.is_none() && !v.standby).then_some(v.settings.pane)
    }

    /// Klipper's state changed by Moonraker's word: it's asked for again at once, at the pace its new state wants.
    pub(super) fn klippy_changed(&mut self) {
        self.sys.next_klippy = Instant::now();
    }

    /// Called every pass of the event loop: polling that's due, the panes coming into view, and standby.
    pub(super) fn system_tick(&mut self, now: Instant) {
        self.saver_tick(now, self.touched);
        // Klipper's state and message while it isn't ready, every 2 seconds as VO UI's initKlippy while it starts,
        // and seldom while it's stopped, which only a restart Moonraker announces ends. Also while it's ready but its
        // objects aren't being read, after Moonraker refused the listing or the subscription, so the screen doesn't
        // stay on the status from before.
        let klippy = self.state.printer.klippy;
        let unread = klippy == Klippy::Ready && !self.listing;
        if self.state.connected && (klippy != Klippy::Ready || unread) && now >= self.sys.next_klippy {
            let stopped = matches!(klippy, Klippy::Shutdown | Klippy::Error);
            self.sys.next_klippy = now + if stopped { KLIPPY_STOPPED_POLL } else { KLIPPY_POLL };
            self.request("server.info", Value::Null, Req::System(MrReq::KlippyState));
            self.request("printer.info", Value::Null, Req::System(MrReq::PrinterInfo));
        }

        // A tab coming into view.
        let pane = self.visible_pane();
        if pane != self.sys.shown_pane {
            self.sys.shown_pane = pane;
            if pane != Some(Pane::Screen) {
                self.saver_previews_drop();
            }
            match pane {
                // The Screensaver row shows the chosen one drawn small, after the pane's first frame.
                Some(Pane::Screen) => {
                    self.saver_load(false);
                    self.saver_previews();
                }
                Some(Pane::Network) => {
                    self.load_wifi();
                }
                // Timelapse's row says whether it's on, as the printer has it now.
                Some(Pane::Printer) => self.refresh_timelapse(),
                Some(Pane::About) => {
                    self.load_time_zone();
                    self.request("printer.info", Value::Null, Req::System(MrReq::PrinterInfo));
                    self.request("server.info", Value::Null, Req::System(MrReq::ServerInfo));
                }
                _ => {}
            }
        }
        // The Gallery's pictures and Image's: read when they or their small drawings show, and dropped when not.
        self.saver_pictures();
        self.saver_image();
        let settings = &self.view.settings;
        if self.view.tab != Tab::Settings
            && (settings.edit.is_some()
                || settings.ask.is_some()
                || settings.time_zone.is_some()
                || settings.timelapse.is_some()
                || settings.choose.is_some()
                || settings.quiet_hours.is_some())
        {
            self.view.settings.edit = None;
            self.view.settings.ask = None;
            self.view.settings.time_zone = None;
            self.view.settings.timelapse = None;
            self.view.settings.choose = None;
            self.view.settings.quiet_hours = None;
            self.state.system.time_zone.error.clear();
        }
        if self.view.tab != Tab::Settings {
            self.view.settings.bed_screws.open = false;
        }
        // Out of Settings, its zone list and the zones' clocks go; About reads them again when it shows.
        if self.view.tab != Tab::Settings {
            let tz = &mut self.state.system.time_zone;
            if tz.info.as_ref().is_some_and(|i| !i.zones.is_empty()) {
                if let Some(info) = tz.info.as_mut() {
                    info.zones = Vec::new();
                }
                tz.forget_clocks();
            }
        } else if self.view.settings.time_zone.is_none() {
            self.state.system.time_zone.forget_clocks();
        }

        // Valve Oil's status: while Screen, Updates, or About shows it and the screen hasn't gone the sleep time
        // without a touch (a print keeps it lit, but Settings left open doesn't ask all print long; a touch asks at
        // once), while Klipper stopped may need to hide its restarts for an update, and while an update or uninstall
        // runs.
        let u = &self.state.system.updates;
        let minutes = self.state.system.prefs.sleep_minutes;
        let doze = if minutes > 0 { Duration::from_secs(minutes as u64 * 60) } else { NEVER_DOZE };
        let dozing = now.duration_since(self.sys.touch_at) >= doze;
        let job_running = u.expect_update
            || u.running()
            || u.uninstall_job.as_ref().is_some_and(|j| j.state == "running")
            || u.usb_job.as_ref().is_some_and(|j| j.state == "running");
        let pane_wants = matches!(pane, Some(Pane::Screen | Pane::Updates | Pane::About)) && !dozing;
        let wanted = pane_wants || klipper::shown(&self.state) || job_running;
        // Klipper stopped alone asks seldom while Klipper is shut down or in error.
        let slow = !pane_wants
            && !job_running
            && matches!(self.state.printer.klippy, Klippy::Shutdown | Klippy::Error)
            && !u.status.as_ref().is_some_and(|s| s.busy || s.check_running);
        let wait = if slow {
            STOPPED_STATUS_POLL.saturating_sub(Duration::from_secs_f64(vo_status::POLL_IDLE_SECS))
        } else {
            Duration::ZERO
        };
        // Once at start, Moonraker or not: the printer's model and a USB installer this screen started come with it.
        if !self.sys.start_asked && !self.sys.status_busy {
            self.sys.start_asked = true;
            self.poll_status();
        }
        if wanted && !self.sys.status_wanted {
            self.state.system.updates.fresh = false;
            self.poll_status();
        } else if wanted && self.sys.next_status.is_some_and(|at| now >= at + wait) {
            self.sys.next_status = None;
            self.poll_status();
        }
        self.sys.status_wanted = wanted;

        // The Wi-Fi every 2 seconds while a scan or a join runs, or Wi-Fi turned on is connecting, and Network is open.
        let n = &self.state.system.network;
        let running =
            n.connecting || n.wifi.as_ref().is_some_and(|w| w.scan_state == "scanning" || w.join.state == "joining");
        if pane == Some(Pane::Network) && running && self.sys.next_wifi.is_some_and(|at| now >= at) {
            self.sys.next_wifi = None;
            self.load_wifi();
        }

        // Standby: after the sleep time without a touch while Klipper is ready and Moonraker is connected, between
        // prints unless `sleep_during_print` is on. A paused print, the probe Z offset notice and a calibration
        // started on the panel keep it awake even after switching tabs.
        let print_paused = self.print_paused();
        let print_running = self.print_running();
        if print_running && !self.sys.was_printing {
            self.refresh_timelapse();
        }
        self.sys.was_printing = print_running;

        let can_sleep = can_enter_standby(
            self.state.printer.klippy == Klippy::Ready,
            self.state.connected,
            print_paused,
            print_running,
            self.state.system.prefs.sleep_during_print,
        ) && !self.probe_notice_shown()
            && !self.view.settings.calibration.active()
            && !self.bed_screws_awake();
        if !can_sleep {
            self.sys.active_at = now;
        }
        if self.view.standby
            && (!can_sleep || minutes == 0)
            && (!self.sys.held_standby || self.probe_notice_shown() || self.bed_screws_awake())
        {
            self.view.standby = false;
            self.sys.caselight_sleep_pending = false;
            self.sys.active_at = now;
            self.dirty = true;
            self.wake_lights();
            self.woke();
        } else if self.view.standby
            && print_running
            && self.state.timelapse.enabled()
            && self.sys.light_sleep[SleepLight::Case.i()].is_slept()
        {
            // A timelapse print started while the screen was already asleep: restore the case light.
            self.sys.caselight_sleep_pending = false;
            self.wake_light(SleepLight::Case);
        } else if !self.view.standby
            && can_sleep
            && minutes > 0
            && now.duration_since(self.sys.active_at) >= Duration::from_secs(minutes as u64 * 60)
        {
            self.view.standby = true;
            self.trim_at = Some(now + super::TRIM_AFTER);
            self.view.dialog = None;
            self.view.control.leave_move();
            self.view.settings.ask = None;
            self.view.settings.picker = false;
            self.view.settings.choose = None;
            self.pressed = None;
            self.sys.standby_key = None;
            self.dirty = true;
            if print_running
                && self.state.timelapse.present
                && self.state.system.prefs.caselight_sleep
                && lights::has_caselight(&self.state.printer)
                && lights::caselight_on(&self.state.printer)
            {
                // Re-read timelapse settings right before turning off the light during a print.
                self.sys.caselight_sleep_pending = true;
                self.refresh_timelapse();
            } else {
                self.sleep_light(SleepLight::Case, print_running);
            }
            self.sleep_light(SleepLight::Rgb, print_running);
            self.saver_load(false);
            self.apply_backlight();
        }
    }

    /// A touch: wakes from standby without acting on what's under the finger. True when the touch was the wake-up.
    pub(super) fn wake(&mut self, t: &Touch, at: Instant) -> bool {
        if let Touch::Down(..) = t {
            self.sys.active_at = at;
            self.sys.touch_at = at;
            self.sys.held_standby = false;
            if self.view.standby {
                self.view.standby = false;
                self.sys.caselight_sleep_pending = false;
                self.dirty = true;
                self.wake_lights();
                self.woke();
                return true;
            }
        }
        false
    }

    #[cfg(test)]
    pub(super) fn sys_status_wanted(&self) -> bool {
        self.sys.status_wanted
    }

    #[cfg(test)]
    pub(super) fn sys_touched_at(&mut self, at: Instant) {
        self.sys.touch_at = at;
    }

    /// The screen woke: the backlight comes back, and the screensaver's kept pictures go.
    fn woke(&mut self) {
        self.apply_backlight();
        self.renderer.icons.stills.borrow_mut().clear();
        self.saver_pictures();
        self.saver_image();
    }

    /// Whether the standby frame would look as it did, so it needn't be recorded again.
    pub(super) fn standby_unchanged(&mut self) -> bool {
        if !self.view.standby {
            self.sys.standby_key = None;
            return false;
        }
        let key = crate::screens::saver::key(&self.state, &self.look);
        if self.sys.standby_key == Some(key) {
            return true;
        }
        self.sys.standby_key = Some(key);
        false
    }

    /// The slider's touch target under (x, y), if there is one.
    fn slider_at(&self, x: f32, y: f32) -> Option<Rect> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .filter(|(_, a)| *a == Action::Settings(Act::Brightness))
            .map(|(r, _)| *r)
    }

    /// A press, drag, or tap on the brightness slider: the backlight follows at once, and the value is saved when
    /// the finger lifts. True when the touch was on the slider.
    pub(super) fn slide(&mut self, from: (f32, f32), to: (f32, f32), done: bool) -> bool {
        let Some(target) = self.slider_at(from.0, from.1) else { return false };
        let value = screen::brightness_at(slider::value_at(target, to.0));
        self.sys.sliding = !done;
        if value != self.state.system.prefs.brightness {
            self.state.system.prefs.brightness = value;
            self.apply_backlight();
            self.dirty = true;
        }
        if done {
            self.send(commands::screen_brightness(value));
        }
        true
    }

    /// The finger lifted after a drag: saves the brightness if it was the slider being dragged.
    pub(super) fn slide_released(&mut self) {
        if std::mem::take(&mut self.sys.sliding) {
            self.send(commands::screen_brightness(self.state.system.prefs.brightness));
        }
    }

    fn persist_slept(&mut self, light: SleepLight, slept: bool) {
        if self.state.connected {
            let call = light.slept(slept);
            self.request(call.method, call.params, Req::LightBg);
        }
    }

    fn sleep_light(&mut self, light: SleepLight, print_running: bool) {
        if self.sys.light_sleep[light.i()] != LightSleep::Idle {
            return;
        }
        let p = &self.state.printer;
        if should_sleep_light(
            light,
            light.enabled(&self.state.system.prefs),
            print_running,
            self.state.timelapse.enabled(),
            light.present(p),
            light.on(p),
        ) {
            self.sys.light_sleep[light.i()] = LightSleep::TurningOff;
            let call = light.off();
            self.request(call.method, call.params, Req::LightBg);
            self.persist_slept(light, true);
        }
    }

    fn wake_lights(&mut self) {
        for light in SleepLight::ALL {
            self.wake_light(light);
        }
    }

    fn wake_light(&mut self, light: SleepLight) {
        if !self.sys.light_sleep[light.i()].needs_restore() {
            return;
        }
        self.sys.light_sleep[light.i()] = LightSleep::PendingRestore;
        self.try_restore_light(light);
    }

    fn try_restore_light(&mut self, light: SleepLight) {
        if self.sys.light_sleep[light.i()] != LightSleep::PendingRestore
            || self.sys.light_restore_inflight[light.i()]
            || !self.state.connected
            || self.state.printer.klippy != Klippy::Ready
            || !self.sys.settings_ready
        {
            return;
        }
        let p = &self.state.printer;
        if !light.present(p) {
            self.sys.light_sleep[light.i()] = LightSleep::Idle;
            self.persist_slept(light, false);
            return;
        }
        self.sys.light_restore_inflight[light.i()] = true;
        let call = light.restore(p);
        self.request(call.method, call.params, Req::LightRestore(light));
    }

    pub(super) fn light_restore_done(&mut self, light: SleepLight, ok: bool, error: Option<&str>) {
        self.sys.light_restore_inflight[light.i()] = false;
        if ok {
            if self.sys.light_sleep[light.i()] == LightSleep::PendingRestore {
                self.sys.light_sleep[light.i()] = LightSleep::Idle;
                self.persist_slept(light, false);
            }
        } else if let Some(msg) = error {
            self.note(format_args!("{light:?} light restore failed: {msg}"));
        }
    }

    pub(super) fn light_status_changed(&mut self, light: SleepLight, on: bool) {
        if self.view.standby && self.sys.light_sleep[light.i()].on_status_while_asleep(on) {
            self.persist_slept(light, false);
        }
    }

    pub(super) fn light_slept_loaded(&mut self, light: SleepLight, slept: bool) {
        if !slept || self.sys.light_sleep[light.i()] != LightSleep::Idle || self.view.standby {
            return;
        }
        // An RGB light already on, as Klipper restarting puts it back to QIDI's status light, is left as it is. One
        // whose effect isn't read yet is turned on anyway, which a light already on doesn't mind.
        let p = &self.state.printer;
        if light == SleepLight::Rgb && !p.text(lights::LIGHT_MACRO, "effect").is_empty() && light.on(p) {
            self.persist_slept(light, false);
            return;
        }
        self.sys.light_sleep[light.i()] = LightSleep::PendingRestore;
        self.try_restore_light(light);
    }

    pub(super) fn lights_settings_ready(&mut self) {
        self.sys.settings_ready = true;
        for light in SleepLight::ALL {
            self.try_restore_light(light);
        }
    }

    pub(super) fn lights_klippy_lost(&mut self) {
        self.sys.settings_ready = false;
    }

    pub(super) fn lights_disconnected(&mut self) {
        self.sys.settings_ready = false;
        self.sys.light_restore_inflight = [false; 2];
        self.sys.timelapse_inflight = false;
        self.sys.caselight_sleep_pending = false;
    }

    pub(super) fn timelapse_component(&mut self, present: bool) {
        self.state.timelapse.present = present;
        if present {
            self.refresh_timelapse();
        } else {
            self.state.timelapse.settings = None;
        }
    }

    fn refresh_timelapse(&mut self) {
        if self.state.connected && self.state.timelapse.present && !self.sys.timelapse_inflight {
            self.sys.timelapse_inflight = true;
            self.request("machine.timelapse.get_settings", Value::Null, Req::Timelapse);
        }
    }

    /// Saves one timelapse setting, as VO UI's `save`: shown at once, then as moonraker-timelapse answers. A setting
    /// the printer's moonraker.conf sets isn't sent.
    fn timelapse_save(&mut self, key: &'static str, value: Value) {
        let tl = &mut self.state.timelapse;
        if !self.state.connected || tl.locked(key) {
            return;
        }
        let Some(settings) = tl.settings.as_mut() else { return };
        settings.insert(key.to_string(), value.clone());
        let call = commands::timelapse_setting(key, value);
        self.request(call.method, call.params, Req::TimelapsePost);
    }

    /// moonraker-timelapse's answer to a change: the settings it now has, or, when it refused, a fresh read to show
    /// them as they are.
    pub(super) fn timelapse_saved(&mut self, v: Option<&Value>) {
        match v {
            Some(v) => self.state.timelapse.set(v),
            None => self.refresh_timelapse(),
        }
    }

    /// A finger went down: where a drag of the Timelapse page's rows starts from.
    pub(super) fn timelapse_press(&mut self) {
        if let Some(page) = self.view.settings.timelapse.as_mut() {
            page.drag_from = Some(page.top);
        }
    }

    /// Dragging the Timelapse page's rows scrolls them a row at a time.
    pub(super) fn timelapse_drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        if self.view.tab != Tab::Settings || self.view.settings.choose.is_some() {
            return;
        }
        let Some(page) = self.view.settings.timelapse.as_mut() else { return };
        let Some(base) = page.drag_from else { return };
        let count = self.state.timelapse.rows(self.state.timelapse.group(page.group)).len();
        self.dirty |= settings::timelapse::LIST.drag(&mut page.top, base, from, to, count);
    }

    /// A finger went down: where a drag of Settings → Screen or Printer starts from.
    pub(super) fn screen_press(&mut self) {
        let local = &mut self.view.settings;
        let scrolls = local.scrolling_rows_visible()
            && local.ask.is_none()
            && local.choose.is_none()
            && local.mesh_keypad.is_none();
        local.pane_drag_from = (self.view.tab == Tab::Settings && scrolls).then_some(local.pane_scroll);
    }

    /// Dragging Settings → Screen or Printer scrolls only its overflowing rows.
    pub(super) fn screen_drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        let local = &mut self.view.settings;
        let printer = local.pane == settings::Pane::Printer;
        let viewport = if printer { settings::printer::viewport() } else { settings::screen::viewport() };
        if self.view.tab != Tab::Settings
            || !local.scrolling_rows_visible()
            || local.ask.is_some()
            || local.choose.is_some()
            || local.mesh_keypad.is_some()
            || !viewport.contains(from.0, from.1)
        {
            return;
        }
        let Some(base) = local.pane_drag_from else { return };
        let max = if printer {
            let ui =
                crate::ui::frame::Ui::new(&self.renderer.fonts, &self.look.theme, None).language(self.state.language());
            settings::printer::max_scroll(&ui, &self.state, local.quiet_hours)
        } else {
            settings::screen::max_scroll()
        };
        self.dirty |= scroll::pixels(&mut local.pane_scroll, base, from.1, to.1, max);
    }

    pub(super) fn timelapse_reply(&mut self, v: Option<&Value>) {
        self.sys.timelapse_inflight = false;
        self.dirty = true;
        match v {
            Some(v) => self.state.timelapse.set(v),
            None => self.state.timelapse.failed = true,
        }
        let print_running = self.print_running();
        if std::mem::take(&mut self.sys.caselight_sleep_pending) && self.view.standby {
            self.sleep_light(SleepLight::Case, print_running);
        } else if self.view.standby
            && print_running
            && self.state.timelapse.enabled()
            && self.sys.light_sleep[SleepLight::Case.i()].is_slept()
        {
            self.wake_light(SleepLight::Case);
        }
    }

    pub(super) fn apply_backlight(&mut self) {
        let pct = self.backlight_target();
        if self.sys.backlight == Some(pct) {
            return;
        }
        self.sys.backlight = Some(pct);
        if let Err(e) = backlight::set(Path::new(backlight::DEVICE), pct) {
            self.note(format_args!("backlight not set: {e}"));
        }
    }

    /// The VO screen's settings as read from Moonraker's database (None when they were never saved).
    pub(super) fn screen_prefs(&mut self, v: Option<&Value>) {
        if self.sys.sliding {
            return;
        }
        let prefs = v.map(ScreenPrefs::from_value).unwrap_or_default();
        if prefs != self.state.system.prefs {
            let saver_changed = prefs.screensaver != self.state.system.prefs.screensaver;
            self.state.system.prefs = prefs;
            // A screensaver chosen in VO UI while the screen sleeps shows at once, with what it shows read now.
            if saver_changed && self.view.standby {
                self.saver_load(false);
            }
            for light in SleepLight::ALL {
                if !light.enabled(&self.state.system.prefs) && self.sys.light_sleep[light.i()].is_slept() {
                    self.wake_light(light);
                }
            }
            self.dirty = true;
        }
        self.apply_backlight();
    }

    pub(super) fn klipper_act(&mut self, a: klipper::Act) {
        // VO UI offers neither restart while Valve Oil updates, as one could interrupt a board flash.
        if self.state.system.updates.running() {
            return;
        }
        match a {
            klipper::Act::FirmwareRestart => self.send(commands::firmware_restart()),
            klipper::Act::Restart => self.send(commands::restart_klipper()),
        }
    }

    pub(super) fn settings_act(&mut self, a: Act) {
        self.dirty = true;
        let local = &mut self.view.settings;
        match a {
            Act::Pane(p) => {
                local.pane = p;
                local.picker = false;
                local.pane_scroll = 0.0;
                local.pane_drag_from = None;
                local.ask = None;
                local.page = 0;
                local.time_zone = None;
                local.timelapse = None;
                local.choose = None;
                local.mesh_keypad = None;
                local.quiet_hours = None;
                local.bed_screws.open = false;
            }
            Act::TimeZone => {
                let Some(info) = &self.state.system.time_zone.info else { return };
                let region = time_zone::region(&info.zone).to_string();
                let top = settings::time_zone::top_for(&self.state, &region);
                local.time_zone = Some(TimeZonePage { region, top, drag_from: None });
                self.state.system.time_zone.error.clear();
                self.load_time_zone();
            }
            Act::Region(region) => {
                let top = settings::time_zone::top_for(&self.state, &region);
                if let Some(page) = local.time_zone.as_mut() {
                    *page = TimeZonePage { region, top, drag_from: None };
                }
            }
            Act::Zone(name) => {
                let tz = &mut self.state.system.time_zone;
                if tz.setting.is_some() || tz.info.as_ref().is_some_and(|i| i.zone == name) {
                    return;
                }
                tz.setting = Some(name.clone());
                tz.error.clear();
                self.status_call(Call::SetTimeZone, "time-zone", Some(json!({ "zone": name })));
            }
            Act::Clock(pick) => {
                let tz = &mut self.state.system.time_zone;
                if tz.clock_setting.is_some() {
                    return;
                }
                tz.clock_setting = Some(pick.clone());
                tz.clock_error.clear();
                self.status_call(Call::SetClock, "clock", Some(json!({ "clock": pick })));
            }
            Act::Brightness | Act::Stay => {}
            Act::Language(language) => {
                self.state.system.prefs.language = language;
                self.send(commands::screen_language(language));
            }
            Act::Sleep(m) => {
                self.state.system.prefs.sleep_minutes = m;
                self.send(commands::screen_sleep(m));
            }
            Act::SleepDuringPrint(enabled) => {
                self.state.system.prefs.sleep_during_print = enabled;
                self.send(commands::screen_sleep_during_print(enabled));
            }
            Act::CaselightSleep(enabled) => {
                self.state.system.prefs.caselight_sleep = enabled;
                if !enabled {
                    self.wake_light(SleepLight::Case);
                }
                self.send(commands::caselight_sleep(enabled));
            }
            Act::RgbSleep(enabled) => {
                self.state.system.prefs.rgb_sleep = enabled;
                if !enabled {
                    self.wake_light(SleepLight::Rgb);
                }
                self.send(commands::rgb_sleep(enabled));
            }
            Act::MotorsOff(m) => self.send(commands::motors_off_minutes(m)),
            Act::ChamberAuxFan(speed) => {
                if self.state.printer.ready() {
                    self.send(commands::chamber_heat_aux_fan(speed));
                }
            }
            Act::Choose(c) => local.choose = c,
            Act::Tune(tune) => {
                local.choose = None;
                if self.state.printer.ready() {
                    self.send(commands::vo_choice("vo_load_alert_tune", &tune));
                }
            }
            Act::PlayTune => {
                let tune = settings::printer::tune(&self.state.printer);
                if self.state.printer.ready() && tune != "off" {
                    self.send(commands::load_alert_test(tune));
                }
            }
            Act::AlertLight(on) => {
                if self.state.printer.ready() {
                    self.send(commands::vo_switch("vo_load_alert_light", on));
                }
            }
            Act::FinishLight(on) => {
                if self.state.printer.ready() {
                    self.send(commands::vo_switch("vo_finish_light", on));
                }
            }
            Act::PolarCoolerAttached(on) => {
                if self.state.printer.ready() {
                    self.send(commands::vo_switch("vo_polar_cooler_attached", on));
                }
            }
            Act::BoxRunout(mode) => {
                if self.state.printer.ready() {
                    self.send(commands::box_runout(mode));
                }
            }
            Act::QuietSwitch(name, on) => {
                if self.state.printer.ready() {
                    self.send(commands::vo_switch(name, on));
                }
            }
            Act::QuietStep(n, up) => {
                let next = n.step(n.read(&self.state.printer), up);
                if let Some(v) = next.filter(|_| self.state.printer.ready()) {
                    self.send(commands::vo_number(n.variable(), v));
                }
            }
            Act::QuietHour(end, hour) => {
                local.choose = None;
                let saved = settings::printer::quiet_window(&self.state.printer);
                let mut hours = local.quiet_hours.unwrap_or(saved);
                hours[end.min(1)] = hour.min(23);
                // Equal hours make no window, so they stay here, unsaved, until one changes, as VO UI keeps them.
                local.quiet_hours = (hours[0] == hours[1]).then_some(hours);
                if hours[0] != hours[1] && hours != saved && self.state.printer.ready() {
                    self.send(commands::quiet_hours_window(hours));
                }
            }
            Act::MeshOpen(field, axis) => {
                let ready = self.state.printer.ready();
                if let Some(grid) = mesh_grid::read(&self.state.printer).filter(|_| ready) {
                    let entry = crate::data::gcode::number(grid.value(field)[axis]);
                    local.mesh_keypad = Some(settings::MeshKeypad { field, axis, entry, fresh: true });
                }
            }
            Act::MeshKey(key) => {
                let Some(k) = local.mesh_keypad.as_mut() else { return };
                match key {
                    keypad::Key::Cancel => local.mesh_keypad = None,
                    keypad::Key::Set => {
                        let Some(grid) = mesh_grid::read(&self.state.printer) else { return };
                        let Some(v) = settings::printer::mesh_entry(&grid, k) else { return };
                        let call = commands::mesh_grid(k.field, Some(grid.with(k.field, k.axis, v)));
                        local.mesh_keypad = None;
                        if self.state.printer.ready() {
                            self.send(call);
                        }
                    }
                    keypad::Key::Off | keypad::Key::Card => {}
                    keypad::Key::Digit(_) | keypad::Key::Delete => {
                        let from = if k.fresh { "" } else { k.entry.as_str() };
                        k.entry = keypad::press(from, key);
                        k.fresh = false;
                    }
                }
            }
            Act::MeshReset(field) => {
                if self.state.printer.ready() {
                    self.send(commands::mesh_grid(field, None));
                }
            }
            Act::Timelapse => {
                local.timelapse = Some(TimelapsePage::default());
                local.choose = None;
                self.refresh_timelapse();
                let call = commands::webcams();
                self.request(call.method, call.params, Req::Webcams);
            }
            Act::TimelapseGroup(group) => {
                if let Some(page) = local.timelapse.as_mut() {
                    *page = TimelapsePage { group, top: 0, drag_from: None };
                }
            }
            Act::TimelapseSwitch(key, on) => self.timelapse_save(key, json!(on)),
            Act::TimelapseStep(key, up) => {
                let Some(row) = timelapse::find(key) else { return };
                let value = self.state.timelapse.number(key);
                if let Some(next) = timelapse::step(row.kind, value, up) {
                    self.timelapse_save(key, timelapse::json_number(next));
                }
            }
            Act::TimelapseChoice(key, value) => {
                local.choose = None;
                self.timelapse_save(key, json!(value));
            }
            Act::SaverPicker(open) => {
                local.picker = open;
                if open {
                    self.saver_load(true);
                }
                // The page's drawings, or the row's for the screensaver chosen there, after this frame.
                self.saver_previews();
            }
            Act::Saver(saver) => {
                self.state.system.prefs.screensaver = saver;
                self.send(commands::screensaver(saver));
                self.saver_load(false);
            }
            Act::EditName => {
                let keys = Keys::new(&self.state.identity.name, TEXT_LIMIT);
                local.edit = Some(Edit { what: Editing::Name, keys, show: false, message: String::new() });
            }
            Act::Accent(i) => {
                let Some(rgb) = screen::PALETTE.get(i).copied() else { return };
                self.state.identity.accent = Some(Color::hex(rgb));
                self.send(commands::accent(rgb));
            }
            Act::CheckNow => {
                let u = &mut self.state.system.updates;
                if u.check_now_disabled() {
                    return;
                }
                u.check_now_pending = true;
                u.error.clear();
                u.blocked_by.clear();
                self.status_call(Call::CheckNow, "check-now", Some(json!({})));
            }
            Act::UpdateNow => {
                if !self.state.system.updates.update_now_disabled() {
                    local.ask = Some(Ask::UpdateNow);
                }
            }
            Act::AutoUpdate(on) | Act::Experimental(on) => {
                let experimental = matches!(a, Act::Experimental(_));
                let u = &mut self.state.system.updates;
                let current = u.status.as_ref().and_then(|s| if experimental { s.experimental } else { s.auto_update });
                if u.auto_disabled() || current == Some(on) {
                    return;
                }
                u.error.clear();
                u.blocked_by.clear();
                let body = if experimental {
                    u.experimental_request = Some(on);
                    json!({ "experimental": on })
                } else {
                    u.auto_request = Some(on);
                    json!({ "enabled": on })
                };
                self.status_call(Call::AutoUpdate, "auto-update", Some(body));
            }
            Act::Uninstall => {
                if !self.state.system.updates.uninstall_disabled() {
                    local.undo_os = true;
                    local.ask = Some(Ask::Uninstall);
                }
            }
            Act::UndoOs => local.undo_os = !local.undo_os,
            Act::UsbInstall => {
                let u = &self.state.system.updates;
                let zip = u.status.as_ref().and_then(|st| st.usb_drive.as_ref()).map(|d| d.zip.clone());
                if let Some(zip) = zip.filter(|_| !u.usb_disabled()) {
                    local.ask = Some(Ask::UsbInstall(zip));
                }
            }
            Act::CloseUsb => {
                let now = crate::data::format::now();
                let u = &mut self.state.system.updates;
                u.usb_closed = u.usb(now).map(|j| j.id);
                u.usb_job = None;
            }
            Act::DismissResult(id) => self.state.system.updates.dismissed.push(id),
            Act::CloseUninstall => {
                let u = &mut self.state.system.updates;
                u.uninstall_closed = u.uninstall().map(|j| j.id);
                u.uninstall_job = None;
                self.poll_status();
            }
            Act::Scan => self.scan(),
            Act::Join(ssid) => {
                let n = &self.state.system.network;
                let Some(net) = n.wifi.as_ref().and_then(|w| w.networks.iter().find(|x| x.ssid == ssid)) else {
                    return;
                };
                if !wifi::joinable(net) {
                    return;
                }
                if net.security.as_deref() == Some("open") {
                    self.join(&ssid, None);
                } else {
                    let keys = Keys::new("", TEXT_LIMIT);
                    let what = Editing::Password { ssid };
                    local.edit = Some(Edit { what, keys, show: false, message: String::new() });
                }
            }
            Act::Page(p) => local.page = p,
            Act::WifiPower(on) => self.wifi_power(on),
            Act::DismissJoin => {
                let n = &mut self.state.system.network;
                n.dismissed = n.wifi.as_ref().and_then(|w| w.join.finished_at.clone());
            }
            Act::Key(k) => {
                if let Some(edit) = local.edit.as_mut() {
                    edit.keys.press(k);
                    edit.message.clear();
                }
            }
            Act::Eye => {
                if let Some(edit) = local.edit.as_mut() {
                    edit.show = !edit.show;
                }
            }
            Act::Back => {
                local.bed_screws.open = false;
                local.edit = None;
                local.time_zone = None;
                local.timelapse = None;
                local.choose = None;
                self.state.system.time_zone.error.clear();
            }
            Act::Done => self.done(),
            Act::Cancel => local.ask = None,
            Act::Confirm => {
                let Some(ask) = local.ask.take() else { return };
                let undo = local.undo_os;
                let u = &mut self.state.system.updates;
                u.error.clear();
                u.blocked_by.clear();
                let allowed = match &ask {
                    Ask::UpdateNow => !u.update_now_disabled(),
                    Ask::Uninstall => !u.uninstall_disabled(),
                    Ask::UsbInstall(_) => !u.usb_disabled(),
                };
                if !allowed {
                    return;
                }
                match &ask {
                    Ask::UpdateNow => u.update_now_pending = true,
                    Ask::Uninstall => u.uninstall_pending = true,
                    Ask::UsbInstall(_) => u.usb_pending = true,
                }
                let (call, route, body) = answer(&ask, undo);
                self.status_call(call, route, Some(body));
            }
        }
    }

    /// Save on the keyboard: the name, or joining with the password.
    fn done(&mut self) {
        let Some(edit) = self.view.settings.edit.as_mut() else { return };
        match edit.what.clone() {
            Editing::Name => {
                let name = edit.keys.text.trim().to_string();
                self.view.settings.edit = None;
                if name != self.state.identity.name {
                    self.state.identity.name = name.clone();
                    self.send(commands::printer_name(&name));
                }
            }
            Editing::Password { ssid } => {
                if let Some(problem) = wifi::password_problem(&edit.keys.text, self.state.language()) {
                    edit.message = problem.to_string();
                    return;
                }
                if self.state.system.network.join_pending {
                    return;
                }
                let password = edit.keys.text.clone();
                self.join(&ssid, Some(password));
            }
        }
    }

    fn scan(&mut self) {
        let n = &mut self.state.system.network;
        let allowed = n.wifi.as_ref().is_some_and(|w| w.scan_allowed && w.scan_state != "scanning");
        if !allowed || n.starting {
            return;
        }
        n.starting = true;
        n.error.clear();
        self.status_call(Call::WifiScan, "wifi-scan", Some(json!({})));
    }

    /// Turn Wi-Fi on or off, when the switch shows and nothing holds it.
    fn wifi_power(&mut self, on: bool) {
        let n = &mut self.state.system.network;
        let allowed = n.wifi.as_ref().is_some_and(|w| wifi::show_switch(w) && w.scan_allowed && w.enabled != Some(on));
        if !allowed || n.power_pending.is_some() || n.starting || n.join_pending {
            return;
        }
        n.power_pending = Some(on);
        n.error.clear();
        self.status_call(Call::WifiPower, "wifi-power", Some(json!({ "enabled": on })));
    }

    fn join(&mut self, ssid: &str, password: Option<String>) {
        let n = &mut self.state.system.network;
        n.join_pending = true;
        n.error.clear();
        self.status_call(Call::WifiJoin, "wifi-join", Some(json!({ "ssid": ssid, "password": password })));
    }

    /// A status-service answer.
    pub(super) fn status_reply(&mut self, r: Reply) {
        let from = match r.call {
            Call::Status => self.sys.status_from,
            Call::Wifi => self.sys.wifi_from,
            Call::TimeZone => self.sys.zone_from,
            _ => 0,
        };
        if r.read < from {
            // A read from before a change: the change's answer, or a read after it, says what is now.
            return;
        }
        let now = crate::data::format::now();
        let answered = r.result.as_ref().is_ok_and(ok);
        if r.call == Call::Status {
            // Asked every 10 seconds while a page shows it: a frame only when something it shows changed.
            let shown = |app: &App| {
                let (s, v) = (&app.state, &app.view);
                (s.system.updates.clone(), s.twelve_hour, s.identity.model.clone(), v.tab, v.settings.pane)
            };
            let before = shown(self);
            self.sys.status_busy = false;
            self.status_answer(r.result, now);
            self.dirty |= shown(self) != before;
            // The zone may have been changed elsewhere, as in VO UI, while About shows it: read again when the
            // printer's zone isn't the one shown.
            let tz = &self.state.system.time_zone;
            let shown_zone = tz.info.as_ref().map(|i| i.zone.clone());
            if self.visible_pane() == Some(Pane::About)
                && tz.setting.is_none()
                && vo_common::tz::printer_zone_name().is_some_and(|z| Some(z) != shown_zone)
            {
                self.load_time_zone();
            }
            return;
        }
        self.dirty = true;
        match r.call {
            Call::Status => {}
            Call::CheckNow => {
                let u = &mut self.state.system.updates;
                u.check_now_pending = false;
                if answered {
                    let body = &r.result.as_ref().map(|a| a.body.clone()).unwrap_or_default();
                    if let Some(st) = u.status.as_mut() {
                        st.check_now = Some(vo_status::Allowed {
                            allowed: body["check_now"]["allowed"].as_bool().unwrap_or(false),
                            blocked_by: vo_status::blockers(&body["check_now"]["blocked_by"]),
                        });
                        st.check_running = body["check_now"]["last"]["state"] == "running";
                    }
                } else {
                    (u.error, u.blocked_by) = refusal(&r.result);
                }
                self.poll_status();
            }
            Call::UpdateNow => {
                let u = &mut self.state.system.updates;
                u.update_now_pending = false;
                if answered {
                    u.expect_update = true;
                    let job = r.result.as_ref().ok().and_then(|a| parse_job(&a.body["job"]));
                    if let (Some(job), Some(st)) = (job, u.status.as_mut()) {
                        st.busy = st.busy || job.state == "running";
                        st.job = Some(job);
                    }
                } else {
                    (u.error, u.blocked_by) = refusal(&r.result);
                }
                self.poll_status();
            }
            Call::AutoUpdate => {
                let language = self.state.language();
                let u = &mut self.state.system.updates;
                u.auto_request = None;
                u.experimental_request = None;
                if answered {
                    if let Some(st) = r.result.as_ref().ok().and_then(|a| vo_status::parse(&a.body)) {
                        u.status = Some(st);
                    }
                } else {
                    let (e, _) = refusal(&r.result);
                    u.error = match language {
                        crate::data::i18n::Language::Hungarian => {
                            format!("Az automatikus frissítés nem módosítható. {e}")
                        }
                        crate::data::i18n::Language::Chinese => format!("无法更改自动更新：{e}"),
                        crate::data::i18n::Language::Japanese => format!("自動アップデートを変更できませんでした：{e}"),
                        crate::data::i18n::Language::English => format!("Automatic updates couldn't be changed: {e}"),
                        crate::data::i18n::Language::Russian => format!("Не удалось изменить автообновления: {e}"),
                    };
                }
                self.poll_status();
            }
            Call::Uninstall => {
                let language = self.state.language();
                let u = &mut self.state.system.updates;
                u.uninstall_pending = false;
                match r.result.as_ref().ok().filter(|a| ok(a)).and_then(|a| parse_job(&a.body["job"])) {
                    Some(job) => u.uninstall_job = Some(job),
                    None if answered => {
                        u.error = language
                            .select(
                                "The uninstall couldn't be started: Invalid response",
                                "Не удалось начать удаление: неверный ответ",
                            )
                            .into()
                    }
                    None => {
                        let (e, b) = refusal(&r.result);
                        u.error = if b.is_empty() {
                            match language {
                                crate::data::i18n::Language::Hungarian => {
                                    format!("Az eltávolítás nem indult el. {e}")
                                }
                                crate::data::i18n::Language::Chinese => format!("无法启动卸载：{e}"),
                                crate::data::i18n::Language::Japanese => {
                                    format!("アンインストールを起動できませんでした：{e}")
                                }
                                crate::data::i18n::Language::English => {
                                    format!("The uninstall couldn't be started: {e}")
                                }
                                crate::data::i18n::Language::Russian => format!("Не удалось начать удаление: {e}"),
                            }
                        } else {
                            String::new()
                        };
                        u.blocked_by = b;
                        if !u.blocked_by.is_empty() {
                            let reason = vo_status::uninstall_blocked_text(&u.blocked_by, language);
                            u.error = match language {
                                crate::data::i18n::Language::Hungarian => {
                                    format!("Az eltávolítás nem indult el. {reason}")
                                }
                                crate::data::i18n::Language::Chinese => format!("无法开始卸载。{reason}"),
                                crate::data::i18n::Language::Japanese => {
                                    format!("アンインストールを開始できませんでした。{reason}")
                                }
                                crate::data::i18n::Language::English => format!("Uninstall couldn't start. {reason}"),
                                crate::data::i18n::Language::Russian => format!("Не удалось начать удаление. {reason}"),
                            };
                            u.blocked_by.clear();
                        }
                    }
                }
                self.poll_status();
            }
            Call::UsbInstall => {
                let language = self.state.language();
                let u = &mut self.state.system.updates;
                u.usb_pending = false;
                match r.result.as_ref().ok().filter(|a| ok(a)).and_then(|a| parse_job(&a.body["job"])) {
                    Some(job) => {
                        if let Some(st) = u.status.as_mut() {
                            st.busy = st.busy || job.state == "running";
                            st.job = Some(job.clone());
                        }
                        u.usb_job = Some(job);
                    }
                    None => {
                        let (e, b) = refusal(&r.result);
                        u.error = if b.is_empty() {
                            match language {
                                crate::data::i18n::Language::Hungarian => {
                                    format!("Az USB-telepítő nem indult el. {e}")
                                }
                                crate::data::i18n::Language::Chinese => format!("无法启动 USB 安装程序：{e}"),
                                crate::data::i18n::Language::Japanese => {
                                    format!("USB インストーラーを起動できませんでした：{e}")
                                }
                                crate::data::i18n::Language::English => {
                                    format!("The USB installer couldn't start: {e}")
                                }
                                crate::data::i18n::Language::Russian => {
                                    format!("Не удалось запустить установщик с USB-накопителя: {e}")
                                }
                            }
                        } else {
                            let reasons: Vec<String> = b.iter().map(|b| vo_status::sentence(&b.message)).collect();
                            match language {
                                crate::data::i18n::Language::Hungarian => {
                                    format!("Az USB-telepítő nem indult el. {}", reasons.join(" "))
                                }
                                crate::data::i18n::Language::Chinese => {
                                    format!("无法启动 USB 安装程序。{}", reasons.join(" "))
                                }
                                crate::data::i18n::Language::Japanese => {
                                    format!("USB インストーラーを起動できませんでした。{}", reasons.join(""))
                                }
                                crate::data::i18n::Language::English => {
                                    format!("The USB installer couldn't start. {}", reasons.join(" "))
                                }
                                crate::data::i18n::Language::Russian => {
                                    format!("Не удалось запустить установщик с USB-накопителя. {}", reasons.join(" "))
                                }
                            }
                        };
                        u.blocked_by.clear();
                    }
                }
                self.poll_status();
            }
            Call::Wifi => {
                self.sys.wifi_busy = false;
                let n = &mut self.state.system.network;
                n.loaded = true;
                match &r.result {
                    Ok(a) if ok(a) => {
                        n.lost = false;
                        n.failures = 0;
                        match wifi::parse(&a.body) {
                            Some(w) => {
                                n.absent = false;
                                n.error.clear();
                                n.wifi = Some(w);
                            }
                            None => n.absent = true,
                        }
                    }
                    Ok(a) if a.status == 404 => n.absent = true,
                    _ => {
                        let (e, _) = refusal(&r.result);
                        n.error = e;
                        n.failures += 1;
                        if n.wifi.as_ref().is_some_and(|w| w.join.state == "joining") {
                            n.lost = true;
                        }
                    }
                }
                // Wi-Fi turned on has connected, or was given long enough: the networks it sees.
                let n = &mut self.state.system.network;
                if n.connecting {
                    let connected = n.wifi.as_ref().is_some_and(|w| w.wifi.up && w.wifi.address.is_some());
                    let expired = self.sys.connecting_until.is_none_or(|at| Instant::now() >= at);
                    if connected || expired {
                        n.connecting = false;
                        n.scanned_on_open = true;
                        self.sys.connecting_until = None;
                        self.scan();
                    }
                }
                // The first time Network opens with no list yet, it scans, unless Wi-Fi is off or still connecting.
                let n = &mut self.state.system.network;
                let fresh = n
                    .wifi
                    .as_ref()
                    .is_some_and(|w| w.scan_state == "idle" && w.scan_allowed && w.enabled != Some(false));
                if !n.scanned_on_open && !n.connecting && n.wifi.is_some() {
                    n.scanned_on_open = true;
                    if fresh {
                        self.scan();
                    }
                }
                self.sys.next_wifi = Some(Instant::now() + Duration::from_secs_f64(wifi::POLL_SECS));
            }
            Call::TimeZone | Call::SetTimeZone => {
                let set = r.call == Call::SetTimeZone;
                let tz = &mut self.state.system.time_zone;
                if set {
                    tz.setting = None;
                } else {
                    self.sys.time_zone_busy = false;
                }
                tz.loaded = true;
                match &r.result {
                    Ok(a) if ok(a) => match time_zone::parse(&a.body) {
                        Some(info) => {
                            tz.absent = false;
                            tz.info = Some(info);
                        }
                        None if !set => tz.absent = true,
                        None => {}
                    },
                    Ok(a) if a.status == 404 && !set => tz.absent = true,
                    _ if set => {
                        let (e, _) = refusal(&r.result);
                        tz.error = e;
                    }
                    _ => {}
                }
                if set {
                    // The clocks read /etc/localtime again at once rather than at their next look.
                    crate::data::format::zone_changed();
                }
            }
            Call::SetClock => {
                let tz = &mut self.state.system.time_zone;
                tz.clock_setting = None;
                match r.result.as_ref().ok().filter(|a| ok(a)).and_then(|a| vo_status::parse_clock(&a.body["clock"])) {
                    Some(clock) => {
                        self.state.twelve_hour = clock.twelve_hour;
                        if let Some(st) = self.state.system.updates.status.as_mut() {
                            st.clock = Some(clock);
                        }
                    }
                    None => {
                        let (e, _) = refusal(&r.result);
                        tz.clock_error = e;
                    }
                }
            }
            Call::WifiScan | Call::WifiJoin => {
                let join = r.call == Call::WifiJoin;
                let n = &mut self.state.system.network;
                n.starting = false;
                n.join_pending = false;
                match &r.result {
                    Ok(a) if ok(a) => {
                        if let Some(w) = wifi::parse(&a.body) {
                            n.wifi = Some(w);
                        }
                        if join {
                            // The password goes with the keyboard once the printer has it.
                            self.view.settings.edit = None;
                        }
                    }
                    _ => {
                        let (e, _) = refusal(&r.result);
                        let refused = matches!(&r.result, Ok(a) if a.status == 409);
                        match self.view.settings.edit.as_mut().filter(|_| join) {
                            Some(edit) => edit.message = e,
                            None => n.error = e,
                        }
                        if refused {
                            self.load_wifi();
                        }
                    }
                }
                self.sys.next_wifi = Some(Instant::now() + Duration::from_secs_f64(wifi::POLL_SECS));
            }
            Call::WifiPower => {
                let n = &mut self.state.system.network;
                let asked = n.power_pending.take();
                match &r.result {
                    Ok(a) if ok(a) => {
                        if let Some(w) = wifi::parse(&a.body) {
                            n.wifi = Some(w);
                        }
                        // Turned on: the page asks until the printer is on a network, then scans.
                        if asked == Some(true) {
                            n.connecting = true;
                            self.sys.connecting_until = Some(Instant::now() + Duration::from_secs_f64(CONNECT_SECS));
                        }
                    }
                    _ => {
                        let (e, _) = refusal(&r.result);
                        n.error = e;
                        if matches!(&r.result, Ok(a) if a.status == 409) {
                            self.load_wifi();
                        }
                    }
                }
                self.sys.next_wifi = Some(Instant::now() + Duration::from_secs_f64(wifi::POLL_SECS));
            }
        }
    }

    /// A finger went down: where a drag of the Time zone page's places starts from.
    pub(super) fn time_zone_press(&mut self) {
        if let Some(page) = self.view.settings.time_zone.as_mut() {
            page.drag_from = Some(page.top);
        }
    }

    /// Dragging the Time zone page's places scrolls them a row at a time.
    pub(super) fn time_zone_drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        if self.view.tab != Tab::Settings {
            return;
        }
        let Some(page) = self.view.settings.time_zone.as_mut() else { return };
        let Some(base) = page.drag_from else { return };
        let count =
            self.state.system.time_zone.info.as_ref().map_or(0, |i| time_zone::places(&i.zones, &page.region).len());
        self.dirty |= settings::time_zone::LIST.drag(&mut page.top, base, from, to, count);
    }

    /// The status, or why it didn't come (VO UI's `poll`, `applyStatus`, and `onPollFailed`).
    fn status_answer(&mut self, result: Result<Answer, String>, now: f64) {
        let u = &mut self.state.system.updates;
        match result {
            Ok(a) if ok(&a) => match vo_status::parse(&a.body) {
                Some(st) => {
                    if let Some(name) = &st.printer_name {
                        if self.state.identity.model != *name {
                            self.state.identity.model = name.clone();
                        }
                    }
                    u.expect_update = st.busy;
                    if let Some(clock) = st.clock {
                        self.state.twelve_hour = clock.twelve_hour;
                    }
                    if let (Some(mine), Some(job)) = (u.uninstall_job.as_mut(), st.job.as_ref()) {
                        if job.id == mine.id {
                            *mine = job.clone();
                        }
                    }
                    if let (Some(mine), Some(job)) = (u.usb_job.as_mut(), st.job.as_ref()) {
                        if job.id == mine.id {
                            *mine = job.clone();
                        }
                    }
                    u.status = Some(st);
                    // The first answer after start: a USB installer started from here that is still starting, or
                    // didn't take the touchscreen over, shows on Settings → Updates.
                    if !self.sys.start_answered {
                        self.sys.start_answered = true;
                        if let Some(job) = u.usb(now) {
                            u.usb_job = Some(job);
                            self.view.tab = crate::screens::Tab::Settings;
                            self.view.settings.pane = Pane::Updates;
                        }
                    }
                    u.fresh = true;
                    u.unavailable = false;
                    u.failures = 0;
                    u.reconnecting_since = None;
                }
                None => {
                    u.status = None;
                    u.unavailable = true;
                    u.reconnecting_since = None;
                }
            },
            _ => {
                u.failures += 1;
                if u.expect_update || u.status.as_ref().is_some_and(|s| s.busy) {
                    u.reconnecting_since.get_or_insert(now);
                } else if u.status.is_none() || u.failures >= vo_status::FAILURES_BEFORE_UNAVAILABLE {
                    u.status = None;
                    u.unavailable = true;
                    u.reconnecting_since = None;
                }
            }
        }
        let u = &self.state.system.updates;
        let secs = if u.reconnecting_since.is_some() {
            vo_status::POLL_RECONNECT_SECS
        } else if u.status.as_ref().is_some_and(|s| s.busy || s.check_running) {
            vo_status::POLL_BUSY_SECS
        } else {
            vo_status::POLL_IDLE_SECS
        };
        self.sys.next_status = Some(Instant::now() + Duration::from_secs_f64(secs));
    }

    pub(super) fn system_reply(&mut self, r: MrReq, v: Value) {
        self.dirty = true;
        match r {
            MrReq::KlippyState => {
                let k = Klippy::parse(v["klippy_state"].as_str().unwrap_or(""));
                if k == Klippy::Ready {
                    self.klippy_said_ready();
                } else {
                    self.state.printer.klippy = k;
                }
            }
            MrReq::PrinterInfo => {
                if let Some(m) = v["state_message"].as_str() {
                    if self.state.printer.klippy != Klippy::Ready {
                        self.state.printer.klippy_message = m.to_string();
                    }
                }
                let versions = &mut self.state.system.versions;
                versions.klipper = Versions::klipper(&v).or(versions.klipper.take());
                versions.hostname = v["hostname"].as_str().map(String::from).or(versions.hostname.take());
            }
            MrReq::ServerInfo => {
                let versions = &mut self.state.system.versions;
                versions.moonraker = Versions::moonraker(&v).or(versions.moonraker.take());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_send_what_vo_ui_sends() {
        assert_eq!(answer(&Ask::UpdateNow, true), (Call::UpdateNow, "update-now", json!({})));
        assert_eq!(answer(&Ask::Uninstall, true).2, json!({"keep_system_optimizations": false}));
        assert_eq!(answer(&Ask::Uninstall, false).2, json!({"keep_system_optimizations": true}));
        assert_eq!(
            answer(&Ask::UsbInstall("QD_MAX4_ValveOil_26.12.11.1.zip".into()), true),
            (Call::UsbInstall, "usb-install", json!({"zip": "QD_MAX4_ValveOil_26.12.11.1.zip"}))
        );
    }

    /// `seconds` since the epoch as the status service writes times.
    fn utc(seconds: f64) -> String {
        let (days, rest) = ((seconds as i64).div_euclid(86_400), (seconds as i64).rem_euclid(86_400));
        // Howard Hinnant's civil_from_days.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
    }

    #[test]
    fn the_usb_installer_is_asked_for_once_then_started_and_its_refusal_said() {
        let mut app = app("tests/fixtures/settings-updates-usb-newer.json");
        app.settings_act(Act::UsbInstall);
        assert_eq!(app.view.settings.ask, Some(Ask::UsbInstall("QD_MAX4_ValveOil_26.12.11.1.zip".into())));
        app.settings_act(Act::Confirm);
        assert!(app.state.system.updates.usb_pending && app.state.system.updates.usb_disabled());
        let job = json!({"job": {"id": "usb-1", "kind": "usb_install", "state": "running", "started_at": null,
                                 "finished_at": null, "log": [], "message": "", "run_id": null}});
        app.status_reply(Reply { call: Call::UsbInstall, result: Ok(Answer { status: 202, body: job }), read: 0 });
        let u = &app.state.system.updates;
        assert!(!u.usb_pending);
        assert_eq!(u.usb(crate::data::format::now()).map(|j| j.state), Some("running".into()));

        let mut app = app_with_usb_refused();
        assert_eq!(
            app.state.system.updates.error,
            "The USB installer couldn't start. A print is running, paused, or starting."
        );
        app.settings_act(Act::CloseUsb);
        assert!(app.state.system.updates.usb(crate::data::format::now()).is_none());
    }

    fn app_with_usb_refused() -> App {
        let mut app = app("tests/fixtures/settings-updates-usb-newer.json");
        app.settings_act(Act::UsbInstall);
        app.settings_act(Act::Confirm);
        let body = json!({"error": "The USB installer can't start: a print is running, paused, or starting.",
                          "blocked_by": [{"code": "printing", "message": "a print is running, paused, or starting"}]});
        app.status_reply(Reply { call: Call::UsbInstall, result: Ok(Answer { status: 409, body }), read: 0 });
        app
    }

    #[test]
    fn a_usb_installer_that_failed_after_this_screen_stopped_shows_on_updates_when_it_starts_again() {
        let now = crate::data::format::now();
        for (finished, shown) in [(now - 60.0, true), (now - 3600.0, false)] {
            let mut app = app("tests/fixtures/settings-updates-usb-newer.json");
            app.view.tab = crate::screens::Tab::Home;
            app.view.settings.pane = Pane::Screen;
            let mut body: Value =
                serde_json::from_str(include_str!("../../tests/fixtures/settings-updates-usb-newer.json")).unwrap();
            body["vo_status"]["job"] = json!({"id": "usb-1", "kind": "usb_install", "state": "failed",
                "started_at": utc(finished - 30.0), "finished_at": utc(finished), "log": [],
                "message": "could not unpack the bundle", "run_id": null});
            let body = body["vo_status"].clone();
            app.status_reply(Reply {
                call: Call::Status,
                result: Ok(Answer { status: 200, body: body.clone() }),
                read: 0,
            });
            assert_eq!(app.view.tab == crate::screens::Tab::Settings, shown);
            assert_eq!(app.state.system.updates.usb(now).is_some(), shown);
            // Only the first answer after start opens Updates.
            app.view.tab = crate::screens::Tab::Home;
            app.status_reply(Reply { call: Call::Status, result: Ok(Answer { status: 200, body }), read: 0 });
            assert_eq!(app.view.tab, crate::screens::Tab::Home);
        }
    }

    #[test]
    fn a_status_read_from_before_a_change_doesnt_undo_it() {
        let mut app = app("tests/fixtures/settings-updates.json");
        let fixture: Value = serde_json::from_str(include_str!("../../tests/fixtures/settings-updates.json")).unwrap();
        let status = |enabled: bool| {
            let mut body = fixture["vo_status"].clone();
            body["auto_update"]["enabled"] = json!(enabled);
            body["clock"] = json!({"hours": 24, "follows_zone": false, "zone_hours": 24});
            Ok(Answer { status: 200, body })
        };
        let auto = |app: &App| app.state.system.updates.status.as_ref().and_then(|s| s.auto_update);
        assert_eq!(auto(&app), Some(true));
        // A read is on its way when automatic updates are turned off; the change answers first, then the read.
        app.poll_status();
        let before = app.sys.asked;
        app.settings_act(Act::AutoUpdate(false));
        app.status_reply(Reply { call: Call::AutoUpdate, result: status(false), read: app.sys.asked });
        assert_eq!(auto(&app), Some(false));
        app.status_reply(Reply { call: Call::Status, result: status(true), read: before });
        assert_eq!(auto(&app), Some(false), "the older read is let go");
        // The change's own answer asked again, and that read counts.
        assert!(app.sys.status_busy && app.sys.asked > before + 1);
        app.status_reply(Reply { call: Call::Status, result: status(true), read: app.sys.asked });
        assert_eq!(auto(&app), Some(true));

        // The clock's format, which the status carries too.
        app.state.twelve_hour = false;
        app.poll_status();
        let before = app.sys.asked;
        app.settings_act(Act::Clock("12".into()));
        let clock = json!({"clock": {"hours": 12, "follows_zone": false, "zone_hours": 24}});
        app.status_reply(Reply { call: Call::SetClock, result: Ok(Answer { status: 200, body: clock }), read: 0 });
        assert!(app.state.twelve_hour);
        app.status_reply(Reply { call: Call::Status, result: status(true), read: before });
        assert!(app.state.twelve_hour, "the older read is let go");
        assert!(app.sys.next_status.is_some(), "and the next read is due");
    }

    #[test]
    fn a_time_zone_read_from_before_setting_one_doesnt_undo_it() {
        let mut app = app("tests/fixtures/settings-updates.json");
        let zone = |name: &str| Ok(Answer { status: 200, body: json!({"zone": name, "zones": [name]}) });
        let shown = |app: &App| app.state.system.time_zone.info.as_ref().map(|i| i.zone.clone());
        app.load_time_zone();
        let before = app.sys.asked;
        app.settings_act(Act::Zone("Europe/Budapest".into()));
        app.status_reply(Reply { call: Call::SetTimeZone, result: zone("Europe/Budapest"), read: app.sys.asked });
        app.status_reply(Reply { call: Call::TimeZone, result: zone("America/Chicago"), read: before });
        assert_eq!(shown(&app).as_deref(), Some("Europe/Budapest"));
        assert!(!app.sys.time_zone_busy, "a later read asks again");
    }

    #[test]
    fn refusals_carry_the_printers_reasons() {
        let refused = Ok(Answer {
            status: 409,
            body: json!({"error": "Update now can't start: a heater is on.", "blocked_by": [{"code": "heaters_on", "message": "a heater is on"}]}),
        });
        let (text, reasons) = refusal(&refused);
        assert_eq!(text, "Update now can't start: a heater is on.");
        assert_eq!(reasons.len(), 1);
        assert_eq!(refusal(&Err("status service: refused".into())).0, "status service: refused");
    }

    fn app(fixture: &str) -> App {
        use crate::data::moonraker::Moonraker;
        use crate::ui::frame::MemoryPanel;
        let (tx, _rx) = std::sync::mpsc::channel();
        let mr = Moonraker::start(
            std::path::PathBuf::from("/nonexistent/vo-screen-clock-test.sock"),
            tx.clone(),
            Event::Moonraker,
        );
        let mut app = App::new(Box::new(MemoryPanel::new(800, 480)), mr, tx, Instant::now());
        let (state, view) = crate::fixture::load(std::path::Path::new(fixture)).unwrap();
        app.state = state;
        app.view = view;
        app
    }

    #[test]
    fn wifi_turns_off_only_on_ethernet_and_scans_once_it_connects_again() {
        // Wi-Fi only: the switch doesn't show, and a stale tap sends nothing.
        let mut first = app("tests/fixtures/settings-network.json");
        first.state.system.network.wifi.as_mut().unwrap().enabled = Some(true);
        first.settings_act(Act::WifiPower(false));
        assert_eq!(first.state.system.network.power_pending, None);

        let mut on_app = app("tests/fixtures/settings-network-off.json");
        on_app.settings_act(Act::WifiPower(true));
        assert_eq!(on_app.state.system.network.power_pending, Some(true));
        // A second tap while the first is on its way does nothing.
        on_app.settings_act(Act::WifiPower(false));
        assert_eq!(on_app.state.system.network.power_pending, Some(true));
        let mut body: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/settings-network-off.json")).unwrap();
        body["wifi"]["enabled"] = json!(true);
        let on = body["wifi"].clone();
        on_app.status_reply(Reply {
            call: Call::WifiPower,
            result: Ok(Answer { status: 200, body: on.clone() }),
            read: 0,
        });
        let n = &on_app.state.system.network;
        assert_eq!((n.power_pending, n.connecting), (None, true));
        assert_eq!(n.wifi.as_ref().unwrap().enabled, Some(true));
        // Not on a network yet: still connecting, and no scan.
        let read = on_app.sys.asked;
        on_app.status_reply(Reply { call: Call::Wifi, result: Ok(Answer { status: 200, body: on.clone() }), read });
        assert!(on_app.state.system.network.connecting && !on_app.state.system.network.starting);
        let mut connected = on;
        connected["wifi"] = json!({"present": true, "up": true, "address": "192.168.1.170"});
        on_app.status_reply(Reply { call: Call::Wifi, result: Ok(Answer { status: 200, body: connected }), read });
        let n = &on_app.state.system.network;
        assert!(!n.connecting && n.starting, "connected, so it scans");

        // A refusal is said, and the switch stays as it was.
        let mut off_app = app("tests/fixtures/settings-network-switch.json");
        off_app.settings_act(Act::WifiPower(false));
        assert_eq!(off_app.state.system.network.power_pending, Some(false));
        let body = json!({"error": "Wi-Fi can't be turned off now: the printer isn't connected over Ethernet.",
                          "blocked_by": [{"code": "no_ethernet", "message": "the printer isn't connected over Ethernet"}]});
        off_app.status_reply(Reply { call: Call::WifiPower, result: Ok(Answer { status: 409, body }), read: 0 });
        let n = &off_app.state.system.network;
        assert_eq!(n.power_pending, None);
        assert_eq!(n.error, "Wi-Fi can't be turned off now: the printer isn't connected over Ethernet.");
        assert_eq!(n.wifi.as_ref().unwrap().enabled, Some(true));
    }

    #[test]
    fn a_clock_pick_goes_to_the_status_service_and_its_answer_sets_the_clock() {
        let mut app = app("tests/fixtures/settings-about-12-hour.json");
        assert!(app.state.twelve_hour);
        app.settings_act(Act::Clock("24".into()));
        assert_eq!(app.state.system.time_zone.clock_setting.as_deref(), Some("24"));
        // A second tap while the first is on its way does nothing.
        app.settings_act(Act::Clock("12".into()));
        assert_eq!(app.state.system.time_zone.clock_setting.as_deref(), Some("24"));
        let body = json!({"clock": {"hours": 24, "follows_zone": false, "country": "US", "zone_hours": 12}});
        app.status_reply(Reply { call: Call::SetClock, result: Ok(Answer { status: 200, body }), read: 0 });
        assert_eq!(app.state.system.time_zone.clock_setting, None);
        assert!(!app.state.twelve_hour);
        let clock = app.state.system.updates.status.as_ref().and_then(|st| st.clock).unwrap();
        assert!(!clock.follows_zone && clock.zone_twelve_hour);
        // A refusal is said under the row, and the clock stays.
        app.settings_act(Act::Clock("zone".into()));
        let body = json!({"error": "Moonraker didn't answer, so the clock wasn't changed."});
        app.status_reply(Reply { call: Call::SetClock, result: Ok(Answer { status: 503, body }), read: 0 });
        assert_eq!(app.state.system.time_zone.clock_error, "Moonraker didn't answer, so the clock wasn't changed.");
        assert!(!app.state.twelve_hour);
    }

    fn asked(app: &App, f: fn(&Req) -> bool) -> usize {
        app.pending.values().filter(|r| f(r)).count()
    }

    #[test]
    fn the_timelapse_page_saves_each_change_as_vo_ui_does() {
        let mut app = app("tests/fixtures/settings-printer.json");
        app.state.connected = true;
        app.state.timelapse.cameras.clear();
        app.settings_act(Act::Timelapse);
        assert!(app.view.settings.timelapse.is_some());
        assert_eq!(asked(&app, |r| matches!(r, Req::Webcams)), 1, "the cameras are read");
        assert_eq!(asked(&app, |r| matches!(r, Req::Timelapse)), 1, "and the settings again");
        app.reply(Req::Webcams, json!({"webcams": [{"name": "Chamber", "uid": "5c1e8a", "enabled": true}]}));
        assert_eq!(app.state.timelapse.cameras.len(), 1);

        // − on Delay Compensation shows at once and is posted.
        app.settings_act(Act::TimelapseStep("stream_delay_compensation", false));
        assert_eq!(app.state.timelapse.number("stream_delay_compensation"), 0.04);
        assert_eq!(asked(&app, |r| matches!(r, Req::TimelapsePost)), 1);
        app.settings_act(Act::TimelapseSwitch("enabled", false));
        assert!(!app.state.timelapse.enabled());
        // moonraker-timelapse's answer is what shows.
        app.reply(Req::TimelapsePost, json!({"enabled": true, "stream_delay_compensation": 0.04}));
        assert!(app.state.timelapse.enabled());

        // A setting the printer's moonraker.conf sets isn't sent.
        app.state.timelapse.settings.as_mut().unwrap().insert("blockedsettings".into(), json!(["mode"]));
        let before = asked(&app, |r| matches!(r, Req::TimelapsePost));
        app.settings_act(Act::TimelapseChoice("mode", "hyperlapse".into()));
        assert_eq!(asked(&app, |r| matches!(r, Req::TimelapsePost)), before);
        assert_eq!(app.state.timelapse.text("mode"), "");

        // A list closes when one is picked.
        app.settings_act(Act::Choose(Some(settings::Choose::ParkPosition)));
        app.settings_act(Act::TimelapseChoice("parkpos", "center".into()));
        assert_eq!(app.view.settings.choose, None);
        assert_eq!(app.state.timelapse.text("parkpos"), "center");

        // A change from VO UI or Fluidd shows here.
        app.notify("notify_timelapse_event", json!([{"action": "newsetting", "parkpos": "back_right"}]));
        assert_eq!(app.state.timelapse.text("parkpos"), "back_right");

        app.settings_act(Act::Back);
        assert!(app.view.settings.timelapse.is_none());
    }

    #[test]
    fn dragging_the_timelapse_page_scrolls_a_row_at_a_time() {
        let mut app = app("tests/fixtures/settings-timelapse-parking.json");
        let rows = app.state.timelapse.rows(crate::data::timelapse::Group::Parking).len();
        assert_eq!(rows, 9, "parked at a corner without firmware retraction");
        let last = settings::timelapse::LIST.last_top(rows);
        app.view.settings.timelapse.as_mut().unwrap().top = 0;
        app.timelapse_press();
        app.timelapse_drag((400.0, 300.0), (400.0, 300.0 - 2.0 * settings::timelapse::ROW));
        assert_eq!(app.view.settings.timelapse.as_ref().unwrap().top, 2);
        app.timelapse_drag((400.0, 300.0), (400.0, 0.0));
        assert_eq!(app.view.settings.timelapse.as_ref().unwrap().top, last, "no further than the last row");
        app.timelapse_press();
        app.timelapse_drag((400.0, 100.0), (400.0, 470.0));
        assert_eq!(app.view.settings.timelapse.as_ref().unwrap().top, 0);
    }

    #[test]
    fn dragging_settings_screen_leaves_rows_that_fit_in_place() {
        let mut app = app("tests/fixtures/settings-screen.json");
        app.screen_press();
        app.screen_drag((400.0, 300.0), (400.0, 0.0));
        assert_eq!(app.view.settings.pane_scroll, 0.0);
        app.screen_press();
        app.screen_drag((400.0, 300.0), (400.0, 480.0));
        assert_eq!(app.view.settings.pane_scroll, 0.0);
        app.settings_act(Act::EditName);
        app.screen_press();
        assert_eq!(app.view.settings.pane_drag_from, None, "the name keyboard does not scroll hidden settings");
    }

    #[test]
    fn dragging_settings_printer_reaches_its_lower_rows_and_saves_the_chamber_fan() {
        let mut app = app("tests/fixtures/settings-printer.json");
        app.screen_press();
        app.screen_drag((400.0, 300.0), (400.0, 0.0));
        assert!(app.view.settings.pane_scroll > 0.0);
        app.settings_act(Act::Choose(Some(settings::Choose::Tune)));
        app.screen_press();
        assert_eq!(app.view.settings.pane_drag_from, None, "the tune list does not scroll the rows under it");
        app.settings_act(Act::Choose(None));
        app.state.printer.klippy = Klippy::Shutdown;
        app.settings_act(Act::ChamberAuxFan(75));
        assert_eq!(asked(&app, |r| matches!(r, Req::Action)), 0, "nothing while Klipper isn't ready");
        app.state.printer.klippy = Klippy::Ready;
        app.settings_act(Act::ChamberAuxFan(75));
        assert_eq!(asked(&app, |r| matches!(r, Req::Action)), 1);
    }

    #[test]
    fn the_bed_mesh_keypad_saves_the_pair_with_klipper_ready() {
        use crate::data::mesh_grid::Field;
        use crate::ui::keypad::Key;
        let mut app = app("tests/fixtures/settings-printer.json");
        app.state.printer.klippy = Klippy::Shutdown;
        app.settings_act(Act::MeshOpen(Field::Max, 1));
        assert_eq!(app.view.settings.mesh_keypad, None, "nothing while Klipper isn't ready");
        app.state.printer.klippy = Klippy::Ready;
        app.settings_act(Act::MeshOpen(Field::Max, 1));
        let k = app.view.settings.mesh_keypad.clone().unwrap();
        assert_eq!((k.field, k.axis, k.entry.as_str(), k.fresh), (Field::Max, 1, "375", true));
        app.screen_press();
        assert_eq!(app.view.settings.pane_drag_from, None, "the keypad does not scroll the rows under it");
        for key in [Key::Digit(3), Key::Digit(9), Key::Digit(9)] {
            app.settings_act(Act::MeshKey(key));
        }
        app.settings_act(Act::MeshKey(Key::Set));
        assert!(app.view.settings.mesh_keypad.is_some(), "399 is past printer.cfg's 375");
        assert_eq!(asked(&app, |r| matches!(r, Req::Action)), 0);
        app.settings_act(Act::MeshKey(Key::Delete));
        app.settings_act(Act::MeshKey(Key::Delete));
        app.settings_act(Act::MeshKey(Key::Digit(0)));
        app.settings_act(Act::MeshKey(Key::Digit(0)));
        assert_eq!(app.view.settings.mesh_keypad.as_ref().unwrap().entry, "300");
        app.settings_act(Act::MeshKey(Key::Set));
        assert_eq!(app.view.settings.mesh_keypad, None);
        app.settings_act(Act::MeshReset(Field::Count));
        assert_eq!(asked(&app, |r| matches!(r, Req::Action)), 2, "the pair, then the reset");
        app.settings_act(Act::MeshOpen(Field::Count, 0));
        app.settings_act(Act::MeshKey(Key::Cancel));
        assert_eq!(app.view.settings.mesh_keypad, None);
    }

    #[test]
    fn the_load_alert_is_saved_and_played_with_klipper_ready() {
        let mut app = app("tests/fixtures/settings-printer.json");
        app.state.printer.klippy = Klippy::Ready;
        app.settings_act(Act::Choose(Some(settings::Choose::Tune)));
        app.settings_act(Act::Tune("chime".into()));
        assert_eq!(app.view.settings.choose, None);
        app.settings_act(Act::PlayTune);
        app.settings_act(Act::AlertLight(false));
        app.settings_act(Act::FinishLight(false));
        app.settings_act(Act::PolarCoolerAttached(false));
        app.settings_act(Act::BoxRunout(crate::data::box_model::RunoutMode::Type));
        assert_eq!(asked(&app, |r| matches!(r, Req::Action)), 6);
        app.state.printer.klippy = Klippy::Shutdown;
        app.settings_act(Act::PlayTune);
        app.settings_act(Act::AlertLight(true));
        app.settings_act(Act::FinishLight(true));
        app.settings_act(Act::PolarCoolerAttached(true));
        app.settings_act(Act::BoxRunout(crate::data::box_model::RunoutMode::Pause));
        assert_eq!(asked(&app, |r| matches!(r, Req::Action)), 6, "nothing while Klipper isn't ready");
    }

    #[test]
    fn quiet_hours_are_saved_with_klipper_ready_and_equal_hours_wait_unsaved() {
        use settings::printer::QuietNumber;
        let mut app = app("tests/fixtures/settings-printer-quiet-hours.json");
        let sent = |app: &App| asked(app, |r| matches!(r, Req::Action));
        app.state.printer.klippy = Klippy::Shutdown;
        app.settings_act(Act::QuietSwitch("vo_quiet_hours", false));
        app.settings_act(Act::QuietStep(QuietNumber::Speed, true));
        app.settings_act(Act::QuietHour(0, 21));
        assert_eq!(sent(&app), 0, "nothing while Klipper isn't ready");
        app.state.printer.klippy = Klippy::Ready;
        app.settings_act(Act::QuietSwitch("vo_quiet_hours", false));
        app.settings_act(Act::QuietStep(QuietNumber::Speed, true));
        app.settings_act(Act::QuietStep(QuietNumber::Exhaust, false));
        assert_eq!(sent(&app), 3);
        // The fixture saves 23 to 7. A start of 7 is no window: kept, shown, and not saved.
        app.settings_act(Act::Choose(Some(settings::Choose::QuietHour(0))));
        app.settings_act(Act::QuietHour(0, 7));
        assert_eq!(app.view.settings.choose, None);
        assert_eq!(app.view.settings.quiet_hours, Some([7, 7]));
        assert_eq!(sent(&app), 3);
        // An end of 9 makes it one: both hours go together.
        app.settings_act(Act::QuietHour(1, 9));
        assert_eq!(app.view.settings.quiet_hours, None);
        assert_eq!(sent(&app), 4);
        // Picking the saved hours again sends nothing.
        app.settings_act(Act::QuietHour(0, 23));
        assert_eq!(sent(&app), 4);
        // Leaving the pane drops hours picked equal.
        app.settings_act(Act::QuietHour(1, 23));
        assert_eq!(app.view.settings.quiet_hours, Some([23, 23]));
        app.settings_act(Act::Pane(settings::Pane::Screen));
        assert_eq!(app.view.settings.quiet_hours, None);
        assert_eq!(sent(&app), 4);
    }

    #[test]
    fn warms_every_settings_tab_and_the_keyboard() {
        let views = warm_views();
        assert_eq!(views.len(), 5);
        assert!(views.iter().all(|v| v.tab == Tab::Settings));
        assert!(views.last().unwrap().settings.edit.is_some());
    }
}

fn can_enter_standby(
    klippy_ready: bool,
    connected: bool,
    print_paused: bool,
    print_running: bool,
    sleep_during_print: bool,
) -> bool {
    klippy_ready && connected && !print_paused && (!print_running || sleep_during_print)
}

/// Whether standby turns a light off: one that's enabled, present, and on, except the case light during a print with
/// timelapse enabled, so the frames aren't dark.
fn should_sleep_light(
    light: SleepLight,
    enabled: bool,
    print_running: bool,
    timelapse_enabled: bool,
    present: bool,
    on: bool,
) -> bool {
    enabled && present && on && !(light == SleepLight::Case && print_running && timelapse_enabled)
}

#[cfg(test)]
mod light_sleep_tests {
    use super::{can_enter_standby, should_sleep_light, LightSleep, SleepLight};

    #[test]
    fn sleeps_caselight_when_idle_or_printing_without_timelapse() {
        assert!(should_sleep_light(SleepLight::Case, true, false, false, true, true));
        assert!(should_sleep_light(SleepLight::Case, true, false, true, true, true));
        assert!(should_sleep_light(SleepLight::Case, true, true, false, true, true));
    }

    #[test]
    fn keeps_caselight_for_timelapse_or_when_off_or_disabled() {
        assert!(!should_sleep_light(SleepLight::Case, true, true, true, true, true));
        assert!(!should_sleep_light(SleepLight::Case, false, false, false, true, true));
        assert!(!should_sleep_light(SleepLight::Case, true, false, false, false, true));
        assert!(!should_sleep_light(SleepLight::Case, true, false, false, true, false));
    }

    #[test]
    fn sleeps_the_rgb_light_during_a_timelapse_print_too() {
        assert!(should_sleep_light(SleepLight::Rgb, true, true, true, true, true));
        assert!(should_sleep_light(SleepLight::Rgb, true, false, false, true, true));
        assert!(!should_sleep_light(SleepLight::Rgb, false, false, false, true, true));
        assert!(!should_sleep_light(SleepLight::Rgb, true, false, false, false, true));
        assert!(!should_sleep_light(SleepLight::Rgb, true, false, false, true, false));
    }

    #[test]
    fn paused_print_prevents_standby_even_when_sleep_during_print_is_on() {
        assert!(can_enter_standby(true, true, false, false, false));
        assert!(!can_enter_standby(true, true, false, true, false));
        assert!(can_enter_standby(true, true, false, true, true));
        assert!(!can_enter_standby(true, true, true, false, true));
        assert!(!can_enter_standby(true, true, true, true, true));
        assert!(!can_enter_standby(false, true, false, false, true));
        assert!(!can_enter_standby(true, false, false, false, true));
    }

    #[test]
    fn caselight_sleep_state_tracks_confirmation_and_external_override() {
        let mut st = LightSleep::TurningOff;
        // Touch before Klipper reports 0 still needs restore.
        assert!(st.needs_restore());
        // Klipper confirming our own SET_PIN 0 moves to Off without cancelling restore.
        assert!(!st.on_status_while_asleep(false));
        assert_eq!(st, LightSleep::Off);
        assert!(st.needs_restore());
        // Someone turning the light on from elsewhere while asleep cancels the restore.
        assert!(st.on_status_while_asleep(true));
        assert_eq!(st, LightSleep::Idle);
        assert!(!st.needs_restore());
        // Turning it back off from elsewhere leaves it Idle so waking doesn't turn it back on.
        assert!(!st.on_status_while_asleep(false));
        assert_eq!(st, LightSleep::Idle);
    }
}

#[cfg(test)]
mod light_sleep_app_tests {
    use super::super::tests::app;
    use super::*;
    use crate::data::moonraker::Incoming;
    use crate::panel::touch::Touch;
    use serde_json::json;

    fn count(app: &App, f: fn(&Req) -> bool) -> usize {
        app.pending.values().filter(|r| f(r)).count()
    }

    fn restores(app: &App) -> usize {
        count(app, |r| matches!(r, Req::LightRestore(SleepLight::Case)))
    }

    /// An idle printer with its case light on, settings read, asleep long enough to sleep at `now`.
    fn lit(now: Instant) -> App {
        let mut app = app();
        app.state.connected = true;
        app.state.printer.klippy = Klippy::Ready;
        app.state.printer.objects.push(lights::CASELIGHT_PIN.into());
        app.notify(
            "notify_status_update",
            json!([{"print_stats": {"state": "standby"}, lights::CASELIGHT_PIN: {"value": 1.0}}]),
        );
        app.reply(Req::Settings, json!({"status": {"configfile": {"settings": {}}}}));
        app.view.standby = false;
        app.sys.active_at = now - Duration::from_secs(11 * 60);
        app
    }

    fn reply_restore(app: &mut App) {
        let id = *app.pending.iter().find(|(_, r)| matches!(r, Req::LightRestore(SleepLight::Case))).unwrap().0;
        app.moonraker(Incoming::Reply { id, result: Ok(json!("ok")) });
    }

    #[test]
    fn calibration_keeps_the_screen_and_case_light_on_until_the_run_ends() {
        use crate::screens::calibration::{Phase, Step};

        let now = Instant::now();
        let mut app = lit(now);
        app.state.system.prefs.sleep_during_print = true;
        app.state.system.prefs.sleep_minutes = 1;
        for phase in [Phase::Homing(Step::InputShaper), Phase::Running(Step::InputShaper), Phase::Running(Step::Bed)] {
            app.view.settings.calibration.phase = phase;
            app.sys.active_at = now - Duration::from_secs(61);
            app.system_tick(now);
            assert!(!app.view.standby);
            assert_eq!(app.sys.light_sleep[SleepLight::Case.i()], LightSleep::Idle);
        }
        app.view.settings.calibration.phase = Phase::Done(Step::Bed);
        app.system_tick(now + Duration::from_secs(59));
        assert!(!app.view.standby);
        app.system_tick(now + Duration::from_secs(60));
        assert!(app.view.standby);
    }

    #[test]
    fn a_wake_while_moonraker_is_gone_restores_the_light_once_it_is_back() {
        let now = Instant::now();
        let mut app = lit(now);
        app.system_tick(now);
        assert!(app.view.standby);
        assert_eq!(app.sys.light_sleep[SleepLight::Case.i()], LightSleep::TurningOff);
        app.notify("notify_status_update", json!([{lights::CASELIGHT_PIN: {"value": 0.0}}]));
        assert_eq!(app.sys.light_sleep[SleepLight::Case.i()], LightSleep::Off);

        app.moonraker(Incoming::Disconnected);
        app.system_tick(now);
        assert!(!app.view.standby, "the drop wakes the screen");
        assert_eq!(
            app.sys.light_sleep[SleepLight::Case.i()],
            LightSleep::PendingRestore,
            "kept until the restore is sent"
        );
        assert_eq!(restores(&app), 0);

        app.moonraker(Incoming::Connected);
        assert_eq!(restores(&app), 0, "not before Klipper's settings are read again");
        app.reply(Req::Settings, json!({"status": {"configfile": {"settings": {}}}}));
        assert_eq!(restores(&app), 1);
        reply_restore(&mut app);
        assert_eq!(app.sys.light_sleep[SleepLight::Case.i()], LightSleep::Idle);
    }

    #[test]
    fn a_touch_before_klipper_reports_the_light_off_still_restores_it() {
        let now = Instant::now();
        let mut app = lit(now);
        app.system_tick(now);
        assert!(app.wake(&Touch::Down(10.0, 10.0), now));
        assert_eq!(restores(&app), 1);
    }

    #[test]
    fn a_light_changed_elsewhere_while_asleep_is_left_alone() {
        let now = Instant::now();
        let mut app = lit(now);
        app.system_tick(now);
        app.notify("notify_status_update", json!([{lights::CASELIGHT_PIN: {"value": 0.0}}]));
        app.notify("notify_status_update", json!([{lights::CASELIGHT_PIN: {"value": 1.0}}]));
        app.notify("notify_status_update", json!([{lights::CASELIGHT_PIN: {"value": 0.0}}]));
        app.wake(&Touch::Down(10.0, 10.0), now);
        assert_eq!(restores(&app), 0);
    }

    #[test]
    fn a_restart_while_asleep_restores_the_light_from_the_saved_state() {
        let mut app = app();
        app.state.connected = true;
        app.state.printer.klippy = Klippy::Ready;
        app.state.printer.objects.push(lights::CASELIGHT_PIN.into());
        app.view.standby = false;
        app.reply(Req::LightSlept(SleepLight::Case), json!({"value": true}));
        assert_eq!(restores(&app), 0, "not before Klipper's settings are read");
        app.reply(Req::Settings, json!({"status": {"configfile": {"settings": {}}}}));
        assert_eq!(restores(&app), 1);
    }

    #[test]
    fn a_paused_print_wakes_the_screen_with_sleep_during_prints_on() {
        let now = Instant::now();
        let mut app = lit(now);
        app.state.system.prefs.sleep_during_print = true;
        app.notify("notify_status_update", json!([{"print_stats": {"state": "printing"}}]));
        app.system_tick(now);
        assert!(app.view.standby);
        app.notify("notify_status_update", json!([{"print_stats": {"state": "paused"}}]));
        app.system_tick(now);
        assert!(!app.view.standby);
        assert_eq!(restores(&app), 1);
    }

    fn rgb_restores(app: &App) -> usize {
        count(app, |r| matches!(r, Req::LightRestore(SleepLight::Rgb)))
    }

    fn rgb(app: &App) -> LightSleep {
        app.sys.light_sleep[SleepLight::Rgb.i()]
    }

    fn effect(app: &mut App, effect: &str) {
        app.notify("notify_status_update", json!([{lights::LIGHT_MACRO: {"effect": effect}}]));
    }

    /// An idle printer with the RGB light on QIDI's status light and RGB sleep on, asleep long enough to sleep at `now`.
    fn rgb_lit(now: Instant) -> App {
        let mut app = app();
        app.state.connected = true;
        app.state.printer.klippy = Klippy::Ready;
        app.state.printer.objects.push(lights::LIGHT_MACRO.into());
        app.state.printer.objects.push("neopixel RGB".into());
        app.state.system.prefs.rgb_sleep = true;
        app.notify(
            "notify_status_update",
            json!([{"print_stats": {"state": "standby"}, lights::LIGHT_MACRO: {"effect": "status"}}]),
        );
        app.reply(Req::Settings, json!({"status": {"configfile": {"settings": {}}}}));
        app.view.standby = false;
        app.sys.active_at = now - Duration::from_secs(11 * 60);
        app
    }

    #[test]
    fn sleeping_turns_the_rgb_light_off_and_waking_turns_it_back_on() {
        let now = Instant::now();
        let mut app = rgb_lit(now);
        app.system_tick(now);
        assert!(app.view.standby);
        assert_eq!(rgb(&app), LightSleep::TurningOff);
        effect(&mut app, "off");
        assert_eq!(rgb(&app), LightSleep::Off);
        assert!(app.wake(&Touch::Down(10.0, 10.0), now));
        assert_eq!(rgb_restores(&app), 1);
        let id = *app.pending.iter().find(|(_, r)| matches!(r, Req::LightRestore(SleepLight::Rgb))).unwrap().0;
        app.moonraker(Incoming::Reply { id, result: Ok(json!("ok")) });
        assert_eq!(rgb(&app), LightSleep::Idle);
    }

    #[test]
    fn the_rgb_light_stays_on_with_rgb_sleep_off_or_already_off() {
        let now = Instant::now();
        let mut app = rgb_lit(now);
        app.state.system.prefs.rgb_sleep = false;
        app.system_tick(now);
        assert!(app.view.standby);
        assert_eq!(rgb(&app), LightSleep::Idle);

        let mut app = rgb_lit(now);
        effect(&mut app, "off");
        app.system_tick(now);
        assert!(app.view.standby);
        assert_eq!(rgb(&app), LightSleep::Idle);
        app.wake(&Touch::Down(10.0, 10.0), now);
        assert_eq!(rgb_restores(&app), 0, "a light the operator turned off stays off");
    }

    #[test]
    fn sleeping_during_a_print_turns_the_rgb_light_off() {
        let now = Instant::now();
        let mut app = rgb_lit(now);
        app.state.system.prefs.sleep_during_print = true;
        app.notify("notify_status_update", json!([{"print_stats": {"state": "printing"}}]));
        app.system_tick(now);
        assert!(app.view.standby);
        assert_eq!(rgb(&app), LightSleep::TurningOff);
        app.notify("notify_status_update", json!([{"print_stats": {"state": "paused"}}]));
        app.system_tick(now);
        assert!(!app.view.standby);
        assert_eq!(rgb_restores(&app), 1);
    }

    #[test]
    fn an_rgb_effect_picked_elsewhere_while_asleep_is_left_alone() {
        let now = Instant::now();
        let mut app = rgb_lit(now);
        app.system_tick(now);
        effect(&mut app, "off");
        effect(&mut app, "rainbow");
        assert_eq!(rgb(&app), LightSleep::Idle);
        app.wake(&Touch::Down(10.0, 10.0), now);
        assert_eq!(rgb_restores(&app), 0);
    }

    #[test]
    fn turning_rgb_sleep_off_while_asleep_turns_the_light_back_on() {
        let now = Instant::now();
        let mut app = rgb_lit(now);
        app.system_tick(now);
        effect(&mut app, "off");
        app.settings_act(Act::RgbSleep(false));
        assert!(app.view.standby);
        assert_eq!(rgb_restores(&app), 1);
    }

    #[test]
    fn a_restart_while_asleep_turns_the_rgb_light_back_on_unless_klipper_did() {
        let now = Instant::now();
        let mut app = rgb_lit(now);
        effect(&mut app, "off");
        app.reply(Req::LightSlept(SleepLight::Rgb), json!({"value": true}));
        assert_eq!(rgb_restores(&app), 1);

        // Klipper restarting puts QIDI's status light back on by itself.
        let mut app = rgb_lit(now);
        app.reply(Req::LightSlept(SleepLight::Rgb), json!({"value": true}));
        assert_eq!(rgb_restores(&app), 0);
        assert_eq!(rgb(&app), LightSleep::Idle);
    }
}
