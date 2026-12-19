//! Settings → Network (mockup `SettingsNetwork`): how the printer is connected, the Wi-Fi networks it sees with their
//! signal, band, and lock, joining one, and turning Wi-Fi off and on, as VO UI's Settings → Network does through the
//! status service. A scan, a join, and the Wi-Fi switch are refused during a print, with the printer's reason shown.
//! The switch turns Wi-Fi off only while the printer is on Ethernet, and on whenever it's off.

use super::{para, Act, Local};
use crate::data::state::State;
use crate::data::system::Network;
use crate::data::wifi::{self, Wifi};
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::screens::frame::CONTENT;
use crate::screens::Action;
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::toggle;
use crate::ui::widgets::{self, lh, ButtonKind, Label, Tone, BOLD, CONTROL, SEMIBOLD};

const GAP: f32 = 12.0;
const ROW: f32 = 62.0;
const BAR_ICONS: [Icon; 5] = [Icon::WifiZero, Icon::WifiLow, Icon::WifiHigh, Icon::Wifi, Icon::Wifi];

/// A network's signal icon, as VO UI picks it.
pub fn signal_icon(signal: Option<i64>) -> Icon {
    BAR_ICONS[wifi::bars(signal) as usize]
}

/// The lines over the list: a join running or its outcome, why scanning isn't available, and failures.
fn notices(n: &Network, w: &Wifi, s: &State, theme: &crate::gfx::color::Theme) -> Vec<(String, Color, bool)> {
    let mut out = Vec::new();
    let busy = w.scan_state == "scanning" || n.starting;
    let joining = w.join.state == "joining";
    let ssid = w.join.ssid.clone().unwrap_or_default();
    if joining {
        let text = match (s.language(), n.lost) {
            (crate::data::i18n::Language::Hungarian, true) => format!("Kapcsolódás · {ssid}… Hálózatváltáskor a gép szolgáltatásai nem érhetők el. Ha a(z) {ssid} nem működik, két percen belül visszaáll a régi hálózat."),
            (crate::data::i18n::Language::English, true) => format!("Joining {ssid}… The screen can't reach the printer's services while it changes networks. If {ssid} doesn't work, the printer goes back to its network within two minutes."),
            (crate::data::i18n::Language::Russian, true) => format!("Подключение к {ssid}… Во время смены сети экран не видит службы принтера. Если подключение не удастся, принтер вернётся в прежнюю сеть в течение двух минут."),
            (crate::data::i18n::Language::Chinese, true) => format!("正在加入 {ssid}…切换网络期间，屏幕无法访问打印机的服务。如果 {ssid} 不可用，打印机将在两分钟内恢复原来的网络。"),
            (crate::data::i18n::Language::Japanese, true) => format!("{ssid} に接続中…ネットワークの切り替え中は、画面からプリンターのサービスに接続できません。{ssid} が使えない場合、プリンターは 2 分以内に元のネットワークに戻ります。"),
            (crate::data::i18n::Language::Hungarian, false) => format!("Kapcsolódás · {ssid}… Ez akár egy percig is tarthat. A(z) {ssid} eléréséig a gép a régi hálózaton marad."),
            (crate::data::i18n::Language::English, false) => format!("Joining {ssid}… This takes up to a minute. The printer stays on its network until {ssid} connects."),
            (crate::data::i18n::Language::Russian, false) => format!("Подключение к {ssid}… Это занимает до минуты. Пока подключение не завершено, принтер остаётся в прежней сети."),
            (crate::data::i18n::Language::Chinese, false) => format!("正在加入 {ssid}…这最多需要一分钟。打印机留在原网络，直到 {ssid} 连接成功。"),
            (crate::data::i18n::Language::Japanese, false) => format!("{ssid} に接続中…最大 1 分かかります。{ssid} に接続できるまで、プリンターは元のネットワークのままです。"),
        };
        out.push((text, theme.accent_ink, false));
    } else if matches!(w.join.state.as_str(), "joined" | "failed") && w.join.finished_at != n.dismissed {
        let (text, ok) = wifi::join_outcome(&w.join, s.language());
        out.push((text, if ok { theme.good } else { theme.bad }, true));
    }
    if !w.scan_allowed && !busy && !joining && !w.blocked_by.is_empty() {
        out.push((wifi::blocked_text(&w.blocked_by, s.language()), theme.ink_3, false));
    }
    if !n.error.is_empty() && !n.lost {
        out.push((n.error.clone(), theme.bad, false));
    }
    if w.scan_state == "failed" {
        let error = w.scan_error.clone().unwrap_or_default();
        let text = match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Keresés megszakadt. {error}"),
            crate::data::i18n::Language::English => format!("The scan didn't finish: {error}"),
            crate::data::i18n::Language::Russian => format!("Поиск сетей не завершён: {error}"),
            crate::data::i18n::Language::Chinese => format!("扫描未完成：{error}"),
            crate::data::i18n::Language::Japanese => format!("スキャンが完了しませんでした：{error}"),
        };
        out.push((text, theme.warn, false));
    }
    out
}

pub fn draw(ui: &mut Ui<Action>, s: &State, local: &Local) {
    let c = CONTENT;
    let n = &s.system.network;
    let t = ui.theme.clone();
    let Some(w) = n.wifi.as_ref().filter(|_| !n.absent) else {
        let text = if n.absent {
            ui.tr("This printer's Valve Oil doesn't list networks. Update Valve Oil to see them here.")
        } else if !n.error.is_empty() {
            n.error.as_str()
        } else {
            ui.tr("Loading…")
        };
        let lines = widgets::wrap(ui, text, &TextStyle::new(15.0, 400), c.w - 32.0, 3).len();
        let r = Rect::new(c.x, c.y, c.w, 32.0 + lines as f32 * lh(15.0));
        widgets::card(ui, r);
        para(ui, r.x + 16.0, r.y + 16.0, r.w - 32.0, text, TextStyle::new(15.0, 400), t.ink_2, 3);
        return;
    };
    let busy = w.scan_state == "scanning" || n.starting;
    let off = w.enabled == Some(false);

    // How the printer is connected, the Wi-Fi switch, and Scan.
    let head = Rect::new(c.x, c.y, c.w, 72.0);
    widgets::card(ui, head);
    let inner = head.inset_xy(16.0, 12.0);
    ui.push(Step::Icon { icon: Icon::Router, x: inner.x, y: inner.center_y() - 11.0, size: 22.0, color: t.ink_2 });
    let (title, sub) = link_text(w, n.connecting, s.language());
    let mut right = inner.right();
    if w.adapter && !off {
        let scan_w = 16.0 + 18.0 + 7.0 + ui.measure(ui.tr("Scan"), &TextStyle::new(15.0, CONTROL)) + 16.0;
        let b = Rect::new(right - scan_w, inner.center_y() - 24.0, scan_w, 48.0);
        let icon = if busy { Icon::LoaderCircle } else { Icon::RefreshCw };
        let enabled = !busy && w.scan_allowed && n.power_pending.is_none();
        let label = Label::new(ui.tr("Scan"), 15.0).icon(icon, 18.0);
        widgets::button(ui, b, ButtonKind::Plain, label, Action::Settings(Act::Scan), enabled);
        right -= scan_w + 12.0;
    }
    if wifi::show_switch(w) {
        // The switch shows what was asked for until the printer answers.
        let on = n.power_pending.unwrap_or(w.enabled == Some(true));
        let enabled =
            w.scan_allowed && n.power_pending.is_none() && !busy && !n.join_pending && w.join.state != "joining";
        let label = ui.tr("Wi-Fi");
        let style = TextStyle::new(15.0, SEMIBOLD);
        let label_w = ui.measure(label, &style);
        let x = right - toggle::WIDTH;
        let y = inner.center_y() - toggle::HEIGHT / 2.0;
        let lx = x - 10.0 - label_w;
        let color = if enabled { t.ink } else { t.ink_3 };
        widgets::text(ui, lx, inner.center_y() - lh(15.0) / 2.0, lh(15.0), label, style, color);
        let target = Rect::new(lx - 8.0, inner.center_y() - 24.0, right + 8.0 - (lx - 8.0), 48.0);
        toggle::toggle(ui, x, y, on, target, Action::Settings(Act::WifiPower(!on)), enabled);
        right = lx - 12.0;
    }
    let tx = inner.x + 22.0 + 12.0;
    let tw = right - tx;
    let top = inner.center_y() - (lh(16.0) + lh(13.0)) / 2.0;
    widgets::text_fit(ui, tx, top, lh(16.0), &title, TextStyle::new(16.0, BOLD), t.ink, tw);
    widgets::text_fit(ui, tx, top + lh(16.0), lh(13.0), &sub, TextStyle::new(13.0, 400), t.ink_2, tw);
    if !w.adapter {
        return;
    }

    // The networks, with what's going on above them.
    let list_top = head.bottom() + GAP;
    let notes = notices(n, w, s, &t);
    let note_style = TextStyle::new(13.0, 400);
    let note_w = c.w - 32.0 - 44.0;
    let wrapped: Vec<(Vec<String>, Color, bool)> = notes
        .iter()
        .map(|(text, col, close)| (widgets::wrap(ui, text, &note_style, note_w, 3), *col, *close))
        .collect();
    let notes_h: f32 = wrapped.iter().map(|(l, _, _)| l.len() as f32 * lh(13.0) + 8.0).sum::<f32>()
        + if wrapped.is_empty() { 0.0 } else { 16.0 };
    let avail = c.bottom() - list_top - notes_h;
    let fit = (avail / ROW).floor().max(1.0) as usize;
    // With Wi-Fi off there are no networks to show or join.
    let total = if off { 0 } else { w.networks.len() };
    let per_page = if total > fit { fit.saturating_sub(1).max(1) } else { fit };
    let pages = total.div_ceil(per_page).max(1);
    let page = local.page.min(pages - 1);
    let shown: Vec<&wifi::Network> = w.networks.iter().skip(page * per_page).take(per_page).collect();
    let rows = shown.len().max(1) as f32 + if pages > 1 { 1.0 } else { 0.0 };
    let list = Rect::new(c.x, list_top, c.w, notes_h + rows * ROW);
    widgets::card(ui, list);
    let mut y = list.y;
    if !wrapped.is_empty() {
        y += 8.0;
        for (lines, color, close) in &wrapped {
            let h = lines.len() as f32 * lh(13.0);
            for (i, l) in lines.iter().enumerate() {
                widgets::text(ui, list.x + 16.0, y + 4.0 + i as f32 * lh(13.0), lh(13.0), l, note_style, *color);
            }
            if *close {
                let b = Rect::new(list.right() - 16.0 - 36.0, y + 4.0 + h / 2.0 - 16.0, 36.0, 32.0);
                let label = Label::new(ui.tr(""), 13.0).icon(Icon::X, 16.0);
                widgets::button(ui, b, ButtonKind::Plain, label, Action::Settings(Act::DismissJoin), true);
            }
            y += h + 8.0;
        }
        y += 8.0;
    }
    if shown.is_empty() {
        let text = ui.tr(if off {
            "Wi-Fi is off."
        } else if busy {
            "Looking for networks…"
        } else if w.scan_state == "done" {
            "The printer didn't find any Wi-Fi networks."
        } else {
            "Scan to see the networks the printer can reach."
        });
        if !wrapped.is_empty() {
            line(ui, list.x, y, list.w);
        }
        let style = TextStyle::new(15.0, 400);
        widgets::text(ui, list.x + 16.0, y + (ROW - lh(15.0)) / 2.0, lh(15.0), text, style, t.ink_3);
        return;
    }
    let can_join = w.scan_allowed && !busy && w.join.state != "joining" && n.power_pending.is_none();
    for (i, net) in shown.iter().enumerate() {
        if i > 0 || !wrapped.is_empty() {
            line(ui, list.x, y, list.w);
        }
        network_row(ui, Rect::new(list.x, y, list.w, ROW), net, can_join);
        y += ROW;
    }
    if pages > 1 {
        line(ui, list.x, y, list.w);
        let r = Rect::new(list.x + 16.0, y, list.w - 32.0, ROW);
        let first = page * per_page + 1;
        let last = (first + per_page - 1).min(total);
        let text = match s.language() {
            crate::data::i18n::Language::Hungarian => format!("{first}–{last} / {total}"),
            crate::data::i18n::Language::English => format!("{first}–{last} of {total}"),
            crate::data::i18n::Language::Russian => format!("{first}–{last} из {total}"),
            crate::data::i18n::Language::Chinese => format!("第 {first}–{last} 个，共 {total} 个"),
            crate::data::i18n::Language::Japanese => format!("{first}–{last} / {total}"),
        };
        widgets::text(ui, r.x, r.center_y() - lh(14.0) / 2.0, lh(14.0), &text, TextStyle::new(14.0, 400), t.ink_3);
        let next = Rect::new(r.right() - 96.0, r.center_y() - 22.0, 96.0, 44.0);
        let prev = Rect::new(next.x - 8.0 - 96.0, next.y, 96.0, 44.0);
        let label = Label::new(ui.tr("Back"), 15.0);
        widgets::button(
            ui,
            prev,
            ButtonKind::Plain,
            label,
            Action::Settings(Act::Page(page.saturating_sub(1))),
            page > 0,
        );
        let label = Label::new(ui.tr("More"), 15.0);
        widgets::button(ui, next, ButtonKind::Plain, label, Action::Settings(Act::Page(page + 1)), page + 1 < pages);
    }
}

fn line(ui: &mut Ui<Action>, x: f32, y: f32, w: f32) {
    let line = ui.theme.line;
    ui.push(Step::Box { r: Rect::new(x, y, w, 1.0), radius: 0.0, fill: line, ring: None });
}

/// The header's title and line: the network the printer is on and its address, as VO UI's `wifiLinkText`. With Wi-Fi
/// off, Ethernet when it's connected, or "Off"; with Wi-Fi turned on and not yet on a network, "Connecting…".
fn link_text(w: &Wifi, connecting: bool, language: crate::data::i18n::Language) -> (String, String) {
    let ethernet_or = |sub: &str| match (&w.ethernet.up, &w.ethernet.address) {
        (true, Some(a)) => ("Ethernet".to_string(), format!("Ethernet · {a}")),
        _ => ("Wi-Fi".to_string(), crate::data::i18n::text(language, sub).to_string()),
    };
    if !w.adapter {
        return ethernet_or("This printer has no Wi-Fi adapter.");
    }
    if w.enabled == Some(false) {
        return ethernet_or("Off");
    }
    if connecting && w.current.is_none() {
        return ("Wi-Fi".into(), crate::data::i18n::text(language, "Connecting…").into());
    }
    match (&w.current, &w.wifi.address) {
        (Some(cur), Some(a)) => (cur.ssid.clone(), format!("Wi-Fi · {a}")),
        (Some(cur), None) => (cur.ssid.clone(), "Wi-Fi".into()),
        (None, _) if w.ethernet.up => {
            ("Ethernet".into(), w.ethernet.address.as_ref().map_or("Ethernet".into(), |a| format!("Ethernet · {a}")))
        }
        (None, Some(a)) => (
            "Wi-Fi".into(),
            match language {
                crate::data::i18n::Language::Hungarian => format!("Csatlakozva · {a}"),
                crate::data::i18n::Language::English => format!("Connected, at {a}"),
                crate::data::i18n::Language::Russian => format!("Подключено, адрес {a}"),
                crate::data::i18n::Language::Chinese => format!("已连接，地址 {a}"),
                crate::data::i18n::Language::Japanese => format!("接続済み、アドレス {a}"),
            },
        ),
        (None, None) => ("Wi-Fi".into(), crate::data::i18n::text(language, "Not connected").into()),
    }
}

/// One network (the mockup's row): signal, name over band, lock, and Current or Join.
fn network_row(ui: &mut Ui<Action>, r: Rect, net: &wifi::Network, can_join: bool) {
    let t = ui.theme;
    let (ink, ink_3) = (t.ink, t.ink_3);
    let inner = r.inset_xy(16.0, 0.0);
    ui.push(Step::Icon { icon: signal_icon(net.signal), x: inner.x, y: r.center_y() - 10.0, size: 20.0, color: ink });
    let mut right = inner.right();
    if net.current {
        let current = ui.tr("Current");
        let (pw, ph) = widgets::pill_size(ui, current);
        widgets::pill(ui, right - pw, r.center_y() - ph / 2.0, current, Tone::Good);
        right -= pw + 12.0;
    } else if wifi::joinable(net) {
        let w = 32.0 + ui.measure(ui.tr("Join"), &TextStyle::new(15.0, CONTROL));
        let b = Rect::new(right - w, r.center_y() - 22.0, w, 44.0);
        let action = Action::Settings(Act::Join(net.ssid.clone()));
        widgets::button(ui, b, ButtonKind::Plain, Label::new(ui.tr("Join"), 15.0), action, can_join);
        right -= w + 12.0;
    }
    if net.security.as_deref().is_some_and(|sec| sec != "open") {
        ui.push(Step::Icon { icon: Icon::Lock, x: right - 15.0, y: r.center_y() - 7.5, size: 15.0, color: ink_3 });
        right -= 15.0 + 12.0;
    }
    let x = inner.x + 20.0 + 12.0;
    let band = wifi::band(net.frequency).unwrap_or("");
    let top = r.center_y() - (lh(16.0) + lh(12.0)) / 2.0;
    widgets::text_fit(ui, x, top, lh(16.0), &net.ssid, TextStyle::new(16.0, SEMIBOLD), ink, right - x);
    widgets::text(ui, x, top + lh(16.0), lh(12.0), band, TextStyle::new(12.0, 400), ink_3);
}
