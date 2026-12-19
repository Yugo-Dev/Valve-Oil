//! Pause at layer, from Tune, as VO UI's `PauseAtLayer.tsx` (Fluidd's dialog): offered when the printer has
//! `SET_PAUSE_NEXT_LAYER` or `SET_PAUSE_AT_LAYER` with `SET_PRINT_STATS_INFO`'s variables and the file reports its
//! layers. QIDI's stock macros don't have them, so it shows only on printers that add them. Drawn as a card over the
//! screen in the confirm dialogs' style, since no mockup has it.

use super::super::Action;
use super::{PauseDraft, PauseEdit, PrintAction};
use crate::data::commands::print as cmd;
use crate::data::printer::Printer;
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::toggle;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};
use serde_json::Value;

const VARIABLES: &str = "gcode_macro SET_PRINT_STATS_INFO";
const CALLS: [&str; 2] = ["PAUSE", "M600"];

/// Whether Klipper has the macro, whatever case its config names it in, compared without lower-casing every object.
fn has_macro(p: &Printer, name: &str) -> bool {
    let want = format!("gcode_macro {name}").to_lowercase();
    // `str::to_lowercase` differs from lower-casing each character only for a final Σ, which can't be in `want`.
    p.objects.iter().any(|o| o.chars().flat_map(char::to_lowercase).eq(want.chars()))
}

/// What the printer offers: (next layer macro, layer number macro, current layer, total layers), or None when Pause at
/// layer isn't offered.
pub fn available(p: &Printer) -> Option<(bool, bool, u32, u32)> {
    let (next, at) = (has_macro(p, "SET_PAUSE_NEXT_LAYER"), has_macro(p, "SET_PAUSE_AT_LAYER"));
    let vars = p.status.get(VARIABLES);
    let info = p.get("print_stats", "info");
    let layer = |k: &str| info.get(k).and_then(Value::as_u64).map(|v| v as u32);
    let has_vars = vars.is_some_and(|v| v.get("pause_next_layer").is_some() && v.get("pause_at_layer").is_some());
    match (next || at, has_vars, layer("current_layer"), layer("total_layer")) {
        (true, true, Some(current), Some(total)) => Some((next, at, current, total)),
        _ => None,
    }
}

/// The Tune button's line when Pause at layer is offered: "Off", "Next layer", or "Layer 140".
pub fn armed(p: &Printer, language: crate::data::i18n::Language) -> Option<String> {
    available(p)?;
    let vars = p.status.get(VARIABLES)?;
    let on = |k: &str| vars.get(k).and_then(|v| v.get("enable")).and_then(Value::as_bool) == Some(true);
    Some(if on("pause_next_layer") {
        crate::data::i18n::text(language, "Next layer").into()
    } else if on("pause_at_layer") {
        let layer = vars.get("pause_at_layer").and_then(|v| v.get("layer")).and_then(Value::as_u64).unwrap_or(0);
        match language {
            crate::data::i18n::Language::Hungarian => format!("{layer}. réteg"),
            crate::data::i18n::Language::English => format!("Layer {layer}"),
            crate::data::i18n::Language::Russian => format!("Слой {layer}"),
            crate::data::i18n::Language::Chinese => format!("第 {layer} 层"),
            crate::data::i18n::Language::Japanese => format!("レイヤー {layer}"),
        }
    } else {
        crate::data::i18n::text(language, "Off").into()
    })
}

/// The draft opened from what Klipper has set.
pub fn draft(p: &Printer) -> PauseDraft {
    let vars = p.status.get(VARIABLES);
    let field = |k: &str, f: &str| vars.and_then(|v| v.get(k)).and_then(|v| v.get(f));
    let call =
        |k: &str| field(k, "call").and_then(Value::as_str).filter(|c| !c.is_empty()).unwrap_or("PAUSE").to_string();
    let current = available(p).map_or(0, |a| a.2);
    let layer =
        field("pause_at_layer", "layer").and_then(Value::as_u64).filter(|l| *l > 0).map_or(current + 1, |l| l as u32);
    PauseDraft {
        next: field("pause_next_layer", "enable").and_then(Value::as_bool).unwrap_or(false),
        next_call: call("pause_next_layer"),
        at: field("pause_at_layer", "enable").and_then(Value::as_bool).unwrap_or(false),
        at_call: call("pause_at_layer"),
        layer,
    }
}

/// Why the layer can't be taken, as VO UI says it.
pub fn layer_error(p: &Printer, d: &PauseDraft) -> Option<String> {
    let (_, _, current, total) = available(p)?;
    (d.at && !(d.layer > current && d.layer <= total)).then(|| format!("Enter a layer after {current}, up to {total}."))
}

/// Accept's command.
pub fn accept(p: &Printer, d: &PauseDraft) -> Option<String> {
    let (next, at, _, _) = available(p)?;
    Some(cmd::pause_at_layer(
        next.then_some((d.next, d.next_call.as_str())),
        at.then_some((d.at, d.layer, d.at_call.as_str())),
    ))
}

/// The draft after an edit (Accept leaves it as it is).
pub fn edit(p: &Printer, d: &PauseDraft, e: PauseEdit) -> PauseDraft {
    let mut d = d.clone();
    let total = available(p).map_or(u32::MAX, |a| a.3);
    match e {
        PauseEdit::Next => d.next = !d.next,
        PauseEdit::At => d.at = !d.at,
        PauseEdit::NextCall(c) => d.next_call = c.to_string(),
        PauseEdit::AtCall(c) => d.at_call = c.to_string(),
        PauseEdit::Layer(true) => d.layer = (d.layer + 1).min(total),
        PauseEdit::Layer(false) => d.layer = d.layer.saturating_sub(1).max(1),
        PauseEdit::Accept => {}
    }
    d
}

fn act(e: PauseEdit) -> Action {
    Action::Print(PrintAction::Pause(e))
}

pub fn draw(ui: &mut Ui<Action>, s: &State, screen: Rect, d: &PauseDraft) {
    let p = &s.printer;
    let Some((next, at, current, total)) = available(p) else { return };
    let error = layer_error(p, d).map(|_| match s.language() {
        crate::data::i18n::Language::Hungarian => format!("Adj meg {current} utáni réteget, legfeljebb {total} lehet."),
        crate::data::i18n::Language::English => format!("Enter a layer after {current}, up to {total}."),
        crate::data::i18n::Language::Russian => format!("Введите слой после {current}, не выше {total}."),
        crate::data::i18n::Language::Chinese => format!("请输入 {current} 之后的层数，最大 {total}。"),
        crate::data::i18n::Language::Japanese => {
            format!("{current} より後、{total} までのレイヤーを入力してください。")
        }
    });
    let mut h = 20.0 + lh(20.0) + 8.0 + lh(14.0) + 12.0;
    if next {
        h += 52.0 + if d.next { 48.0 } else { 0.0 };
    }
    if at {
        h += 52.0 + if d.at { 60.0 + 48.0 } else { 0.0 };
        if error.is_some() {
            h += lh(13.0);
        }
    }
    h += 12.0 + 56.0 + 20.0;
    widgets::dim(ui, screen);
    let close = Action::Print(PrintAction::Close);
    ui.hit(screen, close.clone());
    let r = screen.center(440.0, h);
    widgets::card(ui, r);
    ui.hit(r, Action::Print(PrintAction::Ignore));
    let t = ui.theme;
    let (ink, ink_2, ink_3, bad, inset) = (t.ink, t.ink_2, t.ink_3, t.bad, t.inset);
    let inner = r.inset(20.0);
    widgets::text_fit(
        ui,
        inner.x,
        inner.y,
        lh(20.0),
        ui.tr("Pause at layer"),
        TextStyle::new(20.0, BOLD),
        ink,
        inner.w,
    );
    let now = match s.language() {
        crate::data::i18n::Language::Hungarian => format!("Aktuális réteg · {current} / {total}."),
        crate::data::i18n::Language::English => format!("Now on layer {current} of {total}."),
        crate::data::i18n::Language::Russian => format!("Сейчас слой {current} из {total}."),
        crate::data::i18n::Language::Chinese => format!("当前位于第 {current} 层，共 {total} 层。"),
        crate::data::i18n::Language::Japanese => format!("現在 {total} 層中 {current} 層目です。"),
    };
    let mut y = inner.y + lh(20.0) + 8.0;
    widgets::text(ui, inner.x, y, lh(14.0), &now, TextStyle::new(14.0, 400), ink_2);
    y += lh(14.0) + 12.0;

    let switch_row = |ui: &mut Ui<Action>, y: f32, label: &str, on: bool, e: PauseEdit| {
        let row = Rect::new(inner.x, y, inner.w, 52.0);
        ui.hit(row, act(e));
        widgets::text(
            ui,
            row.x,
            row.center_y() - lh(15.0) / 2.0,
            lh(15.0),
            crate::data::i18n::text(ui.locale(), label),
            TextStyle::new(15.0, SEMIBOLD),
            ink,
        );
        toggle::draw(ui, row.right() - toggle::WIDTH, row.center_y() - toggle::HEIGHT / 2.0, on, true);
    };
    let call_row = |ui: &mut Ui<Action>, y: f32, chosen: &str, pick: fn(&'static str) -> PauseEdit| {
        let row = Rect::new(inner.x, y, inner.w, 40.0);
        let lw = widgets::text(
            ui,
            row.x,
            row.center_y() - lh(13.0) / 2.0,
            lh(13.0),
            ui.tr("Command"),
            TextStyle::new(13.0, 400),
            ink_3,
        );
        let mut options: Vec<(String, Option<&'static str>)> =
            CALLS.iter().map(|c| (c.to_string(), Some(*c))).collect();
        if !CALLS.contains(&chosen) {
            options.push((chosen.to_string(), None));
        }
        let x0 = row.x + lw + 12.0;
        let w = (row.right() - x0 - 8.0 * (options.len() as f32 - 1.0)) / options.len() as f32;
        for (i, (text, call)) in options.iter().enumerate() {
            let b = Rect::new(x0 + i as f32 * (w + 8.0), row.y, w, row.h);
            let kind = if text == chosen { ButtonKind::On } else { ButtonKind::Plain };
            let action = call.map_or(Action::Print(PrintAction::Ignore), |c| act(pick(c)));
            widgets::button(ui, b, kind, Label::new(text, 15.0), action, true);
        }
    };

    if next {
        switch_row(ui, y, "Pause at next layer", d.next, PauseEdit::Next);
        y += 52.0;
        if d.next {
            call_row(ui, y + 4.0, &d.next_call, PauseEdit::NextCall);
            y += 48.0;
        }
    }
    if at {
        switch_row(ui, y, "Pause at layer number", d.at, PauseEdit::At);
        y += 52.0;
        if d.at {
            let row = Rect::new(inner.x, y + 4.0, inner.w, 52.0);
            widgets::text(
                ui,
                row.x,
                row.center_y() - lh(15.0) / 2.0,
                lh(15.0),
                ui.tr("Layer"),
                TextStyle::new(15.0, SEMIBOLD),
                ink,
            );
            let plus = Rect::new(row.right() - 52.0, row.y, 52.0, 52.0);
            let value = Rect::new(plus.x - 8.0 - 86.0, row.y, 86.0, 52.0);
            let minus = Rect::new(value.x - 8.0 - 52.0, row.y, 52.0, 52.0);
            widgets::button(
                ui,
                minus,
                ButtonKind::Plain,
                Label::new(ui.tr("−"), 22.0),
                act(PauseEdit::Layer(false)),
                d.layer > current + 1,
            );
            widgets::button(
                ui,
                plus,
                ButtonKind::Plain,
                Label::new(ui.tr("+"), 22.0),
                act(PauseEdit::Layer(true)),
                d.layer < total,
            );
            widgets::rounded(ui, value, 12.0, inset);
            let text = d.layer.to_string();
            let style = TextStyle::new(20.0, BOLD);
            let w = ui.measure(&text, &style);
            widgets::text(
                ui,
                value.center_x() - w / 2.0,
                value.center_y() - lh(20.0) / 2.0,
                lh(20.0),
                &text,
                style,
                ink,
            );
            y += 60.0;
            if let Some(e) = &error {
                widgets::text_fit(ui, inner.x, y, lh(13.0), e, TextStyle::new(13.0, 400), bad, inner.w);
                y += lh(13.0);
            }
            call_row(ui, y + 4.0, &d.at_call, PauseEdit::AtCall);
        }
    }

    let row = Rect::new(inner.x, inner.bottom() - 56.0, inner.w, 56.0);
    let half = (row.w - 12.0) / 2.0;
    widgets::button(
        ui,
        Rect::new(row.x, row.y, half, row.h),
        ButtonKind::Plain,
        Label::new(ui.tr("Cancel"), 16.0),
        close,
        true,
    );
    let ok = Rect::new(row.x + half + 12.0, row.y, half, row.h);
    widgets::button(
        ui,
        ok,
        ButtonKind::Primary,
        Label::new(ui.tr("Accept"), 16.0),
        act(PauseEdit::Accept),
        error.is_none(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn printer(with_vars: bool) -> Printer {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["print_stats", "gcode_macro SET_PAUSE_AT_LAYER", "gcode_macro SET_PAUSE_NEXT_LAYER", VARIABLES]}));
        p.merge(&json!({"print_stats": {"info": {"current_layer": 128, "total_layer": 272}}}));
        if with_vars {
            p.merge(&json!({VARIABLES: {"pause_next_layer": {"enable": false, "call": "PAUSE"}, "pause_at_layer": {"enable": true, "layer": 140, "call": "M600"}}}));
        }
        p
    }

    #[test]
    fn offered_only_with_the_macros_variables_and_layers() {
        assert_eq!(available(&printer(false)), None);
        let p = printer(true);
        assert_eq!(available(&p), Some((true, true, 128, 272)));
        assert_eq!(armed(&p, crate::data::i18n::Language::English).as_deref(), Some("Layer 140"));
        assert_eq!(available(&Printer::default()), None);
    }

    #[test]
    fn accept_sends_what_vo_ui_sends() {
        let p = printer(true);
        let d = draft(&p);
        assert_eq!((d.at, d.layer, d.at_call.as_str()), (true, 140, "M600"));
        assert_eq!(
            accept(&p, &d).as_deref(),
            Some("SET_PAUSE_NEXT_LAYER ENABLE=0\nSET_PAUSE_AT_LAYER ENABLE=1 LAYER=140 MACRO=M600")
        );
        let mut low = d.clone();
        low.layer = 128;
        assert_eq!(layer_error(&p, &low).as_deref(), Some("Enter a layer after 128, up to 272."));
        let n = edit(&p, &d, PauseEdit::Next);
        assert!(n.next);
        assert_eq!(edit(&p, &d, PauseEdit::Layer(true)).layer, 141);
    }
}
