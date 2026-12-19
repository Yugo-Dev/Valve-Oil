//! Writing a slot's spool tag from its filament page (mockups `tag-write-ready` and `tag-write`), as VO UI's
//! `TagWriteDialog` writes it: a card over the page asks for the tag's format, QIDI or OpenSpool, starting on the last
//! one written; Write saves the slot with the picked filament and color, then `VO_BOX_RFID_WRITE` writes them to the
//! tag, while the card follows Valve Oil's write (`vo_box_rfid.job`) and says how it ended, in VO UI's words.

use super::BoxAction;
use crate::data::box_model::TagFormat;
use crate::data::printer::Printer;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::text::TextStyle;
use crate::screens::Action;
use crate::ui::frame::Ui;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};
use serde_json::Value;

/// Where a write is.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// The format is picked; nothing is sent yet.
    Ready,
    Running,
    Done,
    /// Failed, with the printer's message when the command itself failed.
    Failed(Option<String>),
}

/// A write started from the filament page.
#[derive(Clone, Debug, PartialEq)]
pub struct TagRun {
    pub slot: usize,
    /// The job number before this write; the write's job is a later one.
    pub after: u64,
    pub filament: String,
    pub color: Color,
    /// The Box turns the spool itself (nothing fed from the slot); else the operator turns it by hand.
    pub turns: bool,
    /// The format picked, or None while the card shows the last one written (`State::tag_format`).
    pub format: Option<TagFormat>,
    pub phase: Phase,
}

impl TagRun {
    /// The format the card shows: the one picked, else the last one written.
    pub fn format(&self, stored: TagFormat) -> TagFormat {
        self.format.unwrap_or(stored)
    }
}

/// How a write ended (`vo_box_rfid.job.result`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobResult {
    pub written: bool,
    pub verified: bool,
    pub layout: String,
    pub reason: Option<String>,
    /// `openspool_tag`: the tag can't hold an OpenSpool record.
    pub refusal: Option<String>,
    /// For an OpenSpool write, the library filament the Box sets the slot to from the tag, None when none matches.
    pub reads_as: Option<String>,
}

/// `vo_box_rfid.job`, as far as the card reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub run: u64,
    pub action: String,
    pub test: bool,
    pub seconds: Option<f64>,
    pub elapsed: f64,
    pub turn: f64,
    pub turned: f64,
    pub lost: f64,
    pub result: Option<JobResult>,
}

pub fn job(p: &Printer) -> Option<Job> {
    let j = p.get("vo_box_rfid", "job");
    if !j.is_object() {
        return None;
    }
    let r = &j["result"];
    Some(Job {
        run: j["run"].as_u64().unwrap_or(0),
        action: j["action"].as_str().unwrap_or("").to_string(),
        test: j["test"].as_bool().unwrap_or(false),
        seconds: j["seconds"].as_f64(),
        elapsed: j["elapsed"].as_f64().unwrap_or(0.0),
        turn: j["turn"].as_f64().unwrap_or(0.0).abs(),
        turned: j["turned"].as_f64().unwrap_or(0.0),
        lost: j["lost"].as_f64().unwrap_or(0.0),
        result: r.is_object().then(|| JobResult {
            written: r["written"].as_bool().unwrap_or(false),
            verified: r["verified"].as_bool().unwrap_or(false),
            layout: r["layout"].as_str().unwrap_or("").to_string(),
            reason: r["reason"].as_str().map(String::from),
            refusal: r["refusal"].as_str().map(String::from),
            reads_as: r["reads_as"].as_str().map(String::from),
        }),
    })
}

/// This write's job, once the printer reports it.
fn mine(p: &Printer, run: &TagRun) -> Option<Job> {
    job(p).filter(|j| j.run > run.after && j.action == "write" && !j.test)
}

/// The filament the Box sets a slot to from the written tag: the one written, or for an OpenSpool tag the library's
/// match (None when none matches). Until the printer reports the result, the one written.
pub fn sets(p: &Printer, format: TagFormat, filament: &str, after: u64) -> Option<String> {
    if format != TagFormat::OpenSpool {
        return Some(filament.to_string());
    }
    match job(p).filter(|j| j.run > after && j.action == "write" && !j.test).and_then(|j| j.result) {
        Some(r) => r.reads_as,
        None => Some(filament.to_string()),
    }
}

/// Whether the Box turns the spool: matches `box_rfid.py`'s `_slot_empty` (QIDI counts the slot empty, neither
/// `slot_sync` nor `last_load_slot` names it, and its inlet sensor sees no filament).
pub fn turns(p: &Printer, slot: usize) -> bool {
    let name = format!("slot{slot}");
    let fed = p.variable(&name);
    if fed.as_f64().or_else(|| fed.as_str().and_then(|v| v.parse().ok())) != Some(0.0) {
        return false;
    }
    if p.variable("slot_sync").as_str() == Some(name.as_str())
        || p.variable("last_load_slot").as_str() == Some(name.as_str())
    {
        return false;
    }
    p.num(&format!("box_stepper {name}"), "runout_button") == Some(1.0)
}

/// `refusal`: why a tag wasn't written, in the operator's terms.
fn refusal(r: &JobResult, language: crate::data::i18n::Language) -> String {
    if r.refusal.as_deref() == Some("openspool_tag") {
        return crate::data::i18n::text(language, OPENSPOOL_REFUSAL).into();
    }
    refusal_for(&r.layout, r.reason.as_deref(), language)
}

const OPENSPOOL_REFUSAL: &str =
    "This tag can’t hold an OpenSpool record. Use an NTAG215 or NTAG216 tag, or write it as QIDI.";
const OPENSPOOL_HINT: &str = "OpenSpool needs an NTAG215 or NTAG216 tag.";
const NO_MATCH: &str = "No filament in the library matches it, so the Box doesn’t set the slot from this tag.";

fn refusal_for(layout: &str, reason: Option<&str>, language: crate::data::i18n::Language) -> String {
    let brand = match layout {
        "anycubic" => Some("Anycubic"),
        "elegoo" => Some("Elegoo"),
        "creality" => Some("Creality"),
        "tigertag" => Some("TigerTag"),
        "opentag3d" => Some("OpenTag3D"),
        _ => None,
    };
    if let Some(brand) = brand {
        return match language {
            crate::data::i18n::Language::Hungarian => format!("A Box olvassa a(z) {brand} adatait. A Valve Oil csak üres, QIDI-, OpenSpool- vagy korábban saját maga által írt címkére ír."),
            crate::data::i18n::Language::English => format!("It holds {brand} data, which the Box already reads. Valve Oil writes only blank tags, QIDI spools’ tags, OpenSpool tags, and tags it wrote before."),
            crate::data::i18n::Language::Chinese => format!("它包含 {brand} 数据，Box 已经可以读取。Valve Oil 只写入空白标签、QIDI 料盘的标签、OpenSpool 标签以及它之前写入的标签。"),
            crate::data::i18n::Language::Japanese => format!("このタグには Box が読み取れる {brand} のデータが入っています。Valve Oil が書き込むのは、空のタグ、QIDI スプールのタグ、OpenSpool のタグ、以前に Valve Oil が書き込んだタグだけです。"),
            crate::data::i18n::Language::Russian => format!("Метка содержит данные {brand}, которые Box уже читает. Valve Oil записывает только пустые метки, метки катушек QIDI, метки OpenSpool и ранее записанные им метки."),
        };
    }
    match (language, layout, reason) {
        (crate::data::i18n::Language::Hungarian, "bambu", _) => {
            "A Box olvassa ezt a Bambu Lab címkét, de az nem írható újra.".into()
        }
        (crate::data::i18n::Language::English, "bambu", _) => {
            "It’s a Bambu Lab tag, which the Box already reads. Bambu tags can’t be rewritten.".into()
        }
        (crate::data::i18n::Language::Chinese, "bambu", _) => {
            "这是 Bambu Lab 标签，Box 已经可以读取。Bambu 标签无法重写。".into()
        }
        (crate::data::i18n::Language::Japanese, "bambu", _) => {
            "これは Box がすでに読み取れる Bambu Lab のタグです。Bambu のタグは書き換えられません。".into()
        }
        (crate::data::i18n::Language::Russian, "bambu", _) => {
            "Это метка Bambu Lab, которую Box уже читает. Метки Bambu нельзя перезаписать.".into()
        }
        (crate::data::i18n::Language::Hungarian, "locked", _) => "A címke írásvédett.".into(),
        (crate::data::i18n::Language::English, "locked", _) => "The tag is locked against writing.".into(),
        (crate::data::i18n::Language::Chinese, "locked", _) => "标签已锁定，无法写入。".into(),
        (crate::data::i18n::Language::Japanese, "locked", _) => "タグは書き込み禁止になっています。".into(),
        (crate::data::i18n::Language::Russian, "locked", _) => "Метка защищена от записи.".into(),
        (crate::data::i18n::Language::Hungarian, "unsupported", _) => {
            "A Box ezt a címkét nem tudja írni. Használj MIFARE Classic 1K, NTAG213, 215 vagy 216 címkét.".into()
        }
        (crate::data::i18n::Language::English, "unsupported", _) => {
            "The Box can’t write this kind of tag. Use a MIFARE Classic 1K or NTAG213, 215, or 216 tag.".into()
        }
        (crate::data::i18n::Language::Chinese, "unsupported", _) => {
            "Box 无法写入这种标签。请使用 MIFARE Classic 1K 或 NTAG213、215、216 标签。".into()
        }
        (crate::data::i18n::Language::Japanese, "unsupported", _) => {
            "Box はこの種類のタグに書き込めません。MIFARE Classic 1K か、NTAG213、215、216 のタグを使ってください。"
                .into()
        }
        (crate::data::i18n::Language::Russian, "unsupported", _) => {
            "Box не может записать метку этого типа. Используйте MIFARE Classic 1K либо NTAG213, 215 или 216.".into()
        }
        (crate::data::i18n::Language::Hungarian, _, Some(r)) => format!("Címke · {r}."),
        (crate::data::i18n::Language::English, _, Some(r)) => format!("The tag {r}."),
        (crate::data::i18n::Language::Chinese, _, Some(r)) => format!("标签{r}。"),
        (crate::data::i18n::Language::Japanese, _, Some(r)) => format!("タグ：{r}。"),
        (crate::data::i18n::Language::Russian, _, Some(r)) => format!("Метка: {r}."),
        (crate::data::i18n::Language::Hungarian, _, _) => "A címke adatait a Valve Oil nem írja felül.".into(),
        (crate::data::i18n::Language::English, _, _) => "The tag holds data Valve Oil doesn’t write over.".into(),
        (crate::data::i18n::Language::Chinese, _, _) => "标签包含 Valve Oil 不会覆盖的数据。".into(),
        (crate::data::i18n::Language::Japanese, _, _) => {
            "タグには Valve Oil が上書きしないデータが入っています。".into()
        }
        (crate::data::i18n::Language::Russian, _, _) => {
            "Метка содержит данные, которые Valve Oil не перезаписывает.".into()
        }
    }
}

/// How a failed write ended: (bold first sentence, the rest).
fn failure(
    p: &Printer,
    run: &TagRun,
    message: Option<&str>,
    language: crate::data::i18n::Language,
) -> (String, String) {
    match mine(p, run).and_then(|j| j.result) {
        Some(r) if !r.written => {
            (crate::data::i18n::text(language, "Tag not written.").into(), refusal(&r, language))
        }
        Some(r) if !r.verified => (
            crate::data::i18n::text(language, "Tag not written.").into(),
            crate::data::i18n::text(language, "The tag didn’t read back as written; it may have moved away mid-write.").into(),
        ),
        Some(_) => (String::new(), message.unwrap_or("").to_string()),
        None if message.is_none() || mine(p, run).is_some() => (
            crate::data::i18n::text(language, "No tag came past the reader.").into(),
            crate::data::i18n::text(language, "The Box reads a tag only on the side of the spool facing the reader. If the tag is on the other side, turn the spool over and try again.").into(),
        ),
        None => (String::new(), message.unwrap_or("").to_string()),
    }
}

/// The card over the filament page.
pub fn draw(ui: &mut Ui<Action>, p: &Printer, run: &TagRun, can_write: bool, stored: TagFormat) {
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent_ink) = (t.ink, t.ink_2, t.ink_3, t.accent_ink);
    let format = run.format(stored);
    widgets::dim(ui, screen);
    // A touch outside the card closes it, as VO UI's dialog closes; the write carries on, and one not started yet
    // goes back to the filament page.
    ui.hit(screen, BoxAction::TagClose.into());
    let body = TextStyle::new(15.0, 400);
    let inner_w = 500.0 - 40.0;
    let message: Vec<(String, TextStyle, crate::gfx::color::Color)> = match &run.phase {
        Phase::Ready => Vec::new(),
        Phase::Running => {
            let text = if run.turns {
                ui.tr("The Box turns the spool backward until its tag comes past the reader, about one turn at most.")
            } else {
                ui.tr("Filament is fed from this slot, so the Box can’t turn the spool. Turn it slowly backward by hand for up to a minute.")
            };
            vec![(text.to_string(), body, ink_2)]
        }
        Phase::Done => vec![
            (ui.tr("Tag written and checked.").into(), TextStyle::new(15.0, BOLD), t.good),
            (
                match (ui.locale(), sets(p, format, &run.filament, run.after)) {
                    (_, None) => ui.tr(NO_MATCH).to_string(),
                    (crate::data::i18n::Language::Hungarian, Some(name)) => {
                        format!("A tekercs betöltésekor a Box-hely beállítása mindig {name} lesz.")
                    }
                    (crate::data::i18n::Language::English, Some(name)) => {
                        format!("Whenever this spool is loaded into a Box slot, the slot is set to {name}.")
                    }
                    (crate::data::i18n::Language::Chinese, Some(name)) => {
                        format!("每当此料盘加载到 Box 槽位时，该槽位都会设置为 {name}。")
                    }
                    (crate::data::i18n::Language::Japanese, Some(name)) => {
                        format!(
                            "このスプールを Box のスロットにロードするたびに、そのスロットは {name} に設定されます。"
                        )
                    }
                    (crate::data::i18n::Language::Russian, Some(name)) => {
                        format!("При загрузке этой катушки в ячейку Box для ячейки будет задано: {name}.")
                    }
                },
                body,
                ink_2,
            ),
            (ui.tr("If the spool has a tag on the other side, flip it over before writing again.").into(), body, ink_2),
        ],
        Phase::Failed(m) => {
            let (lead, rest) = failure(p, run, m.as_deref(), ui.locale());
            let mut out = Vec::new();
            if !lead.is_empty() {
                out.push((lead, TextStyle::new(15.0, BOLD), t.bad));
            }
            out.push((rest, body, ink_2));
            out
        }
    };
    let lines: Vec<(String, TextStyle, crate::gfx::color::Color)> = message
        .iter()
        .flat_map(|(text, style, color)| {
            widgets::wrap(ui, text, style, inner_w, 4).into_iter().map(move |l| (l, *style, *color))
        })
        .collect();
    let running = run.phase == Phase::Running;
    let lost = running && mine(p, run).is_some_and(|j| j.lost > 0.0);
    let progress_h = if running { 12.0 + lh(13.0) + 4.0 + 8.0 } else { 0.0 } + if lost { 6.0 + lh(13.0) } else { 0.0 };
    // The format row keeps room for its OpenSpool line, so the card doesn't move as the format changes.
    let ready = run.phase == Phase::Ready;
    let ready_h = if ready { lh(11.0) + 6.0 + 52.0 + 6.0 + lh(14.0) } else { 0.0 };
    let h = 20.0 + 48.0 + 12.0 + lines.len() as f32 * lh(15.0) + ready_h + progress_h + 16.0 + 52.0 + 20.0;
    let card = screen.center(500.0, h);
    widgets::card(ui, card);
    ui.hit(card, Action::Dismiss);
    let inner = card.inset(20.0);
    widgets::spool(ui, inner.x + 24.0, inner.y + 24.0, 48.0, Some(run.color), true, run.phase == Phase::Running);
    let tx = inner.x + 48.0 + 12.0;
    let label = match ui.locale() {
        crate::data::i18n::Language::Hungarian => {
            format!("Címkeírás · Box {} · {}", run.slot / 4 + 1, crate::data::qbox::slot_label(run.slot))
        }
        crate::data::i18n::Language::English => {
            format!("Write tag · Box {} · {}", run.slot / 4 + 1, crate::data::qbox::slot_label(run.slot))
        }
        crate::data::i18n::Language::Chinese => {
            format!("写入标签 · Box {} · {}", run.slot / 4 + 1, crate::data::qbox::slot_label(run.slot))
        }
        crate::data::i18n::Language::Japanese => {
            format!("タグに書き込む · Box {} · {}", run.slot / 4 + 1, crate::data::qbox::slot_label(run.slot))
        }
        crate::data::i18n::Language::Russian => {
            format!("Запись метки · Box {} · {}", run.slot / 4 + 1, crate::data::qbox::slot_label(run.slot))
        }
    };
    widgets::section_label(ui, tx, inner.y + 4.0, &label);
    let name_style = TextStyle::new(19.0, BOLD);
    widgets::text_fit(
        ui,
        tx,
        inner.y + 4.0 + lh(11.0) + 2.0,
        lh(19.0),
        &run.filament,
        name_style,
        ink,
        inner.right() - tx,
    );
    let mut y = inner.y + 48.0 + 12.0;
    for (line, style, color) in &lines {
        widgets::text(ui, inner.x, y, lh(15.0), line, *style, *color);
        y += lh(15.0);
    }
    if ready {
        widgets::section_label(ui, inner.x, y, ui.tr("Tag format"));
        y += lh(11.0) + 6.0;
        let (left, right) = Rect::new(inner.x, y, inner.w, 52.0).split_left((inner.w - 8.0) / 2.0, 8.0);
        for (r, f) in [(left, TagFormat::Qidi), (right, TagFormat::OpenSpool)] {
            let kind = if f == format { ButtonKind::On } else { ButtonKind::Plain };
            widgets::button(ui, r, kind, Label::new(f.label(), 16.0), BoxAction::TagFormat(f).into(), true);
        }
        y += 52.0 + 6.0;
        if format == TagFormat::OpenSpool {
            let hint = ui.tr(OPENSPOOL_HINT);
            widgets::text_fit(ui, inner.x, y, lh(14.0), hint, TextStyle::new(14.0, 400), ink_3, inner.w);
        }
    }
    if run.phase == Phase::Running {
        y += 12.0;
        let j = mine(p, run);
        let (now, right, pct) = match &j {
            Some(j) if run.turns && j.turn > 0.0 => (
                ui.tr("Turning the spool to find its tag…"),
                match ui.locale() {
                    crate::data::i18n::Language::Hungarian => format!("{:.0} / {:.0} mm", j.turned, j.turn),
                    crate::data::i18n::Language::English => format!("{:.0} of {:.0} mm", j.turned, j.turn),
                    crate::data::i18n::Language::Chinese => format!("{:.0} / {:.0} mm", j.turned, j.turn),
                    crate::data::i18n::Language::Japanese => format!("{:.0} / {:.0} mm", j.turned, j.turn),
                    crate::data::i18n::Language::Russian => format!("{:.0} из {:.0} мм", j.turned, j.turn),
                },
                j.turned / j.turn,
            ),
            Some(j) if !run.turns && j.seconds.is_some() => {
                let secs = j.seconds.unwrap_or(0.0);
                let left = (secs - j.elapsed).max(0.0).round();
                let right = match ui.locale() {
                    crate::data::i18n::Language::Hungarian => format!("Még {left:.0} mp"),
                    crate::data::i18n::Language::English => format!("{left:.0} s left"),
                    crate::data::i18n::Language::Chinese => format!("剩余 {left:.0} 秒"),
                    crate::data::i18n::Language::Japanese => format!("残り {left:.0} 秒"),
                    crate::data::i18n::Language::Russian => format!("осталось {left:.0} с"),
                };
                (ui.tr("Turn the spool slowly backward by hand…"), right, j.elapsed / secs.max(1.0))
            }
            _ if run.turns => (ui.tr("Turning the spool to find its tag…"), String::new(), 0.0),
            _ => (ui.tr("Turn the spool slowly backward by hand…"), String::new(), 0.0),
        };
        let small = TextStyle::new(13.0, SEMIBOLD);
        widgets::text(ui, inner.x, y, lh(13.0), now, small, accent_ink);
        widgets::text_right(ui, inner.right(), y, lh(13.0), &right, TextStyle::new(13.0, 400), ink_3);
        y += lh(13.0) + 4.0;
        widgets::bar(ui, Rect::new(inner.x, y, inner.w, 8.0), pct.clamp(0.0, 1.0) as f32);
        if lost {
            let text = ui.tr("The tag moved away before it could be written; trying again as it comes past.");
            widgets::text_fit(ui, inner.x, y + 8.0 + 6.0, lh(13.0), text, TextStyle::new(13.0, 400), ink_3, inner.w);
        }
    }
    let row = Rect::new(inner.x, inner.bottom() - 52.0, inner.w, 52.0);
    match &run.phase {
        Phase::Ready => {
            let (cancel, write) = row.split_left((row.w - 12.0) / 2.0, 12.0);
            widgets::button(
                ui,
                cancel,
                ButtonKind::Plain,
                Label::new(ui.tr("Cancel"), 16.0),
                BoxAction::TagClose.into(),
                true,
            );
            let label = Label::new(ui.tr("Write"), 16.0).icon(crate::gfx::icons::Icon::WriteTag, 18.0);
            widgets::button(ui, write, ButtonKind::Primary, label, BoxAction::TagStart.into(), can_write);
        }
        Phase::Running => widgets::button(
            ui,
            row,
            ButtonKind::Plain,
            Label::new(ui.tr("Hide"), 16.0),
            BoxAction::TagClose.into(),
            true,
        ),
        Phase::Done => {
            let (again, done) = row.split_left((row.w - 12.0) / 2.0, 12.0);
            widgets::button(
                ui,
                again,
                ButtonKind::Plain,
                Label::new(ui.tr("Write again"), 16.0),
                BoxAction::WriteTag.into(),
                can_write,
            );
            widgets::button(
                ui,
                done,
                ButtonKind::Primary,
                Label::new(ui.tr("Done"), 16.0),
                BoxAction::TagClose.into(),
                true,
            );
        }
        Phase::Failed(_) => {
            let (close, again) = row.split_left((row.w - 12.0) / 2.0, 12.0);
            widgets::button(
                ui,
                close,
                ButtonKind::Plain,
                Label::new(ui.tr("Close"), 16.0),
                BoxAction::TagClose.into(),
                true,
            );
            let label = Label::new(ui.tr("Try again"), 16.0);
            widgets::button(ui, again, ButtonKind::Primary, label, BoxAction::TagAgain.into(), true);
        }
    }
}

/// The toast when a write ends after its card was closed, as VO UI's. FILAMENT is what the Box sets the slot to from
/// the tag ([`sets`]), None for an OpenSpool tag no library filament matches.
pub fn ended_toast(slot: usize, filament: Option<&str>, ok: bool, language: crate::data::i18n::Language) -> String {
    let label = crate::data::qbox::slot_label(slot);
    match (language, ok, filament) {
        (crate::data::i18n::Language::Hungarian, true, Some(f)) => {
            format!("A(z) {label} címkéjének új tartalma · {f}.")
        }
        (crate::data::i18n::Language::English, true, Some(f)) => format!("{label}’s spool tag now holds {f}."),
        (crate::data::i18n::Language::Chinese, true, Some(f)) => format!("{label} 的料盘标签现已写入 {f}。"),
        (crate::data::i18n::Language::Japanese, true, Some(f)) => {
            format!("{label} のスプールタグに {f} を書き込みました。")
        }
        (crate::data::i18n::Language::Hungarian, true, None) => {
            format!("A(z) {label} címke megírva, de nincs hozzá anyag az anyagtárban.")
        }
        (crate::data::i18n::Language::English, true, None) => {
            format!("{label}’s spool tag was written, but no filament in the library matches it.")
        }
        (crate::data::i18n::Language::Chinese, true, None) => {
            format!("{label} 的料盘标签已写入，但耗材库中没有匹配的耗材。")
        }
        (crate::data::i18n::Language::Japanese, true, None) => {
            format!(
                "{label} のスプールタグに書き込みましたが、フィラメントライブラリに一致するフィラメントがありません。"
            )
        }
        (crate::data::i18n::Language::Hungarian, false, _) => format!("A(z) {label} címke írása sikertelen."),
        (crate::data::i18n::Language::English, false, _) => format!("{label}’s spool tag wasn’t written."),
        (crate::data::i18n::Language::Chinese, false, _) => format!("{label} 的料盘标签未写入。"),
        (crate::data::i18n::Language::Japanese, false, _) => format!("{label} のスプールタグは書き込まれていません。"),
        (crate::data::i18n::Language::Russian, true, Some(f)) => format!("В метку катушки {label} записано: {f}."),
        (crate::data::i18n::Language::Russian, true, None) => {
            format!("Метка катушки {label} записана, но ни один филамент из библиотеки ей не соответствует.")
        }
        (crate::data::i18n::Language::Russian, false, _) => format!("Метка катушки {label} не записана."),
    }
}

/// A fixture's tag card: `{"phase": "ready" | "running" | "done" | "failed", "message": "...", "format": "qidi" |
/// "openspool"}` with the job in the status.
pub fn from_fixture(v: &Value, slot: usize, filament: String, color: Color) -> Option<TagRun> {
    let phase = match v["phase"].as_str()? {
        "ready" => Phase::Ready,
        "done" => Phase::Done,
        "failed" => Phase::Failed(v["message"].as_str().map(String::from)),
        _ => Phase::Running,
    };
    Some(TagRun {
        slot,
        after: v["after"].as_u64().unwrap_or(0),
        filament,
        color,
        turns: v["turns"].as_bool().unwrap_or(false),
        format: v.get("format").map(TagFormat::from_value),
        phase,
    })
}
