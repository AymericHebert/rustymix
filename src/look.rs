//! How rustymix looks: rustyfiles' palette and its accent on a solid window, so the mixer reads as a part of the file
//! manager. The palette, the accent shades and the reading of rustyfiles' `settings.toml` are taken from HyperTask (gelenmedya/hypertask, MIT, `src/look/`), which copies them from rustyfiles itself: an add-on is a program of
//! its own and can't link rustyfiles' crates. Keep them in step when rustyfiles changes its palette.
//!
//! Light or dark is rustymix's own choice (System, Light, Dark: `model::ThemeChoice`); the accent is the one rustyfiles
//! wears (the colour chosen in its Settings, else Windows' accent).

use std::path::PathBuf;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Window, WindowAppearance, rgb};

use crate::model::Category;

pub fn hex(c: u32) -> Hsla {
    rgb(c).into()
}

pub fn hexa(c: u32, a: f32) -> Hsla {
    let mut h: Hsla = rgb(c).into();
    h.a = a;
    h
}

// ---------------------------------------------------------------- the accent

/// Shades of the accent, as 0xRRGGBB: `[light3, light2, light1, base, dark1, dark2, dark3]`. Fluent uses `light2` on dark
/// surfaces and `dark1` on light ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccentShades {
    pub shades: [u32; 7],
}

impl AccentShades {
    pub fn light2(&self) -> u32 {
        self.shades[1]
    }

    pub fn dark1(&self) -> u32 {
        self.shades[4]
    }
}

/// Windows' `AccentPalette` registry value is 8 RGBA quadruples; the first seven are the shades.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_palette(raw: &[u8]) -> Option<AccentShades> {
    if raw.len() < 28 {
        return None;
    }
    let mut shades = [0u32; 7];
    for (i, s) in shades.iter_mut().enumerate() {
        let c = &raw[i * 4..i * 4 + 4];
        *s = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
    }
    Some(AccentShades { shades })
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32).min(255) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// Shades made from one colour (the accent chosen in rustyfiles), laid out like Windows' own palette.
pub fn from_color(base: u32) -> AccentShades {
    let base = base & 0xFF_FFFF;
    AccentShades {
        shades: [
            mix(base, 0xFF_FFFF, 0.54),
            mix(base, 0xFF_FFFF, 0.36),
            mix(base, 0xFF_FFFF, 0.18),
            base,
            mix(base, 0, 0.15),
            mix(base, 0, 0.30),
            mix(base, 0, 0.45),
        ],
    }
}

/// A colour as rustyfiles stores the user's accent: "#1A2B3C", "1a2b3c", or the short "#abc".
pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match t.len() {
        6 => u32::from_str_radix(t, 16).ok(),
        3 => {
            let d: Vec<u32> = t.chars().filter_map(|c| c.to_digit(16)).collect();
            Some(((d[0] * 17) << 16) | ((d[1] * 17) << 8) | (d[2] * 17))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- the palette

/// rustyfiles' palette (`crates/rf-app/src/theme.rs`, `Palette::light` and `dark`), the keys rustymix draws with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: Hsla,
    pub titlebar_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub content_bg: Hsla,
    pub card_bg: Hsla,
    pub tile_bg: Hsla,
    pub tile_hover: Hsla,
    pub border: Hsla,
    pub divider: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub selection: Hsla,
    pub tab_active: Hsla,
    pub danger: Hsla,
}

impl Palette {
    pub fn light(accent: Option<&AccentShades>) -> Self {
        let accent = accent.map(|a| a.dark1()).unwrap_or(0x005FB8);
        Self {
            dark: false,
            window_bg: hex(0xF3F3F3),
            titlebar_bg: hex(0xEBEBEB),
            sidebar_bg: hex(0xFFFFFF),
            content_bg: hex(0xFFFFFF),
            card_bg: hex(0xF9F9F9),
            tile_bg: hexa(0xFFFFFF, 0.70),
            tile_hover: hexa(0xF9F9F9, 0.50),
            border: hexa(0x000000, 0.07),
            divider: hexa(0x000000, 0.07),
            text: hexa(0x000000, 0.90),
            text_secondary: hexa(0x000000, 0.62),
            text_tertiary: hexa(0x000000, 0.45),
            accent: hex(accent),
            accent_text: hex(0xFFFFFF),
            hover: hexa(0x000000, 0.04),
            pressed: hexa(0x000000, 0.07),
            selection: hexa(0x000000, 0.06),
            tab_active: hexa(0xFFFFFF, 0.70),
            danger: hex(0xC42B1C),
        }
    }

    pub fn dark(accent: Option<&AccentShades>) -> Self {
        let accent = accent.map(|a| a.light2()).unwrap_or(0x60CDFF);
        Self {
            dark: true,
            window_bg: hex(0x202020),
            titlebar_bg: hex(0x1C1C1C),
            sidebar_bg: hex(0x000000),
            content_bg: hex(0x141414),
            card_bg: hex(0x2C2C2C),
            tile_bg: hexa(0xFFFFFF, 0.0512),
            tile_hover: hexa(0xFFFFFF, 0.0837),
            border: hexa(0xFFFFFF, 0.08),
            divider: hexa(0xFFFFFF, 0.07),
            text: hexa(0xFFFFFF, 0.94),
            text_secondary: hexa(0xFFFFFF, 0.70),
            text_tertiary: hexa(0xFFFFFF, 0.46),
            accent: hex(accent),
            // Fluent: text on a light accent fill is dark
            accent_text: hexa(0x000000, 0.90),
            hover: hexa(0xFFFFFF, 0.06),
            pressed: hexa(0xFFFFFF, 0.10),
            selection: hexa(0xFFFFFF, 0.085),
            tab_active: hexa(0xFFFFFF, 0.06),
            danger: hex(0xFF99A4),
        }
    }

    /// A category's own colour, brighter on dark and deeper on light, so each reads at 4.5:1 or more on its tile.
    pub fn category(&self, c: Category) -> Hsla {
        let (dark, light) = match c {
            Category::Game => (0xFF9F5A, 0xB4470F),
            Category::Chat => (0x60CDFF, 0x0B6AA2),
            Category::Media => (0xC9A2FF, 0x6D3FD0),
            Category::Aux => (0x7FE0A0, 0x1E7A3E),
        };
        hex(if self.dark { dark } else { light })
    }

    /// A category's colour as a soft fill (its icon's square, a muted button).
    pub fn category_soft(&self, c: Category) -> Hsla {
        Hsla { a: if self.dark { 0.15 } else { 0.12 }, ..self.category(c) }
    }

    /// The empty part of a slider or meter.
    pub fn track(&self) -> Hsla {
        Hsla { a: if self.dark { 0.14 } else { 0.12 }, ..self.text }
    }

    /// The bright line along the top edge of a tile (rustyfiles' rim light).
    pub fn rim(&self) -> Hsla {
        if self.dark { hexa(0xFFFFFF, 0.10) } else { hexa(0xFFFFFF, 0.85) }
    }

    /// Battery and "connected" green.
    pub fn ok(&self) -> Hsla {
        hex(if self.dark { 0x6CCB8A } else { 0x0F7B0F })
    }
}

// ---------------------------------------------------------------- what rustyfiles says

/// The user's own accent in rustyfiles' `settings.toml`, as 0xRRGGBB; `None` means Windows' accent. That file is never
/// written, rustyfiles owns it.
pub fn parse_accent(text: &str) -> Result<Option<u32>, String> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    Ok(table.get("accent_color").and_then(|v| v.as_str()).and_then(parse_hex))
}

/// rustyfiles' settings folder: `RUSTYFILES_CONFIG_DIR` when set (its test copies), else `%APPDATA%\rustyfiles`.
fn rustyfiles_dir() -> Option<PathBuf> {
    match std::env::var_os("RUSTYFILES_CONFIG_DIR").filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => Some(dirs::config_dir()?.join("rustyfiles")),
    }
}

/// Everything read from the disk and the registry for the look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sources {
    /// The accent chosen in rustyfiles' Settings, as 0xRRGGBB.
    pub accent: Option<u32>,
    pub windows_accent: Option<AccentShades>,
}

/// Reads rustyfiles' settings and Windows' accent. Blocking (a small file, one registry value): off the window's thread.
pub fn read_sources() -> Sources {
    let accent = rustyfiles_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.toml")).ok())
        .and_then(|t| parse_accent(&t).map_err(|e| log::warn!("rustyfiles' settings.toml: {e}")).ok())
        .flatten();
    Sources { accent, windows_accent: windows_accent() }
}

#[cfg(windows)]
fn windows_accent() -> Option<AccentShades> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
    use windows::core::w;
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");
    let value = w!("AccentPalette");
    let mut buf = [0u8; 64];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer is `len` bytes long and outlives the call
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, value, RRF_RT_REG_BINARY, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)) }
        .ok()
        .ok()?;
    parse_palette(&buf[..(len as usize).min(buf.len())])
}

#[cfg(not(windows))]
fn windows_accent() -> Option<AccentShades> {
    None
}

// ---------------------------------------------------------------- putting it on

pub fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// The palette for `dark`: rustyfiles' own with its accent.
pub fn resolve(s: &Sources, dark: bool) -> Palette {
    let own = s.accent.map(from_color);
    let accent = own.as_ref().or(s.windows_accent.as_ref());
    if dark { Palette::dark(accent) } else { Palette::light(accent) }
}

/// Puts a palette on the window and on gpui-kit's own components (the sliders, the switches, the tooltips).
pub fn apply(p: &Palette, window: &mut Window, cx: &mut App) {
    let p = *p;
    // switching the mode loads gpui-kit's theme for it, so the colours go on in a second step
    Theme::change(if p.dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    Theme::update(cx, |t| {
        let c = &mut t.colors;
        c.background = p.window_bg;
        c.foreground = p.text;
        c.muted = p.tile_bg;
        c.muted_foreground = p.text_secondary;
        c.border = p.border;
        c.input = p.border;
        c.ring = p.accent;
        c.primary = p.accent;
        c.primary_foreground = p.accent_text;
        c.danger = p.danger;
        c.secondary = p.tile_bg;
        c.secondary_hover = p.tile_hover;
        c.accent = p.hover;
        c.accent_foreground = p.text;
        c.list_hover = p.hover;
        c.list_active = p.selection;
        c.selection = p.selection;
        c.title_bar = p.titlebar_bg;
        c.title_bar_border = p.divider;
        c.sidebar = p.sidebar_bg;
        // menus and tooltips float over other content: opaque, or their text sits on whatever is behind
        c.popover = Hsla { a: 1.0, ..p.card_bg };
        if let Some(font) = ui_font() {
            t.font_family = font.into();
        }
        t.font_size = gpui_kit::px(16.0);
    });
    window.set_rem_size(gpui_kit::px(16.0));
}

/// Windows 11's Segoe UI Variable where it is installed, as rustyfiles writes by default.
fn ui_font() -> Option<&'static str> {
    static SEGOE_VARIABLE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
        std::path::Path::new(&windir).join(r"Fonts\SegUIVar.ttf").exists()
    });
    SEGOE_VARIABLE.then_some("Segoe UI Variable Text")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_accent_is_light2_and_light_accent_is_dark1() {
        let a = from_color(0x0078D4);
        assert_eq!(Palette::dark(Some(&a)).accent, hex(a.light2()));
        assert_eq!(Palette::light(Some(&a)).accent, hex(a.dark1()));
        assert_eq!(Palette::light(None).accent, hex(0x005FB8));
        assert_eq!(Palette::dark(None).accent, hex(0x60CDFF));
    }

    #[test]
    fn rustyfiles_own_accent_beats_windows() {
        let s = Sources { accent: Some(0xFF8800), windows_accent: Some(from_color(0x00FF00)) };
        assert_eq!(resolve(&s, true).accent, hex(from_color(0xFF8800).light2()));
        let s = Sources { accent: None, windows_accent: Some(from_color(0x00FF00)) };
        assert_eq!(resolve(&s, false).accent, hex(from_color(0x00FF00).dark1()));
    }

    #[test]
    fn the_accent_palette_reads_seven_rgba_shades() {
        let raw: Vec<u8> = (0..8u8).flat_map(|i| [i, i + 1, i + 2, 0xFF]).collect();
        let p = parse_palette(&raw).unwrap();
        assert_eq!(p.shades[0], 0x000102);
        assert_eq!(p.dark1(), 0x040506);
        assert_eq!(parse_palette(&raw[..27]), None);
    }

    #[test]
    fn hex_forms() {
        assert_eq!(parse_hex("#1A2B3C"), Some(0x1A2B3C));
        assert_eq!(parse_hex("abc"), Some(0xAABBCC));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex(""), None);
    }

    #[test]
    fn rustyfiles_settings_give_the_accent() {
        assert_eq!(parse_accent("accent_color = \"#FF8800\"\nhg_frost = 37\nother = 1").unwrap(), Some(0xFF8800));
        assert_eq!(parse_accent("").unwrap(), None);
        assert!(parse_accent("theme = \"dark").is_err());
    }

    #[test]
    fn the_window_and_floating_cards_are_solid_and_follow_the_theme() {
        for dark in [true, false] {
            let p = resolve(&Sources::default(), dark);
            for c in [p.window_bg, p.titlebar_bg, p.sidebar_bg, p.content_bg, p.card_bg] {
                assert_eq!(c.a, 1.0);
                assert_eq!(c.l < 0.5, dark);
            }
        }
    }

    #[test]
    fn category_colours_differ_by_theme() {
        let (d, l) = (Palette::dark(None), Palette::light(None));
        for c in Category::ALL {
            assert_ne!(d.category(c), l.category(c));
        }
    }
}
