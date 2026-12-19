//! Valve Oil's installer set the probe's Z offset (`[probe_air] z_offset`) back to QIDI's, and prints won't start until
//! the operator says they understand. Klipper's `vo_probe_offset_notice` holds the notice: `pending` until anyone
//! acknowledges it (here, VO UI, or Fluidd), and the offset before (`from`), QIDI's (`to`), and the print Z offset
//! change that prints as before (`adjust`). While it's pending, the notice covers every screen, takes every touch,
//! and closes only when Klipper says it was acknowledged.

use super::Action;
use crate::data::files::truthy;
use crate::data::printer::{Klippy, Printer};
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::step::{Ring, Step};
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};
use std::time::Instant;

/// Valve Oil's Klipper object holding the notice.
pub const OBJECT: &str = "vo_probe_offset_notice";
/// The command that acknowledges it.
pub const ACKNOWLEDGE: &str = "VO_PROBE_OFFSET_ACKNOWLEDGE";
pub const TITLE: &str = "Your probe Z offset was reset";
const CONFIRM: &str = "Prints won't start until you confirm.";

/// The notice while it's pending: the offsets in mm, each None when Valve Oil couldn't say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Notice {
    pub from: Option<f64>,
    pub to: Option<f64>,
    pub adjust: Option<f64>,
}

/// The notice when Klipper has it pending; None without the object (a Valve Oil without it) or once acknowledged.
pub fn read(p: &Printer) -> Option<Notice> {
    let o = p.status.get(OBJECT)?;
    if !truthy(&o["pending"]) {
        return None;
    }
    let mm = |field: &str| o[field].as_f64().filter(|v| v.is_finite());
    Some(Notice { from: mm("from"), to: mm("to"), adjust: mm("adjust") })
}

/// The notice to show: pending while Klipper is ready, so it never hides Klipper stopped's restarts.
pub fn shown(s: &State) -> Option<Notice> {
    (s.connected && s.printer.klippy == Klippy::Ready).then(|| read(&s.printer)).flatten()
}

/// Millimetres to 3 places, with VO UI's minus sign and no "−0.000".
fn mm(v: f64) -> String {
    let v = (v * 1000.0).round() / 1000.0;
    if v < 0.0 {
        format!("−{:.3}", -v)
    } else {
        format!("{:.3}", v.abs())
    }
}

/// Millimetres to 3 places with their sign: "+0.150", "−0.150".
fn signed(v: f64) -> String {
    let text = mm(v);
    if text.starts_with('−') {
        text
    } else {
        format!("+{text}")
    }
}

/// The notice's paragraphs. Without all three offsets, the first, which tells them, is left out, and without `adjust`,
/// the change to print as before is too.
pub fn paragraphs(n: &Notice, language: crate::data::i18n::Language) -> Vec<String> {
    let mut out = Vec::with_capacity(3);
    if let (Some(from), Some(to), Some(adjust)) = (n.from, n.to, n.adjust) {
        out.push(match language {
            crate::data::i18n::Language::Hungarian => {
                let way = if adjust > 0.0 { "közelebb" } else { "távolabb" };
                format!(
                    "A Valve Oil visszaállította a szonda gyári Z-eltolását ({} mm). Eddig {} mm volt. Az első réteg így {} mm-rel {way} kerül az asztalhoz képest.",
                    mm(to), mm(from), mm(adjust.abs()),
                )
            }
            crate::data::i18n::Language::English => {
                let way = if adjust > 0.0 { "closer to" } else { "farther from" };
                format!(
                    "Valve Oil set the probe's Z offset back to QIDI's {} mm. It was {} mm, so prints now come out {} mm {way} the bed than before.",
                    mm(to), mm(from), mm(adjust.abs()),
                )
            }
            crate::data::i18n::Language::Russian => {
                let way = if adjust > 0.0 { "ближе к столу" } else { "дальше от стола" };
                format!(
                    "Valve Oil вернул смещение Z датчика к значению QIDI: {} мм. Было {} мм, поэтому теперь модель печатается на {} мм {way}, чем раньше.",
                    mm(to), mm(from), mm(adjust.abs()),
                )
            }
            crate::data::i18n::Language::Chinese => {
                let way = if adjust > 0.0 { "更靠近热床" } else { "更远离热床" };
                format!(
                    "Valve Oil 已将探针的 Z 偏移恢复为 QIDI 的 {} mm。原来为 {} mm，因此现在打印结果比之前{way} {} mm。",
                    mm(to), mm(from), mm(adjust.abs()),
                )
            }
            crate::data::i18n::Language::Japanese => {
                let way = if adjust > 0.0 { "ベッドに近く" } else { "ベッドから遠く" };
                format!(
                    "Valve Oil がプローブの Z オフセットを QIDI の {} mm に戻しました。以前は {} mm だったため、印刷は以前より {2} mm {way}なります。",
                    mm(to), mm(from), mm(adjust.abs()),
                )
            }
        });
    }
    let mut how = match language {
        crate::data::i18n::Language::Hungarian => {
            "Mostantól csak a nyomtatási Z-eltolást állítsd. A gép megőrzi a nyomtatások között.".to_string()
        }
        crate::data::i18n::Language::English => {
            "From now on, set the Z offset only with the print Z offset, which the printer saves between prints."
                .to_string()
        }
        crate::data::i18n::Language::Russian => {
            "Теперь задавайте смещение Z только через смещение Z печати: принтер сохраняет его между заданиями."
                .to_string()
        }
        crate::data::i18n::Language::Chinese => {
            "今后请只用打印 Z 偏移来设置 Z 偏移，打印机会在打印之间保存它。".to_string()
        }
        crate::data::i18n::Language::Japanese => {
            "今後、Z オフセットは印刷の Z オフセットだけで設定してください。プリンターは印刷をまたいで保存します。"
                .to_string()
        }
    };
    if let Some(adjust) = n.adjust {
        match language {
            crate::data::i18n::Language::Hungarian => {
                how.push_str(&format!(" A korábbi nyomtatáshoz módosítsd ennyivel · {} mm.", signed(adjust)));
            }
            crate::data::i18n::Language::English => {
                how.push_str(&format!(" To print as before, change it by {} mm.", signed(adjust)));
            }
            crate::data::i18n::Language::Russian => {
                how.push_str(&format!(" Чтобы печатать как раньше, измените его на {} мм.", signed(adjust)));
            }
            crate::data::i18n::Language::Chinese => {
                how.push_str(&format!("如需按原样打印，请将其调整 {} mm。", signed(adjust)));
            }
            crate::data::i18n::Language::Japanese => {
                how.push_str(&format!("以前と同じように印刷するには、{} mm 調整してください。", signed(adjust)));
            }
        }
    }
    out.push(how);
    out.push(crate::data::i18n::text(language, CONFIRM).into());
    out
}

/// Where the acknowledgement stands on this screen.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Ack {
    #[default]
    Idle,
    /// Sent; Moonraker hasn't answered.
    Sending,
    /// Moonraker answered; waiting a moment for Klipper's status to say the notice went.
    Sent(Instant),
    /// Klipper refused it, with its message.
    Failed(String),
}

impl Ack {
    pub fn busy(&self) -> bool {
        matches!(self, Ack::Sending | Ack::Sent(_))
    }
}

/// What a touch on the notice asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// I understand.
    Acknowledge,
    /// Anywhere else: nothing, so nothing under the notice takes it.
    Covered,
}

const CARD_W: f32 = 680.0;
const PAD: f32 = 28.0;
const ICON: f32 = 34.0;
const TITLE_SIZE: f32 = 26.0;
const BODY_SIZE: f32 = 17.0;
const ERROR_SIZE: f32 = 15.0;
const BUTTON_H: f32 = 60.0;
const GAP: f32 = 14.0;

/// Draws the notice over the whole screen, rail and top bar too.
pub fn draw(ui: &mut Ui<Action>, notice: &Notice, ack: &Ack) {
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    let t = ui.theme;
    ui.push(Step::Box {
        r: screen,
        radius: 0.0,
        fill: crate::gfx::color::Color::hex_alpha(0x000000, 0.78),
        ring: None,
    });
    ui.hit(screen, Action::ProbeNotice(Act::Covered));

    let inner_w = CARD_W - 2.0 * PAD;
    let title = TextStyle::new(TITLE_SIZE, BOLD);
    let title_x = ICON + 14.0;
    let title_lines = widgets::wrap(ui, ui.tr(TITLE), &title, inner_w - title_x, 2);
    let body = TextStyle::new(BODY_SIZE, 400);
    let last = TextStyle::new(BODY_SIZE, SEMIBOLD);
    let texts = paragraphs(notice, ui.locale());
    let blocks: Vec<(Vec<String>, TextStyle)> = texts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let style = if i + 1 == texts.len() { last } else { body };
            (widgets::wrap(ui, p, &style, inner_w, 5), style)
        })
        .collect();
    let error = match ack {
        Ack::Failed(message) => {
            let style = TextStyle::new(ERROR_SIZE, SEMIBOLD);
            widgets::wrap(ui, message, &style, inner_w - 26.0, 2)
        }
        _ => Vec::new(),
    };

    let title_h = (title_lines.len() as f32 * lh(TITLE_SIZE)).max(ICON);
    let body_h: f32 = blocks.iter().map(|(lines, _)| lines.len() as f32 * lh(BODY_SIZE)).sum::<f32>()
        + GAP * (blocks.len().saturating_sub(1)) as f32;
    let error_h = if error.is_empty() { 0.0 } else { error.len() as f32 * lh(ERROR_SIZE) + GAP };
    let h = (PAD + title_h + 18.0 + body_h + 22.0 + error_h + BUTTON_H + PAD).min(screen.h - 16.0);
    let card = screen.center(CARD_W, h);
    ui.push(Step::Box { r: card, radius: 16.0, fill: t.surface, ring: Some(Ring::inset(t.warn, 3.0)) });
    let inner = card.inset(PAD);

    let mut y = inner.y;
    ui.push(Step::Icon {
        icon: Icon::TriangleAlert,
        x: inner.x,
        y: y + (lh(TITLE_SIZE) - ICON) / 2.0,
        size: ICON,
        color: t.warn,
    });
    for line in &title_lines {
        widgets::text(ui, inner.x + title_x, y, lh(TITLE_SIZE), line, title, t.warn);
        y += lh(TITLE_SIZE);
    }
    y = inner.y + title_h + 18.0;
    for (i, (lines, style)) in blocks.iter().enumerate() {
        if i > 0 {
            y += GAP;
        }
        let color = if i + 1 == blocks.len() { t.ink } else { t.ink_2 };
        for line in lines {
            widgets::text(ui, inner.x, y, lh(BODY_SIZE), line, *style, color);
            y += lh(BODY_SIZE);
        }
    }

    let button = Rect::new(inner.x, inner.bottom() - BUTTON_H, inner.w, BUTTON_H);
    if !error.is_empty() {
        let mut ey = button.y - GAP - error.len() as f32 * lh(ERROR_SIZE);
        let size = 17.0;
        ui.push(Step::Icon {
            icon: Icon::CircleAlert,
            x: inner.x,
            y: ey + (lh(ERROR_SIZE) - size) / 2.0,
            size,
            color: t.bad,
        });
        let style = TextStyle::new(ERROR_SIZE, SEMIBOLD);
        for line in &error {
            widgets::text(ui, inner.x + 26.0, ey, lh(ERROR_SIZE), line, style, t.bad);
            ey += lh(ERROR_SIZE);
        }
    }
    let action = Action::ProbeNotice(Act::Acknowledge);
    if ack.busy() {
        let label = Label::new(ui.tr("Confirming…"), 18.0).icon(Icon::LoaderCircle, 20.0);
        widgets::button(ui, button, ButtonKind::Primary, label, action, false);
    } else {
        widgets::button(ui, button, ButtonKind::Primary, Label::new(ui.tr("I understand"), 18.0), action, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::commands::Call;
    use crate::gfx::color::Theme;
    use crate::gfx::text::Fonts;
    use crate::screens::{build, Look, View};
    use serde_json::{json, Value};
    use std::path::Path;

    fn load(name: &str) -> (State, View) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        crate::fixture::load(&path).unwrap()
    }

    fn printer(status: Value) -> Printer {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["webhooks", OBJECT]}));
        p.merge(&status);
        p
    }

    fn targets(s: &State, v: &View) -> Vec<Action> {
        let fonts = Fonts::new();
        let look = Look { theme: Theme::dark(None), logo: None, mark: None, big_mark: None };
        build(s, &look, v, &fonts, None).hits.into_iter().map(|(_, a)| a).collect()
    }

    #[test]
    fn reads_the_notice_only_while_pending() {
        assert_eq!(read(&Printer::default()), None, "a Valve Oil without the object shows nothing");
        let p = printer(json!({OBJECT: {"pending": true, "from": -0.08, "to": 0.0, "adjust": 0.08}}));
        assert_eq!(read(&p), Some(Notice { from: Some(-0.08), to: Some(0.0), adjust: Some(0.08) }));
        let p = printer(json!({OBJECT: {"pending": true, "from": null, "to": null, "adjust": null}}));
        assert_eq!(read(&p), Some(Notice { from: None, to: None, adjust: None }));
        let p = printer(json!({OBJECT: {"pending": false, "from": -0.08, "to": 0.0, "adjust": 0.08}}));
        assert_eq!(read(&p), None, "acknowledged");
        let mut p = printer(json!({OBJECT: {"pending": true, "from": 0.1, "to": 0.0, "adjust": -0.1}}));
        p.merge(&json!({OBJECT: {"pending": false}}));
        assert_eq!(read(&p), None, "acknowledged anywhere closes it here");
    }

    #[test]
    fn the_text_says_which_way_and_by_how_much() {
        let closer = Notice { from: Some(-0.08), to: Some(0.0), adjust: Some(0.08) };
        assert_eq!(
            paragraphs(&closer, crate::data::i18n::Language::English),
            [
                "Valve Oil set the probe's Z offset back to QIDI's 0.000 mm. It was −0.080 mm, so prints now come out \
                 0.080 mm closer to the bed than before.",
                "From now on, set the Z offset only with the print Z offset, which the printer saves between prints. To \
                 print as before, change it by +0.080 mm.",
                "Prints won't start until you confirm.",
            ]
        );
        let farther = Notice { from: Some(0.125), to: Some(-0.02), adjust: Some(-0.145) };
        let text = paragraphs(&farther, crate::data::i18n::Language::English);
        assert!(text[0].contains("QIDI's −0.020 mm. It was 0.125 mm"), "{}", text[0]);
        assert!(text[0].contains("come out 0.145 mm farther from the bed"), "{}", text[0]);
        assert!(text[1].ends_with("change it by −0.145 mm."), "{}", text[1]);
        assert_eq!(mm(-0.0001), "0.000", "no negative zero");
        assert_eq!(signed(0.0004), "+0.000");
    }

    #[test]
    fn without_the_offsets_only_the_last_two_paragraphs_show() {
        let none = Notice { from: None, to: None, adjust: None };
        assert_eq!(
            paragraphs(&none, crate::data::i18n::Language::English),
            [
                "From now on, set the Z offset only with the print Z offset, which the printer saves between prints.",
                "Prints won't start until you confirm.",
            ]
        );
        let no_from = Notice { from: None, to: Some(0.0), adjust: Some(0.05) };
        let text = paragraphs(&no_from, crate::data::i18n::Language::English);
        assert_eq!(text.len(), 2);
        assert!(text[0].ends_with("change it by +0.050 mm."));
    }

    #[test]
    fn the_notice_covers_every_screen_and_takes_every_touch() {
        let (s, v) = load("probe-notice.json");
        assert!(shown(&s).is_some());
        let fonts = Fonts::new();
        let look = Look { theme: Theme::dark(None), logo: None, mark: None, big_mark: None };
        for tab in [super::super::Tab::Home, super::super::Tab::Files, super::super::Tab::Settings] {
            let v = View { tab, ..v.clone() };
            let frame = build(&s, &look, &v, &fonts, None);
            for (x, y) in [(10.0, 10.0), (40.0, 300.0), (790.0, 20.0), (400.0, 100.0)] {
                assert_eq!(frame.hit_at(x, y), Some(Action::ProbeNotice(Act::Covered)), "{tab:?} at {x},{y}");
            }
            let offered = targets(&s, &v);
            assert!(offered.contains(&Action::ProbeNotice(Act::Acknowledge)));
        }
        // Sending: no second acknowledgement.
        let busy = View { probe_notice: Ack::Sending, ..v.clone() };
        assert!(!targets(&s, &busy).contains(&Action::ProbeNotice(Act::Acknowledge)));
        // A refusal: the button comes back.
        let failed = View { probe_notice: Ack::Failed("Klipper said no".into()), ..v.clone() };
        assert!(targets(&s, &failed).contains(&Action::ProbeNotice(Act::Acknowledge)));
        // Acknowledged: gone.
        let mut done = s;
        done.printer.merge(&json!({OBJECT: {"pending": false}}));
        assert!(shown(&done).is_none());
        assert!(!targets(&done, &v).iter().any(|a| matches!(a, Action::ProbeNotice(_))));
    }

    #[test]
    fn hidden_while_klipper_is_not_ready() {
        let (mut s, _) = load("probe-notice.json");
        s.printer.merge(&json!({"webhooks": {"state": "shutdown"}}));
        assert!(shown(&s).is_none(), "Klipper stopped's restarts stay reachable");
    }

    #[test]
    fn subscribed_and_acknowledged_with_valve_oils_command() {
        let (s, _) = load("probe-notice.json");
        assert_eq!(s.printer.subscription()["objects"][OBJECT], Value::Null, "subscribed in full");
        assert_eq!(
            crate::data::commands::probe_offset_acknowledge(),
            Call::gcode("VO_PROBE_OFFSET_ACKNOWLEDGE".into())
        );
    }
}
