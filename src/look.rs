//! How RustyMix looks: rustyfiles' quiet surfaces, thin lines and one accent colour. Only the playback groups, the microphone and
//! the output have a colour of their own, the same on every page.
//!
//! Light or dark is RustyMix's own choice (System, Light, Dark: `model::ThemeChoice`). The accent is the one chosen in rustyfiles'
//! Settings, else Windows'. HyperGlass looks as rustyfiles' Settings say. The accent shades and the reading of rustyfiles'
//! `settings.toml` are taken from HyperTask (gelenmedya/hypertask, MIT, `src/look/`).

use std::path::PathBuf;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, SharedString, Window, WindowAppearance, WindowBackgroundAppearance, rgb};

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

/// What a colour stands for: a playback group, or one of the two devices RustyMix processes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Group(Category),
    /// The microphone, "Input" in the window.
    Mic,
    /// The headset or speakers, "Output" in the window.
    Out,
}

/// The colours RustyMix draws with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// The window. See-through over HyperGlass.
    pub bg: Hsla,
    /// Menus and cards, which float over the rest.
    pub pop: Hsla,
    pub ink: Hsla,
    /// Text that explains, and values.
    pub sub: Hsla,
    /// Labels and units.
    pub dim: Hsla,
    /// Between two rows, and around a number box.
    pub line: Hsla,
    /// Around the window, buttons and fields.
    pub border: Hsla,
    /// What is chosen.
    pub tile: Hsla,
    /// The chosen part of two or three.
    pub seg: Hsla,
    pub hover: Hsla,
    /// The empty part of a slider.
    pub track: Hsla,
    /// Behind a graph.
    pub well: Hsla,
    /// Around the white knob of a slider, where white alone would not show.
    pub edge: Hsla,
    /// rustyfiles' or Windows' accent: the main button, switches that are on, the mark under the page's name.
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
}

impl Palette {
    pub fn light(accent: Option<&AccentShades>) -> Self {
        let accent = hex(accent.map(|a| a.dark1()).unwrap_or(0x005FB8));
        Self {
            dark: false,
            bg: hex(0xF9F9F9),
            pop: hex(0xFFFFFF),
            ink: hex(0x1A1A1A),
            sub: hex(0x5A5A5A),
            dim: hex(0x666666),
            line: hexa(0, 0.08),
            border: hexa(0, 0.13),
            tile: hexa(0, 0.055),
            seg: hex(0xFFFFFF),
            hover: hexa(0, 0.04),
            track: hexa(0, 0.17),
            well: hexa(0, 0.035),
            edge: hexa(0, 0.2),
            accent,
            on_accent: on(accent),
            danger: hex(0xB3203A),
        }
    }

    pub fn dark(accent: Option<&AccentShades>) -> Self {
        let accent = hex(accent.map(|a| a.light2()).unwrap_or(0x60CDFF));
        let white = |a| hexa(0xFFFFFF, a);
        Self {
            dark: true,
            bg: hex(0x2C2C2C),
            pop: hex(0x383838),
            ink: hex(0xF2F2F2),
            sub: hex(0xBDBDBD),
            dim: hex(0xA9A9AD),
            line: white(0.09),
            border: white(0.12),
            tile: white(0.075),
            seg: white(0.12),
            hover: white(0.06),
            track: white(0.2),
            well: hexa(0, 0.16),
            edge: white(0.),
            accent,
            on_accent: on(accent),
            danger: hex(0xFF8B97),
        }
    }

    /// The same over glass: the window lets it through, and grey text is stronger. `behind` is how bright the picture there is.
    pub fn over_glass(self, hg: [u8; 5], behind: f32) -> Self {
        let (bg, sub, dim) = if self.dark { (0x18181C, 0xC8C8CB, 0xBCBCC2) } else { (0xF9F9F9, 0x474747, 0x4B4B4F) };
        Self { bg: hexa(bg, wash(self.dark, hg, behind)), sub: hex(sub), dim: hex(dim), ..self }
    }

    /// The colour of a tone, brighter on dark and deeper on light.
    pub fn color(&self, t: Tone) -> Hsla {
        let (dark, light) = match t {
            Tone::Group(Category::Game) => (0xFF8159, 0xC4431A),
            Tone::Group(Category::Chat) => (0x5FB0FF, 0x1763BD),
            Tone::Group(Category::Media) => (0xB596FF, 0x6D3FD0),
            Tone::Group(Category::Aux) => (0x52D39A, 0x0A7650),
            Tone::Mic => (0xFF7FB0, 0xBF2A67),
            Tone::Out => (0x3FDDE6, 0x006A74),
        };
        hex(if self.dark { dark } else { light })
    }

    /// Connected and working.
    pub fn ok(&self) -> Hsla {
        self.color(Tone::Group(Category::Aux))
    }
}

/// The one button that cannot be undone, the same in both themes, with white text.
pub fn warning() -> Hsla {
    hex(0xB3261E)
}

/// How bright a solid colour is, as WCAG counts it.
fn brightness(c: Hsla) -> f32 {
    let c = c.to_rgb();
    let part = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
}

/// Black or white, whichever reads better on `c`.
fn on(c: Hsla) -> Hsla {
    hex(if brightness(c) > 0.18 { 0x0B0B0B } else { 0xFFFFFF })
}

/// How the glass shows a white and a black picture behind the window, 0 to 1: the dark glass dims it and lays a little near-black
/// over it, the light one a lot of white (`Look::regular` in rf-glass' `gpu.rs`). `tint` is the setting, 0 to 100.
fn through_glass(dark: bool, tint: u8) -> [f32; 2] {
    let t = f32::from(tint.min(100)) / 50.;
    let between = |zero: f32, half: f32, full: f32| if t < 1. { zero + (half - zero) * t } else { half + (full - half) * (t - 1.) };
    if dark {
        let (veil, dimmed) = (between(0., 0.1, 0.2), between(1., 0.8, 0.6));
        [1., 0.].map(|v: f32| v * dimmed * (1. - veil) + 0.08 * veil)
    } else {
        let veil = between(0., 0.7, 0.92);
        [1., 0.].map(|v: f32| v * (1. - veil) + veil)
    }
}

/// How strong the window's own colour lies over the glass: as rustyfiles has it (`theme::glass_washes` there, its "surface" setting),
/// and stronger only where the picture behind is so bright, or in the light theme so dark, that text would not read. `behind` is how
/// bright that picture is on the whole, 0 to 1. Parts of it differ, so it counts as somewhat worse than that.
fn wash(dark: bool, [_, tint, _, _, surface]: [u8; 5], behind: f32) -> f32 {
    let [white, black] = through_glass(dark, tint);
    let seen = |l: f32| black + (white - black) * l.clamp(0., 1.);
    let need = if dark {
        let worst = seen(behind + 0.15);
        if worst > 0.29 { (worst - 0.29) / (worst - 0.1) } else { 0. }
    } else {
        let worst = seen(behind - 0.15);
        if worst < 0.76 { (0.76 - worst) / (0.976 - worst) } else { 0. }
    };
    let (half, full) = if dark { (0.18, 0.40) } else { (0.20, 0.30) };
    let t = f32::from(surface.min(100)) / 50.;
    let own = if t < 1. { half * t } else { half + (full - half) * (t - 1.) };
    own.max(need).min(0.95)
}

// ---------------------------------------------------------------- what rustyfiles says

/// What RustyMix follows of rustyfiles' `settings.toml`. That file is never written, rustyfiles owns it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rustyfiles {
    /// The user's own accent, as 0xRRGGBB; `None` means Windows' accent.
    pub accent: Option<u32>,
    /// HyperGlass: frost, tint, refraction, saturation and surface, 0 to 100 each.
    pub hg: [u8; 5],
}

impl Default for Rustyfiles {
    fn default() -> Self {
        Self { accent: None, hg: [52, 50, 67, 62, 50] }
    }
}

/// Key by key: a value this version does not know leaves only that one at its default.
pub fn parse_settings(text: &str) -> Result<Rustyfiles, String> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let mut found = Rustyfiles { accent: table.get("accent_color").and_then(|v| v.as_str()).and_then(parse_hex), ..Default::default() };
    for (value, key) in found.hg.iter_mut().zip(["hg_frost", "hg_tint", "hg_refraction", "hg_saturation", "hg_surface"]) {
        if let Some(v) = table.get(key).and_then(|v| v.as_integer()) {
            *value = v.clamp(0, 100) as u8;
        }
    }
    Ok(found)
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
    pub rustyfiles: Rustyfiles,
    pub windows_accent: Option<AccentShades>,
}

/// Reads rustyfiles' settings and Windows' accent. Blocking (a small file, one registry value): off the window's thread.
pub fn read_sources() -> Sources {
    let rustyfiles = rustyfiles_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.toml")).ok())
        .and_then(|t| parse_settings(&t).map_err(|e| log::warn!("rustyfiles' settings.toml: {e}")).ok())
        .unwrap_or_default();
    Sources { rustyfiles, windows_accent: windows_accent() }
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

/// The palette for `dark`, with the accent, on a plain window or over glass (`glass` is how bright the picture behind it is, 0 to 1).
pub fn resolve(s: &Sources, dark: bool, glass: Option<f32>) -> Palette {
    let own = s.rustyfiles.accent.map(from_color);
    let accent = own.as_ref().or(s.windows_accent.as_ref());
    let p = if dark { Palette::dark(accent) } else { Palette::light(accent) };
    glass.map_or(p, |behind| p.over_glass(s.rustyfiles.hg, behind))
}

/// Puts a palette on the window and on gpui-kit's own components (the sliders, the text fields, the tooltips).
pub fn apply(p: &Palette, window: &mut Window, cx: &mut App) {
    let p = *p;
    // switching the mode loads gpui-kit's theme for it, so the colours go on in a second step
    Theme::change(if p.dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    let font = font(cx);
    Theme::update(cx, |t| {
        let c = &mut t.colors;
        c.background = p.bg;
        c.foreground = p.ink;
        c.muted = p.tile;
        c.muted_foreground = p.dim;
        c.border = p.border;
        c.input = p.border;
        c.ring = p.accent;
        c.caret = p.ink;
        c.primary = p.accent;
        c.primary_foreground = p.on_accent;
        c.danger = p.danger;
        c.secondary = p.tile;
        c.secondary_hover = p.hover;
        c.accent = p.hover;
        c.accent_foreground = p.ink;
        c.list_hover = p.hover;
        c.list_active = p.tile;
        c.selection = p.accent.opacity(0.35);
        c.popover = p.pop;
        t.font_family = font;
        t.font_size = gpui_kit::px(16.0);
    });
    window.set_rem_size(gpui_kit::px(16.0));
}

/// Lets what is behind the window show, where nothing is drawn over it.
pub fn see_through(through: bool, window: &mut Window) {
    window.set_background_appearance(if through { WindowBackgroundAppearance::Transparent } else { WindowBackgroundAppearance::Opaque });
}

/// Windows' own font, as rustyfiles uses it. Windows 10 has the older one.
#[cfg(windows)]
pub fn font(cx: &App) -> SharedString {
    static FONT: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    let new = "Segoe UI Variable Text";
    (*FONT.get_or_init(|| if cx.text_system().all_font_names().iter().any(|n| n == new) { new } else { "Segoe UI" })).into()
}

/// Away from Windows, where the window is only tried out: Figtree (SIL Open Font License, `assets/fonts/OFL.txt`).
#[cfg(not(windows))]
pub fn font(cx: &App) -> SharedString {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let weights: [&[u8]; 2] =
            [include_bytes!("../assets/fonts/Figtree_400Regular.ttf"), include_bytes!("../assets/fonts/Figtree_600SemiBold.ttf")];
        if let Err(e) = cx.text_system().add_fonts(weights.map(Into::into).to_vec()) {
            log::warn!("the font did not load: {e:#}");
        }
    });
    "Figtree".into()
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
        let own = Rustyfiles { accent: Some(0xFF8800), ..Default::default() };
        let s = Sources { rustyfiles: own, windows_accent: Some(from_color(0x00FF00)) };
        assert_eq!(resolve(&s, true, None).accent, hex(from_color(0xFF8800).light2()));
        let s = Sources { windows_accent: Some(from_color(0x00FF00)), ..Default::default() };
        assert_eq!(resolve(&s, false, None).accent, hex(from_color(0x00FF00).dark1()));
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
        let text = "accent_color = \"#FF8800\"\nhg_frost = 37\nhg_surface = 148\nhg_tint = \"x\"\nother = 1";
        assert_eq!(parse_settings(text).unwrap(), Rustyfiles { accent: Some(0xFF8800), hg: [37, 50, 67, 62, 100] });
        assert_eq!(parse_settings("").unwrap(), Rustyfiles::default());
        assert!(parse_settings("theme = \"dark").is_err());
    }

    #[test]
    fn the_window_and_menus_are_solid_and_follow_the_theme() {
        for dark in [true, false] {
            let (p, glass) = (resolve(&Sources::default(), dark, None), resolve(&Sources::default(), dark, Some(0.5)));
            for c in [p.bg, p.pop, glass.pop] {
                assert_eq!(c.a, 1.0);
                assert_eq!(c.l < 0.5, dark);
            }
            assert!(glass.bg.a < 1.);
        }
    }

    const TONES: [Tone; 6] = [
        Tone::Group(Category::Game),
        Tone::Group(Category::Chat),
        Tone::Group(Category::Media),
        Tone::Group(Category::Aux),
        Tone::Mic,
        Tone::Out,
    ];

    /// WCAG's contrast between two solid colours.
    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (brightness(a), brightness(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_reads_on_every_surface_in_both_themes() {
        for dark in [true, false] {
            let p = resolve(&Sources::default(), dark, None);
            for back in [p.bg, p.pop] {
                for text in [p.ink, p.sub, p.dim, p.danger] {
                    assert!(contrast(text, back) >= 4.5, "dark {dark}: {text:?} on {back:?}");
                }
                for over in [p.tile, p.hover, p.well] {
                    assert!(contrast(p.ink, back.blend(over)) >= 4.5 && contrast(p.sub, back.blend(over)) >= 4.5);
                }
                // (what is chosen there is always in the strongest ink)
                assert!(contrast(p.ink, back.blend(p.seg)) >= 4.5);
                for t in TONES {
                    assert!(contrast(p.color(t), back) >= 3., "dark {dark}: {t:?}");
                }
            }
        }
        assert!(contrast(hex(0xFFFFFF), warning()) >= 4.5);
    }

    #[test]
    fn text_reads_over_glass_whatever_is_behind_it() {
        for dark in [true, false] {
            for (tint, surface) in [(0, 0), (0, 100), (30, 0), (50, 0), (50, 50), (100, 0), (100, 100)] {
                let [white, black] = through_glass(dark, tint);
                for behind in (0..=20).map(|i| i as f32 / 20.) {
                    let p = if dark { Palette::dark(None) } else { Palette::light(None) }.over_glass([52, tint, 67, 62, surface], behind);
                    // the picture on the whole, and a part of it that is worse
                    for l in [behind, (behind + if dark { 0.15 } else { -0.15 }).clamp(0., 1.)] {
                        let back = Hsla { h: 0., s: 0., l: black + (white - black) * l, a: 1. }.blend(p.bg);
                        for text in [p.ink, p.sub, p.dim] {
                            let c = contrast(text, back);
                            assert!(c >= 4.5, "dark {dark}, tint {tint}, surface {surface}, {l} behind: {c}");
                        }
                    }
                }
            }
        }
    }

    /// Over an ordinary picture the glass is as clear as rustyfiles' own, or it looks like a plain window.
    #[test]
    fn the_glass_is_as_clear_as_in_rustyfiles() {
        let hg = |surface| [52, 50, 67, 62, surface];
        for (dark, behind) in [(true, 0.), (true, 0.17), (true, 0.29), (false, 1.), (false, 0.5)] {
            for (surface, own) in [(50, if dark { 0.18 } else { 0.20 }), (100, if dark { 0.40 } else { 0.30 })] {
                let w = wash(dark, hg(surface), behind);
                assert!((w - own).abs() < 1e-4, "dark {dark}, surface {surface}, {behind} behind: {w}");
            }
        }
        assert_eq!(wash(true, hg(0), 0.17), 0.);
        assert!(wash(true, hg(50), 1.) > 0.6);
    }

    #[test]
    fn text_reads_on_any_accent() {
        for accent in [0x0078D4, 0xFFB900, 0x107C10, 0xE81123, 0x000000, 0xFFFFFF, 0x7F7F7F] {
            let a = from_color(accent);
            for p in [Palette::dark(Some(&a)), Palette::light(Some(&a))] {
                assert!(contrast(p.on_accent, p.accent) >= 4.5, "{accent:06X}");
            }
        }
    }

    #[test]
    fn the_colours_tell_the_parts_apart_and_differ_by_theme() {
        let (d, l) = (Palette::dark(None), Palette::light(None));
        for (i, a) in TONES.into_iter().enumerate() {
            assert_ne!(d.color(a), l.color(a));
            for b in &TONES[i + 1..] {
                assert!(d.color(a) != d.color(*b) && l.color(a) != l.color(*b));
            }
        }
    }
}
