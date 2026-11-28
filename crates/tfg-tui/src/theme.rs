//! The dark palette. Every colour in the UI comes from these tokens.

use ratatui::style::{Color, Modifier, Style};

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const BG: Color = rgb(0x0B0B0F);
pub const SURFACE: Color = rgb(0x15151C);
pub const BORDER: Color = rgb(0x26262F);
pub const TEXT: Color = rgb(0xE6E6EB);
pub const MUTED: Color = rgb(0x8A8A96);
pub const ACCENT: Color = rgb(0x8B7CFF);
pub const SUCCESS: Color = rgb(0x4ADE80);
pub const WARNING: Color = rgb(0xFACC15);
pub const ERROR: Color = rgb(0xF87171);
pub const RUNNING: Color = rgb(0x38BDF8);

/// Default text on the app background.
pub fn base() -> Style {
    Style::new().fg(TEXT).bg(BG)
}

pub fn surface() -> Style {
    Style::new().fg(TEXT).bg(SURFACE)
}

pub fn muted() -> Style {
    Style::new().fg(MUTED)
}

pub fn border() -> Style {
    Style::new().fg(BORDER)
}

pub fn border_focused() -> Style {
    Style::new().fg(ACCENT)
}

pub fn accent() -> Style {
    Style::new().fg(ACCENT)
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// The highlighted row in a list.
pub fn selected() -> Style {
    Style::new()
        .fg(TEXT)
        .bg(rgb(0x24203F))
        .add_modifier(Modifier::BOLD)
}

/// A key name in a hint line, e.g. the `↵` in `↵ open`.
pub fn key() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}

pub fn success() -> Style {
    Style::new().fg(SUCCESS)
}

pub fn warning() -> Style {
    Style::new().fg(WARNING)
}

pub fn error() -> Style {
    Style::new().fg(ERROR)
}

pub fn running() -> Style {
    Style::new().fg(RUNNING)
}

/// Blend from the accent to the running colour, `t` in 0..=1. Used for the logo.
pub fn gradient(t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let (a, b) = ((0x8B, 0x7C, 0xFF), (0x38, 0xBD, 0xF8));
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color::Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_match_the_plan() {
        assert_eq!(BG, Color::Rgb(0x0B, 0x0B, 0x0F));
        assert_eq!(ACCENT, Color::Rgb(0x8B, 0x7C, 0xFF));
    }

    #[test]
    fn gradient_ends_are_the_two_colours() {
        assert_eq!(gradient(0.0), ACCENT);
        assert_eq!(gradient(1.0), RUNNING);
    }
}

/// Whether the terminal advertises 24-bit colour (`COLORTERM=truecolor` or `24bit`).
pub fn truecolor() -> bool {
    std::env::var("COLORTERM").is_ok_and(|v| v.contains("truecolor") || v.contains("24bit"))
        || std::env::var("WT_SESSION").is_ok() // Windows Terminal
}

/// The closest xterm-256 colour to an RGB colour, for terminals without truecolor.
pub fn to_256(c: Color) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
    let level = |v: u8| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            (v - 35) / 40
        }
    };
    let steps = [0u8, 95, 135, 175, 215, 255];
    let (cr, cg, cb) = (level(r), level(g), level(b));
    let cube = (steps[cr as usize], steps[cg as usize], steps[cb as usize]);
    let avg = (r as u16 + g as u16 + b as u16) / 3;
    let gi = if avg > 238 {
        23
    } else {
        (avg.saturating_sub(3) / 10) as u8
    };
    let gv = 8 + gi * 10;
    let dist = |(x, y, z): (u8, u8, u8)| {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
        d(x, r) + d(y, g) + d(z, b)
    };
    if dist((gv, gv, gv)) < dist(cube) {
        Color::Indexed(232 + gi)
    } else {
        Color::Indexed(16 + 36 * cr + 6 * cg + cb)
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn maps_to_nearby_palette_entries() {
        assert_eq!(to_256(Color::Rgb(0, 0, 0)), Color::Indexed(16));
        assert_eq!(to_256(Color::Rgb(255, 255, 255)), Color::Indexed(231));
        assert!(
            matches!(to_256(BG), Color::Indexed(232..=234)),
            "near-black bg goes to the grey ramp"
        );
        assert_eq!(to_256(Color::Reset), Color::Reset);
    }
}
