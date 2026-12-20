//! Display-only measurements. Only the matching command reply can advance the calibration.
use super::Step;
use crate::data::printer::Printer;
use serde_json::Value;
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(100);
// The sweep normally reports once a second. Don't keep vibrating on a silent connection.
const FRESH: Duration = Duration::from_secs(2);
pub(super) const TRAVEL: u8 = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    pub(super) axis: Option<char>,
    pub(super) hz: Option<u16>,
    pub(super) grid: Option<Grid>,
    pub(super) frame: u8,
    last_sweep: Option<Instant>,
    next: Option<Instant>,
}

impl Motion {
    pub fn bed(p: &Printer) -> Self {
        Self { grid: p.settings.get("bed_mesh").and_then(Grid::read), ..Self::default() }
    }

    /// A console line while `step` runs. Shake&Tune names each axis before its sweep and analyses after both.
    pub fn report(&mut self, step: Step, line: &str, now: Instant) {
        let line = line.strip_prefix("// ").unwrap_or(line).trim_end();
        match step {
            Step::InputShaper => {
                if let Some(axis) = line.strip_prefix("Measuring ").and_then(|s| s.strip_suffix("...")) {
                    self.axis = match axis {
                        "X" => Some('X'),
                        "Y" => Some('Y'),
                        _ => None,
                    };
                    self.stop_sweep();
                } else if line.starts_with("Analyzing the measurements") {
                    self.axis = None;
                    self.stop_sweep();
                } else if let Some(hz) = line
                    .strip_prefix("Testing frequency ")
                    .and_then(|s| s.strip_suffix(" Hz"))
                    .and_then(|s| s.parse::<u16>().ok())
                    .filter(|&hz| hz > 0)
                {
                    if self.axis.is_some() {
                        self.hz = Some(hz);
                        self.last_sweep = Some(now);
                    }
                }
            }
            Step::Bed => {
                if let Some(grid) = &mut self.grid {
                    if grid.probe(line) {
                        self.frame = if grid.previous.is_some() { 0 } else { TRAVEL - 1 };
                    }
                }
            }
            Step::Chopper | Step::Phase | Step::ZOffset => {}
        }
    }

    fn stop_sweep(&mut self) {
        self.next = None;
        self.hz = None;
        self.last_sweep = None;
        self.frame = 0;
    }

    pub fn due(&self) -> Option<Instant> {
        self.next
    }

    /// Advance the drawing, never the sweep frequency, point count or operation.
    pub fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            self.next = None;
            if self.grid.is_some() {
                self.frame = TRAVEL;
            }
            return false;
        }
        if self.next.is_some_and(|at| now < at) {
            return false;
        }
        self.next = None;
        if let Some(last) = self.last_sweep {
            if now.saturating_duration_since(last) >= FRESH {
                self.stop_sweep();
            } else {
                self.frame = (self.frame + 1) % 12;
                self.next = Some(now + FRAME);
            }
        } else if self.grid.as_ref().is_some_and(|g| g.current.is_some()) && self.frame < TRAVEL {
            self.frame += 1;
            if self.frame < TRAVEL {
                self.next = Some(now + FRAME);
            }
        } else {
            return false;
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Grid {
    pub plate: super::drawing::Plate,
    pub cols: usize,
    pub rows: usize,
    min: [f64; 2],
    step: [f64; 2],
    pub measured: u128,
    pub previous: Option<usize>,
    pub current: Option<usize>,
}

impl Grid {
    fn read(cfg: &Value) -> Option<Self> {
        let counts = &cfg["probe_count"];
        let cols = counts[0].as_u64()?;
        let rows = counts[1].as_u64()?;
        // Bound both the drawing and its fixed-size bit set. All stock grids fit.
        if !(3..=11).contains(&cols) || !(3..=11).contains(&rows) {
            return None;
        }
        let min = [cfg["mesh_min"][0].as_f64()?, cfg["mesh_min"][1].as_f64()?];
        let mut step = [0.0; 2];
        for (i, n) in [cols, rows].into_iter().enumerate() {
            step[i] = (cfg["mesh_max"][i].as_f64()? - min[i]) / (n - 1) as f64;
            if !step[i].is_finite() || step[i] < 1.0 {
                return None;
            }
        }
        Some(Self {
            plate: super::drawing::Plate::new(cols as usize, rows as usize),
            cols: cols as usize,
            rows: rows as usize,
            min,
            step,
            measured: 0,
            previous: None,
            current: None,
        })
    }

    fn index(&self, line: &str) -> Option<usize> {
        let (xy, z) = line.strip_prefix("probe at ")?.split_once(" is z=")?;
        if !z.parse::<f64>().ok()?.is_finite() {
            return None;
        }
        let (x, y) = xy.split_once(',')?;
        let coordinate = |value: &str, axis: usize, count: usize| {
            let distance = value.trim().parse::<f64>().ok()? - self.min[axis];
            let cell = (distance / self.step[axis]).round();
            // Klipper rounds grid spacing and reports the nearest microstep, not exact nominal XY.
            (cell >= 0.0 && cell < count as f64 && (distance - cell * self.step[axis]).abs() <= 0.15)
                .then_some(cell as usize)
        };
        Some(coordinate(y, 1, self.rows)? * self.cols + coordinate(x, 0, self.cols)?)
    }

    fn probe(&mut self, line: &str) -> bool {
        let Some(i) = self.index(line) else { return false };
        // Z tilt probes first, off the mesh's minimum corner, where the mesh starts.
        if (self.current.is_none() && i != 0) || self.measured & (1 << i) != 0 {
            return false;
        }
        self.measured |= 1 << i;
        self.previous = self.current.replace(i);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mesh_counts_distinct_samples_not_tilt_probes_or_time() {
        let mut p = Printer::default();
        assert!(Motion::bed(&p).grid.is_none());
        p.set_settings(&json!({"bed_mesh":{"mesh_min":[15,15],"mesh_max":[375,375],"probe_count":[9,9]}}));
        let mut motion = Motion::bed(&p);
        let now = Instant::now();
        for line in
            ["// probe at 15.000,202.500 is z=0.044531", "// probe at 195,195 is z=0.1", "// probe at 15,15 is z=NaN"]
        {
            motion.report(Step::Bed, line, now);
        }
        assert!(!motion.tick(now, true));
        for row in 0..9 {
            for n in 0..9 {
                let x = if row % 2 == 0 { n } else { 8 - n };
                let line = format!("// probe at {}.002,{}.000 is z=-0.014688", 15 + x * 45, 15 + row * 45);
                motion.report(Step::Bed, &line, now);
                assert!(motion.tick(now, true));
                motion.tick(now, false);
                motion.report(Step::Bed, &line, now);
                assert!(!motion.tick(now + FRESH, true));
                let grid = motion.grid.as_ref().unwrap();
                assert_eq!(grid.current, Some(row * 9 + x));
                assert_eq!(grid.measured.count_ones() as usize, row * 9 + n + 1);
            }
        }
    }

    #[test]
    fn the_sweep_follows_shake_and_tune_axes_until_analysis() {
        let mut motion = Motion::default();
        let now = Instant::now();
        motion.report(Step::InputShaper, "// Testing frequency 20 Hz", now);
        assert_eq!(motion.hz, None, "no axis named yet");
        motion.report(Step::InputShaper, "// Measuring X...", now);
        motion.report(Step::InputShaper, "// Testing frequency 41 Hz", now);
        assert_eq!((motion.axis, motion.hz), (Some('X'), Some(41)));
        assert!(motion.tick(now, true));
        motion.report(Step::InputShaper, "// Measuring Y...", now);
        assert_eq!((motion.axis, motion.hz), (Some('Y'), None));
        motion.report(Step::InputShaper, "// Testing frequency 87 Hz", now);
        motion.report(Step::InputShaper, "// Analyzing the measurements...", now);
        assert_eq!((motion.axis, motion.hz, motion.due()), (None, None, None));
        motion.report(Step::Phase, "// Measuring X...", now);
        assert_eq!(motion.axis, None);
    }
}
