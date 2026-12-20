use super::motion::{Grid, Motion, TRAVEL};
use super::{widgets, Action, Label, Rect, Step as Calibration, TextStyle, Ui, BOLD, CONTROL};
use crate::gfx::color::Color;
use crate::ui::step::Step;
use std::rc::Rc;

/// The running step's measurements under its title, with `counter` ("1 / 4") at the right. False where the step has
/// nothing to draw, so the page shows its steps instead.
pub(super) fn draw(
    ui: &mut Ui<Action>,
    r: Rect,
    step: Calibration,
    motion: &Motion,
    detail: &str,
    counter: &str,
) -> bool {
    let readout = match step {
        Calibration::InputShaper => {
            vibration(ui, r.center_x(), motion);
            match (motion.axis, motion.hz) {
                (Some(axis), Some(hz)) => format!("{axis}   {hz} {}", ui.tr("Hz")),
                _ => String::new(),
            }
        }
        Calibration::Bed => {
            let Some(grid) = &motion.grid else { return false };
            bed(ui, grid, motion.frame);
            format!("{} / {}", grid.measured.count_ones(), grid.cols * grid.rows)
        }
        Calibration::Chopper | Calibration::Phase | Calibration::ZOffset => return false,
    };
    widgets::text_right(ui, r.right(), r.y, 36.0, counter, TextStyle::new(19.0, BOLD), ui.theme.accent_ink);
    let bottom = Rect::new(r.x, r.bottom() - 36.0, r.w, 30.0);
    widgets::centered_label(ui, bottom, &Label::new(detail, 18.0), CONTROL, 0.0, ui.theme.ink_2);
    widgets::centered_label(
        ui,
        Rect::new(r.x, bottom.y - 36.0, r.w, 30.0),
        &Label::new(&readout, 21.0),
        BOLD,
        0.0,
        ui.theme.accent_ink,
    );
    true
}

fn dot(ui: &mut Ui<Action>, cx: f32, cy: f32, r: f32, color: Color) {
    ui.push(Step::Circle { cx, cy, r, fill: Some(color), stroke: None });
}

fn head(ui: &mut Ui<Action>, x: f32, y: f32, scale: f32) {
    let t = ui.theme;
    let mut part = |w: f32, top: f32, h: f32, corner: f32, color| {
        widgets::rounded(
            ui,
            Rect::new(x - scale * w * 0.5, y - scale * top, w * scale, h * scale),
            corner * scale,
            color,
        );
    };
    part(8.0, 9.0, 9.0, 2.0, t.accent);
    part(16.0, 13.0, 8.0, 2.0, t.accent);
    part(24.0, 20.0, 8.0, 2.0, t.ink_2);
    part(40.0, 54.0, 36.0, 6.0, t.ink_3);
    part(38.0, 54.0, 32.0, 5.0, t.ink);
    part(28.0, 50.0, 24.0, 4.0, t.canvas);
    part(14.0, 24.0, 2.0, 1.0, t.accent);
    dot(ui, x, y - 38.0 * scale, 8.0 * scale, t.ink_3);
    dot(ui, x, y - 38.0 * scale, 4.0 * scale, t.canvas);
}

fn vibration(ui: &mut Ui<Action>, cx: f32, motion: &Motion) {
    let t = ui.theme;
    let y = 238.0;
    widgets::rounded(ui, Rect::new(cx - 272.0, y - 6.0, 544.0, 12.0), 5.0, t.line_strong);
    widgets::rounded(ui, Rect::new(cx - 272.0, y - 5.0, 544.0, 2.0), 1.0, t.ink_3);
    widgets::rounded(ui, Rect::new(cx - 170.0, 331.0, 340.0, 4.0), 2.0, t.line_strong);
    // One mirrored wave. No per-bar paths, trig or textures.
    const WAVE: [f32; 12] = [1.0, 0.9, 0.65, 0.37, 0.16, 0.06, 0.0, 0.06, 0.16, 0.37, 0.65, 0.9];
    let frame = usize::from(motion.frame);
    for side in [-1.0, 1.0] {
        let x = cx + side * 272.0;
        widgets::rounded(ui, Rect::new(x - 8.0, y - 17.0, 16.0, 34.0), 4.0, t.ink_3);
        dot(ui, x, y, 3.0, t.canvas);
        if motion.hz.is_some() {
            for i in 0..24 {
                let a = WAVE[(i + 12 - frame) % 12];
                let h = 6.0 + (10.0 + 38.0 * a) * (1.0 - i as f32 / 25.0);
                let bar = Rect::new(cx + side * (64.0 + i as f32 * 8.0) - 2.0, y - h, 4.0, h * 2.0);
                widgets::rounded(ui, bar, 2.0, t.line_strong.mix(t.accent, 0.35 + 0.65 * a));
            }
        }
    }
    let d = if motion.hz.is_some() { [0.0, 11.0, 0.0, -11.0][frame % 4] } else { 0.0 };
    let (dx, dy) = if motion.axis == Some('Y') { (0.0, d) } else { (d, 0.0) };
    head(ui, cx + dx, 305.0 + dy, 1.77);
}

type Point = (f32, f32);

// Viewed from the door, minimum Y is the wide edge at the bottom of the screen.
fn project(x: f32, y: f32) -> Point {
    let width = 460.0 - 120.0 * y;
    (super::CONTENT.center_x() + (x - 0.5) * width, 351.0 - y * 162.0)
}

/// Static paths are built once when the bed routine starts, not on every frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plate {
    outline: Rc<[Point]>,
    lines: Vec<Rc<[Point]>>,
}

impl Plate {
    pub fn new(cols: usize, rows: usize) -> Self {
        let mut lines: Vec<Rc<[Point]>> = Vec::with_capacity(cols + rows);
        for col in 0..cols {
            let x = col as f32 / (cols - 1) as f32;
            lines.push(Rc::from([project(x, 0.0), project(x, 1.0)]));
        }
        for row in 0..rows {
            let y = row as f32 / (rows - 1) as f32;
            lines.push(Rc::from([project(0.0, y), project(1.0, y)]));
        }
        let (a, b) = (-0.06, 1.06);
        Self { outline: Rc::from([project(a, a), project(b, a), project(b, b), project(a, b), project(a, a)]), lines }
    }
}

fn bed(ui: &mut Ui<Action>, grid: &Grid, frame: u8) {
    let t = ui.theme;
    // A filled polygon forces the renderer to redraw the entire plate under a moving head.
    ui.push(Step::Polyline { points: grid.plate.outline.clone(), color: t.ink_3, width: 2.0, dash: None });
    for line in &grid.plate.lines {
        ui.push(Step::Polyline { points: line.clone(), color: t.line_strong, width: 1.0, dash: None });
    }
    let point = |i: usize| {
        project((i % grid.cols) as f32 / (grid.cols - 1) as f32, (i / grid.cols) as f32 / (grid.rows - 1) as f32)
    };
    for i in 0..grid.cols * grid.rows {
        let (x, y) = point(i);
        let sampled = grid.measured & (1 << i) != 0;
        dot(ui, x, y, if sampled { 4.0 } else { 3.0 }, if sampled { t.good } else { t.ink_3 });
    }
    if let Some(i) = grid.current {
        let (x, y) = point(i);
        ui.push(Step::Circle { cx: x, cy: y, r: 8.0, fill: None, stroke: Some((t.accent, 2.0, None)) });
        let (px, py) = point(grid.previous.unwrap_or(i));
        let f = f32::from(frame) / f32::from(TRAVEL);
        head(ui, px + (x - px) * f, py + (y - py) * f - 11.0, 0.80);
    }
}

#[cfg(test)]
mod tests {
    use super::project;

    #[test]
    fn calibration_shows_the_bed_from_the_door() {
        let front_left = project(0.0, 0.0);
        let front_right = project(1.0, 0.0);
        let back_left = project(0.0, 1.0);
        let back_right = project(1.0, 1.0);
        assert!(front_left.0 < front_right.0 && back_left.0 < back_right.0);
        assert!(front_left.1.min(front_right.1) > back_left.1.max(back_right.1));
    }
}
