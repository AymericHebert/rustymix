//! How RustyMix looks: a solid dark or light window on which every playback group, the microphone and the output have a colour of
//! their own, the same on every page.
//!
//! Light or dark is RustyMix's own choice (System, Light, Dark: `model::ThemeChoice`). The ring around what the keyboard is on
//! wears rustyfiles' accent (the colour chosen in its Settings, else Windows' accent). The accent shades and the reading of
//! rustyfiles' `settings.toml` are taken from HyperTask (gelenmedya/hypertask, MIT, `src/look/`).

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

/// What a colour stands for: a playback group, or one of the two devices RustyMix processes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Group(Category),
    /// The microphone, "Input" in the window.
    Mic,
    /// The headset or speakers, "Output" in the window.
    Out,
}

/// The colours RustyMix draws with. A tone has a strong colour, for its number and its fader, and a tint, for the card they
/// stand on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Hsla,
    /// Text, and whatever is selected or switched on.
    pub ink: Hsla,
    pub sub: Hsla,
    pub panel: Hsla,
    /// Menus, and an app being dragged: they float over the rest.
    pub pop: Hsla,
    /// A button on any surface, and a line between two rows.
    pub hi: Hsla,
    /// The empty part of a slider, a switch that is off.
    pub track: Hsla,
    /// The sunken part of a card, behind a fader or a graph.
    pub well: Hsla,
    /// Text on a strong colour.
    pub on: Hsla,
    /// rustyfiles' or Windows' accent: the ring around what the keyboard is on, and selected text.
    pub accent: Hsla,
    pub danger: Hsla,
}

impl Palette {
    pub fn light(accent: Option<&AccentShades>) -> Self {
        Self {
            dark: false,
            bg: hex(0xF3F1F7),
            ink: hex(0x17141F),
            sub: hex(0x57526A),
            panel: hex(0xFFFFFF),
            pop: hex(0xFFFFFF),
            hi: hexa(0x17141F, 0.09),
            track: hexa(0x17141F, 0.16),
            well: hexa(0x17141F, 0.07),
            on: hex(0xFFFFFF),
            accent: hex(accent.map(|a| a.dark1()).unwrap_or(0x005FB8)),
            danger: hex(0xB3203A),
        }
    }

    pub fn dark(accent: Option<&AccentShades>) -> Self {
        Self {
            dark: true,
            bg: hex(0x141219),
            ink: hex(0xFFFFFF),
            sub: hex(0xBCB8C8),
            panel: hex(0x1F1C27),
            pop: hex(0x2F2B3A),
            hi: hexa(0xFFFFFF, 0.13),
            track: hexa(0xFFFFFF, 0.17),
            well: hexa(0x000000, 0.24),
            on: hex(0x141219),
            accent: hex(accent.map(|a| a.light2()).unwrap_or(0x60CDFF)),
            danger: hex(0xFF8B97),
        }
    }

    /// The strong colour of a tone, brighter on dark and deeper on light, so its text reads at 4.5:1 or more on its tint.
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

    pub fn tint(&self, t: Tone) -> Hsla {
        let (dark, light) = match t {
            Tone::Group(Category::Game) => (0x40201A, 0xFFE0D5),
            Tone::Group(Category::Chat) => (0x152C49, 0xD8E9FC),
            Tone::Group(Category::Media) => (0x2D214C, 0xE7DEFC),
            Tone::Group(Category::Aux) => (0x13372A, 0xD3F1E3),
            Tone::Mic => (0x451A30, 0xFDDBE8),
            Tone::Out => (0x0E353A, 0xCBF1F4),
        };
        hex(if self.dark { dark } else { light })
    }

    /// The tint while an app is held over the card.
    pub fn lit(&self, t: Tone) -> Hsla {
        self.tint(t).blend(self.color(t).opacity(0.2))
    }

    /// Connected and working.
    pub fn ok(&self) -> Hsla {
        self.color(Tone::Group(Category::Aux))
    }
}

/// The one button that cannot be undone, the same in both themes, with white text.
pub fn warning() -> Hsla {
    hex(0xD6304A)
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

/// The palette for `dark`, with the accent.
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
        c.background = p.bg;
        c.foreground = p.ink;
        c.muted = p.hi;
        c.muted_foreground = p.sub;
        c.border = p.hi;
        c.input = p.hi;
        c.ring = p.accent;
        c.caret = p.ink;
        c.primary = p.ink;
        c.primary_foreground = p.bg;
        c.danger = p.danger;
        c.secondary = p.panel;
        c.secondary_hover = p.hi;
        c.accent = p.hi;
        c.accent_foreground = p.ink;
        c.list_hover = p.hi;
        c.list_active = p.hi;
        c.selection = p.accent.opacity(0.35);
        c.title_bar = p.bg;
        c.title_bar_border = p.bg;
        c.sidebar = p.bg;
        c.popover = p.pop;
        t.font_family = FONT.into();
        t.font_size = gpui_kit::px(16.0);
    });
    window.set_rem_size(gpui_kit::px(16.0));
}

/// Figtree (SIL Open Font License, `assets/fonts/OFL.txt`), carried in the program so that it looks the same on every PC.
pub const FONT: &str = "Figtree";

/// Once, before the first window.
pub fn load_font(cx: &App) {
    let weights: [&[u8]; 3] = [
        include_bytes!("../assets/fonts/Figtree_400Regular.ttf"),
        include_bytes!("../assets/fonts/Figtree_600SemiBold.ttf"),
        include_bytes!("../assets/fonts/Figtree_700Bold.ttf"),
    ];
    // (without it the system's own font takes over)
    if let Err(e) = cx.text_system().add_fonts(weights.map(Into::into).to_vec()) {
        log::warn!("the font did not load: {e:#}");
    }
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
            for c in [p.bg, p.panel, p.pop].into_iter().chain(TONES.map(|t| p.tint(t))) {
                assert_eq!(c.a, 1.0);
                assert_eq!(c.l < 0.5, dark);
            }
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
        let light = |c: Hsla| {
            let c = c.to_rgb();
            let part = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_reads_on_every_surface_in_both_themes() {
        for dark in [true, false] {
            let p = resolve(&Sources::default(), dark);
            for back in [p.bg, p.panel, p.pop].into_iter().chain(TONES.map(|t| p.tint(t))) {
                for text in [p.ink, p.sub] {
                    assert!(contrast(text, back) >= 4.5, "dark {dark}: {text:?} on {back:?}");
                }
                assert!(contrast(p.ink, back.blend(p.hi)) >= 4.5);
            }
            assert!(contrast(p.danger, p.bg) >= 4.5 && contrast(p.danger, p.panel) >= 4.5);
            for t in TONES {
                assert!(contrast(p.color(t), p.tint(t)) >= 4., "dark {dark}: {t:?} on its card");
                assert!(contrast(p.on, p.color(t)) >= 4.5, "dark {dark}: text on {t:?}");
            }
        }
        assert!(contrast(hex(0xFFFFFF), warning()) >= 4.5);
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
