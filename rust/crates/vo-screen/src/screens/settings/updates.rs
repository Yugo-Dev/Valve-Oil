//! Settings → Updates (mockup `SettingsUpdates`): Valve Oil's release and whether it's up to date, Check now and
//! Update now (Continue for an interrupted firmware update) with the printer's reasons when they can't start,
//! automatic and experimental updates, an install's steps while one runs, the last update's result, and Uninstall.
//! Everything goes through the status service as VO UI's Updates screen does. With a USB drive holding Valve Oil in
//! the printer, a card above Uninstall offers its installer (mockups `usb-*`, OpenSpec change
//! `vo-screen-usb-install`), which VO UI doesn't, since the installer asks its questions on the touchscreen.

use super::{para, row, Act};
use crate::data::format;
use crate::data::state::State;
use crate::data::system::Updates;
use crate::data::vo_status::{self, Progress, Status, UpdateAction};
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::screens::frame::CONTENT;
use crate::screens::Action;
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::toggle;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};

const GAP: f32 = 12.0;
const DONT_POWER_OFF: &str = "Don't turn the printer off until it finishes.";

pub fn draw(ui: &mut Ui<Action>, s: &State) {
    body(ui, s);
    if let Some(job) = s.system.updates.usb(s.now) {
        usb_sheet(ui, s, &job);
    }
}

fn body(ui: &mut Ui<Action>, s: &State) {
    let u = &s.system.updates;
    if let Some(job) = u.uninstall() {
        uninstall_card(ui, s, &job);
        return;
    }
    let c = CONTENT;
    let drive = u.status.as_ref().and_then(|st| st.usb_drive.as_ref().map(|d| (st, d)));
    // The reason under the drive's release takes two lines only where the page has room for them.
    let usb_h = drive.map(|(st, d)| usb_height(ui, st, d, 3)).unwrap_or(0.0);
    let usb_h = if usb_h > USB_ROOM { drive.map(|(st, d)| usb_height(ui, st, d, 2)).unwrap_or(0.0) } else { usb_h };
    let usb_h = if usb_h > USB_ROOM { drive.map(|(st, d)| usb_height(ui, st, d, 1)).unwrap_or(0.0) } else { usb_h };
    let usb_room = if usb_h > 0.0 { usb_h + GAP } else { 0.0 };
    let card = valve_oil_card(ui, s, u, usb_room);
    let y = card.bottom() + GAP;
    let progress = u.status.as_ref().and_then(|st| st.progress.as_ref()).filter(|p| p.state == "running");
    let update = u.status.as_ref().and_then(|st| st.update()).filter(|up| up.state == "running");
    if let Some(p) = progress {
        progress_card(ui, Rect::new(c.x, y, c.w, c.bottom() - y), p, s.now, s.language());
        return;
    }
    if let Some(up) = update {
        running_card(ui, Rect::new(c.x, y, c.w, 0.0), &up.kind, &up.step_label, up.resumed, s.language());
        return;
    }
    // The mockup's 68 px rows, or 60 when the first card has grown into their room.
    let button = Rect::new(c.x, c.bottom() - 52.0, c.w, 52.0);
    let row_h = if y + 137.0 + GAP + usb_room <= button.y { 68.0 } else { 55.0 };
    let toggles = toggles_card(ui, Rect::new(c.x, y, c.w, row_h), u);
    let above = match drive {
        Some((st, d)) => usb_card(ui, Rect::new(c.x, toggles.bottom() + GAP, c.w, usb_h), st, d, u),
        None => toggles,
    };

    // Uninstall, at the bottom, with why it can't start now above it where there's room.
    let Some(offer) = u.status.as_ref().and_then(|st| st.uninstall.clone()) else { return };
    let ink_3 = ui.theme.ink_3;
    if !offer.allowed {
        let text = vo_status::uninstall_blocked_text(&offer.blocked_by, s.language());
        let style = TextStyle::new(13.0, 400);
        let lines = widgets::wrap(ui, &text, &style, c.w, 2);
        let room = ((button.y - 8.0 - above.bottom() - 8.0) / lh(13.0)).floor().max(0.0) as usize;
        let n = lines.len().min(room);
        let top = button.y - 8.0 - n as f32 * lh(13.0);
        para(ui, c.x, top, c.w, &text, style, ink_3, n);
    }
    let label = Label::new(ui.tr("Uninstall Valve Oil"), 15.0);
    let enabled = !u.uninstall_disabled();
    widgets::button(ui, button, ButtonKind::Danger, label, Action::Settings(Act::Uninstall), enabled);
}

/// The headline and its color: updating, checking, waiting, or up to date.
fn headline(ui: &Ui<Action>, u: &Updates, st: &Status) -> (&'static str, crate::gfx::color::Color) {
    let t = ui.theme;
    if st.busy {
        ("Updating", t.accent_ink)
    } else if !u.fresh {
        ("Checking…", t.ink_2)
    } else if !st.pending.is_empty() || st.source_changed() {
        ("Waiting to install", t.accent_ink)
    } else {
        ("Up to date", t.good)
    }
}

/// The first card: Valve Oil's release, whether it's up to date, and Check now and Update now.
fn valve_oil_card(ui: &mut Ui<Action>, s: &State, u: &Updates, usb_room: f32) -> Rect {
    let c = CONTENT;
    let t = ui.theme;
    let (ink, ink_2, ink_3, warn, bad, good) = (t.ink, t.ink_2, t.ink_3, t.warn, t.bad, t.good);
    let Some(st) = &u.status else {
        // Nothing to show yet: loading, the service away, or the printer restarting during an update.
        let text = ui.tr(if u.reconnecting_since.is_some() {
            "Waiting for the printer to answer. It restarts its services while it updates, so this is expected."
        } else if u.unavailable {
            "Valve Oil's update status isn't available on this printer."
        } else {
            "Loading Valve Oil's status…"
        });
        let lines = widgets::wrap(ui, text, &TextStyle::new(15.0, 400), c.w - 32.0, 3);
        let r = Rect::new(c.x, c.y, c.w, 32.0 + lines.len() as f32 * lh(15.0));
        widgets::card(ui, r);
        para(ui, r.x + 16.0, r.y + 16.0, r.w - 32.0, text, TextStyle::new(15.0, 400), ink_2, 3);
        return r;
    };
    let view = st.update_now_view();
    let offered = view.offered;
    // `.btn` with 16 px sides: Check now with its 18 px icon, and Update now or Continue above it when offered.
    let label_w = |ui: &Ui<Action>, s: &str| ui.measure(s, &TextStyle::new(15.0, widgets::CONTROL));
    let check_w = 32.0 + 18.0 + 7.0 + label_w(ui, ui.tr("Check now"));
    let buttons_w = if offered { check_w.max(32.0 + label_w(ui, ui.tr("Update now"))) } else { check_w };
    let text_w = c.w - 32.0 - buttons_w - 16.0;

    // Lines under the headline, most important first: a refusal, the last update's result (closable), why Update now
    // can't start, what's waiting, failed checks, and the rest. What doesn't fit above the toggles and Uninstall is
    // left out from the end.
    let mut notes: Vec<(String, crate::gfx::color::Color, Option<String>)> = Vec::new();
    if !u.error.is_empty() {
        let text = if u.blocked_by.is_empty() {
            u.error.clone()
        } else {
            vo_status::update_blocked_text(&u.blocked_by, s.language())
        };
        notes.push((text, bad, None));
    }
    if u.reconnecting_since.is_some() {
        let text = ui.tr("Waiting for the printer to answer. It restarts its services while it updates.");
        notes.push((text.into(), ink_2, None));
    }
    let result = st.update().filter(|up| up.state != "running" && !u.dismissed.contains(&up.id)).filter(|up| {
        up.state != "succeeded" || up.finished_at.is_none_or(|f| s.now - f <= vo_status::SUCCESS_SHOWN_SECS)
    });
    if let Some(up) = &result {
        let mut text = vo_status::result_title(up, s.language());
        if let Some(f) = up.finished_at {
            text += &format!(" · {}", format::clock(f, s.twelve_hour, s.language()));
        }
        if !up.step_label.is_empty() {
            text += &match s.language() {
                crate::data::i18n::Language::Hungarian => format!(". Itt állt le · {}.", up.step_label),
                crate::data::i18n::Language::English => format!(". It stopped at: {}.", up.step_label),
                crate::data::i18n::Language::Russian => {
                    format!(". Остановлено на этапе: {}.", vo_status::progress_step(&up.step_label, s.language()))
                }
                crate::data::i18n::Language::Chinese => {
                    format!("。停在：{}。", vo_status::progress_step(&up.step_label, s.language()))
                }
                crate::data::i18n::Language::Japanese => {
                    format!("。停止した手順：{}。", vo_status::progress_step(&up.step_label, s.language()))
                }
            };
        }
        if !up.message.is_empty() {
            text += &format!(" {}", vo_status::sentence(vo_status::job_message(&up.message, s.language())));
        }
        if up.can_continue {
            text += ui.tr(" Continue it with Update now or by running the Valve Oil installer.");
        } else if up.state == "interrupted" {
            text += ui.tr(" Finish it with Update now or by running the Valve Oil installer.");
        }
        let color = match up.state.as_str() {
            "succeeded" => good,
            "interrupted" => warn,
            _ => bad,
        };
        notes.push((text, color, Some(up.id.clone())));
    }
    if offered && !view.allowed && !st.busy {
        notes.push((vo_status::update_blocked_text(&view.blocked_by, s.language()), ink_3, None));
    }
    if u.fresh && !st.busy && !st.pending.is_empty() {
        notes.push((st.waiting_lines(s.language()).join(" · "), ink_2, None));
    }
    let checking = st.check_running || u.check_now_pending;
    if let Some((allowed, blocked, failed)) = st.check_now_view() {
        if let Some(f) = failed.filter(|_| !checking) {
            let text = if f.is_empty() {
                ui.tr("The check for updates didn't finish.").to_string()
            } else {
                match s.language() {
                    crate::data::i18n::Language::Hungarian => format!("A frissítéskeresés félbeszakadt. {f}"),
                    crate::data::i18n::Language::English => format!("The check for updates didn't finish: {f}"),
                    crate::data::i18n::Language::Russian => format!("Проверка обновлений не завершена: {f}"),
                    crate::data::i18n::Language::Chinese => format!("检查更新未完成：{f}"),
                    crate::data::i18n::Language::Japanese => format!("アップデートの確認が完了しませんでした：{f}"),
                }
            };
            notes.push((text, warn, None));
        }
        if !checking && !allowed && !st.busy && !blocked.is_empty() {
            notes.push((vo_status::update_blocked_text(&blocked, s.language()), ink_3, None));
        }
    }
    if let Some(m) = st.check_failed() {
        let text = if m.is_empty() {
            ui.tr("The last check for updates failed.").to_string()
        } else {
            match s.language() {
                crate::data::i18n::Language::Hungarian => format!("A legutóbbi keresés sikertelen. {m}"),
                crate::data::i18n::Language::English => format!("The last check for updates failed: {m}"),
                crate::data::i18n::Language::Russian => {
                    format!("Последняя проверка обновлений завершилась ошибкой: {m}")
                }
                crate::data::i18n::Language::Chinese => format!("上次检查更新失败：{m}"),
                crate::data::i18n::Language::Japanese => format!("前回のアップデートの確認に失敗しました：{m}"),
            }
        };
        notes.push((text, warn, None));
    }
    if let Some(target) = st.target_firmware.as_ref().filter(|tf| Some(*tf) != st.firmware.as_ref()) {
        let text = match s.language() {
            crate::data::i18n::Language::Hungarian => {
                format!("Ez a Valve Oil kiadás a QIDI firmware-t is frissíti erre · {target}.")
            }
            crate::data::i18n::Language::English => {
                format!("This Valve Oil release updates the QIDI firmware to {target}.")
            }
            crate::data::i18n::Language::Russian => {
                format!("Эта версия Valve Oil обновляет прошивку QIDI до {target}.")
            }
            crate::data::i18n::Language::Chinese => {
                format!("此 Valve Oil 版本会将 QIDI 固件更新到 {target}。")
            }
            crate::data::i18n::Language::Japanese => {
                format!("この Valve Oil のバージョンは QIDI ファームウェアを {target} にアップデートします。")
            }
        };
        notes.push((text, ink_3, None));
    }
    let head_h = lh(11.0) + lh(22.0) + lh(14.0);
    let note_style = TextStyle::new(13.0, 400);
    // Room left with the toggles card (rows 60 tall) and Uninstall under this card.
    let budget = c.h - 32.0 - head_h - 6.0 - GAP - 121.0 - GAP - usb_room - 52.0 - 8.0;
    let mut note_lines: Vec<(Vec<String>, crate::gfx::color::Color, Option<String>)> = Vec::new();
    let mut used = 0.0;
    for (text, color, close) in &notes {
        let w = if close.is_some() { text_w - 40.0 } else { text_w };
        let lines = widgets::wrap(ui, text, &note_style, w, 3);
        let h = lines.len() as f32 * lh(13.0);
        if used + h > budget {
            break;
        }
        used += h;
        note_lines.push((lines, *color, close.clone()));
    }
    let notes_h = used;

    let buttons_h = if offered { 52.0 + 8.0 + 52.0 } else { 52.0 };
    let inner_h = (head_h + if notes_h > 0.0 { 6.0 + notes_h } else { 0.0 }).max(buttons_h);
    let r = Rect::new(c.x, c.y, c.w, 32.0 + inner_h);
    widgets::card(ui, r);
    let inner = r.inset(16.0);

    widgets::section_label(ui, inner.x, inner.y, ui.tr("Valve Oil"));
    let mut y = inner.y + lh(11.0);
    let release = st.release.clone().unwrap_or_else(|| ui.tr("Unknown").into());
    let vw = widgets::text(ui, inner.x, y, lh(22.0), &release, TextStyle::new(22.0, BOLD), ink);
    if let Some(dev) = st.dev_build() {
        let note = if dev.is_empty() {
            ui.tr("Dev build").to_string()
        } else {
            match s.language() {
                crate::data::i18n::Language::Hungarian => format!("Fejlesztői verzió {dev}"),
                crate::data::i18n::Language::English => format!("Dev build {dev}"),
                crate::data::i18n::Language::Russian => format!("Версия для разработки {dev}"),
                crate::data::i18n::Language::Chinese => format!("开发版本 {dev}"),
                crate::data::i18n::Language::Japanese => format!("開発ビルド {dev}"),
            }
        };
        let base = crate::gfx::text::baseline(y, lh(22.0), 22.0);
        widgets::text_runs(ui, inner.x + vw, base, &[(&note, TextStyle::new(13.0, 400), ink_3, 10.0)]);
    }
    y += lh(22.0);
    let (head, color) = headline(ui, u, st);
    let head = ui.tr(head);
    let line = if checking {
        match s.language() {
            crate::data::i18n::Language::Hungarian => format!("{head} · frissítéskeresés…"),
            crate::data::i18n::Language::English => format!("{head} · checking for updates…"),
            crate::data::i18n::Language::Russian => format!("{head} · проверка обновлений…"),
            crate::data::i18n::Language::Chinese => format!("{head} · 正在检查更新…"),
            crate::data::i18n::Language::Japanese => format!("{head} · アップデートを確認中…"),
        }
    } else {
        match st.checked_at {
            Some(at) => match s.language() {
                crate::data::i18n::Language::Hungarian => {
                    format!("{head} · ellenőrizve {}", format::ago(at, s.now, s.language()))
                }
                crate::data::i18n::Language::English => {
                    format!("{head} · checked {}", format::ago(at, s.now, s.language()))
                }
                crate::data::i18n::Language::Russian => {
                    format!("{head} · проверено {}", format::ago(at, s.now, s.language()))
                }
                crate::data::i18n::Language::Chinese => {
                    format!("{head} · 上次检查更新：{}", format::ago(at, s.now, s.language()))
                }
                crate::data::i18n::Language::Japanese => {
                    format!("{head} · 前回のアップデート確認：{}", format::ago(at, s.now, s.language()))
                }
            },
            None => head.to_string(),
        }
    };
    widgets::text_fit(ui, inner.x, y, lh(14.0), &line, TextStyle::new(14.0, 400), color, text_w);
    y += lh(14.0) + 6.0;
    for (lines, color, close) in &note_lines {
        if let Some(id) = close {
            // Closes the result, as VO UI's notice closes.
            let b = Rect::new(inner.x + text_w - 32.0, y + lines.len() as f32 * lh(13.0) / 2.0 - 16.0, 32.0, 32.0);
            let action = Action::Settings(Act::DismissResult(id.clone()));
            widgets::button(ui, b, ButtonKind::Plain, Label::new(ui.tr(""), 13.0).icon(Icon::X, 16.0), action, true);
        }
        for l in lines {
            widgets::text(ui, inner.x, y, lh(13.0), l, note_style, *color);
            y += lh(13.0);
        }
    }
    // Buttons at the right, centred: Update now over Check now when something can be installed.
    let bx = inner.right() - buttons_w;
    let mut by = inner.center_y() - buttons_h / 2.0;
    if offered {
        let label = if view.action == UpdateAction::Continue { "Continue" } else { "Update now" };
        let b = Rect::new(bx, by, buttons_w, 52.0);
        let enabled = !u.update_now_disabled();
        widgets::button(
            ui,
            b,
            ButtonKind::Primary,
            Label::new(ui.tr(label), 15.0),
            Action::Settings(Act::UpdateNow),
            enabled,
        );
        by += 60.0;
    }
    if st.check_now.is_some() {
        let b = Rect::new(bx, by, buttons_w, 52.0);
        let icon = if checking { Icon::LoaderCircle } else { Icon::RefreshCw };
        let enabled = !u.check_now_disabled();
        let label = Label::new(ui.tr("Check now"), 15.0).icon(icon, 18.0);
        widgets::button(ui, b, ButtonKind::Plain, label, Action::Settings(Act::CheckNow), enabled);
    }
    r
}

const USB_BUTTON: &str = "Install from USB drive";
const USB_CHECKING: &str = "Checking the drive…";
/// The USB card's room on the page: under the first card at its smallest and the toggles' 60 px rows, above
/// Uninstall.
const USB_ROOM: f32 = CONTENT.h - 104.0 - GAP - 111.0 - GAP - 4.0 - 52.0;

/// The USB card's height: its label, the release, and the reason under it when there's one.
fn usb_height(ui: &Ui<Action>, st: &Status, d: &vo_status::UsbDrive, max_lines: usize) -> f32 {
    let lines = vo_status::usb_reason(st, d, ui.locale())
        .map(|r| widgets::wrap(ui, &r, &TextStyle::new(13.0, 400), usb_text_w(ui, d), max_lines).len())
        .unwrap_or(0);
    (24.0 + lh(11.0) + lh(19.0) + lines as f32 * lh(13.0)).max(if usb_offered(d) { 76.0 } else { 0.0 })
}

/// The installer can be started from the card: the drive is checked and nothing stands in the way.
fn usb_offered(d: &vo_status::UsbDrive) -> bool {
    d.state == "ready" && d.start.allowed
}

/// Room for the card's text: the card less its sides, the drive's icon, and the button or the checking line.
fn usb_text_w(ui: &Ui<Action>, d: &vo_status::UsbDrive) -> f32 {
    let right = if usb_offered(d) {
        32.0 + ui.measure(ui.tr(USB_BUTTON), &TextStyle::new(15.0, widgets::CONTROL)) + 16.0
    } else if d.state == "checking" {
        18.0 + 8.0 + ui.measure(ui.tr(USB_CHECKING), &TextStyle::new(14.0, 400)) + 16.0
    } else {
        0.0
    };
    CONTENT.w - 32.0 - 22.0 - 16.0 - right
}

/// The USB drive's card (mockups `usb-newer` to `usb-checking`): the drive's release against the installed one, and
/// Install from USB drive while it can start, or why it can't in its place.
fn usb_card(ui: &mut Ui<Action>, r: Rect, st: &Status, d: &vo_status::UsbDrive, u: &Updates) -> Rect {
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent_ink, warn) = (t.ink, t.ink_2, t.ink_3, t.accent_ink, t.warn);
    widgets::card(ui, r);
    let inner = r.inset_xy(16.0, 12.0);
    ui.push(Step::Icon { icon: Icon::HardDrive, x: inner.x, y: r.center_y() - 11.0, size: 22.0, color: ink_2 });
    let x = inner.x + 22.0 + 16.0;
    let text_w = usb_text_w(ui, d);
    let reason = vo_status::usb_reason(st, d, ui.locale());
    let max_lines = if r.h >= usb_height(ui, st, d, 3) {
        3
    } else if r.h >= usb_height(ui, st, d, 2) {
        2
    } else {
        1
    };
    let reason_lines = reason
        .as_ref()
        .map(|r| widgets::wrap(ui, r, &TextStyle::new(13.0, 400), text_w, max_lines))
        .unwrap_or_default();
    let h = lh(11.0) + lh(19.0) + reason_lines.len() as f32 * lh(13.0);
    let mut y = r.center_y() - h / 2.0;
    widgets::section_label(ui, x, y, ui.tr("USB drive"));
    y += lh(11.0);
    let vw = widgets::text(ui, x, y, lh(19.0), &d.release, TextStyle::new(19.0, BOLD), ink);
    let tag = match (d.state.as_str(), d.compared.as_deref()) {
        ("older" | "mixed", _) => None,
        (_, Some("newer")) => Some(("Newer", accent_ink)),
        (_, Some("same")) => Some(("Installed", ink_3)),
        _ => None,
    };
    if let Some((tag, color)) = tag {
        let base = crate::gfx::text::baseline(y, lh(19.0), 19.0);
        widgets::text_runs(ui, x + vw, base, &[(ui.tr(tag), TextStyle::new(14.0, SEMIBOLD), color, 8.0)]);
    }
    y += lh(19.0);
    let reason_color = if matches!(d.state.as_str(), "older" | "mixed") { warn } else { ink_3 };
    for l in &reason_lines {
        widgets::text(ui, x, y, lh(13.0), l, TextStyle::new(13.0, 400), reason_color);
        y += lh(13.0);
    }
    if usb_offered(d) {
        let w = 32.0 + ui.measure(ui.tr(USB_BUTTON), &TextStyle::new(15.0, widgets::CONTROL));
        let b = Rect::new(inner.right() - w, r.center_y() - 26.0, w, 52.0);
        let kind = if d.compared.as_deref() == Some("newer") { ButtonKind::Primary } else { ButtonKind::Plain };
        let label = Label::new(ui.tr(USB_BUTTON), 15.0);
        widgets::button(ui, b, kind, label, Action::Settings(Act::UsbInstall), !u.usb_disabled());
    } else if d.state == "checking" {
        let style = TextStyle::new(14.0, 400);
        let tw = ui.measure(ui.tr(USB_CHECKING), &style);
        let tx = inner.right() - tw;
        widgets::text(ui, tx, r.center_y() - lh(14.0) / 2.0, lh(14.0), ui.tr(USB_CHECKING), style, ink_2);
        let icon =
            Step::Icon { icon: Icon::LoaderCircle, x: tx - 26.0, y: r.center_y() - 9.0, size: 18.0, color: ink_2 };
        ui.push(icon);
    }
    r
}

/// Over Updates while the USB installer starts, until the VO screen is stopped for it (mockup `usb-starting`), or
/// when it didn't start, with why (`usb-failed`).
fn usb_sheet(ui: &mut Ui<Action>, s: &State, job: &vo_status::Job) {
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    let t = ui.theme;
    let (ink, ink_2, accent_ink, bad) = (t.ink, t.ink_2, t.accent_ink, t.bad);
    widgets::dim(ui, screen);
    ui.hit(screen, Action::Settings(Act::Stay));
    let w = 620.0;
    let body_style = TextStyle::new(15.0, 400);
    if job.state == "failed" {
        let text = if job.message.is_empty() {
            ui.tr("The USB installer stopped before it started.").to_string()
        } else {
            vo_status::sentence(vo_status::job_message(&job.message, s.language()))
        };
        let lines = widgets::wrap(ui, &text, &body_style, w - 40.0, 6);
        let h = 20.0 + lh(20.0) + 12.0 + lines.len() as f32 * lh(15.0) + 20.0 + 56.0 + 20.0;
        let r = screen.center(w, h);
        widgets::card(ui, r);
        let inner = r.inset(20.0);
        ui.push(Step::Icon { icon: Icon::CircleX, x: inner.x, y: inner.y + 4.0, size: 22.0, color: bad });
        let title = ui.tr("The USB installer didn't start");
        widgets::text_fit(
            ui,
            inner.x + 30.0,
            inner.y,
            lh(20.0),
            title,
            TextStyle::new(20.0, BOLD),
            ink,
            inner.w - 30.0,
        );
        let mut y = inner.y + lh(20.0) + 12.0;
        for l in &lines {
            widgets::text(ui, inner.x, y, lh(15.0), l, body_style, ink_2);
            y += lh(15.0);
        }
        let b = Rect::new(inner.x, r.bottom() - 20.0 - 56.0, inner.w, 56.0);
        widgets::button(
            ui,
            b,
            ButtonKind::Plain,
            Label::new(ui.tr("Close"), 16.0),
            Action::Settings(Act::CloseUsb),
            true,
        );
        return;
    }
    let release = s.system.updates.status.as_ref().and_then(|st| st.usb_drive.as_ref()).map(|d| d.release.clone());
    let line = match (s.language(), release.filter(|r| !r.is_empty())) {
        (crate::data::i18n::Language::Hungarian, Some(r)) => format!("Valve Oil {r} másolása a meghajtóról…"),
        (crate::data::i18n::Language::English, Some(r)) => format!("Copying Valve Oil {r} from the drive…"),
        (crate::data::i18n::Language::Russian, Some(r)) => format!("Копирование Valve Oil {r} с накопителя…"),
        (crate::data::i18n::Language::Chinese, Some(r)) => format!("正在从驱动器复制 Valve Oil {r}…"),
        (crate::data::i18n::Language::Japanese, Some(r)) => format!("ドライブから Valve Oil {r} をコピー中…"),
        (crate::data::i18n::Language::Hungarian, None) => "Valve Oil másolása a meghajtóról…".to_string(),
        (crate::data::i18n::Language::English, None) => "Copying Valve Oil from the drive…".to_string(),
        (crate::data::i18n::Language::Russian, None) => "Копирование Valve Oil с накопителя…".to_string(),
        (crate::data::i18n::Language::Chinese, None) => "正在从驱动器复制 Valve Oil…".to_string(),
        (crate::data::i18n::Language::Japanese, None) => "ドライブから Valve Oil をコピー中…".to_string(),
    };
    let h = 24.0 + 36.0 + 12.0 + lh(20.0) + 12.0 + lh(15.0) + 24.0;
    let r = screen.center(w, h);
    widgets::card(ui, r);
    let inner = r.inset(24.0);
    ui.push(Step::Icon { icon: Icon::LoaderCircle, x: r.center_x() - 18.0, y: inner.y, size: 36.0, color: accent_ink });
    let mut y = inner.y + 36.0 + 12.0;
    let title = ui.tr("Starting the USB installer");
    let style = TextStyle::new(20.0, BOLD);
    let tw = ui.measure(title, &style).min(inner.w);
    widgets::text_fit(ui, r.center_x() - tw / 2.0, y, lh(20.0), title, style, ink, inner.w);
    y += lh(20.0) + 12.0;
    let lw = ui.measure(&line, &body_style).min(inner.w);
    widgets::text_fit(ui, r.center_x() - lw / 2.0, y, lh(15.0), &line, body_style, ink_2, inner.w);
}

/// Automatic and experimental updates.
fn toggles_card(ui: &mut Ui<Action>, at: Rect, u: &Updates) -> Rect {
    // Read in place: the status holds the jobs, steps and lists, too much to copy every frame.
    let none;
    let st = match &u.status {
        Some(st) => st,
        None => {
            none = crate::data::vo_status::Status::default();
            &none
        }
    };
    let window = st.window.map(|w| match ui.locale() {
        crate::data::i18n::Language::Hungarian => format!("{:02}:00 és {:02}:00 között", w.start, w.end),
        crate::data::i18n::Language::English => format!("Between {:02}:00 and {:02}:00", w.start, w.end),
        crate::data::i18n::Language::Russian => format!("С {:02}:00 до {:02}:00", w.start, w.end),
        crate::data::i18n::Language::Chinese => format!("{:02}:00 至 {:02}:00", w.start, w.end),
        crate::data::i18n::Language::Japanese => format!("{:02}:00〜{:02}:00", w.start, w.end),
    });
    let h = at.h;
    let r = Rect::new(at.x, at.y, at.w, 2.0 * h + 1.0);
    widgets::card(ui, r);
    let disabled = u.auto_disabled();
    let auto = u.auto_request.unwrap_or(st.auto_update == Some(true));
    let row1 = row(ui, Rect::new(r.x, r.y, r.w, h), "Automatic updates", window.as_deref(), true);
    let y = row1.center_y() - toggle::HEIGHT / 2.0;
    toggle::toggle(
        ui,
        row1.right() - toggle::WIDTH,
        y,
        auto,
        toggle::target(row1.right() - toggle::WIDTH, y),
        Action::Settings(Act::AutoUpdate(!auto)),
        !disabled,
    );
    let exp = u.experimental_request.unwrap_or(st.experimental == Some(true));
    let row2 = row(ui, Rect::new(r.x, r.y + h, r.w, h + 1.0), "Experimental updates", None, false);
    let y = row2.center_y() - toggle::HEIGHT / 2.0;
    let enabled = !disabled && st.experimental.is_some();
    toggle::toggle(
        ui,
        row2.right() - toggle::WIDTH,
        y,
        exp,
        toggle::target(row2.right() - toggle::WIDTH, y),
        Action::Settings(Act::Experimental(!exp)),
        enabled,
    );
    r
}

/// An install running now, step by step (VO UI's `InstallStepsCard`).
fn progress_card(ui: &mut Ui<Action>, r: Rect, p: &Progress, now: f64, language: crate::data::i18n::Language) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent_ink, accent_tint, good, warn) =
        (t.ink, t.ink_2, t.ink_3, t.accent_ink, t.accent_tint, t.good, t.warn);
    let half = (p.steps.len() as f32 / 2.0).ceil();
    let step_h = 28.0;
    let h = 16.0 + lh(11.0) + 4.0 + lh(20.0) + 12.0 + 8.0 + 12.0 + half * (step_h + 2.0) + 12.0 + lh(14.0) + 16.0;
    let r = Rect::new(r.x, r.y, r.w, h.min(r.h));
    widgets::card(ui, r);
    let inner = r.inset(16.0);
    widgets::section_label(ui, inner.x, inner.y, vo_status::origin_text(p.origin.as_deref(), language));
    let mut y = inner.y + lh(11.0) + 4.0;
    ui.push(Step::Icon {
        icon: Icon::LoaderCircle,
        x: inner.x,
        y: y + (lh(20.0) - 20.0) / 2.0,
        size: 20.0,
        color: accent_ink,
    });
    // Step n of N over the time it has run, at the right.
    let mut right_w: f32 = 0.0;
    if p.index > 0 {
        let step = match language {
            crate::data::i18n::Language::Hungarian => format!("{}/{}. lépés", p.index, p.steps.len()),
            crate::data::i18n::Language::English => format!("Step {} of {}", p.index, p.steps.len()),
            crate::data::i18n::Language::Russian => format!("Шаг {} из {}", p.index, p.steps.len()),
            crate::data::i18n::Language::Chinese => format!("第 {} 步，共 {} 步", p.index, p.steps.len()),
            crate::data::i18n::Language::Japanese => format!("手順 {} / {}", p.index, p.steps.len()),
        };
        let x = widgets::text_right(ui, inner.right(), inner.y, lh(13.0), &step, TextStyle::new(13.0, SEMIBOLD), ink_2);
        right_w = right_w.max(inner.right() - x);
    }
    if let Some(started) = p.started_at {
        let e = vo_status::elapsed(now - started);
        let x =
            widgets::text_right(ui, inner.right(), inner.y + lh(13.0), lh(12.5), &e, TextStyle::new(12.5, 400), ink_3);
        right_w = right_w.max(inner.right() - x);
    }
    let title_w = inner.w - 30.0 - right_w - 12.0;
    let title = vo_status::install_title(p, language);
    widgets::text_fit(ui, inner.x + 30.0, y, lh(20.0), &title, TextStyle::new(20.0, BOLD), ink, title_w);
    y += lh(20.0) + 12.0;
    if !p.steps.is_empty() {
        let done = p.index.saturating_sub(1) as f32 / p.steps.len() as f32;
        widgets::bar(ui, Rect::new(inner.x, y, inner.w, 8.0), done);
    }
    y += 8.0 + 12.0;
    let col_w = (inner.w - 12.0) / 2.0;
    // The card is no taller than the room it has: steps that don't fit above the warning at its foot aren't drawn,
    // rather than below the card.
    let room = inner.bottom() - lh(14.0) - 8.0;
    for (i, step) in p.steps.iter().enumerate() {
        let n = i + 1;
        let (col, rowi) = ((i as f32 / half).floor(), (i as f32 % half));
        let cell = Rect::new(inner.x + col * (col_w + 12.0), y + rowi * (step_h + 2.0), col_w, step_h);
        if cell.bottom() > room {
            continue;
        }
        let (icon, color, text_color, weight) = if n < p.index {
            (Icon::CircleCheck, good, ink_2, 400)
        } else if n == p.index {
            ui.push(Step::Box { r: cell, radius: 9.0, fill: accent_tint, ring: None });
            (Icon::LoaderCircle, accent_ink, ink, 600)
        } else {
            (Icon::Circle, ink_3, ink_3, 400)
        };
        ui.push(Step::Icon { icon, x: cell.x + 8.0, y: cell.center_y() - 7.5, size: 15.0, color });
        let step = vo_status::progress_step(step, language);
        let label = match (&p.detail, n == p.index) {
            (Some(d), true) => format!("{step} · {d}"),
            _ => step,
        };
        let style = TextStyle::new(13.0, weight);
        widgets::text_fit(
            ui,
            cell.x + 33.0,
            cell.center_y() - lh(13.0) / 2.0,
            lh(13.0),
            &label,
            style,
            text_color,
            cell.w - 41.0,
        );
    }
    widgets::text_fit(
        ui,
        inner.x,
        inner.bottom() - lh(14.0),
        lh(14.0),
        ui.tr(DONT_POWER_OFF),
        TextStyle::new(14.0, 600),
        warn,
        inner.w,
    );
}

/// An update running without its steps reported (VO UI's `RunningBox`).
fn running_card(
    ui: &mut Ui<Action>,
    at: Rect,
    kind: &str,
    step: &str,
    resumed: bool,
    language: crate::data::i18n::Language,
) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent_ink, warn) = (t.ink, t.ink_2, t.ink_3, t.accent_ink, t.warn);
    let title = match kind {
        "automatic" => "Automatic update running…",
        "install" => "The Valve Oil installer is running…",
        _ => "Updating…",
    };
    let h = 32.0 + lh(18.0) + 6.0 + lh(14.0) + if resumed { lh(12.5) } else { 0.0 } + 6.0 + lh(14.0);
    let r = Rect::new(at.x, at.y, at.w, h);
    widgets::card(ui, r);
    let inner = r.inset(16.0);
    ui.push(Step::Icon { icon: Icon::LoaderCircle, x: inner.x, y: inner.y + 3.0, size: 20.0, color: accent_ink });
    widgets::text_fit(
        ui,
        inner.x + 30.0,
        inner.y,
        lh(18.0),
        ui.tr(title),
        TextStyle::new(18.0, BOLD),
        ink,
        inner.w - 30.0,
    );
    let mut y = inner.y + lh(18.0) + 6.0;
    let step =
        if step.is_empty() { ui.tr("Starting the update…").into() } else { vo_status::progress_step(step, language) };
    widgets::text_fit(ui, inner.x, y, lh(14.0), &step, TextStyle::new(14.0, SEMIBOLD), ink_2, inner.w);
    y += lh(14.0);
    if resumed {
        let text = ui.tr("Picking up where the last attempt stopped.");
        widgets::text_fit(ui, inner.x, y, lh(12.5), text, TextStyle::new(12.5, 400), ink_3, inner.w);
        y += lh(12.5);
    }
    widgets::text_fit(ui, inner.x, y + 6.0, lh(14.0), ui.tr(DONT_POWER_OFF), TextStyle::new(14.0, 600), warn, inner.w);
}

/// The whole tab while Valve Oil uninstalls (VO UI's `UninstallScreen`), until this program is stopped by it.
fn uninstall_card(ui: &mut Ui<Action>, s: &State, job: &vo_status::Job) {
    let c = CONTENT;
    let t = ui.theme;
    let (ink, ink_2, accent_ink, bad, warn, good) = (t.ink, t.ink_2, t.accent_ink, t.bad, t.warn, t.good);
    widgets::card(ui, c);
    let inner = c.inset(20.0);
    let (icon, color, title) = match job.state.as_str() {
        "failed" => (Icon::CircleX, bad, "The uninstall didn't finish"),
        "succeeded" => (Icon::CircleCheck, good, "Valve Oil is uninstalled"),
        _ => (Icon::LoaderCircle, accent_ink, "Uninstalling Valve Oil"),
    };
    ui.push(Step::Icon { icon, x: inner.x, y: inner.y + 4.0, size: 22.0, color });
    widgets::text_fit(
        ui,
        inner.x + 32.0,
        inner.y,
        lh(22.0),
        ui.tr(title),
        TextStyle::new(22.0, BOLD),
        ink,
        inner.w - 32.0,
    );
    let mut y = inner.y + lh(22.0) + 12.0;
    let body_style = TextStyle::new(15.0, 400);
    match job.state.as_str() {
        "failed" => {
            if !job.message.is_empty() {
                y += para(
                    ui,
                    inner.x,
                    y,
                    inner.w,
                    vo_status::job_message(&job.message, s.language()),
                    body_style,
                    ink_2,
                    4,
                ) + 8.0;
            }
            let text = ui.tr("Its log, under Installer logs on Valve Oil UI's Updates screen, says what went wrong and what state the printer was left in.");
            para(ui, inner.x, y, inner.w, text, body_style, ink_2, 3);
            let b = Rect::new(inner.x, inner.bottom() - 56.0, 200.0, 56.0);
            widgets::button(
                ui,
                b,
                ButtonKind::Plain,
                Label::new(ui.tr("Close"), 16.0),
                Action::Settings(Act::CloseUninstall),
                true,
            );
        }
        _ => {
            let text = ui.tr("Don't turn the printer off. Klipper and Moonraker restart during the uninstall, and QIDI's touchscreen app takes this screen back when it's done.");
            y += para(ui, inner.x, y, inner.w, text, TextStyle::new(15.0, 600), warn, 3) + 8.0;
            if !job.message.is_empty() {
                let message = vo_status::job_message(&job.message, s.language());
                para(ui, inner.x, y, inner.w, message, TextStyle::new(13.0, 400), ink_2, 3);
            }
        }
    }
}
