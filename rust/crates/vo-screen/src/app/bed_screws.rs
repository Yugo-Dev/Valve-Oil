//! The app's side of Settings → Calibration → Bed screws (`screens::bed_screws`): the check's commands in turn, Klipper's
//! by-hand helper, and opening the page when that helper starts from anywhere.

use super::{App, Req};
use crate::data::commands::Call;
use crate::screens::bed_screws::{self, Act, Ask};
use crate::screens::settings::Pane;
use crate::screens::{Action, Dialog, Tab};

impl App {
    pub(super) fn bed_screws_act(&mut self, act: Act) {
        self.dirty = true;
        let view = &mut self.view.settings.bed_screws;
        match act {
            Act::Open if bed_screws::available(&self.state) => view.open = true,
            Act::Open => {}
            // Only a check that homes asks first; on a homed printer it just probes the screws again.
            Act::Check
                if !view.busy()
                    && bed_screws::blocked(&self.state).is_none()
                    && bed_screws::check_homes(&self.state) =>
            {
                self.view.dialog = Some(Dialog::BedScrews(Ask::Check));
            }
            Act::Check | Act::ConfirmCheck => {
                if act == Act::ConfirmCheck {
                    self.view.dialog = None;
                }
                if let Some(call) = bed_screws::check(&self.state, view) {
                    let id = view.command_id;
                    self.request(call.method, call.params, Req::BedScrews(id));
                }
            }
            // Klipper's helper takes these only while it waits at a screw.
            Act::Accept | Act::Adjusted | Act::Abort if bed_screws::helper_active(&self.state) => {
                let command = match act {
                    Act::Accept => "ACCEPT",
                    Act::Adjusted => "ADJUSTED",
                    _ => "ABORT",
                };
                let call = Call::gcode(command.into());
                self.request(call.method, call.params, Req::Action);
            }
            Act::Accept | Act::Adjusted | Act::Abort => {}
        }
    }

    /// Moonraker answered the page's command: the next one goes under the same id.
    pub(super) fn bed_screws_answered(&mut self, id: u64, refused: Option<&str>) {
        let view = &mut self.view.settings.bed_screws;
        if id != view.command_id {
            return;
        }
        self.dirty = true;
        if let Some(message) = refused {
            self.note(format_args!("bed screws refused: {message}"));
            bed_screws::failed(&mut self.view.settings.bed_screws, message);
            return;
        }
        if let Some(call) = bed_screws::completed(&self.state, view) {
            self.request(call.method, call.params, Req::BedScrews(id));
        }
    }

    /// After each status: Klipper's by-hand helper starting anywhere opens the page, once each time it starts.
    pub(super) fn bed_screws_status(&mut self) {
        let active = bed_screws::helper_active(&self.state);
        let view = &mut self.view.settings.bed_screws;
        if active == view.helper_seen {
            return;
        }
        view.helper_seen = active;
        self.dirty = true;
        if !active {
            return;
        }
        view.open = true;
        let settings = &mut self.view.settings;
        settings.pane = Pane::Calibration;
        settings.edit = None;
        settings.ask = None;
        settings.picker = false;
        settings.time_zone = None;
        settings.timelapse = None;
        settings.choose = None;
        settings.mesh_keypad = None;
        self.view.dialog = None;
        if self.view.tab != Tab::Settings {
            self.act(Action::Tab(Tab::Settings));
        }
    }

    /// Klipper's helper waits for the operator, or the page's own command runs: the screen stays awake for it.
    pub(super) fn bed_screws_awake(&self) -> bool {
        bed_screws::helper_active(&self.state) || self.view.settings.bed_screws.busy()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;
    use serde_json::json;
    use std::time::Instant;

    fn ready(app: &mut App) {
        app.state.connected = true;
        app.state.commands = vec![bed_screws::CHECK.into(), "Z_TILT_ADJUST".into()];
        app.state.printer.objects.extend(
            ["webhooks", "print_stats", "toolhead", "idle_timeout", "z_tilt", bed_screws::TILT, bed_screws::HELPER]
                .map(String::from),
        );
        let cfg =
            json!({"screw1": [30.0, 30.0], "screw2": [345.0, 30.0], "screw3": [345.0, 345.0], "screw4": [30.0, 345.0]});
        app.state.printer.set_settings(&json!({bed_screws::TILT: cfg, bed_screws::HELPER: cfg}));
        app.notify(
            "notify_status_update",
            json!([{"webhooks": {"state": "ready"}, "print_stats": {"state": "standby"}, "toolhead": {"homed_axes": ""}, "idle_timeout": {"state": "Ready"}}]),
        );
        app.draw(Instant::now());
    }

    fn sent(app: &App) -> usize {
        app.pending.values().filter(|r| matches!(r, Req::BedScrews(_))).count()
    }

    #[test]
    fn the_check_runs_its_commands_in_turn() {
        let mut app = app();
        ready(&mut app);
        app.act(Action::BedScrews(Act::Open));
        app.act(Action::BedScrews(Act::Check));
        assert_eq!(app.view.dialog, Some(Dialog::BedScrews(Ask::Check)));
        app.act(Action::BedScrews(Act::ConfirmCheck));
        assert_eq!(app.view.dialog, None);
        assert_eq!(sent(&app), 1);
        let id = app.view.settings.bed_screws.command_id;
        app.bed_screws_answered(id, None);
        app.bed_screws_answered(id, None);
        assert!(app.view.settings.bed_screws.probing());
        app.bed_screws_answered(id, Some("Probe triggered prior to movement"));
        assert_eq!(
            app.view.settings.bed_screws.phase,
            bed_screws::Phase::Failed("Probe triggered prior to movement".into())
        );
        // A late answer to an older run moves nothing on.
        app.act(Action::BedScrews(Act::ConfirmCheck));
        app.bed_screws_answered(id, None);
        assert_eq!(
            app.view.settings.bed_screws.phase,
            bed_screws::Phase::Running { stage: bed_screws::Stage::Homing, first: bed_screws::Stage::Homing }
        );
    }

    #[test]
    fn a_homed_and_tilted_printer_checks_again_without_asking_or_homing() {
        let mut app = app();
        ready(&mut app);
        app.notify("notify_status_update", json!([{"toolhead": {"homed_axes": "xyz"}, "z_tilt": {"applied": true}}]));
        app.act(Action::BedScrews(Act::Open));
        app.act(Action::BedScrews(Act::Check));
        assert_eq!(app.view.dialog, None);
        assert_eq!(sent(&app), 1);
        assert_eq!(
            app.view.settings.bed_screws.phase,
            bed_screws::Phase::Running { stage: bed_screws::Stage::Probing, first: bed_screws::Stage::Probing }
        );
    }

    #[test]
    fn the_by_hand_helper_opens_the_page_once_when_it_starts() {
        let mut app = app();
        ready(&mut app);
        app.view.tab = Tab::Files;
        app.notify("notify_status_update", json!([{bed_screws::HELPER: {"is_active": true, "state": "adjust", "current_screw": 0, "accepted_screws": 0}}]));
        assert_eq!(app.view.tab, Tab::Settings);
        assert_eq!(app.view.settings.pane, Pane::Calibration);
        assert!(app.view.settings.bed_screws.open);
        assert!(app.bed_screws_awake());
        // Left while the helper still waits, the page stays closed until the helper starts again.
        app.act(Action::Tab(Tab::Home));
        app.notify("notify_status_update", json!([{bed_screws::HELPER: {"current_screw": 1, "accepted_screws": 1}}]));
        assert_eq!(app.view.tab, Tab::Home);
        app.notify("notify_status_update", json!([{bed_screws::HELPER: {"is_active": false}}]));
        app.notify("notify_status_update", json!([{bed_screws::HELPER: {"is_active": true}}]));
        assert_eq!(app.view.tab, Tab::Settings);
    }
}
