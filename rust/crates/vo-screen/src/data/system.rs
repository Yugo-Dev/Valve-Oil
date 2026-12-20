//! What the Settings screens, Klipper stopped, and standby read beyond the printer: Valve Oil's status from the status
//! service with the requests in flight and their refusals (as VO UI's `state/valve-oil.ts` and `state/uninstall.ts`
//! keep them), the printer's Wi-Fi, the VO screen's own settings, and the versions and time zone About shows.

use super::i18n::Language;
use super::time_zone::TimeZone;
use super::vo_status::{Blocker, Job, Status};
use super::wifi::Wifi;
use serde_json::Value;

/// The lowest brightness the VO screen sets, in percent.
pub const BRIGHTNESS_MIN: f64 = 50.0;
pub const BRIGHTNESS_DEFAULT: f64 = 100.0;
/// Never, then the minutes offered (VO UI's `SLEEP_CHOICES`).
pub const SLEEP_CHOICES: [u32; 4] = [0, 5, 10, 30];
pub const SLEEP_DEFAULT: u32 = 10;
pub const SLEEP_DURING_PRINT_DEFAULT: bool = false;
pub const CASELIGHT_SLEEP_DEFAULT: bool = true;
pub const RGB_SLEEP_DEFAULT: bool = false;

/// What the VO screen shows once it has slept (VO UI's `SCREENSAVERS`): the backlight off, the clock, one of the fun
/// ones, or the operator's own picture. Every one but Off and Image keeps moving, so nothing stays in one place on the
/// panel; the operator chose to have Image stand still.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Saver {
    Off,
    #[default]
    Clock,
    Logo,
    Gallery,
    Spools,
    Stats,
    Rain,
    /// The picture the operator uploaded in VO UI, filling the screen.
    Image,
}

impl Saver {
    pub const ALL: [Saver; 8] =
        [Saver::Off, Saver::Clock, Saver::Logo, Saver::Gallery, Saver::Spools, Saver::Stats, Saver::Rain, Saver::Image];

    /// The stored name, `vo_screen.screensaver`.
    pub fn id(self) -> &'static str {
        match self {
            Saver::Off => "off",
            Saver::Clock => "clock",
            Saver::Logo => "logo",
            Saver::Gallery => "gallery",
            Saver::Spools => "spools",
            Saver::Stats => "stats",
            Saver::Rain => "rain",
            Saver::Image => "image",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Saver::Off => "Off",
            Saver::Clock => "Clock",
            Saver::Logo => "Logo",
            Saver::Gallery => "Gallery",
            Saver::Spools => "Spools",
            Saver::Stats => "Stats",
            Saver::Rain => "Rain",
            Saver::Image => "Custom image",
        }
    }

    /// A stored name as VO UI reads it: an unknown one is the clock.
    pub fn from_value(v: &Value) -> Saver {
        let id = v.as_str().unwrap_or("");
        Saver::ALL.into_iter().find(|s| s.id() == id).unwrap_or_default()
    }
}

/// The VO screen's own settings, `vo_screen` in the `valve_oil_ui` namespace.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenPrefs {
    /// English unless the operator selected another language.
    pub language: Language,
    /// Percent, 50 to 100.
    pub brightness: f64,
    /// 0 for never.
    pub sleep_minutes: u32,
    /// Whether the VO screen may sleep while a print runs. A paused print wakes it either way.
    pub sleep_during_print: bool,
    pub screensaver: Saver,
    /// Whether sleeping turns `output_pin caselight` off (and restores it on wake).
    pub caselight_sleep: bool,
    /// Whether sleeping turns the RGB light off (and restores it on wake).
    pub rgb_sleep: bool,
}

impl Default for ScreenPrefs {
    fn default() -> Self {
        ScreenPrefs {
            language: Language::English,
            brightness: BRIGHTNESS_DEFAULT,
            sleep_minutes: SLEEP_DEFAULT,
            sleep_during_print: SLEEP_DURING_PRINT_DEFAULT,
            screensaver: Saver::Clock,
            caselight_sleep: CASELIGHT_SLEEP_DEFAULT,
            rgb_sleep: RGB_SLEEP_DEFAULT,
        }
    }
}

impl ScreenPrefs {
    /// Reads `{brightness, sleep_minutes, sleep_during_print, screensaver, caselight_sleep, rgb_sleep}`; a value
    /// missing or out of range reads as VO UI reads it.
    pub fn from_value(v: &Value) -> ScreenPrefs {
        ScreenPrefs {
            language: Language::from_value(&v["language"]),
            brightness: brightness(&v["brightness"]),
            sleep_minutes: sleep_minutes(&v["sleep_minutes"]),
            sleep_during_print: sleep_during_print(&v["sleep_during_print"]),
            screensaver: Saver::from_value(&v["screensaver"]),
            caselight_sleep: caselight_sleep(&v["caselight_sleep"]),
            rgb_sleep: rgb_sleep(&v["rgb_sleep"]),
        }
    }
}

/// A stored brightness as a whole percent from 50 to 100 (VO UI's `brightness`).
pub fn brightness(v: &Value) -> f64 {
    v.as_f64().filter(|b| b.is_finite()).map_or(BRIGHTNESS_DEFAULT, |b| b.round().clamp(BRIGHTNESS_MIN, 100.0))
}

/// A stored sleep time as one of the choices (VO UI's `sleepMinutes`).
pub fn sleep_minutes(v: &Value) -> u32 {
    v.as_u64().map(|m| m as u32).filter(|m| SLEEP_CHOICES.contains(m)).unwrap_or(SLEEP_DEFAULT)
}

pub fn sleep_during_print(v: &Value) -> bool {
    v.as_bool().unwrap_or(SLEEP_DURING_PRINT_DEFAULT)
}

pub fn caselight_sleep(v: &Value) -> bool {
    v.as_bool().unwrap_or(CASELIGHT_SLEEP_DEFAULT)
}

pub fn rgb_sleep(v: &Value) -> bool {
    v.as_bool().unwrap_or(RGB_SLEEP_DEFAULT)
}

/// Valve Oil's status and what's been asked of it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Updates {
    pub status: Option<Status>,
    /// The status was asked for since the screen showing it opened.
    pub fresh: bool,
    /// The service said it isn't there, or answered with something unreadable.
    pub unavailable: bool,
    pub failures: u32,
    /// An update runs or was just started, so failed requests mean the printer is restarting its services.
    pub expect_update: bool,
    /// When requests started failing during an update (seconds since the epoch).
    pub reconnecting_since: Option<f64>,
    pub auto_request: Option<bool>,
    pub experimental_request: Option<bool>,
    pub update_now_pending: bool,
    pub check_now_pending: bool,
    pub uninstall_pending: bool,
    /// The last refused or failed request on the Updates screen, and the printer's reasons when it gave them.
    pub error: String,
    pub blocked_by: Vec<Blocker>,
    /// Update results closed on this screen.
    pub dismissed: Vec<String>,
    /// The uninstall this screen started.
    pub uninstall_job: Option<Job>,
    /// A stopped uninstall whose screen was closed.
    pub uninstall_closed: Option<String>,
    /// The USB installer's start is being asked for.
    pub usb_pending: bool,
    /// The USB installer's start this screen asked for, or found running when it started.
    pub usb_job: Option<Job>,
    /// A failed start of the USB installer whose sheet was closed.
    pub usb_closed: Option<String>,
}

impl Updates {
    /// An update runs, or the printer went quiet during one (VO UI's `updateRunning`).
    pub fn running(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.busy) || (self.expect_update && self.reconnecting_since.is_some())
    }

    /// The uninstall to show: one this screen started, or one the printer says runs.
    pub fn uninstall(&self) -> Option<Job> {
        let from_status = self.status.as_ref().and_then(|s| s.job.clone()).filter(|j| j.kind == "uninstall");
        match (&self.uninstall_job, from_status) {
            (Some(mine), Some(seen)) if seen.id == mine.id => Some(seen),
            (Some(mine), _) => Some(mine.clone()),
            (None, Some(seen)) if seen.state == "running" && self.uninstall_closed.as_deref() != Some(&seen.id) => {
                Some(seen)
            }
            _ => None,
        }
    }

    /// The USB installer's start to show over Updates: one running, or one that failed in the last
    /// [`USB_FAILURE_SHOWN_SECS`] and hasn't been closed, whether this screen started it or one before a restart did.
    pub fn usb(&self, now: f64) -> Option<Job> {
        let from_status = self.status.as_ref().and_then(|s| s.job.clone()).filter(|j| j.kind == "usb_install");
        let job = match (&self.usb_job, from_status) {
            (Some(mine), Some(seen)) if seen.id == mine.id => seen,
            (Some(mine), _) => mine.clone(),
            (None, Some(seen)) => seen,
            (None, None) => return None,
        };
        let shown = match job.state.as_str() {
            "running" => true,
            "failed" => job.finished_at.is_none_or(|f| now - f <= USB_FAILURE_SHOWN_SECS),
            _ => false,
        };
        (shown && self.usb_closed.as_deref() != Some(job.id.as_str())).then_some(job)
    }

    /// The USB installer can't be started now.
    pub fn usb_disabled(&self) -> bool {
        self.status.as_ref().and_then(|s| s.usb_drive.as_ref()).is_none_or(|d| !d.start.allowed)
            || self.usb_pending
            || self.reconnecting_since.is_some()
    }

    /// Automatic and experimental updates can't be changed now.
    pub fn auto_disabled(&self) -> bool {
        self.status.as_ref().and_then(|s| s.auto_update).is_none()
            || self.auto_request.is_some()
            || self.experimental_request.is_some()
            || self.reconnecting_since.is_some()
    }

    pub fn update_now_disabled(&self) -> bool {
        let Some(s) = &self.status else { return true };
        let v = s.update_now_view();
        !v.offered
            || !v.allowed
            || self.update_now_pending
            || self.experimental_request.is_some()
            || self.reconnecting_since.is_some()
    }

    pub fn check_now_disabled(&self) -> bool {
        let Some(s) = &self.status else { return true };
        match s.check_now_view() {
            Some((allowed, _, _)) => !allowed || s.busy || self.check_now_pending || self.reconnecting_since.is_some(),
            None => true,
        }
    }

    pub fn uninstall_disabled(&self) -> bool {
        self.status.as_ref().and_then(|s| s.uninstall.as_ref()).is_none_or(|u| !u.allowed)
            || self.uninstall_pending
            || self.reconnecting_since.is_some()
    }
}

/// How long a failed start of the USB installer stays shown, from when it failed: the VO screen restarts when the
/// launcher gives the touchscreen back, and says why when it does.
pub const USB_FAILURE_SHOWN_SECS: f64 = 600.0;

/// The printer's Wi-Fi as the Network screen has it.
#[derive(Clone, Debug, Default)]
pub struct Network {
    pub wifi: Option<Wifi>,
    /// The first answer came, or failed.
    pub loaded: bool,
    /// The status service has no Wi-Fi (an older Valve Oil).
    pub absent: bool,
    pub error: String,
    /// A scan was asked for and hasn't been answered.
    pub starting: bool,
    /// Requests failed while a join ran: the printer may be changing networks.
    pub lost: bool,
    pub failures: u32,
    /// The finished join whose outcome was closed (its `finished_at`).
    pub dismissed: Option<String>,
    /// The scan the Network screen starts when it first opens has been asked for.
    pub scanned_on_open: bool,
    /// A join is being asked for (the password stays on the keyboard until the printer answers).
    pub join_pending: bool,
    /// Wi-Fi is being turned on (true) or off (false), asked for and not yet answered.
    pub power_pending: Option<bool>,
    /// Wi-Fi was turned on and the printer hasn't connected to a network yet.
    pub connecting: bool,
}

/// What About shows from Moonraker.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Versions {
    pub klipper: Option<String>,
    pub moonraker: Option<String>,
    pub hostname: Option<String>,
}

/// Valve Oil's Klipper's tree (installer/runtime/klipper_tree.py TREE_ROOT).
const VALVE_OIL_KLIPPER: &str = "/home/qidi/vo-klipper";

/// A version Klipper or Moonraker reported. Both report "?" when they can read neither git nor a `.version` file,
/// as QIDI ships them.
fn reported(version: &Value) -> Option<&str> {
    version.as_str().filter(|v| !v.is_empty() && *v != "?")
}

impl Versions {
    /// Klipper's version from `printer.info`, as VO UI's About shows it. QIDI's Klipper reports none, so it's named.
    pub fn klipper(info: &Value) -> Option<String> {
        if let Some(v) = reported(&info["software_version"]) {
            return Some(v.to_string());
        }
        let path = info["klipper_path"].as_str()?;
        let ours = path == VALVE_OIL_KLIPPER || path.starts_with(&format!("{VALVE_OIL_KLIPPER}/"));
        (!ours).then(|| "QIDI's Klipper".to_string())
    }

    /// Moonraker's version from `server.info`, as VO UI's About shows it: its API's version when it reports none.
    pub fn moonraker(info: &Value) -> Option<String> {
        reported(&info["moonraker_version"])
            .map(String::from)
            .or_else(|| info["api_version_string"].as_str().filter(|v| !v.is_empty()).map(|v| format!("API {v}")))
    }
}

#[derive(Clone, Debug, Default)]
pub struct System {
    pub updates: Updates,
    pub network: Network,
    pub prefs: ScreenPrefs,
    pub versions: Versions,
    pub time_zone: TimeZone,
}

impl System {
    /// From a state file (`vo-screen render`): `vo_status`, `wifi`, `vo_screen`, `versions`, and `time_zone`, as the
    /// status service and Moonraker answer them.
    pub fn from_fixture(v: &Value) -> System {
        let status = super::vo_status::parse(&v["vo_status"]);
        let text = |k: &str| v["versions"][k].as_str().map(String::from);
        let network = &v["network"];
        System {
            updates: Updates {
                fresh: status.is_some(),
                unavailable: v["updates"]["unavailable"].as_bool().unwrap_or(false),
                reconnecting_since: v["updates"]["reconnecting"].as_bool().filter(|v| *v).map(|_| 0.0),
                uninstall_job: super::vo_status::parse_job(&v["updates"]["uninstall_job"]),
                usb_job: super::vo_status::parse_job(&v["updates"]["usb_job"]),
                status,
                ..Updates::default()
            },
            network: Network {
                loaded: network["loaded"].as_bool().unwrap_or(true),
                wifi: super::wifi::parse(&v["wifi"]),
                absent: network["absent"].as_bool().unwrap_or(false),
                error: network["error"].as_str().unwrap_or("").to_string(),
                starting: network["starting"].as_bool().unwrap_or(false),
                lost: network["lost"].as_bool().unwrap_or(false),
                scanned_on_open: network["scanned_on_open"].as_bool().unwrap_or(true),
                ..Network::default()
            },
            prefs: ScreenPrefs::from_value(&v["vo_screen"]),
            versions: Versions { klipper: text("klipper"), moonraker: text("moonraker"), hostname: text("hostname") },
            time_zone: TimeZone::from_fixture(&v["time_zone"]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_name_what_qidis_klipper_and_moonraker_leave_out() {
        // The Plus 5 on QIDI's Klipper, and the Smart 5 on Valve Oil's, on 2026-12-09.
        let qidi = json!({"software_version": "?", "klipper_path": "/home/qidi/klipper", "hostname": "qidi-plus5"});
        assert_eq!(Versions::klipper(&qidi).as_deref(), Some("QIDI's Klipper"));
        let ours = json!({"software_version": "v0.14.0-valve-oil-26.12.06.1", "klipper_path": "/home/qidi/vo-klipper"});
        assert_eq!(Versions::klipper(&ours).as_deref(), Some("v0.14.0-valve-oil-26.12.06.1"));
        assert_eq!(Versions::klipper(&json!({"software_version": "?", "klipper_path": "/home/qidi/vo-klipper"})), None);
        assert_eq!(Versions::klipper(&json!({})), None);
        let server = json!({"moonraker_version": "?", "api_version": [1, 4, 0], "api_version_string": "1.4.0"});
        assert_eq!(Versions::moonraker(&server).as_deref(), Some("API 1.4.0"));
        let git = json!({"moonraker_version": "v0.9.3-41-g1a2b3c4", "api_version_string": "1.5.0"});
        assert_eq!(Versions::moonraker(&git).as_deref(), Some("v0.9.3-41-g1a2b3c4"));
        assert_eq!(Versions::moonraker(&json!({"moonraker_version": "?"})), None);
    }

    #[test]
    fn prefs_read_as_vo_ui_reads_them() {
        assert_eq!(ScreenPrefs::from_value(&json!({"language": "ru"})).language, Language::Russian);
        assert_eq!(ScreenPrefs::from_value(&json!({"language": "zh"})).language, Language::Chinese);
        assert_eq!(ScreenPrefs::from_value(&json!({"language": "en"})).language, Language::English);
        assert_eq!(ScreenPrefs::from_value(&json!({"language": "unknown"})).language, Language::English);
        let p = ScreenPrefs::from_value(&json!({"brightness": 20, "sleep_minutes": 7, "screensaver": "lava"}));
        assert_eq!(
            p,
            ScreenPrefs {
                language: Language::English,
                brightness: 50.0,
                sleep_minutes: 10,
                sleep_during_print: false,
                screensaver: Saver::Clock,
                caselight_sleep: true,
                rgb_sleep: false
            }
        );
        let p = ScreenPrefs::from_value(&json!({"brightness": 72.4, "sleep_minutes": 0, "screensaver": "rain"}));
        assert_eq!(
            p,
            ScreenPrefs {
                language: Language::English,
                brightness: 72.0,
                sleep_minutes: 0,
                sleep_during_print: false,
                screensaver: Saver::Rain,
                caselight_sleep: true,
                rgb_sleep: false
            }
        );
        let p =
            ScreenPrefs::from_value(&json!({"sleep_during_print": true, "caselight_sleep": false, "rgb_sleep": true}));
        assert_eq!(
            p,
            ScreenPrefs {
                language: Language::English,
                brightness: 100.0,
                sleep_minutes: 10,
                sleep_during_print: true,
                screensaver: Saver::Clock,
                caselight_sleep: false,
                rgb_sleep: true
            }
        );
        assert_eq!(ScreenPrefs::from_value(&Value::Null), ScreenPrefs::default());
    }
}
