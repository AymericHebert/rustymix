//! How rustymix looks: rustyfiles' palette, its accent and its HyperGlass, so the mixer reads as a part of the file
//! manager. The palette, the accent shades, the glass washes and the reading of rustyfiles' `settings.toml` are taken from
//! HyperTask (gelenmedya/hypertask, MIT, `src/look/`), which copies them from rustyfiles itself: an add-on is a program of
//! its own and can't link rustyfiles' crates. Keep them in step when rustyfiles changes its palette.
//!
//! Light or dark is rustymix's own choice (System, Light, Dark: `model::ThemeChoice`); the accent is the one rustyfiles
//! wears (the colour chosen in its Settings, else Windows' accent), and the glass looks as rustyfiles' Settings › HyperGlass
//! says.

use std::path::PathBuf;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Window, WindowAppearance, WindowBackgroundAppearance, rgb};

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
            window_bg: hexa(0xF3F3F3, 0.30),
            titlebar_bg: hexa(0xEBEBEB, 0.0),
            sidebar_bg: hexa(0xFFFFFF, 0.0),
            content_bg: hexa(0xFFFFFF, 0.50),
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
            window_bg: hexa(0x202020, 0.40),
            titlebar_bg: hexa(0x1C1C1C, 0.0),
            sidebar_bg: hexa(0x000000, 0.0),
            content_bg: hexa(0x141414, 0.45),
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

    /// The bright line along the top edge of a piece of glass (rustyfiles' rim light).
    pub fn rim(&self) -> Hsla {
        if self.dark { hexa(0xFFFFFF, 0.10) } else { hexa(0xFFFFFF, 0.85) }
    }

    /// Battery and "connected" green.
    pub fn ok(&self) -> Hsla {
        hex(if self.dark { 0x6CCB8A } else { 0x0F7B0F })
    }
}

/// rustyfiles' surface wash over HyperGlass (`theme::glass_washes` there): the window and content alphas for a surface value
/// 0-100. 50 is dark 0.18 / 0.22, light 0.20 / 0.35; 0 no veil; 100 the strength made for Mica.
pub fn glass_washes(dark: bool, surface: u8) -> (f32, f32) {
    let ((w50, c50), (w100, c100)) = if dark { ((0.18, 0.22), (0.40, 0.45)) } else { ((0.20, 0.35), (0.30, 0.50)) };
    let v = f32::from(surface.min(100));
    let lerp = |a: f32, b: f32, t: f32| a * (1.0 - t) + b * t;
    if v <= 50.0 {
        let t = v / 50.0;
        (lerp(0.0, w50, t), lerp(0.0, c50, t))
    } else {
        let t = (v - 50.0) / 50.0;
        (lerp(w50, w100, t), lerp(c50, c100, t))
    }
}

// ---------------------------------------------------------------- what rustyfiles says

/// rustyfiles' own HyperGlass defaults (frost, tint, refraction, saturation, surface), for keys its settings don't have.
pub const HG_DEFAULT: [u8; 5] = [52, 50, 67, 62, 50];

/// What rustymix follows of rustyfiles' `settings.toml`: never written, rustyfiles owns that file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RfLook {
    /// The user's own accent as 0xRRGGBB; `None` means Windows' accent.
    pub accent: Option<u32>,
    /// Settings › HyperGlass, 0-100 each: frost, tint, refraction, saturation, surface wash.
    pub hg: [u8; 5],
    pub hg_freeze_behind: bool,
}

impl Default for RfLook {
    fn default() -> Self {
        RfLook { accent: None, hg: HG_DEFAULT, hg_freeze_behind: false }
    }
}

/// Key by key, so a value a newer rustyfiles writes that this one doesn't know falls back to its default alone.
pub fn parse_settings(text: &str) -> Result<RfLook, String> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let mut hg = HG_DEFAULT;
    for (slot, key) in hg.iter_mut().zip(["hg_frost", "hg_tint", "hg_refraction", "hg_saturation", "hg_surface"]) {
        if let Some(v) = table.get(key).and_then(|v| v.as_integer()) {
            *slot = v.clamp(0, 100) as u8;
        }
    }
    Ok(RfLook {
        accent: table.get("accent_color").and_then(|v| v.as_str()).and_then(parse_hex),
        hg,
        hg_freeze_behind: table.get("hg_freeze_behind").and_then(|v| v.as_bool()).unwrap_or(false),
    })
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
    pub rf: RfLook,
    pub windows_accent: Option<AccentShades>,
}

/// Reads rustyfiles' settings and Windows' accent. Blocking (a small file, one registry value): off the window's thread.
pub fn read_sources() -> Sources {
    let rf = rustyfiles_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.toml")).ok())
        .and_then(|t| parse_settings(&t).map_err(|e| log::warn!("rustyfiles' settings.toml: {e}")).ok())
        .unwrap_or_default();
    Sources { rf, windows_accent: windows_accent() }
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub palette: Palette,
    /// The window's material while there is no glass (starting, failed, or not Windows).
    pub material: WindowBackgroundAppearance,
}

pub fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// The look for `dark`: rustyfiles' palette with its accent, over Mica.
pub fn resolve(s: &Sources, dark: bool) -> Look {
    let own = s.rf.accent.map(from_color);
    let accent = own.as_ref().or(s.windows_accent.as_ref());
    let mut palette = if dark { Palette::dark(accent) } else { Palette::light(accent) };
    if !cfg!(windows) {
        // no Mica and no glass to show through: Windows 11's plain window colour, as rustyfiles' "Solid" material
        palette.window_bg = if dark { hex(0x202020) } else { hex(0xF3F3F3) };
        return Look { palette, material: WindowBackgroundAppearance::Opaque };
    }
    Look { palette, material: WindowBackgroundAppearance::MicaBackdrop }
}

/// A fully opaque window when HyperGlass is disabled. Do not leave Mica active: it is translucent itself.
pub fn opaque(mut look: Look) -> Look {
    look.palette.window_bg.a = 1.0;
    look.palette.titlebar_bg.a = 1.0;
    look.palette.sidebar_bg.a = 1.0;
    look.palette.content_bg.a = 1.0;
    look.material = WindowBackgroundAppearance::Opaque;
    look
}

/// The look while HyperGlass runs behind the window: the washes at rustyfiles' surface strength, the side and title bars
/// clear, and the window itself transparent so the glass shows through.
pub fn over_glass(mut look: Look, surface: u8) -> Look {
    let p = &mut look.palette;
    let (w, c) = glass_washes(p.dark, surface);
    p.window_bg.a = w;
    p.content_bg.a = c;
    p.sidebar_bg.a = 0.0;
    p.titlebar_bg.a = 0.0;
    look.material = WindowBackgroundAppearance::Transparent;
    look
}

/// Puts a look on the window and on gpui-kit's own components (the sliders, the switches, the tooltips).
pub fn apply(look: &Look, window: &mut Window, cx: &mut App) {
    let p = look.palette;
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
    window.set_background_appearance(look.material);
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
        let s = Sources { rf: RfLook { accent: Some(0xFF8800), ..RfLook::default() }, windows_accent: Some(from_color(0x00FF00)) };
        assert_eq!(resolve(&s, true).palette.accent, hex(from_color(0xFF8800).light2()));
        let s = Sources { rf: RfLook::default(), windows_accent: Some(from_color(0x00FF00)) };
        assert_eq!(resolve(&s, false).palette.accent, hex(from_color(0x00FF00).dark1()));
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
    fn rustyfiles_settings_give_the_accent_and_the_glass() {
        let l = parse_settings("accent_color = \"#FF8800\"\nhg_frost = 37\nhg_surface = 148\nhg_tint = \"x\"\nhg_freeze_behind = true\nother = 1").unwrap();
        assert_eq!(l.accent, Some(0xFF8800));
        assert_eq!(l.hg, [37, 50, 67, 62, 100]);
        assert!(l.hg_freeze_behind);
        assert_eq!(parse_settings("").unwrap(), RfLook::default());
        assert!(parse_settings("theme = \"dark").is_err());
    }

    #[test]
    fn glass_washes_match_rustyfiles() {
        assert_eq!(glass_washes(true, 50), (0.18, 0.22));
        assert_eq!(glass_washes(false, 0), (0.0, 0.0));
        assert_eq!(glass_washes(true, 100), (0.40, 0.45));
        let g = over_glass(resolve(&Sources::default(), true), 50);
        assert_eq!(g.material, WindowBackgroundAppearance::Transparent);
        assert_eq!(g.palette.sidebar_bg.a, 0.0);
    }

    #[test]
    fn disabling_glass_makes_the_window_fully_opaque() {
        let solid = opaque(resolve(&Sources::default(), false));
        assert_eq!(solid.material, WindowBackgroundAppearance::Opaque);
        assert_eq!(solid.palette.window_bg.a, 1.0);
        assert_eq!(solid.palette.titlebar_bg.a, 1.0);
        assert_eq!(solid.palette.sidebar_bg.a, 1.0);
        assert_eq!(solid.palette.content_bg.a, 1.0);
    }

    #[test]
    fn floating_cards_are_opaque_and_follow_the_theme() {
        for dark in [true, false] {
            let base = resolve(&Sources::default(), dark);
            for look in [base, opaque(base), over_glass(base, 50)] {
                let card = look.palette.card_bg;
                assert_eq!(card.a, 1.0);
                assert_eq!(card.l < 0.5, dark);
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
