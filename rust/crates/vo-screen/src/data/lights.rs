//! Case light (`output_pin caselight`) and RGB strip effects (`gcode_macro VO_LIGHT_EFFECT`), matching VO UI's
//! `home-deck/light-effects.ts` and `home-deck/OutputsCard.tsx`.

use super::commands::{self, Call};
use super::printer::Printer;
use crate::gfx::color::Color;
use serde_json::Value;

/// The case light's pin name, and its Klipper object.
pub const CASELIGHT: &str = "caselight";
pub const CASELIGHT_PIN: &str = "output_pin caselight";
pub const LIGHT_MACRO: &str = "gcode_macro VO_LIGHT_EFFECT";

/// VO UI's seven color swatches (`OutputsCard.tsx` `SWATCHES`).
pub const SWATCHES: [u32; 7] = [0xffffff, 0xffd9a0, 0xf2b05a, 0xff3b30, 0x34c759, 0x2a78d6, 0xaf52de];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    Solid,
    Breathe,
    Flow,
    Rainbow,
    Comet,
    Spread,
    Flash,
    Status,
}

impl Effect {
    pub const ALL: [Effect; 8] = [
        Effect::Solid,
        Effect::Breathe,
        Effect::Flow,
        Effect::Rainbow,
        Effect::Comet,
        Effect::Spread,
        Effect::Flash,
        Effect::Status,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Effect::Solid => "solid",
            Effect::Breathe => "breathe",
            Effect::Flow => "flow",
            Effect::Rainbow => "rainbow",
            Effect::Comet => "comet",
            Effect::Spread => "spread",
            Effect::Flash => "flash",
            Effect::Status => "status",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Effect::Solid => "Solid",
            Effect::Breathe => "Breathe",
            Effect::Flow => "Flow",
            Effect::Rainbow => "Rainbow",
            Effect::Comet => "Comet",
            Effect::Spread => "Spread",
            Effect::Flash => "Flash",
            Effect::Status => "Printer status",
        }
    }

    pub fn parse(s: &str) -> Option<Effect> {
        Effect::ALL.into_iter().find(|e| e.id() == s)
    }

    pub const fn takes_color(self) -> bool {
        !matches!(self, Effect::Rainbow | Effect::Status)
    }

    pub const fn has_period(self) -> bool {
        !matches!(self, Effect::Solid | Effect::Status)
    }

    pub const fn has_direction(self) -> bool {
        matches!(self, Effect::Flow | Effect::Rainbow | Effect::Comet | Effect::Spread)
    }

    /// Base period in milliseconds at normal speed, matching VO UI's `EFFECTS`.
    pub const fn base_period_ms(self) -> f64 {
        match self {
            Effect::Solid | Effect::Status => 0.0,
            Effect::Breathe => 5000.0,
            Effect::Flow | Effect::Spread => 3000.0,
            Effect::Rainbow => 6000.0,
            Effect::Comet => 1500.0,
            Effect::Flash => 1000.0,
        }
    }

    pub const fn period_ms(self, speed: Speed) -> f64 {
        let factor = match speed {
            Speed::Slow => 2.0,
            Speed::Normal => 1.0,
            Speed::Fast => 0.5,
        };
        self.base_period_ms() * factor
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Speed {
    Slow,
    Normal,
    Fast,
}

impl Speed {
    pub const ALL: [Speed; 3] = [Speed::Slow, Speed::Normal, Speed::Fast];

    pub const fn id(self) -> &'static str {
        match self {
            Speed::Slow => "slow",
            Speed::Normal => "normal",
            Speed::Fast => "fast",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Speed::Slow => "Slow",
            Speed::Normal => "Normal",
            Speed::Fast => "Fast",
        }
    }

    pub fn parse(s: &str) -> Option<Speed> {
        Speed::ALL.into_iter().find(|sp| sp.id() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightState {
    /// `None` when the light is off (`effect == "off"`).
    pub effect: Option<Effect>,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub brightness: f64,
    pub speed: Speed,
    pub direction: u8,
}

impl LightState {
    /// Reads `gcode_macro VO_LIGHT_EFFECT`, defaulting to QIDI's status light just like VO UI's `lightState()`.
    pub fn read(p: &Printer) -> LightState {
        let raw_effect = p.text(LIGHT_MACRO, "effect");
        let effect = if raw_effect == "off" { None } else { Some(Effect::parse(raw_effect).unwrap_or(Effect::Status)) };
        let speed = Speed::parse(p.text(LIGHT_MACRO, "speed")).unwrap_or(Speed::Normal);
        let chan = |field| p.num(LIGHT_MACRO, field).unwrap_or(255.0).round().clamp(0.0, 255.0) as u8;
        let brightness = p.num(LIGHT_MACRO, "brightness").unwrap_or(100.0).round().clamp(0.0, 100.0);
        let direction = if p.num(LIGHT_MACRO, "direction").unwrap_or(1.0) != 0.0 { 1 } else { 0 };
        LightState { effect, red: chan("red"), green: chan("green"), blue: chan("blue"), brightness, speed, direction }
    }

    pub fn is_on(self) -> bool {
        self.effect.is_some()
    }

    pub fn rgb(self) -> (u8, u8, u8) {
        (self.red, self.green, self.blue)
    }

    pub fn effect_label(self) -> &'static str {
        self.effect.map_or("Off", Effect::label)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightChange {
    pub effect: Option<&'static str>,
    pub rgb: Option<(u8, u8, u8)>,
    pub brightness: Option<f64>,
    pub speed: Option<Speed>,
    pub direction: Option<u8>,
}

/// Formats `VO_LIGHT_EFFECT` matching VO UI's `lightEffectGcode`.
pub fn effect_gcode(change: LightChange) -> String {
    let mut parts = vec!["VO_LIGHT_EFFECT".to_string()];
    if let Some(effect) = change.effect {
        parts.push(format!("EFFECT={effect}"));
    }
    if let Some((r, g, b)) = change.rgb {
        parts.push(format!("RED={r}"));
        parts.push(format!("GREEN={g}"));
        parts.push(format!("BLUE={b}"));
    }
    if let Some(b) = change.brightness {
        parts.push(format!("BRIGHTNESS={}", b.round().clamp(0.0, 100.0) as u32));
    }
    if let Some(d) = change.direction {
        parts.push(format!("DIRECTION={d}"));
    }
    if let Some(speed) = change.speed {
        parts.push(format!("SPEED={}", speed.id()));
    }
    parts.join(" ")
}

/// Normalizes a 24-bit swatch hex color to full brightness, matching VO UI's `hueOf`.
pub fn hue_of(hex: u32) -> (u8, u8, u8) {
    let r = ((hex >> 16) & 0xff) as f64;
    let g = ((hex >> 8) & 0xff) as f64;
    let b = (hex & 0xff) as f64;
    let max = r.max(g).max(b).max(1.0);
    (((r / max) * 255.0).round() as u8, ((g / max) * 255.0).round() as u8, ((b / max) * 255.0).round() as u8)
}

pub fn has_caselight(p: &Printer) -> bool {
    p.has(CASELIGHT_PIN)
}

/// The RGB light runs effects: Valve Oil's macro and the printer's one neopixel, as VO UI's `useEffectLight`. The macro
/// is installed on every printer, and a printer without the light (the Q2) has no neopixel.
pub fn has_rgb(p: &Printer) -> bool {
    p.has(LIGHT_MACRO) && p.objects.iter().filter(|o| o.starts_with("neopixel ")).count() == 1
}

pub fn has_any(p: &Printer) -> bool {
    has_caselight(p) || has_rgb(p)
}

pub fn caselight_on(p: &Printer) -> bool {
    p.num(CASELIGHT_PIN, "value").unwrap_or(0.0) > 0.0
}

pub fn caselight_scale(p: &Printer) -> f64 {
    p.settings
        .get(CASELIGHT_PIN)
        .and_then(|v| v.get("scale"))
        .and_then(Value::as_f64)
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(1.0)
}

/// `SET_PIN` for the case light.
pub fn set_caselight(value: f64) -> Call {
    commands::set_pin(CASELIGHT, value)
}

/// `VO_LIGHT_EFFECT` turning the RGB light off, or on again in its last effect.
pub fn rgb_power(on: bool) -> Call {
    Call::gcode(effect_gcode(LightChange { effect: Some(if on { "on" } else { "off" }), ..LightChange::default() }))
}

pub fn toggle_caselight(p: &Printer) -> Call {
    set_caselight(if caselight_on(p) { 0.0 } else { caselight_scale(p) })
}

fn hsl(h: f64) -> (f64, f64, f64) {
    let h = h.rem_euclid(360.0);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        255.0 * (0.5 - 0.5 * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0))
    };
    (f(0.0), f(8.0), f(4.0))
}

/// Live animated LED color at `t_ms`, matching VO UI's `previewColor()` in `light-effects.ts`.
#[allow(clippy::too_many_arguments)]
pub fn preview_led(
    effect: Option<Effect>,
    i: usize,
    n: usize,
    t_ms: f64,
    rgb: (u8, u8, u8),
    brightness: f64,
    speed: Speed,
    direction: u8,
    progress: Option<f64>,
) -> Option<Color> {
    let effect = effect?;
    let b = (brightness / 100.0).clamp(0.0, 1.0);
    let (r, g, bl) = (rgb.0 as f64, rgb.1 as f64, rgb.2 as f64);
    let col = |k: f64| {
        Color::rgb(
            (r * k * b).round().clamp(0.0, 255.0) as u8,
            (g * k * b).round().clamp(0.0, 255.0) as u8,
            (bl * k * b).round().clamp(0.0, 255.0) as u8,
        )
    };
    let period = effect.period_ms(speed);
    let ph = if period > 0.0 { t_ms.rem_euclid(period) / period } else { 0.0 };
    let dir = direction != 0;
    let dim = 0.03;
    let n_f = n.max(1) as f64;
    let i_f = i as f64;
    match effect {
        Effect::Solid => Some(col(1.0)),
        Effect::Breathe => Some(col(0.06 + 0.94 * (0.5 - 0.5 * (std::f64::consts::TAU * ph).cos()))),
        Effect::Flow => {
            let x = i_f / n_f + if dir { ph } else { -ph };
            let wave = ((std::f64::consts::TAU * x).sin() + 1.0) * 0.5;
            Some(col(0.12 + 0.88 * wave * wave))
        }
        Effect::Rainbow => {
            let shift = if dir { ph * 360.0 } else { -ph * 360.0 };
            let (hr, hg, hb) = hsl((i_f / n_f) * 360.0 + shift);
            Some(Color::rgb(
                (hr * b).round().clamp(0.0, 255.0) as u8,
                (hg * b).round().clamp(0.0, 255.0) as u8,
                (hb * b).round().clamp(0.0, 255.0) as u8,
            ))
        }
        Effect::Comet => {
            let tail = (n_f * 0.35).max(3.0);
            let pos = if dir { n_f - 1.0 - i_f } else { i_f };
            let d = ph * (n_f + tail) - 1.0 - pos;
            if d < 0.0 || d > tail {
                Some(col(dim))
            } else {
                Some(col((1.0 - d / tail).powf(1.6)))
            }
        }
        Effect::Spread => {
            let c = (n_f - 1.0) / 2.0;
            let reach = (if dir { ph } else { 1.0 - ph }) * (c + 1.5);
            let d = (i_f - c).abs();
            if d <= reach {
                Some(col(0.35 + 0.65 * (1.0 - (reach - d) / (c + 1.5))))
            } else {
                Some(col(dim))
            }
        }
        Effect::Flash => Some(col(if ph < 0.5 { 1.0 } else { dim })),
        Effect::Status => {
            if let Some(prog) = progress {
                let lit = ((prog * n_f).round() as usize).max(1);
                if i < lit {
                    Some(Color::rgb(255, 255, 255))
                } else {
                    None
                }
            } else {
                let p = t_ms.rem_euclid(5000.0) / 5000.0;
                let k = 0.06 + 0.94 * (0.5 - 0.5 * (std::f64::consts::TAU * p).cos());
                Some(Color::rgb(
                    (140.0 * k).round().clamp(0.0, 255.0) as u8,
                    (225.0 * k).round().clamp(0.0, 255.0) as u8,
                    (255.0 * k).round().clamp(0.0, 255.0) as u8,
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rgb_light_needs_the_macro_and_one_neopixel() {
        let mut p = Printer::default();
        for (objects, has) in [
            (json!([LIGHT_MACRO, "neopixel RGB"]), true),
            (json!([LIGHT_MACRO]), false),
            (json!(["neopixel RGB"]), false),
            (json!([LIGHT_MACRO, "neopixel RGB", "neopixel other"]), false),
        ] {
            p.set_objects(&json!({ "objects": objects }));
            assert_eq!(has_rgb(&p), has, "{objects}");
        }
    }

    #[test]
    fn reads_light_state_and_formats_vo_ui_gcode() {
        let mut p = Printer::default();
        assert_eq!(LightState::read(&p).effect, Some(Effect::Status));

        p.merge(&json!({
            "gcode_macro VO_LIGHT_EFFECT": {
                "effect": "flow",
                "red": 255,
                "green": 176,
                "blue": 90,
                "brightness": 75,
                "speed": "fast",
                "direction": 0
            }
        }));
        let st = LightState::read(&p);
        assert_eq!(st.effect, Some(Effect::Flow));
        assert_eq!(st.rgb(), (255, 176, 90));
        assert_eq!(st.brightness, 75.0);
        assert_eq!(st.speed, Speed::Fast);
        assert_eq!(st.direction, 0);

        assert_eq!(
            effect_gcode(LightChange {
                effect: Some("solid"),
                rgb: Some(hue_of(0x2a78d6)),
                brightness: Some(80.0),
                ..LightChange::default()
            }),
            "VO_LIGHT_EFFECT EFFECT=solid RED=50 GREEN=143 BLUE=255 BRIGHTNESS=80"
        );
        assert_eq!(
            effect_gcode(LightChange { effect: Some("off"), ..LightChange::default() }),
            "VO_LIGHT_EFFECT EFFECT=off"
        );
        assert_eq!(
            effect_gcode(LightChange { speed: Some(Speed::Slow), direction: Some(0), ..LightChange::default() }),
            "VO_LIGHT_EFFECT DIRECTION=0 SPEED=slow"
        );
    }

    #[test]
    fn caselight_toggle_uses_configured_scale() {
        let mut p = Printer::default();
        p.set_objects(&json!({"objects": ["output_pin caselight"]}));
        p.set_settings(&json!({"output_pin caselight": {"scale": 255.0}}));
        p.merge(&json!({"output_pin caselight": {"value": 0.0}}));
        assert_eq!(toggle_caselight(&p), Call::gcode("SET_PIN PIN=caselight VALUE=255".into()));
        p.merge(&json!({"output_pin caselight": {"value": 1.0}}));
        assert_eq!(toggle_caselight(&p), Call::gcode("SET_PIN PIN=caselight VALUE=0".into()));
    }

    #[test]
    fn rgb_power_turns_the_light_off_and_back_to_its_last_effect() {
        assert_eq!(rgb_power(false), Call::gcode("VO_LIGHT_EFFECT EFFECT=off".into()));
        assert_eq!(rgb_power(true), Call::gcode("VO_LIGHT_EFFECT EFFECT=on".into()));
    }

    #[test]
    fn animated_previews_advance_with_time() {
        let rgb = (255, 176, 90);
        for effect in [
            Effect::Breathe,
            Effect::Flow,
            Effect::Rainbow,
            Effect::Comet,
            Effect::Spread,
            Effect::Flash,
            Effect::Status,
        ] {
            let a: Vec<_> =
                (0..7).map(|i| preview_led(Some(effect), i, 7, 100.0, rgb, 100.0, Speed::Normal, 1, None)).collect();
            let b: Vec<_> =
                (0..7).map(|i| preview_led(Some(effect), i, 7, 700.0, rgb, 100.0, Speed::Normal, 1, None)).collect();
            assert_ne!(a, b, "{effect:?} should animate over time");
        }
        // Status shows white progress bars while printing.
        assert_eq!(
            preview_led(Some(Effect::Status), 0, 7, 0.0, rgb, 100.0, Speed::Normal, 1, Some(0.5)),
            Some(Color::rgb(255, 255, 255))
        );
        assert_eq!(preview_led(Some(Effect::Status), 6, 7, 0.0, rgb, 100.0, Speed::Normal, 1, Some(0.5)), None);
        // Low brightness scales linearly down to 0, matching VO UI's previewColor().
        assert_eq!(
            preview_led(Some(Effect::Solid), 0, 7, 0.0, (200, 100, 50), 0.0, Speed::Normal, 1, None),
            Some(Color::rgb(0, 0, 0))
        );
        assert_eq!(
            preview_led(Some(Effect::Solid), 0, 7, 0.0, (200, 100, 50), 5.0, Speed::Normal, 1, None),
            Some(Color::rgb(10, 5, 3))
        );
    }
}
