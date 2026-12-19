//! The screens. [`build`] turns the state and what the operator is looking at ([`View`]) into a frame; touches on it
//! come back as [`Action`]s, which the app carries out.
//!
//! To add a screen: give it a [`Tab`] or a [`Dialog`], a module with a `draw(ui, state, look, view)` that lays out in
//! [`frame::CONTENT`] with the widgets in [`crate::ui::widgets`], the [`Action`]s its controls send, and a case in
//! [`build`]. The commands an action sends live in [`crate::app`], next to the Moonraker calls VO UI makes for them.

pub mod bed_screws;
pub mod calibration;
pub mod control;
pub mod dry;
pub mod files;
pub mod frame;
pub mod home;
pub mod klipper;
pub mod preheat;
pub mod print_flow;
pub mod print_setup;
pub mod printing;
pub mod probe_notice;
pub mod qbox;
pub mod saver;
pub(crate) mod scroll;
pub mod settings;
pub mod standby;

use crate::data::format;
use crate::data::job::{Job, JobState};
use crate::data::printer::Klippy;
use crate::data::state::{Identity, State};
use crate::gfx::color::{Color, Theme};
use crate::gfx::geom::Rect;
use crate::gfx::image::{image_id, Image};
use crate::gfx::text::Fonts;
use crate::ui::frame::{Frame, Ui};
use crate::ui::widgets::{self, ButtonKind, Label};
use std::rc::Rc;

/// The rail's screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tab {
    #[default]
    Home,
    Files,
    Box,
    Control,
    Settings,
}

/// A question over the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// Stop, when Fluidd's "Confirm emergency stop" is on.
    Estop,
    /// Cancel the print.
    Cancel,
    /// Ask before moving the printer or resetting its print Z offset.
    Calibration(calibration::Step),
    /// Ask before Bed screws moves the printer.
    BedScrews(bed_screws::Ask),
    /// Resume the print a power cut or a Klipper stop interrupted.
    ResumePrint,
    /// Discard that print, so it isn't offered again.
    DiscardPrint,
    /// Dry's Start: the bed must be empty.
    DryBed,
}

/// What the operator is looking at.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct View {
    pub tab: Tab,
    pub dialog: Option<Dialog>,
    pub files: files::FilesView,
    /// The print setup, over Files, for the file in it.
    pub setup: Option<print_setup::Setup>,
    /// The print's pages, what's over them, and Tune's values on their way.
    pub print: print_flow::PrintView,
    /// The Box tab's Box, slot, and page.
    pub qbox: qbox::BoxView,
    pub control: control::ControlView,
    /// Preheat, over Home.
    pub preheat: Option<preheat::Preheat>,
    /// Dry, over Home.
    pub dry: Option<dry::Dry>,
    /// Settings' tab, the keyboard, and its questions.
    pub settings: settings::Local,
    /// The standby screen is up.
    pub standby: bool,
    /// A message at the top of the content area for a few seconds, as VO UI's toasts.
    pub toast: Option<crate::ui::toast::Toast>,
    /// The probe Z offset notice's acknowledgement, while the notice shows.
    pub probe_notice: probe_notice::Ack,
}

/// What a touch asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Tab(Tab),
    /// Stop: an emergency stop, after asking when the operator wants to be asked.
    Stop,
    /// The emergency stop confirmed.
    StopNow,
    /// Close the dialog.
    Dismiss,
    /// Close the toast.
    DismissToast,
    Pause,
    Resume,
    /// Ask whether to cancel the print.
    Cancel,
    /// Cancel confirmed.
    CancelNow,
    Tune,
    /// Print this file again (opens the print setup).
    PrintAgain(String),
    /// A Box slot's Load, Unload, or Eject from Home's Loaded card; the Box tab then shows the slot, where the Box's
    /// progress is.
    Slot(qbox::BoxAction),
    /// Control on one of its tabs (Home's fans strip opens Fans).
    ControlTab(control::Sub),
    /// On Preheat.
    Preheat(preheat::Act),
    /// On Dry, and Home's Stop while the bed dries.
    Dry(dry::Act),
    /// The heaters' chart.
    Temps,
    /// Files and the print setup.
    Files(files::FilesAction),
    /// On the print's screens (Tune, Objects, the start, a runout, a finished print, the heaters' chart).
    Print(print_flow::PrintAction),
    /// On the Box tab.
    Box(qbox::BoxAction),
    /// A touch on Control.
    Control(control::Act),
    /// A touch on the guided full-calibration page.
    Calibration(calibration::Act),
    /// A touch on Settings → Calibration → Bed screws.
    BedScrews(bed_screws::Act),
    /// Klipper stopped's restarts.
    Klipper(klipper::Act),
    /// Something in Settings.
    Settings(settings::Act),
    /// On the probe Z offset notice, over every screen.
    ProbeNotice(probe_notice::Act),
    /// Home's resume of an interrupted print.
    PowerLoss(home::PowerLossAct),
}

/// The theme and the rail's logo for the printer's identity. Rebuilt when the identity changes.
pub struct Look {
    pub theme: Theme,
    pub logo: Option<Rc<Image>>,
    /// The printer's icon at 34 by 34, or the oil can at 18 by 32, for Settings and standby.
    pub mark: Option<Rc<Image>>,
    /// The printer's icon, or the oil can, at 56 by 56, for the Logo screensaver.
    pub big_mark: Option<Rc<Image>>,
}

static FAVICON: &str = include_str!("../../../../../ui/public/favicon.svg");

impl Look {
    pub fn new(identity: &Identity) -> Look {
        let theme = Theme::dark(identity.accent);
        // The printer's icon at 40 by 40 when VO UI has one, as VO UI's logo shows it; else Valve Oil's oil can at
        // 22 by 40 in the accent color, as `tintedFavicon` colors it.
        let can = || match identity.accent {
            Some(_) => FAVICON.replace("#F2B05A", &hex(theme.accent)).replace("#E39A3E", &hex(theme.accent_2)),
            None => FAVICON.to_string(),
        };
        // (own icon size, oil can size).
        let draw = |own: (u32, u32), oil: (u32, u32)| {
            let found = identity
                .icon
                .as_deref()
                .and_then(|svg| crate::gfx::svg::render(svg, own.0, own.1).map(|p| (svg.to_string(), p)));
            let (svg, pixmap) = match found {
                Some(found) => found,
                None => {
                    let svg = can();
                    let pixmap = crate::gfx::svg::render(&svg, oil.0, oil.1)?;
                    (svg, pixmap)
                }
            };
            Some(Rc::new(Image::from_pixmap(&pixmap, image_id(&(svg, own, oil)))))
        };
        let logo = draw((40, 40), (22, 40));
        let mark = draw((34, 34), (18, 32));
        let big_mark = draw((56, 56), (56, 56));
        Look { theme, logo, mark, big_mark }
    }
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// The top bar's status line: VO UI's status pill, with the print's progress and finish time while printing.
pub fn status_line(s: &State) -> String {
    let p = &s.printer;
    if !s.connected {
        return if p.klippy == Klippy::Unknown {
            crate::data::i18n::text(s.language(), "Loading…").into()
        } else {
            crate::data::i18n::text(s.language(), "Offline").into()
        };
    }
    match p.klippy {
        Klippy::Ready => {}
        Klippy::Unknown => return crate::data::i18n::text(s.language(), "Loading…").into(),
        Klippy::Startup => return crate::data::i18n::text(s.language(), "Klipper startup").into(),
        Klippy::Error => return crate::data::i18n::text(s.language(), "Klipper error").into(),
        Klippy::Shutdown => return crate::data::i18n::text(s.language(), "Klipper shutdown").into(),
        Klippy::Disconnected => return crate::data::i18n::text(s.language(), "Klipper disconnected").into(),
    }
    let job = Job::read(p);
    let pct = (job.progress() * 100.0).floor();
    match job.state {
        JobState::Printing if p.status.contains_key("vo_start_stages") => {
            let stages = crate::data::start_stages::read(p).unwrap_or_default();
            match stages.iter().find(|st| st.state == crate::data::start_stages::StageState::Now) {
                Some(now) => match s.language() {
                    crate::data::i18n::Language::Hungarian => {
                        format!("Indítás · {}", now.label(s.language()).to_lowercase())
                    }
                    crate::data::i18n::Language::English => {
                        format!("Starting · {}", now.label(s.language()).to_lowercase())
                    }
                    crate::data::i18n::Language::Russian => {
                        format!("Запуск · {}", now.label(s.language()).to_lowercase())
                    }
                    crate::data::i18n::Language::Chinese => {
                        format!("启动中 · {}", now.label(s.language()).to_lowercase())
                    }
                    crate::data::i18n::Language::Japanese => {
                        format!("開始中 · {}", now.label(s.language()).to_lowercase())
                    }
                },
                None if !stages.is_empty() => crate::data::i18n::text(s.language(), "Starting").into(),
                None => printing_line(s, &job, pct),
            }
        }
        JobState::Printing => printing_line(s, &job, pct),
        JobState::Paused if p.get("vo_pause_timeout", "resuming").as_bool() == Some(true) => {
            // VO UI's job card: heating the nozzle back up, then purging and wiping.
            let target = p.num("extruder", "target").unwrap_or(0.0);
            let temp = p.num("extruder", "temperature").unwrap_or(0.0);
            match (s.language(), target > 0.0 && temp < target - 2.0) {
                (crate::data::i18n::Language::Hungarian, true) => {
                    format!("Folytatás · fúvóka fűtése {target:.0}°-ra")
                }
                (crate::data::i18n::Language::English, true) => {
                    format!("Resuming · heating the nozzle to {target:.0}°")
                }
                (crate::data::i18n::Language::Hungarian, false) => "Folytatás · fúvóka öblítése és törlése".into(),
                (crate::data::i18n::Language::English, false) => "Resuming · purging and wiping the nozzle".into(),
                (crate::data::i18n::Language::Russian, true) => {
                    format!("Продолжение · нагрев сопла до {target:.0}°")
                }
                (crate::data::i18n::Language::Russian, false) => "Продолжение · продувка и очистка сопла".into(),
                (crate::data::i18n::Language::Chinese, true) => {
                    format!("继续中 · 喷嘴加热至 {target:.0}°")
                }
                (crate::data::i18n::Language::Japanese, true) => {
                    format!("再開中 · ノズルを {target:.0}° に加熱")
                }
                (crate::data::i18n::Language::Chinese, false) => "继续中 · 排料并擦拭喷嘴".into(),
                (crate::data::i18n::Language::Japanese, false) => "再開中 · パージとノズルの拭き取り".into(),
            }
        }
        JobState::Paused => match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Szünet · {pct}%"),
            crate::data::i18n::Language::English => format!("Paused · {pct}%"),
            crate::data::i18n::Language::Russian => format!("Пауза · {pct}%"),
            crate::data::i18n::Language::Chinese => format!("已暂停 · {pct}%"),
            crate::data::i18n::Language::Japanese => format!("一時停止中 · {pct}%"),
        },
        _ if !p.get("box_extras", "box_button_state").is_null()
            && p.get("box_extras", "box_button_state").as_bool() != Some(false)
            && p.get("box_extras", "box_button_state").as_u64() != Some(0) =>
        {
            crate::data::i18n::text(s.language(), "Box busy").into()
        }
        _ => crate::data::i18n::text(s.language(), "Ready").into(),
    }
}

/// "Printing · 47% · done at 17:03".
fn printing_line(s: &State, job: &Job, pct: f64) -> String {
    match job.state {
        JobState::Printing => match job.remaining(s.meta.get(&job.filename)) {
            Some(left) => match s.language() {
                crate::data::i18n::Language::Hungarian => {
                    format!("Nyomtatás · {pct}% · vége {}", format::clock(s.now + left, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::English => {
                    format!("Printing · {pct}% · done at {}", format::clock(s.now + left, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::Russian => {
                    format!("Печать · {pct}% · до {}", format::clock(s.now + left, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::Chinese => {
                    format!("打印中 · {pct}% · 预计 {} 完成", format::clock(s.now + left, s.twelve_hour, s.language()))
                }
                crate::data::i18n::Language::Japanese => {
                    format!("印刷中 · {pct}% · {} に完了予定", format::clock(s.now + left, s.twelve_hour, s.language()))
                }
            },
            None => match s.language() {
                crate::data::i18n::Language::Hungarian => format!("Nyomtatás · {pct}%"),
                crate::data::i18n::Language::English => format!("Printing · {pct}%"),
                crate::data::i18n::Language::Russian => format!("Печать · {pct}%"),
                crate::data::i18n::Language::Chinese => format!("打印中 · {pct}%"),
                crate::data::i18n::Language::Japanese => format!("印刷中 · {pct}%"),
            },
        },
        _ => match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Nyomtatás · {pct}%"),
            crate::data::i18n::Language::English => format!("Printing · {pct}%"),
            crate::data::i18n::Language::Russian => format!("Печать · {pct}%"),
            crate::data::i18n::Language::Chinese => format!("打印中 · {pct}%"),
            crate::data::i18n::Language::Japanese => format!("印刷中 · {pct}%"),
        },
    }
}

/// The power-loss resume's safety check under its question, VO UI's `home.power_loss.resume_body` without its first
/// sentence.
pub const RESUME_CHECK: &str = "Check that the part is still on the bed and nothing is in the way of the toolhead.";

/// The frame for the state and view.
pub fn build(s: &State, look: &Look, view: &View, fonts: &Fonts, pressed: Option<Action>) -> Frame<Action> {
    build_in(Ui::new(fonts, &look.theme, pressed).language(s.system.prefs.language), s, look, view)
}

/// [`build`], recorded into `ui`, such as one reusing the last frame's lists ([`Ui::reusing`]).
pub fn build_in(mut ui: Ui<Action>, s: &State, look: &Look, view: &View) -> Frame<Action> {
    if view.standby {
        saver::draw(&mut ui, s, look);
        return ui.finish();
    }
    let job = Job::read(&s.printer);
    let printing = job.state.active() && s.printer.klippy == Klippy::Ready;
    let setup = view.setup.as_ref().filter(|_| view.tab == Tab::Files);
    let back = match view.tab {
        Tab::Files => setup.map(|p| (format::display_name(&p.filename), Action::Files(files::FilesAction::Back))),
        Tab::Box => qbox::title(&view.qbox, s.language()).map(|t| (t, Action::Box(qbox::BoxAction::Back))),
        Tab::Home if !printing => match (&view.preheat, &view.dry) {
            (Some(_), _) => {
                Some((crate::data::i18n::text(s.language(), "Preheat").into(), Action::Preheat(preheat::Act::Back)))
            }
            (None, Some(d)) if dry::shows(s, d) => {
                Some((crate::data::i18n::text(s.language(), "Dry filament").into(), Action::Dry(dry::Act::Back)))
            }
            _ => None,
        },
        Tab::Control if view.control.light_picker => Some((
            crate::data::i18n::text(s.language(), "RGB effect").into(),
            Action::Control(control::Act::RgbPicker(false)),
        )),
        _ => None,
    };
    let home = view.tab == Tab::Home;
    let files_tab = view.tab == Tab::Files;
    // Worked out once a frame: the bar, the page, and the start stages' memory each need it.
    let flow = print_flow::screen(s, &view.print, &job);
    let bar = home.then(|| print_flow::bar_for(s, &job, flow.as_ref())).flatten().unwrap_or_else(|| {
        let own_title = view.tab == Tab::Settings || (files_tab && setup.is_none());
        // The status line shows only under the printer's name, never beside a back button, Control's tabs, or a
        // page's own title.
        let shows_status = back.is_none() && view.tab != Tab::Control && !own_title;
        frame::Bar {
            status: if shows_status { status_line(s) } else { String::new() },
            progress: printing.then(|| job.progress()),
            back,
            own_title,
            ..frame::Bar::default()
        }
    });
    if view.tab == Tab::Settings && view.settings.scrolling_rows_visible() {
        match view.settings.pane {
            settings::Pane::Printer => {
                settings::printer::draw(&mut ui, s, view.settings.pane_scroll, view.settings.quiet_hours)
            }
            _ => settings::screen::draw(&mut ui, s, look, &view.settings),
        }
    }
    // Scrolling rows stay below the frame; keypads, questions and settings titles stay above it. The Box filament
    // page's strips scroll sideways under the rail, so it goes under the frame too, with its tag card over it.
    let box_under = view.tab == Tab::Box && qbox::under_frame(&view.qbox) && !klipper::shown(s);
    if box_under {
        qbox::draw(&mut ui, s, &view.qbox);
    }
    let title = if files_tab { frame::title_area(&ui, s) } else { frame::frame(&mut ui, s, look, view, &bar) };
    match view.tab {
        Tab::Settings => settings::draw(&mut ui, s, &view.settings, title),
        _ if klipper::shown(s) => klipper::draw(&mut ui, s),
        Tab::Home if print_flow::draw_screen(&mut ui, s, &view.print, &job, flow.as_ref()) => {}
        Tab::Home if printing => printing::draw(&mut ui, s, &job, &view.print),
        Tab::Home => match (&view.preheat, &view.dry) {
            (Some(p), _) => preheat::draw(&mut ui, s, p),
            (None, Some(d)) if dry::shows(s, d) => dry::draw(&mut ui, s, d),
            _ => home::draw(&mut ui, s),
        },
        Tab::Files => match setup {
            Some(p) => print_setup::draw(&mut ui, s, p),
            None => files::draw(&mut ui, s, &view.files),
        },
        Tab::Box if box_under => qbox::over(&mut ui, s, &view.qbox),
        Tab::Box => {
            qbox::draw(&mut ui, s, &view.qbox);
            qbox::over(&mut ui, s, &view.qbox);
        }
        Tab::Control => control::draw(&mut ui, s, &view.control),
    }
    if files_tab {
        let area = frame::frame(&mut ui, s, look, view, &bar);
        match setup {
            Some(p) => print_setup::over(&mut ui, s, p),
            None => {
                if !klipper::shown(s) {
                    files::title(&mut ui, s, &view.files, area);
                }
                files::over(&mut ui, &view.files)
            }
        }
    }
    if !matches!(flow, Some(print_flow::Screen::Start(_))) {
        print_flow::start::forget();
    }
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    match view.dialog {
        Some(Dialog::Estop) => {
            let (question, keep, stop) =
                (ui.tr("Stop the printer now?"), ui.tr("Keep going"), crate::data::i18n::estop(ui.locale()));
            widgets::confirm(
                &mut ui,
                screen,
                question,
                Label::new(keep, 16.0),
                (Label::new(stop, 16.0).icon(crate::gfx::icons::Icon::OctagonX, 20.0), ButtonKind::Danger),
                Action::Dismiss,
                Action::StopNow,
            )
        }
        Some(Dialog::Cancel) => {
            let (question, keep, cancel) = (ui.tr("Cancel this print?"), ui.tr("Keep printing"), ui.tr("Cancel print"));
            widgets::confirm(
                &mut ui,
                screen,
                question,
                Label::new(keep, 16.0),
                (Label::new(cancel, 16.0).icon(crate::gfx::icons::Icon::X, 20.0), ButtonKind::Danger),
                Action::Dismiss,
                Action::CancelNow,
            )
        }
        Some(Dialog::Calibration(step)) => {
            let (question, detail) = calibration::question(step);
            let (question, detail, back, start) = (ui.tr(question), ui.tr(detail), ui.tr("Back"), ui.tr("Start"));
            widgets::confirm_body(
                &mut ui,
                screen,
                question,
                detail,
                Label::new(back, 16.0),
                (Label::new(start, 16.0), ButtonKind::Primary),
                Action::Dismiss,
                Action::Calibration(calibration::Act::ConfirmRun),
            )
        }
        Some(Dialog::BedScrews(ask)) => {
            let (question, detail) = bed_screws::question(s, ask);
            let (question, detail, back, start) = (ui.tr(question), ui.tr(detail), ui.tr("Back"), ui.tr("Start"));
            let confirm = match ask {
                bed_screws::Ask::Check => bed_screws::Act::ConfirmCheck,
            };
            widgets::confirm_body(
                &mut ui,
                screen,
                question,
                detail,
                Label::new(back, 16.0),
                (Label::new(start, 16.0), ButtonKind::Primary),
                Action::Dismiss,
                Action::BedScrews(confirm),
            )
        }
        // VO UI's confirmations for the power-loss resume; Resume keeps VO UI's safety check.
        Some(Dialog::ResumePrint) => {
            let (question, back, resume) = (ui.tr("Resume this print?"), ui.tr("Back"), ui.tr("Resume print"));
            let check = ui.tr(RESUME_CHECK);
            // The icon goes when the label wouldn't keep 16 px each side in its half of the card (`width` holds 12 of
            // them), as in Russian.
            let iconed = Label::new(resume, 16.0).icon(crate::gfx::icons::Icon::Play, 20.0);
            let half = (440.0 - 40.0 - 12.0) / 2.0;
            let resume_label = if iconed.width(&ui) + 8.0 <= half { iconed } else { Label::new(resume, 16.0) };
            widgets::confirm_body(
                &mut ui,
                screen,
                question,
                check,
                Label::new(back, 16.0),
                (resume_label, ButtonKind::Primary),
                Action::Dismiss,
                Action::PowerLoss(home::PowerLossAct::Resume),
            )
        }
        Some(Dialog::DiscardPrint) => {
            let (question, back, discard) = (ui.tr("Discard this print?"), ui.tr("Back"), ui.tr("Discard"));
            widgets::confirm(
                &mut ui,
                screen,
                question,
                Label::new(back, 16.0),
                (Label::new(discard, 16.0).icon(crate::gfx::icons::Icon::X, 20.0), ButtonKind::Danger),
                Action::Dismiss,
                Action::PowerLoss(home::PowerLossAct::Discard),
            )
        }
        Some(Dialog::DryBed) => {
            let (question, back) = (ui.tr("Make sure the bed is empty."), ui.tr("Back"));
            let start = ui.locale().select("Start", "Начать");
            widgets::confirm(
                &mut ui,
                screen,
                question,
                Label::new(back, 16.0),
                (Label::new(start, 16.0), ButtonKind::Primary),
                Action::Dismiss,
                Action::Dry(dry::Act::Confirm),
            )
        }
        None => {}
    }
    if home && view.dialog.is_none() {
        print_flow::overlay(&mut ui, s, &view.print);
    }
    if let Some(toast) = &view.toast {
        // Over everything but the rail and the top bar, as VO UI's toasts are over its dialogs.
        let area = Rect::new(frame::RAIL, frame::BAR, 800.0 - frame::RAIL, 480.0 - frame::BAR);
        crate::ui::toast::toast(&mut ui, area, toast, Action::DismissToast);
    }
    // Over everything, the frame and toasts too, until Klipper says it was acknowledged.
    if let Some(notice) = probe_notice::shown(s) {
        probe_notice::draw(&mut ui, &notice, &view.probe_notice);
    }
    ui.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_lines() {
        let mut s = State { connected: true, ..State::default() };
        s.printer.merge(&json!({"webhooks": {"state": "ready"}, "print_stats": {"state": "standby"}}));
        assert_eq!(status_line(&s), "Ready");
        s.printer.merge(&json!({"print_stats": {"state": "printing", "print_duration": 10.0}, "virtual_sdcard": {"progress": 0.475}}));
        assert_eq!(status_line(&s), "Printing · 47%");
        s.printer.merge(&json!({"print_stats": {"state": "paused"}}));
        assert_eq!(status_line(&s), "Paused · 47%");
        s.printer.merge(&json!({"webhooks": {"state": "shutdown"}}));
        assert_eq!(status_line(&s), "Klipper shutdown");
        s.connected = false;
        assert_eq!(status_line(&s), "Offline");
    }

    #[test]
    fn printers_icon_replaces_the_oil_can() {
        let plain = Look::new(&Identity::default());
        let logo = plain.logo.as_ref().unwrap();
        assert_eq!((logo.width, logo.height), (22, 40));
        let own = Look::new(&Identity { icon: Some(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#30a6a6"/></svg>"##.into()), ..Identity::default() });
        let logo = own.logo.as_ref().unwrap();
        assert_eq!((logo.width, logo.height), (40, 40));
        let tinted = Look::new(&Identity { accent: Some(Color::hex(0x30a6a6)), ..Identity::default() });
        assert_ne!(tinted.logo.as_ref().unwrap().id, plain.logo.as_ref().unwrap().id);
        assert_eq!(tinted.theme.accent, Color::hex(0x30a6a6));
    }
}
