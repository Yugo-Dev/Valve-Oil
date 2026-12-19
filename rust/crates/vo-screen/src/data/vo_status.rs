//! Valve Oil's status (`GET api/status` on the status service), read as VO UI's `qidi/vo-status.ts` reads it, for the
//! parts the VO screen shows: the release and firmware, what's waiting, Update now and Check now with the printer's
//! reasons when they can't start, automatic and experimental updates, the install's steps, the last update's result,
//! and uninstall. Missing or unreadable fields read as unknown, as VO UI's do.
//!
//! The wording is VO UI's English (`ui/src/i18n/locales/en/updates.json` and `settings.json`).

use super::i18n::Language;
use serde_json::Value;

/// The status schema VO UI understands; another means the status isn't available.
pub const SCHEMA: u64 = 1;
/// How often the status is asked for while a screen shows it, and while an update or check runs (VO UI's
/// `voStatusPollInterval`).
pub const POLL_IDLE_SECS: f64 = 10.0;
pub const POLL_BUSY_SECS: f64 = 2.0;
pub const POLL_RECONNECT_SECS: f64 = 3.0;
/// Failed polls in a row before a status shown is dropped, when no update runs.
pub const FAILURES_BEFORE_UNAVAILABLE: u32 = 3;
/// How long a finished update's success is shown.
pub const SUCCESS_SHOWN_SECS: f64 = 24.0 * 3600.0;

/// A reason the printer gives for refusing an action.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Blocker {
    pub code: String,
    pub message: String,
}

/// Whether an action would start now, and every reason it wouldn't.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Allowed {
    pub allowed: bool,
    pub blocked_by: Vec<Blocker>,
}

/// Something waiting to be installed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Pending {
    pub kind: String,
    pub version: Option<String>,
    pub current: Option<String>,
    pub board: Option<String>,
    pub reinstall: bool,
}

/// An update run as the status records it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Run {
    pub id: String,
    pub kind: String,
    pub state: String,
    pub step: String,
    pub step_label: String,
    pub started_at: Option<f64>,
    pub finished_at: Option<f64>,
    pub message: String,
    pub resumed: bool,
    pub firmware_update: Option<bool>,
    pub can_continue: Option<bool>,
}

/// What the status service ran for a UI: Update now, Uninstall, the USB installer, or the VO screen started again.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Job {
    pub id: String,
    /// `update_now`, `uninstall`, `usb_install`, or `screen`.
    pub kind: String,
    /// `running`, `succeeded`, or `failed`.
    pub state: String,
    pub started_at: Option<f64>,
    pub finished_at: Option<f64>,
    pub message: String,
    pub run_id: Option<String>,
}

/// An install's steps (installer/runtime/progress.py), however it was started.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Progress {
    /// `running`, `succeeded`, `failed`, `interrupted`, or `handed_off`.
    pub state: String,
    pub origin: Option<String>,
    pub steps: Vec<String>,
    /// 1-based place of the current step; 0 before the first.
    pub index: usize,
    pub detail: Option<String>,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
    pub started_at: Option<f64>,
    pub finished_at: Option<f64>,
}

/// A USB drive with Valve Oil for this printer (`usb_drive`, vo-services status/usb_drive.rs), and whether
/// POST api/usb-install would start its installer now.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct UsbDrive {
    pub zip: String,
    /// The drive's release, as its package names it.
    pub release: String,
    /// `newer`, `same`, or `older` than the installed release; None when either can't be read.
    pub compared: Option<String>,
    /// `ready`, `checking`, `busy`, `mixed`, or `older`.
    pub state: String,
    pub start: Allowed,
}

/// The service's `usb_drive`, or None without a drive (or from a service without it).
pub fn parse_usb_drive(v: &Value) -> Option<UsbDrive> {
    let zip = opt_text(&v["zip"])?;
    let state = v["state"].as_str().filter(|s| ["ready", "checking", "busy", "mixed", "older"].contains(s))?;
    let compared = v["compared"].as_str().filter(|c| ["newer", "same", "older"].contains(c)).map(String::from);
    let blocked_by = blockers(&v["blocked_by"]);
    Some(UsbDrive {
        zip,
        release: text(&v["release"]),
        compared,
        state: state.into(),
        start: Allowed { allowed: v["allowed"] == Value::Bool(true) && blocked_by.is_empty(), blocked_by },
    })
}

/// The printer's clock as the status service says it (`clock` in `GET api/status`, vo-services status/clock.rs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub twelve_hour: bool,
    /// It follows the printer's time zone, rather than a clock someone picked.
    pub follows_zone: bool,
    /// The clock the time zone gives is 12-hour.
    pub zone_twelve_hour: bool,
}

/// The service's `clock` block, or None when it isn't one.
pub fn parse_clock(v: &Value) -> Option<Clock> {
    let hours = |v: &Value| v.as_u64().filter(|h| *h == 12 || *h == 24).map(|h| h == 12);
    Some(Clock {
        twelve_hour: hours(&v["hours"])?,
        follows_zone: v["follows_zone"].as_bool()?,
        zone_twelve_hour: hours(&v["zone_hours"])?,
    })
}

/// The update window's hours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub start: u32,
    pub end: u32,
}

/// The status, as far as the VO screen reads it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Status {
    pub release: Option<String>,
    pub channel: Option<String>,
    pub commit: Option<String>,
    pub printer_name: Option<String>,
    pub firmware: Option<String>,
    pub target_firmware: Option<String>,
    pub auto_update: Option<bool>,
    pub experimental: Option<bool>,
    pub source_checked: Option<bool>,
    pub window: Option<Window>,
    pub checked_at: Option<f64>,
    pub check_result: Option<String>,
    pub check_message: String,
    pub check_running: bool,
    pub check_now: Option<Allowed>,
    /// The check Check now started last: (state, started_at, error).
    pub check_now_last: Option<(String, Option<String>, Option<String>)>,
    pub check_at_text: Option<String>,
    pub pending: Vec<Pending>,
    pub run: Option<Run>,
    pub progress: Option<Progress>,
    pub job: Option<Job>,
    pub busy: bool,
    pub printer_busy: bool,
    pub update_now: Option<Allowed>,
    pub uninstall: Option<Allowed>,
    pub usb_drive: Option<UsbDrive>,
    pub clock: Option<Clock>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn opt_text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(String::from)
}

fn opt_bool(v: &Value) -> Option<bool> {
    v.as_bool()
}

fn opt_time(v: &Value) -> Option<f64> {
    v.as_str().and_then(parse_time)
}

/// The printer's reasons (`blocked_by`): entries without a code are skipped, and a missing message is the code.
pub fn blockers(v: &Value) -> Vec<Blocker> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let code = opt_text(&b["code"])?;
            let message = opt_text(&b["message"]).unwrap_or_else(|| code.clone());
            Some(Blocker { code, message })
        })
        .collect()
}

fn allowed(v: &Value) -> Option<Allowed> {
    let allowed = v["allowed"].as_bool()?;
    Some(Allowed { allowed, blocked_by: blockers(&v["blocked_by"]) })
}

fn parse_run(v: &Value) -> Option<Run> {
    let id = opt_text(&v["id"])?;
    let state = v["state"].as_str().filter(|s| ["running", "succeeded", "failed", "interrupted"].contains(s))?;
    let kind = v["kind"].as_str().filter(|k| ["update_now", "automatic", "install"].contains(k)).unwrap_or("other");
    Some(Run {
        id,
        kind: kind.into(),
        state: state.into(),
        step: text(&v["step"]),
        step_label: text(&v["step_label"]),
        started_at: opt_time(&v["started_at"]),
        finished_at: opt_time(&v["finished_at"]),
        message: text(&v["message"]),
        resumed: v["resumed"] == Value::Bool(true),
        firmware_update: opt_bool(&v["firmware_update"]),
        can_continue: opt_bool(&v["can_continue"]),
    })
}

/// A job as the status or a POST's `{"job": ...}` holds it.
pub fn parse_job(v: &Value) -> Option<Job> {
    let id = opt_text(&v["id"])?;
    let state = v["state"].as_str().filter(|s| ["running", "succeeded", "failed"].contains(s))?;
    let kind =
        v["kind"].as_str().filter(|k| ["uninstall", "screen", "usb_install"].contains(k)).unwrap_or("update_now");
    Some(Job {
        id,
        kind: kind.into(),
        state: state.into(),
        started_at: opt_time(&v["started_at"]),
        finished_at: opt_time(&v["finished_at"]),
        message: text(&v["message"]),
        run_id: opt_text(&v["run_id"]),
    })
}

fn parse_progress(v: &Value) -> Option<Progress> {
    let state =
        v["state"].as_str().filter(|s| ["running", "succeeded", "failed", "interrupted", "handed_off"].contains(s))?;
    let steps: Vec<String> = v["steps"].as_array().into_iter().flatten().filter_map(opt_text).collect::<Vec<_>>();
    let index = v["index"].as_u64().map(|i| i as usize).filter(|i| *i <= steps.len()).unwrap_or(0);
    let origin = v["origin"].as_str().filter(|o| ["ssh", "usb", "automatic", "firmware_update"].contains(o));
    Some(Progress {
        state: state.into(),
        origin: origin.map(String::from),
        steps,
        index,
        detail: opt_text(&v["detail"]),
        from_version: opt_text(&v["from_version"]),
        to_version: opt_text(&v["to_version"]),
        started_at: opt_time(&v["started_at"]),
        finished_at: opt_time(&v["finished_at"]),
    })
}

/// Reads the status, or None when it isn't one VO UI understands (another schema, or not an object).
pub fn parse(v: &Value) -> Option<Status> {
    if !v.is_object() || v["schema"].as_u64() != Some(SCHEMA) {
        return None;
    }
    let (release, printer, auto, check) = (&v["release"], &v["printer"], &v["auto_update"], &v["check"]);
    let run = parse_run(&v["run"]);
    let progress = parse_progress(&v["progress"]);
    let job = parse_job(&v["job"]);
    let last = &v["check_now"]["last"];
    let check_now_last = last["state"]
        .as_str()
        .filter(|s| ["running", "done", "failed"].contains(s))
        .map(|s| (s.to_string(), opt_text(&last["started_at"]), opt_text(&last["error"])));
    let window = match (&auto["window"]["start"], &auto["window"]["end"]) {
        (Value::Number(s), Value::Number(e)) => match (s.as_u64(), e.as_u64()) {
            (Some(s), Some(e)) if s < 24 && e < 24 && s != e => Some(Window { start: s as u32, end: e as u32 }),
            _ => None,
        },
        _ => None,
    };
    let screen_job_running = job.as_ref().is_some_and(|j| j.kind == "screen" && j.state == "running");
    let busy = (v["busy"] == Value::Bool(true) && !screen_job_running)
        || run.as_ref().is_some_and(|r| r.state == "running")
        || job.as_ref().is_some_and(|j| j.state == "running" && j.kind != "screen")
        || progress.as_ref().is_some_and(|p| p.state == "running");
    Some(Status {
        release: opt_text(&release["installed"]),
        channel: opt_text(&release["channel"]),
        commit: opt_text(&release["commit"]),
        printer_name: opt_text(&printer["name"]),
        firmware: opt_text(&printer["firmware"]),
        target_firmware: opt_text(&printer["target_firmware"]),
        auto_update: opt_bool(&auto["enabled"]),
        experimental: opt_bool(&auto["experimental"]),
        source_checked: opt_bool(&auto["source_checked"]),
        window,
        checked_at: opt_time(&check["at"]),
        check_at_text: opt_text(&check["at"]),
        check_result: opt_text(&check["result"]),
        check_message: text(&check["message"]),
        check_running: check["running"] == Value::Bool(true)
            || check_now_last.as_ref().is_some_and(|(s, _, _)| s == "running"),
        check_now: allowed(&v["check_now"]),
        check_now_last,
        pending: v["pending"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let kind = p["kind"].as_str().filter(|k| ["release", "firmware", "board"].contains(k))?;
                Some(Pending {
                    kind: kind.into(),
                    version: opt_text(&p["version"]),
                    current: opt_text(&p["current"]),
                    board: opt_text(&p["board"]),
                    reinstall: p["reinstall"] == Value::Bool(true),
                })
            })
            .collect(),
        run,
        progress,
        job,
        busy,
        printer_busy: v["printer_busy"] == Value::Bool(true),
        update_now: allowed(&v["update_now"]),
        uninstall: allowed(&v["uninstall"]),
        usb_drive: parse_usb_drive(&v["usb_drive"]),
        clock: parse_clock(&v["clock"]),
    })
}

/// `2026-12-06T10:42:07Z`, with optional fractions and a `+HH:MM` offset, as seconds since the epoch.
pub fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim();
    let (date, rest) = s.split_once(['T', ' '])?;
    let mut d = date.split('-');
    let (y, mo, day): (i64, i64, i64) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    let (clock, offset) = if let Some(c) = rest.strip_suffix('Z').or_else(|| rest.strip_suffix('z')) {
        (c, 0)
    } else if let Some(at) = rest.rfind(['+', '-']).filter(|at| *at >= 8) {
        let (c, off) = rest.split_at(at);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let (oh, om) = off[1..].split_once(':').unwrap_or((&off[1..3.min(off.len())], "0"));
        (c, sign * (oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60))
    } else {
        (rest, 0)
    };
    let mut t = clock.split(':');
    let (h, m): (i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    let sec: f64 = t.next().unwrap_or("0").parse().ok()?;
    // Days from the civil date (Howard Hinnant's days_from_civil).
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some((days * 86400 + h * 3600 + m * 60 - offset) as f64 + sec)
}

// ---- what the screen shows ----

/// What Update now would do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAction {
    Continue,
    Install,
    Finish,
}

/// VO UI's `VoUpdateNowView`.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateNow {
    pub offered: bool,
    pub action: UpdateAction,
    pub allowed: bool,
    pub blocked_by: Vec<Blocker>,
}

/// VO UI's `VoUpdateView`: the update running now, or the last one's result.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub id: String,
    pub kind: String,
    /// `running`, `succeeded`, `failed`, or `interrupted`.
    pub state: String,
    pub firmware: bool,
    pub can_continue: bool,
    pub step_label: String,
    pub message: String,
    pub resumed: bool,
    pub finished_at: Option<f64>,
}

const FIRMWARE_STEPS: [&str; 7] = ["stage", "closed_loop", "stop_services", "soc", "update_folder", "finish", "resume"];

fn is_firmware_run(run: &Run) -> bool {
    run.firmware_update.unwrap_or_else(|| {
        FIRMWARE_STEPS.contains(&run.step.as_str())
            || (run.step == "install" && run.step_label.contains("QIDI firmware"))
            || (run.step == "boards" && (run.kind != "automatic" || run.message.contains("./install.sh")))
    })
}

impl Status {
    /// A dev build's short commit, or "" for one that doesn't say; None for a release.
    pub fn dev_build(&self) -> Option<&str> {
        (self.channel.as_deref() == Some("dev")).then(|| self.commit.as_deref().unwrap_or(""))
    }

    /// Experimental updates were just turned on and no check has read the dev feed yet.
    pub fn source_changed(&self) -> bool {
        self.experimental == Some(true) && self.channel.as_deref() != Some("dev") && self.source_checked == Some(false)
    }

    /// VO UI's `updateView`.
    pub fn update(&self) -> Option<Update> {
        let job = self.job.as_ref().filter(|j| j.kind == "update_now");
        let named = matches!((&self.run, job), (Some(r), Some(j)) if j.run_id.as_deref() == Some(r.id.as_str()));
        let current = self.run.as_ref().filter(|r| {
            named || !matches!((job.and_then(|j| j.started_at), r.started_at), (Some(js), Some(rs)) if rs < js)
        });
        if let Some(run) = current {
            let state = if self.busy { "running".to_string() } else { run.state.clone() };
            let stopped = state != "running" && (run.state == "interrupted" || run.state == "failed");
            let can_continue =
                state == "failed" && run.state == "failed" && run.can_continue.unwrap_or(is_firmware_run(run));
            let own_log = job.is_some_and(|j| {
                named
                    || match (j.started_at, run.started_at) {
                        (Some(js), Some(rs)) => rs >= js && j.finished_at.is_none_or(|jf| rs <= jf),
                        _ => true,
                    }
            });
            let job_failed = job.filter(|j| own_log && j.state == "failed").map(|j| j.message.clone());
            return Some(Update {
                id: run.id.clone(),
                kind: run.kind.clone(),
                firmware: is_firmware_run(run),
                can_continue,
                step_label: if run.state == "running" || stopped { run.step_label.clone() } else { String::new() },
                message: if run.message.is_empty() { job_failed.unwrap_or_default() } else { run.message.clone() },
                resumed: run.resumed,
                finished_at: if state == "running" { None } else { run.finished_at },
                state,
            });
        }
        let job = job?;
        let state = if self.busy { "running".to_string() } else { job.state.clone() };
        Some(Update {
            id: job.id.clone(),
            kind: "update_now".into(),
            firmware: false,
            can_continue: false,
            step_label: String::new(),
            message: if state == "failed" { job.message.clone() } else { String::new() },
            resumed: false,
            finished_at: if state == "running" { None } else { job.finished_at },
            state,
        })
    }

    /// VO UI's `updateNowView`.
    pub fn update_now_view(&self) -> UpdateNow {
        let update = self.update();
        let waiting = !self.pending.is_empty() || self.source_changed();
        let unfinished = update.as_ref().is_some_and(|u| u.state == "failed" || u.state == "interrupted");
        let mut blocked_by = match &self.update_now {
            Some(live) => live.blocked_by.clone(),
            None => {
                let mut b = Vec::new();
                if self.busy {
                    b.push(Blocker {
                        code: "run_in_progress".into(),
                        message: "another update is still running".into(),
                    });
                }
                if self.printer_busy {
                    b.push(Blocker { code: "printing".into(), message: "a print is running or paused".into() });
                }
                b
            }
        };
        if self.busy && !blocked_by.iter().any(|b| b.code == "run_in_progress") {
            blocked_by.insert(
                0,
                Blocker { code: "run_in_progress".into(), message: "another update is still running".into() },
            );
        }
        let action = if update.as_ref().is_some_and(|u| u.can_continue) {
            UpdateAction::Continue
        } else if waiting {
            UpdateAction::Install
        } else {
            UpdateAction::Finish
        };
        UpdateNow {
            offered: waiting || unfinished,
            action,
            allowed: self.update_now.as_ref().is_none_or(|u| u.allowed) && blocked_by.is_empty(),
            blocked_by,
        }
    }

    /// Check now: (whether it can start now, its reasons other than a check running, why the last one failed).
    pub fn check_now_view(&self) -> Option<(bool, Vec<Blocker>, Option<String>)> {
        let c = self.check_now.as_ref()?;
        let (state, started, error) = self.check_now_last.clone().unwrap_or_default();
        let since = matches!((&started, &self.check_at_text), (Some(s), Some(at)) if at >= s);
        let failed = (state == "failed" && !since).then(|| error.unwrap_or_default());
        let blocked = c.blocked_by.iter().filter(|b| b.code != "check_running").cloned().collect();
        Some((c.allowed && !self.check_running, blocked, failed))
    }

    /// The last check's error, when it failed (a dev build's isn't reported, as VO UI's `checkFailed`).
    pub fn check_failed(&self) -> Option<String> {
        let dev = self.channel.as_deref() == Some("dev");
        (self.check_result.as_deref() == Some("failed") && (!dev || self.experimental.is_some()))
            .then(|| self.check_message.clone())
    }

    /// What's waiting, one line each, as VO UI's `waitingText`.
    pub fn waiting_lines(&self, language: Language) -> Vec<String> {
        self.pending
            .iter()
            .map(|p| match p.kind.as_str() {
                "release" if p.reinstall => language
                    .select(
                        "Valve Oil needs to be installed again (its files on the printer are missing or changed)",
                        "Valve Oil нужно установить заново: его файлы на принтере отсутствуют или изменены",
                    )
                    .into(),
                "release" => match (&p.version, &p.current) {
                    (None, _) => language.select("A new Valve Oil release", "Новая версия Valve Oil").into(),
                    (Some(v), Some(c)) => match language {
                        Language::Hungarian => format!("Valve Oil {v} (telepítve {c})"),
                        Language::English => format!("Valve Oil {v} (this printer has {c})"),
                        Language::Russian => format!("Valve Oil {v} (на принтере установлена {c})"),
                        Language::Chinese => format!("Valve Oil {v}（此打印机为 {c}）"),
                        Language::Japanese => format!("Valve Oil {v}（このプリンターは {c}）"),
                    },
                    (Some(v), None) => format!("Valve Oil {v}"),
                },
                "firmware" => match (&p.version, &p.current) {
                    (None, _) => language.select("A QIDI firmware update", "Обновление прошивки QIDI").into(),
                    (Some(v), Some(c)) => match language {
                        Language::Hungarian => format!("QIDI firmware {v} (telepítve {c})"),
                        Language::English => format!("QIDI firmware {v} (this printer has {c})"),
                        Language::Russian => format!("Прошивка QIDI {v} (на принтере установлена {c})"),
                        Language::Chinese => format!("QIDI 固件 {v}（此打印机为 {c}）"),
                        Language::Japanese => format!("QIDI ファームウェア {v}（このプリンターは {c}）"),
                    },
                    (Some(v), None) => match language {
                        Language::Hungarian => format!("QIDI firmware {v}"),
                        Language::English => format!("QIDI firmware {v}"),
                        Language::Russian => format!("Прошивка QIDI {v}"),
                        Language::Chinese => format!("QIDI 固件 {v}"),
                        Language::Japanese => format!("QIDI ファームウェア {v}"),
                    },
                },
                _ => match board_name(p.board.as_deref(), language) {
                    Some(name) => match language {
                        Language::Hungarian => format!("Új firmware · {name}"),
                        Language::English => format!("New firmware for {name}"),
                        Language::Russian => format!("Новая прошивка для {name}"),
                        Language::Chinese => format!("{name} 的新固件"),
                        Language::Japanese => format!("{name} の新しいファームウェア"),
                    },
                    None => language.select("New firmware for a board", "Новая прошивка для платы").into(),
                },
            })
            .collect()
    }

    /// The confirmation Update now asks, and whether it's a strong one (VO UI's `confirmText`).
    pub fn confirm_text(&self, language: Language) -> (String, bool) {
        let view = self.update_now_view();
        let release = self.pending.iter().find(|p| p.kind == "release");
        let firmware_waiting = self.pending.iter().any(|p| p.kind != "release");
        match view.action {
            UpdateAction::Continue => (
                match language {
                    Language::Chinese => CONFIRM_CONTINUE_ZH,
                    Language::Japanese => CONFIRM_CONTINUE_JA,
                    _ => language.select(CONFIRM_CONTINUE, CONFIRM_CONTINUE_RU),
                }
                .into(),
                true,
            ),
            UpdateAction::Finish => (
                match language {
                    Language::Chinese => CONFIRM_FINISH_ZH,
                    Language::Japanese => CONFIRM_FINISH_JA,
                    _ => language.select(CONFIRM_FINISH, CONFIRM_FINISH_RU),
                }
                .into(),
                true,
            ),
            _ if firmware_waiting => (
                match language {
                    Language::Chinese => CONFIRM_FIRMWARE_ZH,
                    Language::Japanese => CONFIRM_FIRMWARE_JA,
                    _ => language.select(CONFIRM_FIRMWARE, CONFIRM_FIRMWARE_RU),
                }
                .into(),
                true,
            ),
            _ => match release {
                Some(Pending { reinstall: true, version: Some(v), .. }) => (match language {
                    Language::Hungarian => format!("Újratelepíted a Valve Oil {v} verziót? Fájlok hiányoznak vagy megváltoztak. A Klipper újraindul, a gép pár percig nem használható."),
                    Language::English => format!("Install Valve Oil {v} again now? Its files on the printer are missing or changed. Klipper restarts while it installs, so the printer can't be used for a few minutes."),
                    Language::Russian => format!("Установить Valve Oil {v} заново? Его файлы на принтере отсутствуют или изменены. Во время установки Klipper перезапустится, поэтому принтер будет недоступен несколько минут."),
                    Language::Chinese => format!("立即重新安装 Valve Oil {v} 吗？打印机上的文件缺失或被更改。安装期间 Klipper 会重启，因此打印机有几分钟无法使用。"),
                    Language::Japanese => format!("Valve Oil {v} を今すぐ再インストールしますか？プリンター上のファイルが見つからないか、変更されています。インストール中は Klipper が再起動するため、数分間プリンターを使えません。"),
                }, false),
                Some(Pending { reinstall: false, version: Some(v), .. }) => (match language {
                    Language::Hungarian => format!("Telepíted a Valve Oil {v} verziót? A Klipper újraindul, a gép pár percig nem használható."),
                    Language::English => format!("Install Valve Oil {v} now? Klipper restarts while it installs, so the printer can't be used for a few minutes."),
                    Language::Russian => format!("Установить Valve Oil {v} сейчас? Во время установки Klipper перезапустится, поэтому принтер будет недоступен несколько минут."),
                    Language::Chinese => format!("立即安装 Valve Oil {v} 吗？安装期间 Klipper 会重启，因此打印机有几分钟无法使用。"),
                    Language::Japanese => format!("Valve Oil {v} を今すぐインストールしますか？インストール中は Klipper が再起動するため、数分間プリンターを使えません。"),
                }, false),
                _ => (language.select(
                    "Install the latest Valve Oil release now? Klipper restarts while it installs, so the printer can't be used for a few minutes.",
                    "Установить последнюю версию Valve Oil сейчас? Во время установки Klipper перезапустится, поэтому принтер будет недоступен несколько минут.",
                ).into(), false),
            },
        }
    }
}

const CONFIRM_CONTINUE: &str = "Continue the QIDI firmware update that stopped? The printer can't be used until the update finishes, which can take a while. Don't turn the printer off until the update finishes.";
const CONFIRM_CONTINUE_RU: &str = "Продолжить остановившееся обновление прошивки QIDI? До завершения обновления принтер будет недоступен. Это может занять некоторое время. Не выключайте принтер до завершения обновления.";
const CONFIRM_CONTINUE_ZH: &str =
    "继续已停止的 QIDI 固件更新吗？更新完成前无法使用打印机，这可能需要一段时间。更新完成前请不要关闭打印机。";
const CONFIRM_FINISH: &str = "Finish the update that stopped? The printer can't be used until it finishes, which can take a while. Don't turn the printer off until the update finishes.";
const CONFIRM_FINISH_RU: &str = "Завершить остановившееся обновление? До его завершения принтер будет недоступен. Это может занять некоторое время. Не выключайте принтер до завершения обновления.";
const CONFIRM_FINISH_ZH: &str =
    "完成已停止的更新吗？完成前无法使用打印机，这可能需要一段时间。更新完成前请不要关闭打印机。";
const CONFIRM_FIRMWARE: &str = "Install everything that's waiting now, including QIDI firmware and board firmware? The printer can't be used until the update finishes, which can take a while. Don't turn the printer off until the update finishes.";
const CONFIRM_FIRMWARE_RU: &str = "Установить все ожидающие обновления, включая прошивку QIDI и прошивки плат? До завершения обновления принтер будет недоступен. Это может занять некоторое время. Не выключайте принтер до завершения обновления.";
const CONFIRM_FIRMWARE_ZH: &str = "立即安装所有等待中的更新，包括 QIDI 固件和板卡固件吗？更新完成前无法使用打印机，这可能需要一段时间。更新完成前请不要关闭打印机。";
const CONFIRM_CONTINUE_JA: &str = "止まった QIDI ファームウェアのアップデートを続行しますか？アップデートが終わるまでプリンターは使えず、時間がかかることがあります。終わるまでプリンターの電源を切らないでください。";
const CONFIRM_FINISH_JA: &str = "止まったアップデートを完了しますか？終わるまでプリンターは使えず、時間がかかることがあります。終わるまでプリンターの電源を切らないでください。";
const CONFIRM_FIRMWARE_JA: &str = "QIDI ファームウェアとボードのファームウェアを含め、待機中のものをすべて今すぐインストールしますか？アップデートが終わるまでプリンターは使えず、時間がかかることがあります。終わるまでプリンターの電源を切らないでください。";

/// VO UI's names for the boards it knows.
pub fn board_name(id: Option<&str>, language: Language) -> Option<String> {
    let id = id?;
    Some(match id {
        "thr" => "THR".into(),
        "mcu" => language.select("the mainboard", "основной платы").into(),
        "closed_loop" => {
            language.select("the closed-loop motor drivers", "драйверов двигателей с обратной связью").into()
        }
        b if b.starts_with("box") && b[3..].parse::<u32>().is_ok() => format!("Box {}", &b[3..]),
        b => b.into(),
    })
}

/// A known installer-owned job message in the selected language. Unknown service text stays untouched.
pub fn job_message(message: &str, language: Language) -> &str {
    if language == Language::Hungarian {
        return super::i18n::text(language, message);
    }
    match (language, message) {
        (
            Language::Russian,
            "This drive mixes Valve Oil releases. Empty its QD_Update folder and extract the USB download to the drive again.",
        ) => "На накопителе смешаны версии. Очистите QD_Update и снова распакуйте загрузку.",
        (
            Language::Chinese,
            "This drive mixes Valve Oil releases. Empty its QD_Update folder and extract the USB download to the drive again.",
        ) => "此驱动器混有多个 Valve Oil 版本。请清空其 QD_Update 文件夹，并将 USB 下载内容重新解压到驱动器。",
        (
            Language::Japanese,
            "This drive mixes Valve Oil releases. Empty its QD_Update folder and extract the USB download to the drive again.",
        ) => "このドライブには複数の Valve Oil リリースが混在しています。QD_Update フォルダーを空にして、USB 用のダウンロードをもう一度ドライブに展開してください。",
        _ => message,
    }
}

/// The printer's text as a sentence: capitalized, ending in a full stop (VO UI's `voSentence`).
pub fn sentence(s: &str) -> String {
    let t = s.trim();
    let mut chars = t.chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut out: String = first.to_uppercase().chain(chars).collect();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

/// Why the USB drive's installer can't start now, as the approved mockup words it; None while it can, or while the
/// drive is still being checked (the card says so itself).
pub fn usb_reason(st: &Status, d: &UsbDrive, language: Language) -> Option<String> {
    match d.state.as_str() {
        "older" => {
            return Some(match &st.release {
                Some(installed) => match language {
                    Language::Hungarian => format!("Régebbi a telepítettnél ({installed})"),
                    Language::English => format!("Older than the installed {installed}"),
                    Language::Russian => format!("Старее установленной версии {installed}"),
                    Language::Chinese => format!("低于已安装的版本 {installed}"),
                    Language::Japanese => format!("インストール済みの {installed} より古い"),
                },
                None => language.select("Older than the installed release", "Старее установленной версии").into(),
            })
        }
        "mixed" => return Some(
            language
                .select(
                    "This drive mixes Valve Oil releases. Empty its QD_Update folder and extract the download again.",
                    "На накопителе смешаны версии. Очистите QD_Update и снова распакуйте загрузку.",
                )
                .into(),
        ),
        _ => {}
    }
    let shown: Vec<&Blocker> = d.start.blocked_by.iter().filter(|b| b.code != "usb_checking").collect();
    if shown.is_empty() {
        return None;
    }
    let texts: Vec<String> = shown
        .iter()
        .map(|b| match (language, b.code.as_str()) {
            (Language::Hungarian, "printing") => "Nyomtatás folyik".to_string(),
            (Language::English, "printing") => "A print is running".to_string(),
            (Language::Russian, "printing") => "Идёт печать".to_string(),
            (Language::Hungarian, "heaters_on") => "Aktív a fűtés".to_string(),
            (Language::English, "heaters_on") => "A heater is on".to_string(),
            (Language::Russian, "heaters_on") => "Включён нагреватель".to_string(),
            (Language::Hungarian, "run_in_progress" | "installer_busy") => "Másik frissítés fut".to_string(),
            (Language::English, "run_in_progress" | "installer_busy") => "Another update is running".to_string(),
            (Language::Russian, "run_in_progress" | "installer_busy") => "Выполняется другое обновление".to_string(),
            (Language::Hungarian, "check_running") => "A Valve Oil frissítést keres".to_string(),
            (Language::English, "check_running") => "Valve Oil is checking for updates".to_string(),
            (Language::Russian, "check_running") => "Valve Oil проверяет обновления".to_string(),
            (Language::Hungarian, "usb_installer_running") => "Az USB-telepítő már fut".to_string(),
            (Language::English, "usb_installer_running") => "The USB installer is already running".to_string(),
            (Language::Russian, "usb_installer_running") => "Установщик с USB-накопителя уже запущен".to_string(),
            (Language::Hungarian, "firmware_update_pending") => {
                "A QIDI frissítése félbeszakadt. Előbb fejezd be a Frissítés most gombbal".into()
            }
            (Language::English, "firmware_update_pending") => {
                "A QIDI firmware update hasn't finished. Finish it with Update now first".into()
            }
            (Language::Russian, "firmware_update_pending") => {
                "Обновление прошивки QIDI не завершено. Сначала завершите его через «Обновить сейчас»".into()
            }
            (Language::Hungarian, "printer_state_unknown") => {
                "A Klipper még nem jelezte, hogy szabad-e a gép".to_string()
            }
            (Language::English, "printer_state_unknown") => {
                "Klipper hasn't said whether the printer is idle".to_string()
            }
            (Language::Russian, "printer_state_unknown") => "Klipper не сообщил, свободен ли принтер".to_string(),
            (Language::Hungarian, "installer_missing") => "Hiányzik a Valve Oil telepítője".to_string(),
            (Language::English, "installer_missing") => "Valve Oil's installer is missing from the printer".to_string(),
            (Language::Russian, "installer_missing") => "На принтере отсутствует установщик Valve Oil".to_string(),
            (Language::Chinese, "printing") => "打印正在进行".to_string(),
            (Language::Japanese, "printing") => "印刷を実行中です".to_string(),
            (Language::Chinese, "heaters_on") => "加热器已开启".to_string(),
            (Language::Japanese, "heaters_on") => "ヒーターがオンです".to_string(),
            (Language::Chinese, "run_in_progress" | "installer_busy") => "另一项更新正在进行".to_string(),
            (Language::Japanese, "run_in_progress" | "installer_busy") => "別のアップデートを実行中です".to_string(),
            (Language::Chinese, "check_running") => "Valve Oil 正在检查更新".to_string(),
            (Language::Japanese, "check_running") => "Valve Oil がアップデートを確認中です".to_string(),
            (Language::Chinese, "usb_installer_running") => "USB 安装程序已在运行".to_string(),
            (Language::Japanese, "usb_installer_running") => "USB インストーラーがすでに実行中です".to_string(),
            (Language::Chinese, "firmware_update_pending") => {
                "QIDI 固件更新尚未完成。请先用“立即更新”完成它".to_string()
            }
            (Language::Japanese, "firmware_update_pending") => {
                "QIDI ファームウェアのアップデートが完了していません。先に「今すぐアップデート」で完了してください"
                    .to_string()
            }
            (Language::Chinese, "printer_state_unknown") => "Klipper 尚未说明打印机是否空闲".to_string(),
            (Language::Japanese, "printer_state_unknown") => {
                "プリンターが待機中かどうか Klipper がまだ報告していません".to_string()
            }
            (Language::Chinese, "installer_missing") => "打印机上缺少 Valve Oil 安装程序".to_string(),
            (Language::Japanese, "installer_missing") => {
                "プリンターに Valve Oil インストーラーがありません".to_string()
            }
            _ => sentence(&b.message).trim_end_matches('.').to_string(),
        })
        .collect();
    let mut seen = Vec::new();
    for t in texts {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    let sep = if matches!(language, Language::Chinese | Language::Japanese) { "。" } else { ". " };
    Some(seen.join(sep))
}

/// Update now's and Check now's reasons in VO UI's words (`updates.blocked`).
pub fn update_blocked_text(blocked_by: &[Blocker], language: Language) -> String {
    let none = language.select("Not available right now.", "Сейчас недоступно.");
    let unknown = match language {
        Language::Chinese => "现在不可用",
        Language::Japanese => "現在は利用できません",
        _ => language.select("Not available now", "Сейчас недоступно"),
    };
    reasons(blocked_by, none, unknown, language, |b| {
        match (language, b.code.as_str()) {
        (Language::Hungarian, "run_in_progress") => Some("A folyamatban lévő frissítés után érhető el."),
        (Language::English, "run_in_progress") => Some("Available once the running update finishes."),
        (Language::Russian, "run_in_progress") => Some("Станет доступно после завершения текущего обновления."),
        (Language::Chinese, "run_in_progress") => Some("正在进行的更新完成后可用。"),
        (Language::Japanese, "run_in_progress") => Some("実行中のアップデートが終わると利用できます。"),
        (Language::Hungarian, "installer_busy") => Some("A Valve Oil frissítést keres vagy telepít. Várd meg a végét."),
        (Language::English, "installer_busy") => {
            Some("Valve Oil is checking for updates or installing. Available once it finishes.")
        }
        (Language::Russian, "installer_busy") => {
            Some("Valve Oil проверяет или устанавливает обновления. Станет доступно после завершения.")
        }
        (Language::Chinese, "installer_busy") => Some("Valve Oil 正在检查更新或安装。完成后可用。"),
        (Language::Japanese, "installer_busy") => Some("Valve Oil がアップデートの確認またはインストール中です。終わると利用できます。"),
        (Language::Hungarian, "check_running") => Some("A Valve Oil frissítést keres. Várd meg a végét."),
        (Language::English, "check_running") => {
            Some("Valve Oil is checking for updates. Available once the check finishes.")
        }
        (Language::Russian, "check_running") => {
            Some("Valve Oil проверяет обновления. Станет доступно после завершения проверки.")
        }
        (Language::Chinese, "check_running") => Some("Valve Oil 正在检查更新。检查完成后可用。"),
        (Language::Japanese, "check_running") => Some("Valve Oil がアップデートを確認中です。確認が終わると利用できます。"),
        (Language::Hungarian, "printing") => Some("Nyomtatás folyik vagy szünetel. Várd meg a végét."),
        (Language::English, "printing") => Some("A print is running or paused. Available once it finishes."),
        (Language::Russian, "printing") => Some("Идёт или приостановлена печать. Станет доступно после её завершения."),
        (Language::Chinese, "printing") => Some("打印正在进行或已暂停。打印完成后可用。"),
        (Language::Japanese, "printing") => Some("印刷を実行中か一時停止中です。印刷が終わると利用できます。"),
        (Language::Hungarian, "heaters_on") => Some("Aktív a fűtés. Az összes fűtés leállítása után érhető el."),
        (Language::English, "heaters_on") => Some("A heater is on. Available once every heater is off."),
        (Language::Russian, "heaters_on") => {
            Some("Включён нагреватель. Станет доступно после выключения всех нагревателей.")
        }
        (Language::Chinese, "heaters_on") => Some("加热器已开启。所有加热器关闭后可用。"),
        (Language::Japanese, "heaters_on") => Some("ヒーターがオンです。すべてのヒーターがオフになると利用できます。"),
        (Language::Hungarian, "printer_state_unknown") => {
            Some("A Klipper még nem jelezte, hogy szabad-e a gép. Várj a készenlétre.")
        }
        (Language::English, "printer_state_unknown") => {
            Some("Klipper hasn't said whether the printer is idle. Available once it's ready.")
        }
        (Language::Russian, "printer_state_unknown") => {
            Some("Klipper не сообщил, свободен ли принтер. Станет доступно после получения состояния.")
        }
        (Language::Chinese, "printer_state_unknown") => Some("Klipper 尚未说明打印机是否空闲。就绪后可用。"),
        (Language::Japanese, "printer_state_unknown") => Some("プリンターが待機中かどうか Klipper がまだ報告していません。準備ができると利用できます。"),
        (Language::Hungarian, "installer_missing") => {
            Some("Hiányzik a telepítő. A Frissítés most gombhoz telepítsd újra a Valve Oilt.")
        }
        (Language::English, "installer_missing") => {
            Some("Valve Oil's installer is missing from the printer. Install Valve Oil again to use Update now.")
        }
        (Language::Russian, "installer_missing") => Some(
            "На принтере отсутствует установщик Valve Oil. Установите Valve Oil заново, чтобы обновлять его отсюда.",
        ),
        (Language::Chinese, "installer_missing") => {
            Some("打印机上缺少 Valve Oil 安装程序。请重新安装 Valve Oil 以使用立即更新。")
        }
        (Language::Japanese, "installer_missing") => {
            Some("プリンターに Valve Oil インストーラーがありません。「今すぐアップデート」を使うには Valve Oil を再インストールしてください。")
        }
        _ => None,
    }
    })
}

/// Uninstall's reasons (`updates.uninstall.blocked`, then Update now's).
pub fn uninstall_blocked_text(blocked_by: &[Blocker], language: Language) -> String {
    let own = |b: &Blocker| match (language, b.code.as_str()) {
        (Language::Hungarian, "firmware_update_pending") => {
            Some("A QIDI frissítése félbeszakadt. Előbb fejezd be a Frissítés most gombbal.")
        }
        (Language::English, "firmware_update_pending") => {
            Some("A QIDI firmware update hasn't finished. Finish it with Update now first.")
        }
        (Language::Russian, "firmware_update_pending") => {
            Some("Обновление прошивки QIDI не завершено. Сначала завершите его через «Обновить сейчас».")
        }
        (Language::Hungarian, "installer_missing") => {
            Some("Hiányzik a Valve Oil telepítője. Távolítsd el SSH-n keresztül.")
        }
        (Language::English, "installer_missing") => {
            Some("Valve Oil's installer is missing from the printer. Uninstall over SSH instead.")
        }
        (Language::Russian, "installer_missing") => {
            Some("На принтере отсутствует установщик Valve Oil. Удалите Valve Oil через SSH.")
        }
        (Language::Chinese, "firmware_update_pending") => Some("QIDI 固件更新尚未完成。请先用“立即更新”完成它。"),
        (Language::Japanese, "firmware_update_pending") => {
            Some("QIDI ファームウェアのアップデートが完了していません。先に「今すぐアップデート」で完了してください。")
        }
        (Language::Chinese, "installer_missing") => Some("打印机上缺少 Valve Oil 安装程序。请改用 SSH 卸载。"),
        (Language::Japanese, "installer_missing") => {
            Some("プリンターに Valve Oil インストーラーがありません。SSH でアンインストールしてください。")
        }
        _ => None,
    };
    if blocked_by.is_empty() {
        return language.select("Not available right now.", "Сейчас недоступно.").into();
    }
    let sep = if matches!(language, Language::Chinese | Language::Japanese) { "" } else { " " };
    blocked_by
        .iter()
        .map(|b| match own(b) {
            Some(t) => t.to_string(),
            None => update_blocked_text(std::slice::from_ref(b), language),
        })
        .collect::<Vec<_>>()
        .join(sep)
}

fn reasons(
    blocked_by: &[Blocker],
    none: &str,
    unknown: &str,
    language: Language,
    worded: impl Fn(&Blocker) -> Option<&'static str>,
) -> String {
    if blocked_by.is_empty() {
        return none.into();
    }
    blocked_by
        .iter()
        .map(|b| match worded(b) {
            Some(t) => t.to_string(),
            None if b.code == "recovery_required" => sentence(&b.message),
            None => match language {
                Language::Chinese => format!("{unknown}：{}。", b.message),
                Language::Japanese => format!("{unknown}：{}。", b.message),
                _ => format!("{unknown}: {}.", b.message),
            },
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A failed request's text: the service's `error`, else its status.
pub fn error_text(status: u16, body: &Value) -> String {
    opt_text(&body["error"]).unwrap_or_else(|| if status == 0 { "No answer".into() } else { format!("{status}") })
}

/// A known installer progress step in the selected language. Unknown service text stays untouched.
pub fn progress_step(step: &str, language: Language) -> String {
    if language == Language::Hungarian {
        for (prefix, label) in [
            ("QIDI firmware ", "QIDI firmware"),
            ("Unpacking QIDI firmware ", "QIDI firmware kibontása"),
            ("Installing QIDI firmware ", "QIDI firmware telepítése"),
            ("Installing Valve Oil for QIDI firmware ", "Valve Oil telepítése ehhez a QIDI firmware-hez"),
            ("Installing Valve Oil ", "Valve Oil telepítése"),
        ] {
            if let Some(target) = step.strip_prefix(prefix) {
                return format!("{label} {target}");
            }
        }
        return super::i18n::text(language, step).into();
    }
    if language == Language::Chinese {
        return match step {
            "Check the printer" => "检查打印机".into(),
            "Back up your configuration" => "备份配置".into(),
            "Macros and Klipper fixes" => "宏与 Klipper 修复".into(),
            "System changes" => "系统更改".into(),
            "Restart Klipper and verify" => "重启 Klipper 并验证".into(),
            "Toolhead and mainboard firmware" => "工具头与主板固件".into(),
            "Finish" => "完成".into(),
            "Remove Valve Oil's configuration" => "移除 Valve Oil 的配置".into(),
            "Restore system changes" => "恢复系统更改".into(),
            "Continuing the firmware update" => "继续固件更新".into(),
            "Checking that the printer is idle" => "检查打印机是否空闲".into(),
            "Downloading the latest Valve Oil release" => "下载最新的 Valve Oil 版本".into(),
            "Installing the latest Valve Oil release" => "安装最新的 Valve Oil 版本".into(),
            "Checking that the printer can be updated" => "检查打印机是否可以更新".into(),
            "Updating the closed-loop motor drivers" => "更新闭环电机驱动".into(),
            "Stopping Klipper, Moonraker, and the touchscreen" => "停止 Klipper、Moonraker 和触摸屏".into(),
            "Updating QIDI's update folder" => "更新 QIDI 的更新文件夹".into(),
            "Updating the board firmware" => "更新板卡固件".into(),
            "Starting the printer again" => "重新启动打印机".into(),
            _ => {
                if let Some(target) = step.strip_prefix("QIDI firmware ") {
                    format!("QIDI 固件 {target}")
                } else if let Some(target) = step.strip_prefix("Unpacking QIDI firmware ") {
                    format!("解压 QIDI 固件 {target}")
                } else if let Some(target) = step.strip_prefix("Installing QIDI firmware ") {
                    format!("安装 QIDI 固件 {target}")
                } else if let Some(target) = step.strip_prefix("Installing Valve Oil for QIDI firmware ") {
                    format!("为 QIDI 固件 {target} 安装 Valve Oil")
                } else if let Some(version) = step.strip_prefix("Installing Valve Oil ") {
                    format!("安装 Valve Oil {version}")
                } else if step.starts_with("QIDI Box ") && step.ends_with(" firmware") {
                    format!("{} 固件", step.trim_end_matches(" firmware"))
                } else {
                    super::i18n::text(language, step).into()
                }
            }
        };
    }
    if language == Language::Japanese {
        return match step {
            "Check the printer" => "プリンターの確認".into(),
            "Back up your configuration" => "設定のバックアップ".into(),
            "Macros and Klipper fixes" => "マクロと Klipper の修正".into(),
            "System changes" => "システムの変更".into(),
            "Restart Klipper and verify" => "Klipper の再起動と確認".into(),
            "Toolhead and mainboard firmware" => "ツールヘッドとメインボードのファームウェア".into(),
            "Finish" => "完了".into(),
            "Remove Valve Oil's configuration" => "Valve Oil の設定を削除".into(),
            "Restore system changes" => "システムの変更を元に戻す".into(),
            "Continuing the firmware update" => "ファームウェアのアップデートを続行".into(),
            "Checking that the printer is idle" => "プリンターが待機中か確認".into(),
            "Downloading the latest Valve Oil release" => "最新の Valve Oil リリースをダウンロード".into(),
            "Installing the latest Valve Oil release" => "最新の Valve Oil リリースをインストール".into(),
            "Checking that the printer can be updated" => "プリンターをアップデートできるか確認".into(),
            "Updating the closed-loop motor drivers" => "クローズドループのモータードライバーをアップデート".into(),
            "Stopping Klipper, Moonraker, and the touchscreen" => "Klipper、Moonraker、タッチスクリーンを停止".into(),
            "Updating QIDI's update folder" => "QIDI のアップデートフォルダーを更新".into(),
            "Updating the board firmware" => "ボードのファームウェアをアップデート".into(),
            "Starting the printer again" => "プリンターを再起動".into(),
            _ => {
                if let Some(target) = step.strip_prefix("QIDI firmware ") {
                    format!("QIDI ファームウェア {target}")
                } else if let Some(target) = step.strip_prefix("Unpacking QIDI firmware ") {
                    format!("QIDI ファームウェア {target} を展開")
                } else if let Some(target) = step.strip_prefix("Installing QIDI firmware ") {
                    format!("QIDI ファームウェア {target} をインストール")
                } else if let Some(target) = step.strip_prefix("Installing Valve Oil for QIDI firmware ") {
                    format!("QIDI ファームウェア {target} 用の Valve Oil をインストール")
                } else if let Some(version) = step.strip_prefix("Installing Valve Oil ") {
                    format!("Valve Oil {version} をインストール")
                } else if step.starts_with("QIDI Box ") && step.ends_with(" firmware") {
                    format!("{} のファームウェア", step.trim_end_matches(" firmware"))
                } else {
                    super::i18n::text(language, step).into()
                }
            }
        };
    }
    if language != Language::Russian {
        return step.into();
    }
    match step {
        "Check the printer" => "Проверка принтера".into(),
        "Back up your configuration" => "Резервная копия настроек".into(),
        "Macros and Klipper fixes" => "Макросы и правки Klipper".into(),
        "System changes" => "Системные изменения".into(),
        "Restart Klipper and verify" => "Перезапуск и проверка Klipper".into(),
        "Toolhead and mainboard firmware" => "Прошивка головки и платы".into(),
        "Finish" => "Завершение".into(),
        "Remove Valve Oil's configuration" => "Удаление настроек Valve Oil".into(),
        "Restore system changes" => "Откат системных изменений".into(),
        "Continuing the firmware update" => "Продолжение обновления прошивки".into(),
        "Checking that the printer is idle" => "Проверка готовности принтера".into(),
        "Downloading the latest Valve Oil release" => "Загрузка последней версии Valve Oil".into(),
        "Installing the latest Valve Oil release" => "Установка последней версии Valve Oil".into(),
        "Checking that the printer can be updated" => "Проверка готовности принтера к обновлению".into(),
        "Updating the closed-loop motor drivers" => "Обновление драйверов двигателей".into(),
        "Stopping Klipper, Moonraker, and the touchscreen" => "Остановка Klipper, Moonraker и экрана".into(),
        "Updating QIDI's update folder" => "Обновление папки обновлений QIDI".into(),
        "Updating the board firmware" => "Обновление прошивки плат".into(),
        "Starting the printer again" => "Повторный запуск принтера".into(),
        _ => {
            if let Some(target) = step.strip_prefix("QIDI firmware ") {
                format!("Прошивка QIDI {target}")
            } else if let Some(target) = step.strip_prefix("Unpacking QIDI firmware ") {
                format!("Распаковка прошивки QIDI {target}")
            } else if let Some(target) = step.strip_prefix("Installing QIDI firmware ") {
                format!("Установка прошивки QIDI {target}")
            } else if let Some(target) = step.strip_prefix("Installing Valve Oil for QIDI firmware ") {
                format!("Установка Valve Oil для прошивки QIDI {target}")
            } else if let Some(version) = step.strip_prefix("Installing Valve Oil ") {
                format!("Установка Valve Oil {version}")
            } else if step.starts_with("QIDI Box ") && step.ends_with(" firmware") {
                format!("Прошивка {}", step.trim_end_matches(" firmware"))
            } else {
                step.into()
            }
        }
    }
}

/// "Updating Valve Oil from 26.11.30.1 to 26.12.06.1" (VO UI's `installTitle`).
pub fn install_title(p: &Progress, language: Language) -> String {
    match (language, &p.from_version, &p.to_version) {
        (Language::Hungarian, Some(f), Some(t)) if f != t => format!("Valve Oil frissítése · {f} → {t}"),
        (Language::English, Some(f), Some(t)) if f != t => format!("Updating Valve Oil from {f} to {t}"),
        (Language::Russian, Some(f), Some(t)) if f != t => format!("Обновление Valve Oil с {f} до {t}"),
        (Language::Chinese, Some(f), Some(t)) if f != t => format!("正在将 Valve Oil 从 {f} 更新到 {t}"),
        (Language::Japanese, Some(f), Some(t)) if f != t => format!("Valve Oil を {f} から {t} にアップデート中"),
        (Language::Hungarian, Some(_), Some(t)) => format!("Valve Oil {t} újratelepítése"),
        (Language::English, Some(_), Some(t)) => format!("Installing Valve Oil {t} again"),
        (Language::Russian, Some(_), Some(t)) => format!("Повторная установка Valve Oil {t}"),
        (Language::Chinese, Some(_), Some(t)) => format!("正在重新安装 Valve Oil {t}"),
        (Language::Japanese, Some(_), Some(t)) => format!("Valve Oil {t} を再インストール中"),
        (Language::Hungarian, Some(_), None) => "Valve Oil újratelepítése".into(),
        (Language::English, Some(_), None) => "Installing Valve Oil again".into(),
        (Language::Russian, Some(_), None) => "Повторная установка Valve Oil".into(),
        (Language::Chinese, Some(_), None) => "正在重新安装 Valve Oil".into(),
        (Language::Japanese, Some(_), None) => "Valve Oil を再インストール中".into(),
        (Language::Hungarian, None, Some(t)) => format!("Valve Oil {t} telepítése"),
        (Language::English, None, Some(t)) => format!("Installing Valve Oil {t}"),
        (Language::Russian, None, Some(t)) => format!("Установка Valve Oil {t}"),
        (Language::Chinese, None, Some(t)) => format!("正在安装 Valve Oil {t}"),
        (Language::Japanese, None, Some(t)) => format!("Valve Oil {t} をインストール中"),
        (Language::Hungarian, None, None) => "Valve Oil telepítése".into(),
        (Language::English, None, None) => "Installing Valve Oil".into(),
        (Language::Russian, None, None) => "Установка Valve Oil".into(),
        (Language::Chinese, None, None) => "正在安装 Valve Oil".into(),
        (Language::Japanese, None, None) => "Valve Oil をインストール中".into(),
    }
}

/// How an install was started (`updates.install.origin`).
pub fn origin_text(origin: Option<&str>, language: Language) -> &'static str {
    match (language, origin) {
        (Language::Hungarian, Some("ssh")) => "SSH-ról indítva",
        (Language::English, Some("ssh")) => "Started over SSH",
        (Language::Russian, Some("ssh")) => "Запущено через SSH",
        (Language::Hungarian, Some("usb")) => "USB-ről indítva",
        (Language::English, Some("usb")) => "Started from a USB drive",
        (Language::Russian, Some("usb")) => "Запущено с USB-накопителя",
        (Language::Hungarian, Some("automatic")) => "Automatikusan indult",
        (Language::English, Some("automatic")) => "Started by automatic updates",
        (Language::Russian, Some("automatic")) => "Запущено автоматическим обновлением",
        (Language::Hungarian, Some("firmware_update")) => "Folytatás a QIDI firmware-frissítés után",
        (Language::English, Some("firmware_update")) => "Continuing after the QIDI firmware update",
        (Language::Russian, Some("firmware_update")) => "Продолжение после обновления прошивки QIDI",
        (Language::Chinese, Some("ssh")) => "通过 SSH 启动",
        (Language::Japanese, Some("ssh")) => "SSH から開始",
        (Language::Chinese, Some("usb")) => "从 USB 驱动器启动",
        (Language::Japanese, Some("usb")) => "USB ドライブから開始",
        (Language::Chinese, Some("automatic")) => "由自动更新启动",
        (Language::Japanese, Some("automatic")) => "自動アップデートで開始",
        (Language::Chinese, Some("firmware_update")) => "在 QIDI 固件更新后继续",
        (Language::Japanese, Some("firmware_update")) => "QIDI ファームウェアのアップデート後に続行",
        (Language::Hungarian, _) => "Valve Oil telepítő",
        (Language::English, _) => "Valve Oil installer",
        (Language::Russian, _) => "Установщик Valve Oil",
        (Language::Chinese, _) => "Valve Oil 安装程序",
        (Language::Japanese, _) => "Valve Oil インストーラー",
    }
}

/// `fmtElapsed`: "4:05" or "1:04:05".
pub fn elapsed(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// An update's result headline (`updates.progress.result`).
pub fn result_title(u: &Update, language: Language) -> String {
    if u.state == "failed" && u.firmware {
        return match language {
            Language::Chinese => "QIDI 固件更新未完成".into(),
            Language::Japanese => "QIDI ファームウェアのアップデートが完了しませんでした".into(),
            _ => language
                .select("The QIDI firmware update didn't finish", "Обновление прошивки QIDI не завершено")
                .into(),
        };
    }
    let what = match (language, u.state.as_str(), u.kind.as_str()) {
        (Language::Hungarian, "succeeded", "automatic") => "Automatikus frissítés kész",
        (Language::English, "succeeded", "automatic") => "The automatic update finished",
        (Language::Russian, "succeeded", "automatic") => "Автоматическое обновление завершено",
        (Language::Chinese, "succeeded", "automatic") => "自动更新已完成",
        (Language::Japanese, "succeeded", "automatic") => "自動アップデートが完了しました",
        (Language::Hungarian, "succeeded", "install") => "A Valve Oil telepítője végzett",
        (Language::English, "succeeded", "install") => "The Valve Oil installer finished",
        (Language::Russian, "succeeded", "install") => "Установщик Valve Oil завершил работу",
        (Language::Chinese, "succeeded", "install") => "Valve Oil 安装程序已完成",
        (Language::Japanese, "succeeded", "install") => "Valve Oil インストーラーが完了しました",
        (Language::Hungarian, "succeeded", _) => "Frissítés kész",
        (Language::English, "succeeded", _) => "The update finished",
        (Language::Russian, "succeeded", _) => "Обновление завершено",
        (Language::Chinese, "succeeded", _) => "更新已完成",
        (Language::Japanese, "succeeded", _) => "アップデートが完了しました",
        (Language::Hungarian, "failed", "automatic") => "Sikertelen automatikus frissítés",
        (Language::English, "failed", "automatic") => "The automatic update failed",
        (Language::Russian, "failed", "automatic") => "Автоматическое обновление завершилось ошибкой",
        (Language::Chinese, "failed", "automatic") => "自动更新失败",
        (Language::Japanese, "failed", "automatic") => "自動アップデートに失敗しました",
        (Language::Hungarian, "failed", "install") => "A Valve Oil telepítő hibát jelzett",
        (Language::English, "failed", "install") => "The Valve Oil installer failed",
        (Language::Russian, "failed", "install") => "Установщик Valve Oil завершился ошибкой",
        (Language::Chinese, "failed", "install") => "Valve Oil 安装程序失败",
        (Language::Japanese, "failed", "install") => "Valve Oil インストーラーが失敗しました",
        (Language::Hungarian, "failed", _) => "Sikertelen frissítés",
        (Language::English, "failed", _) => "The update failed",
        (Language::Russian, "failed", _) => "Обновление завершилось ошибкой",
        (Language::Chinese, "failed", _) => "更新失败",
        (Language::Japanese, "failed", _) => "アップデートに失敗しました",
        (Language::Hungarian, _, "automatic") => "Az automatikus frissítés félbeszakadt",
        (Language::English, _, "automatic") => "The automatic update stopped before it finished",
        (Language::Russian, _, "automatic") => "Автоматическое обновление остановилось до завершения",
        (Language::Chinese, _, "automatic") => "自动更新在完成前已停止",
        (Language::Japanese, _, "automatic") => "自動アップデートは完了前に停止しました",
        (Language::Hungarian, _, "install") => "A Valve Oil telepítése félbeszakadt",
        (Language::English, _, "install") => "The Valve Oil installer stopped before it finished",
        (Language::Russian, _, "install") => "Установщик Valve Oil остановился до завершения",
        (Language::Chinese, _, "install") => "Valve Oil 安装程序在完成前已停止",
        (Language::Japanese, _, "install") => "Valve Oil インストーラーは完了前に停止しました",
        (Language::Hungarian, _, _) => "A frissítés félbeszakadt",
        (Language::English, _, _) => "The update stopped before it finished",
        (Language::Russian, _, _) => "Обновление остановилось до завершения",
        (Language::Chinese, _, _) => "更新在完成前已停止",
        (Language::Japanese, _, _) => "アップデートは完了前に停止しました",
    };
    what.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_usb_drive_reads_as_vo_ui_would_and_says_why_it_cant_start() {
        assert_eq!(parse_usb_drive(&Value::Null), None);
        let v = serde_json::json!({"zip": "QD_MAX4_ValveOil_26.12.11.1.zip", "release": "26.12.11.1",
            "version": "26.12.11.1", "compared": "newer", "state": "ready", "allowed": true, "blocked_by": []});
        let d = parse_usb_drive(&v).unwrap();
        assert!(d.start.allowed && d.compared.as_deref() == Some("newer"));
        let st = Status { release: Some("26.12.10.1".into()), ..Status::default() };
        assert_eq!(usb_reason(&st, &d, Language::English), None);
        let older = UsbDrive { state: "older".into(), ..d.clone() };
        assert_eq!(usb_reason(&st, &older, Language::English).as_deref(), Some("Older than the installed 26.12.10.1"));
        let blocked = |codes: &[&str]| UsbDrive {
            state: "ready".into(),
            start: Allowed {
                allowed: false,
                blocked_by: codes
                    .iter()
                    .map(|c| Blocker { code: c.to_string(), message: format!("{c} here") })
                    .collect(),
            },
            ..d.clone()
        };
        assert_eq!(
            usb_reason(&st, &blocked(&["printing", "heaters_on"]), Language::English).as_deref(),
            Some("A print is running. A heater is on")
        );
        assert_eq!(usb_reason(&st, &blocked(&["usb_checking"]), Language::English), None);
        assert_eq!(
            usb_reason(&st, &blocked(&["recovery_required"]), Language::English).as_deref(),
            Some("Recovery_required here")
        );
        assert_eq!(
            job_message(
                "This drive mixes Valve Oil releases. Empty its QD_Update folder and extract the USB download to the drive again.",
                Language::Russian,
            ),
            "На накопителе смешаны версии. Очистите QD_Update и снова распакуйте загрузку."
        );
        assert_eq!(job_message("Heat", Language::Russian), "Heat", "unknown external text stays raw");
        // A refusal the service gives isn't hidden by an `allowed` that says otherwise.
        let v = serde_json::json!({"zip": "z.zip", "state": "ready", "allowed": true,
            "blocked_by": [{"code": "printing", "message": "a print"}]});
        assert!(!parse_usb_drive(&v).unwrap().start.allowed);
        assert_eq!(
            parse_job(&serde_json::json!({"id": "a", "kind": "usb_install", "state": "failed"})).unwrap().kind,
            "usb_install"
        );
    }
    use serde_json::json;

    fn status(extra: Value) -> Status {
        let mut v = json!({
            "schema": 1,
            "release": {"installed": "26.12.06.1", "channel": "release"},
            "printer": {"name": "QIDI Max 4", "firmware": "01.01.07.02"},
            "auto_update": {"enabled": true, "experimental": false, "window": {"start": 2, "end": 6}},
            "check": {"at": "2026-12-06T10:00:00Z", "result": "ok", "running": false},
            "check_now": {"allowed": true, "blocked_by": [], "last": null},
            "pending": [], "busy": false, "printer_busy": false,
            "update_now": {"allowed": true, "blocked_by": []},
            "uninstall": {"allowed": true, "blocked_by": []},
        });
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        parse(&v).unwrap()
    }

    #[test]
    fn reads_the_status() {
        let s = status(json!({}));
        assert_eq!(s.release.as_deref(), Some("26.12.06.1"));
        assert_eq!(s.window, Some(Window { start: 2, end: 6 }));
        assert_eq!(s.checked_at, Some(1796551200.0));
        assert!(!s.update_now_view().offered);
        assert!(parse(&json!({"schema": 2})).is_none());
    }

    #[test]
    fn installer_progress_translates_only_known_owned_labels() {
        assert_eq!(progress_step("System changes", Language::Russian), "Системные изменения");
        assert_eq!(
            progress_step("Installing QIDI firmware 01.01.07.02", Language::Russian),
            "Установка прошивки QIDI 01.01.07.02"
        );
        assert_eq!(
            progress_step("Installing Valve Oil 26.12.11.1", Language::Russian),
            "Установка Valve Oil 26.12.11.1"
        );
        assert_eq!(progress_step("Unknown status", Language::Russian), "Unknown status");
        assert_eq!(progress_step("System changes", Language::English), "System changes");
        assert_eq!(progress_step("System changes", Language::Chinese), "系统更改");
        assert_eq!(
            progress_step("Installing QIDI firmware 01.01.07.02", Language::Chinese),
            "安装 QIDI 固件 01.01.07.02"
        );
        assert_eq!(progress_step("Unknown status", Language::Chinese), "Unknown status");
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse_time("2026-12-06T10:00:00+00:00"), Some(1796551200.0));
        assert_eq!(parse_time("2026-12-06T11:00:00.5+01:00"), Some(1796551200.5));
    }

    #[test]
    fn update_now_continues_a_failed_firmware_update() {
        let s = status(json!({
            "run": {"id": "r1", "kind": "update_now", "state": "failed", "step": "soc", "step_label": "QIDI firmware", "started_at": "2026-12-06T09:00:00Z"},
        }));
        let view = s.update_now_view();
        assert!(view.offered);
        assert_eq!(view.action, UpdateAction::Continue);
        assert!(s.confirm_text(Language::English).1);
    }

    #[test]
    fn blockers_are_worded_as_vo_ui_words_them() {
        let s = status(json!({
            "pending": [{"kind": "release", "version": "26.12.07.1", "current": "26.12.06.1"}],
            "update_now": {"allowed": false, "blocked_by": [{"code": "printing", "message": "a print is running"}, {"code": "odd", "message": "something"}]},
        }));
        let view = s.update_now_view();
        assert!(view.offered && !view.allowed);
        assert_eq!(
            update_blocked_text(&view.blocked_by, Language::English),
            "A print is running or paused. Available once it finishes. Not available now: something."
        );
        assert_eq!(
            s.waiting_lines(Language::English),
            vec!["Valve Oil 26.12.07.1 (this printer has 26.12.06.1)".to_string()]
        );
        assert_eq!(
            s.waiting_lines(Language::Chinese),
            vec!["Valve Oil 26.12.07.1（此打印机为 26.12.06.1）".to_string()]
        );
        assert_eq!(
            update_blocked_text(&[Blocker { code: "printing".into(), message: "a print".into() }], Language::Chinese),
            "打印正在进行或已暂停。打印完成后可用。"
        );
    }

    #[test]
    fn the_vo_screen_started_again_is_not_an_update() {
        // Starting the VO screen again holds the installer's lock for a moment, so the service says it's busy.
        let s = status(json!({
            "busy": true,
            "job": {"id": "j", "kind": "screen", "state": "running"},
        }));
        assert!(!s.busy);
        assert_eq!(s.job.unwrap().kind, "screen");
    }
}
