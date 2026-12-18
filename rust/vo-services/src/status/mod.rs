//! `vo-services status`: Valve Oil's status and settings service for Valve Oil UI and Fluidd, run as qidi by
//! vo-status.service on 127.0.0.1:7133 behind nginx's `/vo-status/`, which authorizes every request through Moonraker.
//!
//! It reports the installed Valve Oil release, the printer's QIDI firmware, each board's firmware, and the work waiting
//! for the printer, from the pending-work status file the update check and update runs write ([`body`]); switches
//! automatic updates and saves the update window ([`settings`]); starts Update now, Uninstall, and Check now from the
//! installed bundle and runs the Diagnostics check ([`jobs`]); reports Valve Oil's Klipper version and any problem its
//! launcher found ([`klipper`]); says what draws on the touchscreen and tries the VO screen again ([`screen`]); finds a
//! Valve Oil USB drive and starts its installer for the VO screen ([`usb_drive`]); scans for and joins Wi-Fi networks,
//! turns Wi-Fi off and on, and changes the qidi password ([`wifi`]); shows and sets the printer's time zone
//! ([`time_zone`]) and its 12- or 24-hour clock ([`clock`]); makes the support bundle ([`support`]); streams the
//! toolhead accelerometer to Valve Oil UI's Motion tab ([`accel`]); and names the processes holding the memory when the
//! printer runs short of it ([`memory`]).
//!
//! API, under nginx's /vo-status/ prefix:
//! - `GET api/status`, `GET api/wifi`, `GET api/diagnostics`, `GET api/support-bundle`, `GET api/time-zone`,
//!   `GET api/clock`
//! - `POST api/auto-update`, `api/update-now`, `api/uninstall`, `api/screen`, `api/check-now`,
//!   `api/diagnostics`, `api/wifi-scan`, `api/wifi-join`, `api/wifi-power`, `api/password`, `api/time-zone`,
//!   `api/clock`, `api/usb-install`
//! - `GET live`, a WebSocket from the same origin
//!
//! POSTs need the `X-Valve-Oil: status` header and a JSON body, and a same-origin Origin when a browser sends one.
//! Each request runs on a thread of its own, as `ThreadingHTTPServer` ran them. `GET api/status` pollers share one
//! answer: one is made at a time, and one made within the last second is sent as it is, which is inside Klipper's own
//! status pass. Any POST makes the next answer fresh.

mod accel;
mod body;
mod clock;
mod jobs;
mod klipper;
mod live;
mod memory;
mod screen;
mod settings;
mod support;
mod support_extras;
mod time_zone;
mod timer;
mod units;
mod usb_drive;
mod util;
pub(crate) mod wifi;
mod zip;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use vo_http::{ActionCheck, HttpError, Reply, Request, Server};

use jobs::{CheckNow, Diagnostics, Jobs, Kind};
use settings::UpdateSettings;
use util::{log, Object};
use wifi::Wifi;

const LISTEN: &str = "127.0.0.1:7133";
/// The POST check: `X-Valve-Oil: status`, same origin, no Transfer-Encoding, and a JSON object of at most 1 KB.
const ACTION_CHECK: ActionCheck = ActionCheck {
    service: "status",
    max_body: 1024,
    refuse_transfer_encoding: true,
    bad_length_status: 400,
};
const ROUTES: [&str; 16] = [
    "status",
    "auto-update",
    "update-now",
    "uninstall",
    "support-bundle",
    "diagnostics",
    "screen",
    "check-now",
    "wifi",
    "wifi-scan",
    "wifi-join",
    "wifi-power",
    "password",
    "time-zone",
    "clock",
    "usb-install",
];
const GET_ONLY: [&str; 3] = ["status", "support-bundle", "wifi"];
/// How long one `GET api/status` answer serves every poller.
const SHARED_SECONDS: f64 = 1.0;

/// Why a request was refused.
#[derive(Debug)]
pub enum Refusal {
    /// 409 with `{"error", "blocked_by"}`.
    Conflict(String, Vec<Value>),
    /// A status with `{"error"}`.
    Request(u16, String),
    /// A status with `{"error", "code"}`, for the password change.
    Password(u16, &'static str, String),
}

impl Refusal {
    /// A conflict whose message is `prefix` and every reason it gives.
    pub fn conflict(prefix: &str, blocked: Vec<Value>) -> Refusal {
        let reasons: Vec<&str> = blocked.iter().filter_map(|item| item["message"].as_str()).collect();
        Refusal::Conflict(format!("{prefix}: {}.", reasons.join("; ")), blocked)
    }

    pub fn conflict_plain(message: &str, blocked: Vec<Value>) -> Refusal {
        Refusal::Conflict(message.to_string(), blocked)
    }

    pub fn request(status: u16, message: &str) -> Refusal {
        Refusal::Request(status, message.to_string())
    }

    pub fn password(status: u16, code: &'static str, message: &str) -> Refusal {
        Refusal::Password(status, code, message.to_string())
    }
}

impl From<HttpError> for Refusal {
    fn from(error: HttpError) -> Refusal {
        Refusal::Request(error.status, error.message)
    }
}

struct Service {
    jobs: Jobs,
    diagnostics: Diagnostics,
    checks: CheckNow,
    wifi: Wifi,
    shared: Shared,
}

/// The status answer the GET pollers share.
#[derive(Default)]
struct Shared {
    /// Held while an answer is made, so pollers that ask meanwhile wait for it instead of making their own.
    making: Mutex<()>,
    /// The last answer, when it was made, and the generation it was made in.
    last: Mutex<Option<(Instant, u64, Value)>>,
    /// Moves on with each POST, so no answer made before one is shared after it.
    generation: AtomicU64,
}

impl Shared {
    fn fresh(&self, max_age: Duration) -> Option<Value> {
        let last = self.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (at, generation, body) = last.as_ref()?;
        (*generation == self.generation.load(Ordering::SeqCst) && at.elapsed() < max_age).then(|| body.clone())
    }

    /// An answer made within `max_age`, or a new one from `make`.
    fn get(&self, max_age: Duration, make: impl FnOnce() -> Value) -> Value {
        if let Some(body) = self.fresh(max_age) {
            return body;
        }
        let _making = self.making.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(body) = self.fresh(max_age) {
            return body;
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let body = make();
        *self.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
            Some((Instant::now(), generation, body.clone()));
        body
    }

    fn forget(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn main(args: &[String]) -> u8 {
    if !args.is_empty() {
        eprintln!("usage: vo-services status");
        return 2;
    }
    let jobs = match Jobs::new() {
        Ok(jobs) => jobs,
        Err(error) => {
            log(&format!("Couldn't keep jobs in {}: {error}", jobs::STATE_DIR));
            return 1;
        }
    };
    let diagnostics = Diagnostics::new();
    let checks = match CheckNow::new() {
        Ok(checks) => checks,
        Err(error) => {
            log(&format!("Couldn't keep update checks in {}: {error}", jobs::STATE_DIR));
            return 1;
        }
    };
    let server = match Server::bind(&*vo_common::net::local(LISTEN)) {
        Ok(server) => server,
        Err(error) => {
            log(&format!("Couldn't listen on {LISTEN}: {error}"));
            return 1;
        }
    };
    log(&format!("Listening on {LISTEN}"));
    memory::start();
    clock::start();
    let service = Arc::new(Service {
        jobs,
        diagnostics,
        checks,
        wifi: Wifi::new(),
        shared: Shared::default(),
    });
    service.wifi.keep_switch_at_start();
    server.serve(move |mut request| {
        if request.method() == "GET" && request.path() == "/live" {
            return accel::serve(request);
        }
        let reply = service.answer(&mut request);
        request.respond(reply);
    });
    0
}

/// The route: exactly `/api/<name>` (nginx strips its `/vo-status/` prefix), the query aside.
fn route(path: &str) -> Option<&'static str> {
    let parts: Vec<&str> = path.split('/').collect();
    match parts[..] {
        ["", "api", name] => ROUTES.iter().copied().find(|route| *route == name),
        _ => None,
    }
}

impl Service {
    fn answer(&self, request: &mut Request) -> Reply {
        match request.method() {
            "GET" => self.get(request),
            "POST" => {
                let reply = self
                    .post(request)
                    .unwrap_or_else(|refusal| reply(refusal, route(request.path())));
                // Whatever the POST changed shows in the next answer. A refused one (4xx) started nothing, so the units'
                // states it kept stay good.
                self.shared.forget();
                if !(400..500).contains(&reply.status()) {
                    units::forget();
                }
                reply
            }
            method => crate::addons::unsupported(method),
        }
    }

    fn status(&self) -> Value {
        body::status_body(&self.jobs, &self.checks)
    }

    fn get(&self, request: &Request) -> Reply {
        match route(request.path()) {
            Some("status") => Reply::json(
                200,
                &self
                    .shared
                    .get(vo_common::clock::seconds(SHARED_SECONDS), || self.status()),
            ),
            Some("support-bundle") => self.support_bundle(),
            Some("diagnostics") => {
                let body = self.diagnostics.current_json();
                let length = body.len();
                Reply::stream(
                    200,
                    "application/json",
                    Box::new(std::io::Cursor::new(Bytes(body))),
                    length,
                )
                .header("Cache-Control", "no-store")
            }
            Some("wifi") => Reply::json(200, &self.wifi.body(None)),
            Some("time-zone") => Reply::bytes(200, "application/json", time_zone::body_json().into_bytes())
                .header("Cache-Control", "no-store"),
            Some("clock") => Reply::json(200, &json!({ "clock": clock::status() })),
            Some(_) => Reply::error(405, "Use POST.").header("Allow", "POST"),
            None => Reply::error(404, "Not found."),
        }
    }

    fn post(&self, request: &mut Request) -> Result<Reply, Refusal> {
        let body = ACTION_CHECK.check(request)?;
        match route(request.path()) {
            Some("auto-update") => {
                auto_update(&body)?;
                Ok(Reply::json(200, &self.status()))
            }
            Some("update-now") => {
                if !body.is_empty() {
                    return Err(Refusal::request(400, "Update now takes no options."));
                }
                let status = self.status();
                refuse_if_blocked("Update now can't start", &status["update_now"]["blocked_by"])?;
                let job = self
                    .jobs
                    .start(&status, Kind::UpdateNow, &jobs::job_command(Kind::UpdateNow, false))?;
                Ok(Reply::json(202, &json!({ "job": job })))
            }
            Some("uninstall") => {
                let keep = body.get("keep_system_optimizations").unwrap_or(&Value::Bool(false));
                let Some(keep) = keep
                    .as_bool()
                    .filter(|_| body.keys().all(|key| key == "keep_system_optimizations"))
                else {
                    return Err(Refusal::request(
                        400,
                        "Expected {} or {\"keep_system_optimizations\": true}.",
                    ));
                };
                let status = self.status();
                refuse_if_blocked("Uninstall can't start", &status["uninstall"]["blocked_by"])?;
                let job = self
                    .jobs
                    .start(&status, Kind::Uninstall, &jobs::job_command(Kind::Uninstall, keep))?;
                Ok(Reply::json(202, &json!({ "job": job })))
            }
            Some("screen") => {
                let source = match body.get("source") {
                    None => Some("ui"),
                    Some(source) => source.as_str().filter(|source| screen::SOURCES.contains(source)),
                };
                let Some(source) = source.filter(|_| body.keys().all(|key| key == "source")) else {
                    return Err(Refusal::request(
                        400,
                        "Expected an optional \"source\" of \"ui\" or \"screen\".",
                    ));
                };
                let (status, live) = body::status_and_live(&self.jobs, &self.checks);
                let busy = self.jobs.busy() || status["run"]["state"] == json!("running");
                let checking = status["check"]["running"] == json!(true);
                let blocked = screen::blockers(&live, busy, checking, live::installer_lock_held());
                if !blocked.is_empty() {
                    return Err(Refusal::conflict("The VO screen can't be started again now", blocked));
                }
                let command = jobs::screen_command(source);
                let job = self.jobs.start(&status, Kind::Screen, &command)?;
                Ok(Reply::json(202, &json!({ "job": job })))
            }
            Some("usb-install") => {
                let zip = body.get("zip").and_then(Value::as_str);
                let Some(zip) = zip.filter(|_| body.len() == 1) else {
                    return Err(Refusal::request(400, "Expected {\"zip\": \"...\"}."));
                };
                let status = self.status();
                let drive = &status["usb_drive"];
                if drive.is_null() {
                    return Err(Refusal::request(
                        404,
                        "No USB drive with Valve Oil for this printer is in.",
                    ));
                }
                if drive["zip"] != json!(zip) {
                    return Err(Refusal::request(409, "The drive changed. Check it again."));
                }
                refuse_if_blocked("The USB installer can't start", &drive["blocked_by"])?;
                let job = self
                    .jobs
                    .start(&status, Kind::UsbInstall, &jobs::usb_install_command(zip))?;
                Ok(Reply::json(202, &json!({ "job": job })))
            }
            Some("diagnostics") => {
                if body.keys().any(|key| key != "since") {
                    return Err(Refusal::request(
                        400,
                        "Expected {\"since\": \"all\"}, \"day\", or \"start\".",
                    ));
                }
                let since = body.get("since").cloned().unwrap_or_else(|| json!("all"));
                Ok(Reply::json(202, &self.diagnostics.start(&since, self.status())?))
            }
            Some("check-now") => {
                if !body.is_empty() {
                    return Err(Refusal::request(400, "Check now takes no options."));
                }
                let blocked = self.status()["check_now"]["blocked_by"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let last = self.checks.start(blocked)?;
                let running = vec![body::blocker("check_running", body::CHECK_RUNNING)];
                Ok(Reply::json(
                    202,
                    &json!({"check_now": {"allowed": false, "blocked_by": running, "last": last}}),
                ))
            }
            Some("wifi-scan") => {
                if !body.is_empty() {
                    return Err(Refusal::request(400, "A Wi-Fi scan takes no options."));
                }
                Ok(Reply::json(202, &self.wifi.start()?))
            }
            Some("wifi-join") => Ok(Reply::json(202, &self.wifi.join(&body)?)),
            Some("wifi-power") => Ok(Reply::json(200, &self.wifi.power(&body)?)),
            Some("time-zone") => Ok(Reply::json(200, &time_zone::post(&body)?)),
            Some("clock") => Ok(Reply::json(200, &clock::post(&body)?)),
            Some("password") => {
                let (Some(Value::String(current)), Some(Value::String(new))) = (body.get("current"), body.get("new"))
                else {
                    return Err(bad_password());
                };
                if body.len() != 2 {
                    return Err(bad_password());
                }
                wifi::change_password(current, new)?;
                Ok(Reply::json(200, &json!({"changed": true})))
            }
            Some(route) if GET_ONLY.contains(&route) => Err(Refusal::request(405, "Use GET.")),
            _ => Err(Refusal::request(404, "Not found.")),
        }
    }

    fn support_bundle(&self) -> Reply {
        if support::BUNDLING.swap(true, Ordering::SeqCst) {
            return Reply::error(409, "A support bundle is already being made.");
        }
        clock::wait_for_settling();
        let status = self.status();
        let file = match support::bundle(&status) {
            Ok(file) => file,
            Err(error) => {
                log(&format!("Support bundle failed: {error}"));
                support::BUNDLING.store(false, Ordering::SeqCst);
                return Reply::error(500, "The support bundle could not be made.");
            }
        };
        let size = file.metadata().map(|info| info.len()).unwrap_or(0);
        // The flag is cleared once the bundle is sent, or dropped unsent.
        let sending = support::Sending::new(file, size);
        Reply::stream(200, "application/zip", Box::new(sending), size as usize)
            .header(
                "Content-Disposition",
                &format!("attachment; filename=\"{}\"", support::bundle_name(&status)),
            )
            .header("Cache-Control", "no-store")
    }
}

/// Shared bytes sent as they are.
struct Bytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

fn bad_password() -> Refusal {
    Refusal::request(400, "Expected {\"current\": \"...\", \"new\": \"...\"}.")
}

fn refuse_if_blocked(prefix: &str, blocked: &Value) -> Result<(), Refusal> {
    match blocked.as_array() {
        Some(blocked) if !blocked.is_empty() => Err(Refusal::conflict(prefix, blocked.clone())),
        _ => Ok(()),
    }
}

fn reply(refusal: Refusal, route: Option<&str>) -> Reply {
    match refusal {
        Refusal::Conflict(message, blocked) => Reply::json(409, &json!({"error": message, "blocked_by": blocked})),
        Refusal::Password(status, code, message) => Reply::json(status, &json!({"error": message, "code": code})),
        Refusal::Request(405, message) => {
            let allow = if route.is_some_and(|route| GET_ONLY.contains(&route)) {
                "GET"
            } else {
                "POST"
            };
            Reply::error(405, &message).header("Allow", allow)
        }
        Refusal::Request(status, message) => Reply::error(status, &message),
    }
}

/// Switch automatic updates, experimental updates, the update window, and its timezone, as posted.
fn auto_update(body: &Object) -> Result<(), Refusal> {
    const KEYS: [&str; 4] = ["enabled", "experimental", "window", "timezone"];
    if body.is_empty() || !body.keys().all(|key| KEYS.contains(&key.as_str())) {
        return Err(Refusal::request(
            400,
            "Expected any of \"enabled\", \"experimental\", \"window\", and \"timezone\", such as {\"enabled\": true}.",
        ));
    }
    let enabled = body.get("enabled").map(Value::as_bool);
    if enabled == Some(None) {
        return Err(Refusal::request(
            400,
            "Expected {\"enabled\": true} or {\"enabled\": false}.",
        ));
    }
    let experimental = body.get("experimental").map(Value::as_bool);
    if experimental == Some(None) {
        return Err(Refusal::request(
            400,
            "Expected {\"experimental\": true} or {\"experimental\": false}.",
        ));
    }
    let mut settings = UpdateSettings::read();
    if body.contains_key("window") {
        settings.window = settings::window_from(body.get("window")).map_err(|error| Refusal::request(400, error))?;
    }
    // A browser's zone sent with a window sets the printer's only while nothing has set it.
    let timezone = match body.get("timezone") {
        None => None,
        Some(timezone) => match timezone.as_str().filter(|name| vo_common::tz::zone(name).is_some()) {
            Some(name) => Some(name),
            None => return Err(Refusal::request(400, "The timezone isn't one this printer knows.")),
        },
    };
    if let Some(name) = timezone.filter(|_| time_zone::unset()) {
        time_zone::set(name, "browser")?;
        settings = UpdateSettings {
            window: settings.window,
            ..UpdateSettings::read()
        };
    }
    let saved = (|| -> std::io::Result<()> {
        if body.contains_key("window") {
            settings.save()?;
            log(&format!(
                "Update window {} in {}",
                settings.window_text(),
                settings.timezone.as_deref().unwrap_or("UTC")
            ));
        }
        if let Some(Some(enabled)) = enabled {
            settings::set_auto_update(enabled)?;
            log(&format!("Automatic updates {}", if enabled { "on" } else { "off" }));
        }
        if let Some(Some(experimental)) = experimental {
            settings::set_experimental_updates(experimental)?;
            log(&format!(
                "Experimental updates {}",
                if experimental { "on" } else { "off" }
            ));
        }
        Ok(())
    })();
    saved.map_err(|error| {
        log(&format!("Automatic update settings failed: {error}"));
        Refusal::request(500, "The automatic update setting could not be saved.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_exactly_api_and_a_name() {
        assert_eq!(route("/api/status"), Some("status"));
        assert_eq!(route("/api/wifi-join"), Some("wifi-join"));
        assert_eq!(route("/api/status/"), None);
        assert_eq!(route("/api//status"), None);
        assert_eq!(route("//api/status"), None);
        assert_eq!(route("/status"), None);
        assert_eq!(route("/api/reboot"), None);
    }

    #[test]
    fn conflicts_name_every_reason() {
        let refusal = Refusal::conflict(
            "Update now can't start",
            vec![
                body::blocker("printing", "a print is running or paused"),
                body::blocker("x", "y"),
            ],
        );
        match refusal {
            Refusal::Conflict(message, blocked) => {
                assert_eq!(message, "Update now can't start: a print is running or paused; y.");
                assert_eq!(blocked.len(), 2);
            }
            _ => panic!(),
        }
    }
}
