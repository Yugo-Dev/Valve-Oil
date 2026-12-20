//! Real-font geometry for the translated controls, including their English counterparts.
use std::path::PathBuf;
use vo_screen::data::i18n::{self, Language};
use vo_screen::fixture;
use vo_screen::gfx::geom::Rect;
use vo_screen::screens::{self, Action, Look};
use vo_screen::ui::frame::{Frame, Renderer};
use vo_screen::ui::step::{Item, Step};

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(format!("{name}.json"))
}

fn check_content(items: &[Item], r: Rect, renderer: &Renderer, padding: f32) {
    for item in items {
        match &item.step {
            Step::Text { x, text, style, .. } => {
                let right = x + renderer.fonts.measure(text, style);
                assert!(
                    *x >= r.x + padding - 0.1 && right <= r.right() - padding + 0.1,
                    "{text:?} at {x}..{right} does not fit {r:?}"
                );
                // Damage bounds include 3 px around the line, unlike its actual ink.
                let b = item.bounds;
                assert!(
                    b.y as f32 >= r.y - 3.0 && (b.y + b.h) as f32 <= r.bottom() + 3.0,
                    "{text:?} escapes vertically: {b:?} in {r:?}"
                );
            }
            Step::Icon { x, y, size, .. } => {
                assert!(
                    *x >= r.x + padding - 0.1 && x + size <= r.right() - padding + 0.1,
                    "icon outside {r:?}: {x} + {size}"
                );
                assert!(*y >= r.y && y + size <= r.bottom(), "icon outside {r:?}");
            }
            _ => {}
        }
    }
}

fn button(frame: &Frame<Action>, label: &str, renderer: &Renderer) -> Rect {
    for (index, item) in frame.items.iter().enumerate() {
        let Step::Box { r, radius: 10.0, .. } = item.step else { continue };
        let rest = &frame.items[index + 1..];
        let end = rest.iter().position(|item| matches!(item.step, Step::Box { .. })).unwrap_or(rest.len());
        let parts = &rest[..end];
        let text = parts
            .iter()
            .filter_map(|item| match &item.step {
                Step::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        if text != label {
            continue;
        }
        assert!(r.w >= 44.0 && r.h >= 44.0, "small touch target for {label}: {r:?}");
        check_content(parts, r, renderer, 10.0);
        return r;
    }
    panic!("button {label:?} missing or truncated");
}

#[test]
fn full_calibration_actions_fit_in_every_language() {
    let renderer = Renderer::new();
    for (name, action) in [
        ("calibration-ru", "Calibrate input shaper"),
        ("calibration-interrupted-ru", "I checked the saved mesh"),
        ("calibration-chopper-ru", "Run chopper tuning"),
    ] {
        for language in
            [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
        {
            let (mut state, view) = fixture::load(&path(name)).expect("fixture");
            state.system.prefs.language = language;
            let look = Look::new(&state.identity);
            let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
            button(&frame, i18n::text(language, action), &renderer);
        }
    }
}

#[test]
fn tag_homing_and_repeat_buttons_keep_full_labels() {
    let renderer = Renderer::new();
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        for (name, labels) in [
            ("home", vec!["Print again"]),
            ("home-power-loss", vec!["Resume print", "Discard"]),
            ("home-power-loss-no-filament", vec!["Discard"]),
            ("power-loss-resume", vec!["Back", "Resume print"]),
            ("power-loss-discard", vec!["Back", "Discard"]),
            ("finished", vec!["Print again"]),
            ("box-slot-at-box", vec!["Read tag"]),
            ("box-slot-edit", vec!["Read tag"]),
            ("box-slot-tangled", vec!["Clear Tangled", "Eject", "Read tag"]),
            ("control-move", vec!["All", "Motors off"]),
            ("control-move-unhomed", vec!["XYZ", "Motors off", "No homing"]),
            ("control-move-unhomed-on", vec!["XYZ", "Unhomed"]),
        ] {
            let (mut state, view) = fixture::load(&path(name)).expect("fixture");
            state.system.prefs.language = language;
            if name.starts_with("box-slot-") {
                let mut vars = state.printer.get("save_variables", "variables").clone();
                vars["slot_sync"] = serde_json::json!("slot-1");
                state.printer.merge(&serde_json::json!({
                    "save_variables": {"variables": vars},
                    "box_extras": {"b_endstop_state": 1},
                    "filament_switch_sensor filament_switch_sensor": {"filament_detected": false}
                }));
            }
            let look = Look::new(&state.identity);
            let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
            for label in labels {
                button(&frame, i18n::text(language, label), &renderer);
            }
            if name.starts_with("control-move") {
                let heading = i18n::text(language, "Homing").to_uppercase();
                let item = frame
                    .items
                    .iter()
                    .find(|item| matches!(&item.step, Step::Text {text,..} if text == &heading))
                    .expect("homing heading");
                let right = item.bounds.x + item.bounds.w;
                let first = button(&frame, "X", &renderer);
                assert!(right as f32 + 6.0 <= first.x, "homing heading touches X");
                let mut controls: Vec<_> = frame.hits.iter().filter(|(r, _)| r.y == first.y).map(|(r, _)| *r).collect();
                controls.sort_by(|a, b| a.x.total_cmp(&b.x));
                for pair in controls.windows(2) {
                    assert!(pair[0].right() <= pair[1].x, "overlapping homing controls: {pair:?}");
                }
                assert!(!frame.items.iter().any(|item| matches!(&item.step, Step::Text{text,..} if text == "ГЛАВНАЯ")));
            }
        }
    }
}

#[test]
fn print_actions_fit_while_printing_paused_and_resuming() {
    let renderer = Renderer::new();
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        for (name, resuming, key) in [
            ("printing", false, "Pause"),
            ("printing-paused-external", false, "Resume"),
            ("printing-paused-box-step", false, "Resume"),
            ("printing-paused-external", true, "Resuming…"),
        ] {
            let (mut state, view) = fixture::load(&path(name)).expect("fixture");
            state.system.prefs.language = language;
            if resuming {
                state.printer.merge(&serde_json::json!({"vo_pause_timeout": {"resuming": true}}));
            }
            let look = Look::new(&state.identity);
            let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
            let pause = button(&frame, i18n::text(language, key), &renderer);
            let tune = button(&frame, i18n::text(language, "Tune"), &renderer);
            let cancel = button(&frame, i18n::cancel_print(language), &renderer);
            assert!(pause.right() + 11.9 <= tune.x && tune.right() + 11.9 <= cancel.x);
            let resume_hit = frame.hits.iter().any(|(_, action)| *action == Action::Resume);
            assert_eq!(resume_hit, key == "Resume", "resuming must remain disabled");
        }
    }
}

#[test]
fn current_object_status_does_not_touch_exclusion_button() {
    let renderer = Renderer::new();
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        let (mut state, view) = fixture::load(&path("objects")).expect("fixture");
        state.system.prefs.language = language;
        let look = Look::new(&state.identity);
        let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
        let status = i18n::text(language, "Printing now");
        let item = frame
            .items
            .iter()
            .find(|item| matches!(&item.step, Step::Text{text,..} if text == status))
            .expect("current object status");
        let b = item.bounds;
        for (r, _) in &frame.hits {
            if r.y < (b.y + b.h) as f32 && r.bottom() > b.y as f32 && r.x > b.x as f32 {
                assert!((b.x + b.w) as f32 + 6.0 <= r.x, "{status} touches {r:?}");
            }
        }
    }
}

#[test]
fn fan_tile_keeps_full_heading_and_auxiliary_reading() {
    let renderer = Renderer::new();
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        for speed in [0.0, 0.4, 1.0] {
            let (mut state, view) = fixture::load(&path("printing")).expect("fixture");
            state.system.prefs.language = language;
            state.printer.merge(&serde_json::json!({"fan_generic auxiliary_cooling_fan": {"speed": speed}}));
            let look = Look::new(&state.identity);
            let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
            let heading = i18n::text(language, "Part fan").to_uppercase();
            let index = frame
                .items
                .iter()
                .position(|item| matches!(&item.step, Step::Text{text,..} if text == &heading))
                .expect("fan heading");
            let Step::Box { r, .. } = frame.items[index - 1].step else { panic!("fan tile") };
            let rest = &frame.items[index..];
            let end = rest.iter().position(|item| matches!(item.step, Step::Box { .. })).unwrap_or(rest.len());
            check_content(&rest[..end], r, &renderer, 8.0);
            let aux = format!("{} {:.0}%", i18n::text(language, "Aux fan"), speed * 100.0);
            assert!(
                rest[..end].iter().any(|item| matches!(&item.step, Step::Text{text,..} if text == &aux)),
                "missing full auxiliary reading {aux}"
            );
        }
    }
}

#[test]
fn print_action_transitions_redraw_exactly() {
    use vo_screen::ui::frame::MemoryPanel;
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        let (mut state, view) = fixture::load(&path("printing")).expect("fixture");
        state.system.prefs.language = language;
        let look = Look::new(&state.identity);
        let mut partial = Renderer::new();
        let mut panel = MemoryPanel::new(800, 480);
        for (status, resuming) in [("printing", false), ("paused", false), ("paused", true), ("printing", false)] {
            state.printer.merge(
                &serde_json::json!({"print_stats": {"state": status}, "vo_pause_timeout": {"resuming": resuming}}),
            );
            let frame = screens::build(&state, &look, &view, &partial.fonts, None);
            partial.draw(frame.items, look.theme.page, &mut panel);
            let mut whole = Renderer::new();
            let mut reference = MemoryPanel::new(800, 480);
            let frame = screens::build(&state, &look, &view, &whole.fonts, None);
            whole.draw(frame.items, look.theme.page, &mut reference);
            assert!(panel.bgra == reference.bgra, "{language:?}: {status}, resuming={resuming}");
        }
    }
}

#[test]
fn all_fixtures_build_in_every_language() {
    let renderer = Renderer::new();
    let fixtures = std::fs::read_dir(path("printing").parent().unwrap()).expect("fixtures");
    for entry in fixtures {
        let file = entry.unwrap().path();
        if file.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        for language in
            [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
        {
            let (mut state, view) = fixture::load(&file).expect("fixture");
            state.system.prefs.language = language;
            let look = Look::new(&state.identity);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                screens::build(&state, &look, &view, &renderer.fonts, None)
            }));
            assert!(result.is_ok(), "{} {language:?} failed to lay out", file.display());
        }
    }
}

#[test]
fn resume_confirm_shows_the_whole_safety_check_inside_its_card() {
    let renderer = Renderer::new();
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        let (mut state, view) = fixture::load(&path("power-loss-resume")).expect("fixture");
        state.system.prefs.language = language;
        let look = Look::new(&state.identity);
        let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
        let check = i18n::text(language, screens::RESUME_CHECK);
        let squash = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let wanted = squash(check);
        let text_items: Vec<&Item> = frame
            .items
            .iter()
            .filter(|item| matches!(&item.step, Step::Text { text, .. } if !text.is_empty()))
            .collect();
        let mut found = None;
        'search: for start in 0..text_items.len() {
            let mut shown = String::new();
            for end in start..text_items.len() {
                let Step::Text { text, .. } = &text_items[end].step else { unreachable!() };
                shown.push_str(&squash(text));
                if shown == wanted {
                    found = Some(&text_items[start..=end]);
                    break 'search;
                }
                if !wanted.starts_with(&shown) {
                    break;
                }
            }
        }
        let lines = found.expect("the whole check, in order");
        let lines: Vec<Item> = lines.iter().map(|item| (*item).clone()).collect();
        if !matches!(language, Language::Chinese | Language::Japanese) {
            // Latin and Cyrillic lines break at spaces, so they join back into the check with every space it has.
            let shown: Vec<&str> = lines
                .iter()
                .filter_map(|item| match &item.step {
                    Step::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(shown.join(" "), check, "the whole check, in order");
        }
        let back = button(&frame, i18n::text(language, "Back"), &renderer);
        // The card is 440 wide in the middle of the 800 px layout, with 20 px inside it.
        let inner = Rect::new(200.0, 0.0, 400.0, back.y);
        check_content(&lines, inner, &renderer, 0.0);
        button(&frame, i18n::text(language, "Resume print"), &renderer);
    }
}

#[test]
fn chopper_tuning_shows_its_motor_stage_and_progress_in_every_language() {
    let renderer = Renderer::new();
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        let (mut state, view) = fixture::load(&path("calibration-chopper-running")).expect("fixture");
        state.system.prefs.language = language;
        let look = Look::new(&state.identity);
        let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
        let line = format!("stepper_x · {} · 48 / 260", i18n::text(language, "Searching"));
        let item = frame
            .items
            .iter()
            .find(|item| matches!(&item.step, Step::Text { text, .. } if *text == line))
            .unwrap_or_else(|| panic!("{line:?} missing"));
        check_content(std::slice::from_ref(item), screens::frame::CONTENT, &renderer, 0.0);
        let title = format!("2. {} · {}", i18n::text(language, "Chopper tuning"), i18n::text(language, "Optional"));
        assert!(
            frame.items.iter().any(|item| matches!(&item.step, Step::Text { text, .. } if *text == title)),
            "{title:?}"
        );
    }
}

#[test]
fn chinese_wrap_breaks_between_characters_and_keeps_punctuation() {
    let renderer = Renderer::new();
    let (mut state, _view) = fixture::load(&path("home")).expect("fixture");
    state.system.prefs.language = Language::Chinese;
    let look = Look::new(&state.identity);
    let ui = vo_screen::ui::frame::Ui::<Action>::new(&renderer.fonts, &look.theme, None).language(Language::Chinese);
    let style = vo_screen::gfx::text::TextStyle::new(16.0, 400);
    let text = "检查零件是否仍在热床上，且工具头移动路径上没有障碍物。";
    let lines = vo_screen::ui::widgets::wrap(&ui, text, &style, 160.0, 4);
    assert!(lines.len() > 1, "{lines:?}");
    assert!(lines.iter().all(|line| renderer.fonts.measure(line, &style) <= 160.01), "{lines:?}");
    assert_eq!(lines.concat(), text);
    assert!(lines.iter().all(|line| !line.starts_with('，') && !line.starts_with('。')));
    let clamped = vo_screen::ui::widgets::wrap(&ui, text, &style, 100.0, 2);
    assert_eq!(clamped.len(), 2);
    assert!(clamped[1].ends_with('…'));
    let english = "Pick a different start and end hour.";
    assert_eq!(vo_screen::ui::widgets::wrap(&ui, english, &style, 400.0, 2), [english]);
    // Latin text breaks only at spaces at any width. It never breaks inside "can’t" and keeps the space before a dash
    // or an ellipsis.
    let latin = "Bambu tags can’t be rewritten — it’s “locked” … До 65 °C — предел QIDI.";
    for width in (60..=400).step_by(4) {
        let lines = vo_screen::ui::widgets::wrap(&ui, latin, &style, width as f32, 40);
        assert_eq!(lines.join(" "), latin, "at {width} px: {lines:?}");
    }
    // Beside Chinese, the same marks stay off the start of a line.
    let quoted = "点击“立即更新”继续，或运行安装程序……";
    for width in (60..=300).step_by(4) {
        let lines = vo_screen::ui::widgets::wrap(&ui, quoted, &style, width as f32, 40);
        assert_eq!(lines.concat(), quoted, "at {width} px: {lines:?}");
        assert!(lines.iter().skip(1).all(|l| !l.starts_with(['”', '…', '，'])), "at {width} px: {lines:?}");
        assert!(lines.iter().all(|l| !l.ends_with('“')), "at {width} px: {lines:?}");
    }
}
