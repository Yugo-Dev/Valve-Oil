//! Every screen drawn from its fixture: each as its status changes, and each after the one before it, redrawn only where
//! it changed, gives the same pixels as drawing it whole, and a status update on a print screen redraws only a small
//! part of the screen. Each is checked on an 800x480 panel and on a 480x272 one, where the screen is drawn at 9/16.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use vo_screen::fixture;
use vo_screen::gfx::canvas::Canvas;
use vo_screen::gfx::color::Color;
use vo_screen::gfx::geom::{IRect, Scale};
use vo_screen::screens::{self, Look};
use vo_screen::ui::frame::{MemoryPanel, Renderer};
use vo_screen::ui::step::Step;

const PANELS: [Scale; 2] = [Scale::of_800x480(), Scale::of_480x272()];

/// A renderer and an empty panel at `scale`.
fn renderer(scale: Scale) -> (Renderer, MemoryPanel) {
    let screen = scale.panel();
    (Renderer::with_scale(scale), MemoryPanel::new(screen.w as usize, screen.h as usize))
}

/// A limit on pixels redrawn on the 800x480 panel, for a panel at `scale`.
fn scaled_limit(limit: i64, scale: Scale) -> i64 {
    (limit as f32 * scale.s * scale.s).ceil() as i64
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(format!("{name}.json"))
}

/// Draws `name` through a print's status changes; returns the most pixels one update redrew. Every third update is
/// a second's sample, which moves the sparklines and the chart and, as the app reads it once a second, the toolhead.
fn updates_match_whole_frames(name: &str, scale: Scale) -> i64 {
    let (mut state, view) = fixture::load(&fixture_path(name)).expect("fixture");
    let look = Look::new(&state.identity);
    let (mut partial, mut panel) = renderer(scale);
    let frame = screens::build(&state, &look, &view, &partial.fonts, None);
    partial.draw(frame.items, look.theme.page, &mut panel);
    let mut most = 0;
    for i in 0..12 {
        let f = i as f64;
        state.printer.merge(&serde_json::json!({
            "extruder": {"temperature": 250.0 + (f * 1.7).sin() * 0.6, "power": 0.45 + (f * 0.9).sin() * 0.05},
            "heater_bed": {"temperature": 60.0 + (f * 1.3).sin() * 0.3},
            "motion_report": {"live_velocity": 150.0 + f * 7.0},
            "print_stats": {"filament_used": 18230.0 + f * 7.0, "print_duration": 8040.0 + f},
        }));
        if i % 3 == 0 {
            state.printer.sample();
            state
                .printer
                .merge(&serde_json::json!({"toolhead": {"position": [214.0 + f * 3.0, 178.0 - f * 2.0, 25.6]}}));
        }
        let frame = screens::build(&state, &look, &view, &partial.fonts, None);
        let stats = partial.draw(frame.items, look.theme.page, &mut panel);
        most = most.max(stats.pixels);
        let (mut whole, mut reference) = renderer(scale);
        let frame = screens::build(&state, &look, &view, &whole.fonts, None);
        whole.draw(frame.items, look.theme.page, &mut reference);
        assert!(panel.bgra == reference.bgra, "{name} at {scale:?}: update {i} redrawn in part differs from whole");
    }
    most
}

#[test]
fn calibration_moves_with_partial_redraws() {
    use std::time::{Duration, Instant};
    for scale in PANELS {
        for (name, limit) in [("calibration", 60000), ("calibration-bed-ru", 12000)] {
            let (state, mut view) = fixture::load(&fixture_path(name)).unwrap();
            let look = Look::new(&state.identity);
            let (mut partial, mut panel) = renderer(scale);
            let mut peak = 0;
            let now = Instant::now();
            for i in 0..=12 {
                if i > 0 && !view.settings.motion.tick(now + Duration::from_millis(i * 100), true) {
                    break;
                }
                let frame = screens::build(&state, &look, &view, &partial.fonts, None);
                let stats = partial.draw(frame.items, look.theme.page, &mut panel);
                if i == 0 {
                    continue;
                }
                peak = peak.max(stats.pixels);
                let (mut whole, mut reference) = renderer(scale);
                let frame = screens::build(&state, &look, &view, &whole.fonts, None);
                whole.draw(frame.items, look.theme.page, &mut reference);
                assert!(panel.bgra == reference.bgra, "{name} at {scale:?}, frame {i}");
            }
            assert!(peak > 0 && peak <= scaled_limit(limit, scale), "{name} at {scale:?}: {peak}");
        }
    }
}

#[test]
fn print_screens_redraw_exactly_and_little() {
    for (name, limit) in [
        ("print-start", 40_000),
        ("tune", 10_000),
        // The toolhead's crosshairs span the plate: a move redraws the two lines, old and new, and the outlines they
        // cross, once a second.
        ("objects", 70_000),
        ("runout", 30_000),
        ("runout-external", 30_000),
        ("runout-to-external", 30_000),
        ("finished", 50_000),
        ("temps-chart", 100_000),
        ("cancel-ask", 30_000),
    ] {
        for scale in PANELS {
            let most = updates_match_whole_frames(name, scale);
            // A heater card's reading, its label above and its sparkline below have bounds that meet at 800x480 and,
            // rounded outward at 9/16, overlap by a row, so a changed reading pulls in the label and the whole
            // sparkline: 123x60 a card. The first update redraws both cards and two smaller areas, 19,044 px, over
            // the 15,822 a scale squared would allow.
            // The chart's panel, 720 px wide since upstream fitted Russian, redraws 32,315 px at 9/16 as its edges
            // round outward, over the 31,641 a scale squared would allow; at 800x480 it stays under 100,000.
            // The toolhead's crosshairs and the outlines they cross are thin lines whose widths round outward to whole
            // pixels at 9/16, so a move redraws 42,025 px there, over the 22,148 a scale squared would allow.
            let limit = match name {
                "objects" if scale.s < 1.0 => 44_000,
                "finished" if scale.s < 1.0 => 20_000,
                "temps-chart" if scale.s < 1.0 => 34_000,
                _ => scaled_limit(limit, scale),
            };
            assert!(most <= limit, "{name} at {scale:?}: an update redrew {most} px");
        }
    }
}

/// Every fixture's name, in order.
fn all_fixtures() -> Vec<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("fixtures")
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".json").map(String::from))
        .collect();
    names.sort();
    names
}

#[test]
fn scrolling_screen_settings_keeps_navigation_unchanged() {
    for name in [
        "settings-screen",
        "settings-screen-ru",
        "settings-printer",
        "settings-printer-ru",
        "settings-screen-hu",
        "settings-printer-hu",
    ] {
        let (state, mut view) = fixture::load(&fixture_path(name)).expect("fixture");
        let look = Look::new(&state.identity);
        let mut renderer = Renderer::new();
        let mut panel = MemoryPanel::new(800, 480);
        view.settings.pane_scroll = 0.0;
        let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
        renderer.draw(frame.items, look.theme.page, &mut panel);
        let header = panel.bgra[..800 * screens::frame::BAR as usize * 4].to_vec();
        view.settings.pane_scroll = f32::MAX;
        let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
        renderer.draw(frame.items, look.theme.page, &mut panel);
        assert!(header == panel.bgra[..header.len()], "{name}: scrolling painted over navigation");
    }
}

#[test]
fn every_screen_redraws_exactly_as_its_status_changes() {
    for name in all_fixtures() {
        for scale in PANELS {
            updates_match_whole_frames(&name, scale);
        }
    }
}

#[test]
fn every_screen_redraws_exactly_after_the_one_before() {
    let names = all_fixtures();
    for scale in PANELS {
        let (mut partial, mut panel) = renderer(scale);
        // Forwards, then back, so each screen follows two others.
        for name in names.iter().chain(names.iter().rev()) {
            let (state, view) = fixture::load(&fixture_path(name)).expect("fixture");
            let look = Look::new(&state.identity);
            let frame = screens::build(&state, &look, &view, &partial.fonts, None);
            partial.draw(frame.items, look.theme.page, &mut panel);
            let (mut whole, mut reference) = renderer(scale);
            let frame = screens::build(&state, &look, &view, &whole.fonts, None);
            whole.draw(frame.items, look.theme.page, &mut reference);
            assert!(panel.bgra == reference.bgra, "{name} at {scale:?}: drawn over the one before differs from whole");
        }
    }
}

/// At 480x272 the rail's 1 px border line shows its whole height, beside the top bar as below it.
#[test]
fn the_rails_line_shows_beside_the_top_bar() {
    let (state, view) = fixture::load(&fixture_path("home")).expect("fixture");
    let look = Look::new(&state.identity);
    let (mut r, mut panel) = renderer(Scale::of_480x272());
    let frame = screens::build(&state, &look, &view, &r.fonts, None);
    r.draw(frame.items, look.theme.page, &mut panel);
    // The rail is device columns 0 to 61, its line column 61, the top bar from column 62 and rows 0 to 31.
    let px = |x: usize, y: usize| &panel.bgra[(y * 480 + x) * 4..][..4];
    assert_eq!(px(61, 10), px(61, 100), "the line beside the top bar");
    assert_ne!(px(61, 100), px(55, 100), "the line against the rail");
    assert_ne!(px(61, 10), px(62, 10), "the line against the top bar");
}

/// At 9/16, every step of every screen, drawn alone over black and over white, changes no pixel outside its bounds,
/// which is what redrawing only the changed areas relies on.
#[test]
fn every_scaled_step_stays_in_its_bounds() {
    let scale = Scale::of_480x272();
    let r = Renderer::new();
    let mut resize = |image: &Rc<vo_screen::gfx::image::Image>, w: usize, h: usize| Rc::new(image.resized(w, h));
    for name in all_fixtures() {
        let (state, view) = fixture::load(&fixture_path(name.as_str())).expect("fixture");
        let look = Look::new(&state.identity);
        for item in screens::build(&state, &look, &view, &r.fonts, None).items {
            let step = item.step.scaled(&scale, &r.fonts, &mut resize);
            let bounds = step.bounds(&r.fonts);
            // A picture draws only inside its clip, so drawing it shows nothing outside; what can go wrong is a clip
            // reaching past the picture, leaving pixels inside the bounds undrawn. (Spools draw through a layer cut
            // to their bounds; step.rs checks the glyph drawn without it.)
            if let Step::Image { image, x, y, clip, .. } = &step {
                let picture = IRect::new(*x, *y, image.width as i32, image.height as i32);
                assert!(picture.contains_rect(&clip.outer()), "{name}: {step:?} clipped past its picture");
            }
            let region = bounds.grow(24);
            for bg in [Color::BLACK, Color::WHITE] {
                let mut buf = vec![0u32; (region.w * region.h) as usize];
                let mut c = Canvas::new(&mut buf, region, &r.fonts, &r.icons);
                c.clear(bg);
                step.draw(&mut c);
                let blank = buf[0];
                for (i, px) in buf.iter().enumerate() {
                    let at = IRect::new(region.x + i as i32 % region.w, region.y + i as i32 / region.w, 1, 1);
                    assert!(
                        *px == blank || bounds.contains_rect(&at),
                        "{name}: {step:?} drew {at:?} outside {bounds:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn translated_settings_copy_is_visible_without_ellipsis() {
    for name in [
        "settings-screen-ru",
        "settings-printer-chime-ru",
        "settings-timelapse-locked-ru",
        "settings-timelapse-parking-ru",
        "settings-timelapse-render-end-ru",
        "settings-printer-ru",
        "settings-printer-tune-ru",
        "settings-timelapse-ru",
        "settings-timelapse-loading-ru",
        "settings-timelapse-error-ru",
        "settings-timelapse-parking-scroll-ru",
        "settings-timelapse-render-ru",
        "settings-timelapse-park-picker-ru",
        "settings-timelapse-camera-picker-ru",
        "settings-screen-hu",
        "settings-printer-hu",
    ] {
        let (state, view) = fixture::load(&fixture_path(name)).expect("fixture");
        let look = Look::new(&state.identity);
        let renderer = Renderer::new();
        let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
        let text: Vec<&str> = frame
            .items
            .iter()
            .filter_map(|item| match &item.step {
                Step::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let intentional_ellipsis = ["Чтение настроек таймлапса…"];
        assert!(
            text.iter().all(|text| !text.contains('…') || intentional_ellipsis.contains(text)),
            "{name} contains truncated text: {text:?}"
        );
        if !name.contains("picker") && name != "settings-printer-tune-ru" {
            let content = vo_screen::screens::frame::CONTENT;
            for (index, item) in frame.items.iter().enumerate() {
                let Step::Text { text: label, .. } = &item.step else { continue };
                let b = item.bounds;
                if (b.y as f32) < content.y || ((b.y + b.h) as f32) > content.bottom() {
                    continue;
                }
                for later in &frame.items[index + 1..] {
                    if let Step::Box { r, radius, .. } = &later.step {
                        if *radius > 0.0 {
                            let b = item.bounds;
                            assert!(
                                b.x as f32 >= r.right()
                                    || (b.x + b.w) as f32 <= r.x
                                    || b.y as f32 >= r.bottom()
                                    || (b.y + b.h) as f32 <= r.y,
                                "{name}: {label:?} is covered by a later control {r:?}"
                            );
                        }
                    }
                }
            }
        }
        if name == "settings-timelapse-camera-picker-ru" {
            assert!(text.contains(&"Settings"), "external camera name changed: {text:?}");
        }
    }
}

/// Each moving screensaver through some of its frames: every frame redrawn in part matches drawing it whole, and
/// returns the most pixels one frame redrew and how long the slowest took here.
fn saver_frames(name: &str, every: f64, frames: usize, scale: Scale) -> (i64, f64) {
    let (mut state, view) = fixture::load(&fixture_path(name)).expect("fixture");
    let look = Look::new(&state.identity);
    let (mut partial, mut panel) = renderer(scale);
    let frame = screens::build(&state, &look, &view, &partial.fonts, None);
    partial.draw(frame.items, look.theme.page, &mut panel);
    let (mut most, mut slowest) = (0, 0.0f64);
    for i in 0..frames {
        state.now += every;
        let t = std::time::Instant::now();
        let frame = screens::build(&state, &look, &view, &partial.fonts, None);
        let stats = partial.draw(frame.items, look.theme.page, &mut panel);
        slowest = slowest.max(t.elapsed().as_secs_f64() * 1000.0);
        most = most.max(stats.pixels);
        if i % 7 == 0 {
            let (mut whole, mut reference) = renderer(scale);
            let frame = screens::build(&state, &look, &view, &whole.fonts, None);
            whole.draw(frame.items, look.theme.page, &mut reference);
            assert!(panel.bgra == reference.bgra, "{name} at {scale:?}: frame {i} redrawn in part differs from whole");
        }
    }
    (most, slowest)
}

#[test]
fn clock_bounces_inside_the_panel_and_localizes_its_preview() {
    use vo_screen::data::{i18n::Language, system::Saver};
    for language in [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
        for twelve_hour in [false, true] {
            let (mut state, view) = fixture::load(&fixture_path("standby")).expect("fixture");
            state.system.prefs.language = language;
            state.twelve_hour = twelve_hour;
            let look = Look::new(&state.identity);
            let renderer = Renderer::new();
            let start = state.now;
            let mut last: Option<[i32; 2]> = None;
            let mut directions = [(false, false); 2];
            for tick in 0..900 {
                state.now = start + tick as f64 / screens::saver::CLOCK_FPS;
                let frame = screens::build(&state, &look, &view, &renderer.fonts, None);
                for item in frame.items.iter().skip(1) {
                    let r = item.bounds;
                    assert!(
                        r.x >= 0 && r.y >= 0 && r.x + r.w <= 800 && r.y + r.h <= 480,
                        "{language:?}, {twelve_hour}, tick {tick}: content escaped the panel: {r:?}"
                    );
                }
                let clock = frame
                    .items
                    .iter()
                    .find(|item| {
                        matches!(&item.step,
                    Step::Text { text, .. } if text.contains(':'))
                    })
                    .unwrap()
                    .bounds;
                let position = [clock.x, clock.y];
                if let Some(previous) = last {
                    for axis in 0..2 {
                        let delta: i32 = position[axis] - previous[axis];
                        assert!(delta.abs() <= 4, "clock jumped instead of moving");
                        directions[axis].0 |= delta > 0;
                        directions[axis].1 |= delta < 0;
                    }
                }
                last = Some(position);
            }
            assert_eq!(directions, [(true, true); 2], "both axes reflect at their edges");
            let at = state.now;
            let (preview, _) = screens::settings::saver::record(&mut state, &look, &renderer.fonts, Saver::Clock, at);
            let wake = vo_screen::data::i18n::text(language, "Tap to wake");
            assert!(preview.items.iter().any(|item| matches!(&item.step,
                Step::Text { text, .. } if text == wake)));
            let before = screens::saver::key(&state, &look);
            state.now += 1.0 / screens::saver::CLOCK_FPS + 0.01;
            assert_ne!(before, screens::saver::key(&state, &look));
        }
    }
}

#[test]
fn screensavers_move_exactly_and_redraw_little() {
    for (name, every, limit) in [
        // The clock's column where it is and where it was, a step of its own lines apart.
        ("standby-ru", 0.25, 60_000),
        ("standby-12-hour-ru", 0.25, 65_000),
        // The logo's box and where it was.
        ("saver-logo", 0.1, 40_000),
        // The hubs turn, and each spool's rings go round its hub, so each spool is redrawn.
        ("saver-spools", 0.5, 110_000),
        // Each column's head and the lines crossing a step of the fade.
        ("saver-rain", 1.0 / 6.0, 90_000),
        // The line toward the next print each second, and the next print every 20 seconds.
        ("saver-gallery", 1.0, 260_000),
    ] {
        for scale in PANELS {
            let (most, slowest) = saver_frames(name, every, 40, scale);
            // At 9/16 the rain's raised lines have bounds taller than the row pitch, so neighbouring lines redraw
            // together.
            let limit = if name == "saver-rain" && scale.s < 1.0 { 160_000 } else { limit };
            let limit = scaled_limit(limit, scale);
            eprintln!("{name} at {scale:?}: at most {most} px a frame, slowest {slowest:.2} ms");
            assert!(most <= limit, "{name} at {scale:?}: a frame redrew {most} px, more than {limit}");
        }
    }
}

/// Scrolling screens, each scroll step drawn in part, match drawing them whole: the print setup's spools are kept as
/// pictures however far they scroll, the Files grid's cards, and the rows under each pane's mask.
#[test]
fn scrolling_redraws_exactly() {
    use vo_screen::screens::qbox::Page;
    let names =
        ["print-setup", "print-setup-external", "files-grid", "files-list", "spoolman-pick", "settings-printer"];
    for scale in PANELS {
        for name in names {
            let (state, mut view) = fixture::load(&fixture_path(name)).expect("fixture");
            let look = Look::new(&state.identity);
            let (mut partial, mut panel) = renderer(scale);
            for i in 0..48 {
                // Down three pixels a step, half a pixel off on the way back, as a finger's drag moves.
                let scroll = if i < 24 { i as f32 * 3.0 } else { (48 - i) as f32 * 3.0 + 0.5 };
                match (view.setup.as_mut(), &mut view.qbox.page) {
                    (Some(setup), _) => setup.scroll = scroll,
                    (None, Page::Spool(p)) => p.list_y = scroll,
                    _ if name == "settings-printer" => view.settings.pane_scroll = scroll,
                    _ => view.files.scroll = scroll,
                }
                let frame = screens::build(&state, &look, &view, &partial.fonts, None);
                partial.draw(frame.items, look.theme.page, &mut panel);
                let (mut whole, mut reference) = renderer(scale);
                let frame = screens::build(&state, &look, &view, &whole.fonts, None);
                whole.draw(frame.items, look.theme.page, &mut reference);
                assert!(
                    panel.bgra == reference.bgra,
                    "{name} at {scale:?}: scroll step {i} redrawn in part differs from drawing it whole"
                );
            }
        }
    }
}

/// Settings' small drawings of each screensaver, drawn a band at a time, are the screensaver drawn whole and resized.
#[test]
fn screensaver_previews_are_the_whole_frame_resized() {
    use vo_screen::data::system::Saver;
    use vo_screen::gfx::image::{image_id, Image};
    use vo_screen::screens::settings::saver::{make, preview_size, record, ROW_PREVIEW};
    let (mut state, _) = fixture::load(&fixture_path("saver-spools")).expect("fixture");
    let look = Look::new(&state.identity);
    let (r, _) = renderer(Scale::of_800x480());
    for saver in Saver::ALL {
        let at = state.now;
        let (frame, key) = record(&mut state, &look, &r.fonts, saver, at);
        let mut whole = vec![0u32; 800 * 480];
        let mut c = Canvas::new(&mut whole, IRect::new(0, 0, 800, 480), &r.fonts, &r.icons);
        c.clear(Color::BLACK);
        frame.items.iter().for_each(|item| item.step.draw(&mut c));
        let picture = Image::from_bgra(0, 800, 480, bytemuck::cast_slice::<u32, u8>(&whole).to_vec());
        let (card, row) = make(&frame, key, true, true, &r.fonts, &r.icons);
        for (made, size) in [(card, preview_size()), (row, ROW_PREVIEW)] {
            let made = made.expect("made");
            assert_eq!(made.id, image_id(&(key, size.0, size.1, "preview")));
            assert!(made.bgra() == picture.resized(size.0, size.1).bgra(), "{saver:?} at {size:?}");
        }
    }
}
