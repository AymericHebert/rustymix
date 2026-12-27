//! The Equalizer, Profiles and Microphone pages, the Mixer's Mic column, and choosing devices.

use super::*;
use gpui_kit::component::slider::ValueMapping;
use crate::shared::Health;
use crate::studio::{DEFAULT, Device, Equalizer, Filter, HEADSET, MIC, NAMES, Studio, VIRTUAL_MIC, cable_end, mic_pair};
use crate::{dsp::Coeff, profiles};

pub(super) struct StudioUi {
    channel: usize,
    band: usize,
    pub(super) picker: Option<(usize, bool)>,
    sliders: Vec<Entity<SliderState>>,
    hardware: Entity<SliderState>,
    peaks: std::collections::VecDeque<f32>,
    graph_bounds: MeasuredBounds,
    /// While a band is held in the graph: how many dB its height stands for, which must not change under the pointer.
    held: Option<f32>,
    /// The gains the bars and the curve are on their way from, and since when.
    gliding: Option<([f32; 10], std::time::Instant)>,
    query: Entity<InputState>,
    tab: usize,
    offset: usize,
}

/// How many of the last levels the Microphone page shows.
const WAVE: usize = 64;

// The four EQ sliders always address the currently selected channel and band.
const PARAMS: [(&str, f32, f32, f32, &str); 12] = [
    ("Master", 0., 100., 1., "%"),
    ("Send level", 0., 100., 1., "%"),
    ("Frequency", 20., 20000., 1., " Hz"),
    ("Gain", -24., 24., 0.1, " dB"),
    ("Q", 0.1, 20., 0.05, ""),
    ("Preamp", -30., 12., 0.1, " dB"),
    ("Stereo width", -100., 100., 1., "%"),
    ("Volume boost", 0., 12., 0.1, " dB"),
    ("Suppression", 0., 100., 1., "%"),
    ("Threshold", -80., 0., 1., " dB"),
    ("Ratio", 1., 12., 0.5, ":1"),
    ("Monitor level", 0., 100., 1., "%"),
];
fn values(s: &Studio, i: usize, b: usize) -> [f32; 12] {
    let t = s.strip(i);
    let band = t.eq.bands[b];
    let v = &s.voice;
    [
        s.master * 100.,
        v.volume * 100.,
        band.hz,
        band.db,
        band.q,
        t.eq.preamp,
        t.width * 100.,
        t.boost,
        v.strength * 100.,
        v.threshold,
        v.ratio,
        v.monitor * 100.,
    ]
}
impl StudioUi {
    pub(super) fn new(s: &Studio, window: &mut Window, cx: &mut Context<MixerWindow>, subs: &mut Vec<Subscription>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search profiles or headphones"));
        let initial = values(s, HEADSET, 0);
        let sliders = PARAMS
            .iter()
            .enumerate()
            .map(|(k, &(_, lo, hi, step, _))| {
                // (what one hears as equal steps of a frequency or a width are equal ratios)
                let mapping = if matches!(k, 2 | 4) { ValueMapping::Logarithmic } else { ValueMapping::Linear };
                let slider =
                    cx.new(|_| SliderState::new().min(lo).max(hi).step(step).mapping(mapping).default_value(initial[k]));
                subs.push(cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                    let value = slider_value(event);
                    let i = this.studio.channel;
                    let b = this.studio.band;
                    this.change(|cfg| {
                        let s = &mut cfg.studio;
                        if (2..=5).contains(&k) {
                            s.strip_mut(i).eq.name = "Custom".into()
                        }
                        let t = s.strip_mut(i);
                        match k {
                            0 => s.master = value / 100.,
                            1 => s.voice.volume = value / 100.,
                            2 => t.eq.bands[b].hz = value,
                            3 => t.eq.bands[b].db = value,
                            4 => t.eq.bands[b].q = value,
                            5 => t.eq.preamp = value,
                            6 => t.width = value / 100.,
                            7 => t.boost = value,
                            8 => s.voice.strength = value / 100.,
                            9 => s.voice.threshold = value,
                            10 => s.voice.ratio = value,
                            11 => s.voice.monitor = value / 100.,
                            _ => unreachable!(),
                        }
                    });
                    cx.notify()
                }));
                slider
            })
            .collect();
        let hardware = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.));
        subs.push(cx.subscribe(&hardware, |this, _, event: &SliderEvent, _| {
            let mut s = this.shared.lock();
            let id = s.config.studio.strips[MIC].source.clone();
            s.mic_request = Some((id, crate::shared::MicChange::Level(slider_value(event) / 100.)));
        }));
        subs.push(cx.subscribe(&query, |this, _, _: &InputEvent, cx| {
            this.studio.offset = 0;
            cx.notify()
        }));
        Self {
            channel: HEADSET,
            band: 0,
            picker: None,
            sliders,
            query,
            tab: 0,
            offset: 0,
            hardware,
            peaks: Default::default(),
            graph_bounds: Default::default(),
            held: None,
            gliding: None,
        }
    }
    pub(super) fn sync(
        &mut self,
        s: &Studio,
        peak: f32,
        hardware: Option<(String, f32, bool, f32)>,
        window: &mut Window,
        cx: &mut Context<MixerWindow>,
    ) {
        if self.peaks.len() == WAVE {
            self.peaks.pop_front();
        }
        let direct = hardware.as_ref().filter(|h| h.0 == s.strips[MIC].source).map_or(0., |h| h.3);
        self.peaks.push_back(peak.max(direct));
        if let Some((id, level, _, _)) = hardware
            && s.strips[MIC].source == id
            && (slider_now(&self.hardware, cx) - level * 100.).abs() > 0.5
        {
            self.hardware.update(cx, |slider, cx| slider.set_value(level * 100., window, cx));
        }
        for (state, v) in self.sliders.iter().zip(values(s, self.channel, self.band)) {
            if (slider_now(state, cx) - v).abs() > 0.001 {
                state.update(cx, |slider, cx| slider.set_value(v, window, cx));
            }
        }
    }

    pub(super) fn master(&self) -> &Entity<SliderState> {
        &self.sliders[0]
    }

    /// A page was opened. The Equalizer's bars then grow from nothing.
    pub(super) fn opened(&mut self, page: Page) {
        self.held = None;
        self.gliding = (page == Page::Equalizer).then(|| ([0.; 10], std::time::Instant::now()));
    }

    /// The gains to draw for `eq`, and whether they are still moving.
    fn gains(&self, eq: &Equalizer, cx: &App) -> ([f32; 10], bool) {
        let to = eq.bands.map(|b| b.db);
        let Some((from, since)) = self.gliding.filter(|_| !cx.reduce_motion()) else { return (to, false) };
        let t = since.elapsed().as_secs_f32() / TURN.mul_f32(1.4).as_secs_f32();
        (std::array::from_fn(|i| from[i] + (to[i] - from[i]) * settle(t)), t < 1.)
    }

    /// How many dB the graph reaches up and down.
    fn reach(&self, eq: &Equalizer) -> f32 {
        self.held.unwrap_or_else(|| if eq.bands.iter().any(|b| b.db.abs() > 12.) { 24. } else { 12. })
    }
}

fn tone(i: usize) -> Tone {
    match i {
        MIC => Tone::Mic,
        HEADSET => Tone::Out,
        _ => Tone::Group(Category::ALL[i]),
    }
}

/// The device to set up when none was chosen: the one in use.
fn likely(devices: &[Device], input: bool) -> Option<&Device> {
    devices.iter().filter(|d| d.input == input && !d.native && !d.is_cable()).max_by_key(|d| d.default)
}

/// Where the graph's left edge lies; from there to its right edge are ten octaves, one for each band as they come.
const LOWEST: f32 = 22.6;

fn along(hz: f32) -> f32 {
    ((hz / LOWEST).log2() / 10.).clamp(0., 1.)
}

/// What the microphone does just now, whoever sets its level: Windows, or RustyMix where it carries the sound itself.
struct MicNow<'a> {
    slider: &'a Entity<SliderState>,
    /// Windows' own mute to change, if it is Windows'.
    device: Option<(String, bool)>,
    volume: f32,
    muted: bool,
    peak: f32,
    note: String,
}

impl MixerWindow {
    /// A name, its value and a slider for one of [`PARAMS`].
    fn param(&self, k: usize, f: &Frame, color: Hsla, p: &Palette, cx: &App) -> Div {
        let (label, _, _, _, unit) = PARAMS[k];
        let v = values(&f.config.studio, self.studio.channel, self.studio.band)[k];
        let text = match k {
            2 => hertz(v),
            4 => format!("{v:.2}"),
            3 | 5 | 7 => format!("{} dB", signed(v)),
            _ => format!("{v:.0}{unit}"),
        };
        named_slider(label, text, &self.studio.sliders[k], color, p, cx)
    }

    /// Runs `act` on a click.
    fn on(cx: &Context<Self>, act: impl Fn(&mut Self) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |t, _, _, cx| {
            act(t);
            cx.notify()
        })
    }

    fn flip(cx: &Context<Self>, set: impl Fn(&mut Studio) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        Self::on(cx, move |t| t.change(|c| set(&mut c.studio)))
    }

    // ------------------------------------------------------------ devices

    /// The device a strip uses, and the menu to choose another.
    pub(super) fn device_button(&self, i: usize, source: bool, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let strip = f.config.studio.strip(i);
        let id = if source { &strip.source } else { &strip.output };
        let name = if id == VIRTUAL_MIC {
            "RustyMix Microphone"
        } else if id == DEFAULT {
            "Windows default"
        } else if id.is_empty() {
            match (i == MIC, source) {
                _ if i == HEADSET => "Select output",
                (true, true) => "Select mic",
                (true, false) => "Nowhere",
                _ => "App device",
            }
        } else {
            f.devices.iter().find(|d| d.id == *id).map_or("Disconnected", |d| d.name.as_str())
        };
        let open = self.studio.picker == Some((i, source));
        div()
            .relative()
            .flex()
            .min_w_0()
            .child(
                press(SharedString::from(format!("device-{i}-{source}")), p)
                    .aria_label(format!("Device: {name}"))
                    .flex_shrink_1()
                    .min_w_0()
                    .max_w(px(320.))
                    .h(px(28.))
                    .gap(px(5.))
                    .rounded(px(8.))
                    .text_size(px(14.))
                    .text_color(p.sub)
                    .child(div().min_w_0().truncate().child(name.to_string()))
                    .child(icon("icons/chevron-down.svg", p.sub, 14.))
                    .on_click(Self::on(cx, move |t| t.studio.picker = (!open).then_some((i, source)))),
            )
            .when(open, |el| {
                el.child(
                    div().absolute().left(px(-8.)).top(px(32.)).child(
                        deferred(anchored().snap_to_window_with_margin(px(8.)).child(self.device_menu(i, source, f, p, cx)))
                            .with_priority(2),
                    ),
                )
            })
            .into_any_element()
    }

    fn device_menu(&self, i: usize, source: bool, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let input = i == MIC && source;
        let hint = match (i == MIC, source) {
            _ if i == HEADSET => "Each output has its own EQ, for everything it plays. This does not change where your apps play.",
            (true, true) => "",
            (true, false) => "The playback end of a virtual cable, such as VB-CABLE. Never your speakers.",
            _ => "App device leaves each app on the output set for it in Windows. Windows default takes that away, so the apps follow \
                  the output you choose in Windows. An app may need a restart to move.",
        };
        let strip = f.config.studio.strip(i);
        let current = if source { &strip.source } else { &strip.output };
        let mut choices = Vec::new();
        // (the output's is only looked at here: Bypass and Remove are what turns it off)
        if i != HEADSET {
            let none = match i {
                MIC if source => "None",
                MIC => "Nowhere",
                _ => "App device",
            };
            choices.push((String::new(), none.to_string()))
        }
        if !source && i < MIC {
            choices.push((DEFAULT.into(), "Windows default".into()))
        }
        if i == MIC && !source && mic_pair(&f.devices).is_ok() {
            choices.push((VIRTUAL_MIC.into(), "RustyMix Microphone, for Discord and OBS".into()))
        }
        for d in &f.devices {
            if d.native || d.input != input || (!input && i == MIC && d.default) {
                continue;
            }
            choices.push((d.id.clone(), d.name.clone()))
        }
        let over = p.hi;
        let ring = ring(p);
        v_flex()
            .id("devices")
            .occlude()
            .relative()
            .w(px(300.))
            .p(px(6.))
            .rounded(px(16.))
            .bg(p.pop)
            .text_color(p.ink)
            .text_size(px(14.))
            .shadow_lg()
            .child(v_flex().id("choices").max_h(px(300.)).overflow_y_scroll().children(choices.into_iter().enumerate().map(
                |(j, (id, name))| {
                    let ring = ring.clone();
                    let on = id == *current;
                    let equalized = i == HEADSET && f.has_engine(&id);
                    press(("endpoint", j), p)
                        .aria_toggled(if on { Toggled::True } else { Toggled::False })
                        .w_full()
                        .justify_start()
                        .gap(px(8.))
                        .min_h(px(42.))
                        .px(px(12.))
                        .rounded(px(11.))
                        .hover(move |s| s.bg(over))
                        .focus_visible(move |s| s.shadow(ring.into_iter().map(|r| BoxShadow { inset: true, ..r }).collect()))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .when(equalized, |el| el.child(div().flex_none().text_size(px(13.)).text_color(p.sub).child("EQ")))
                        .when(on, |el| el.child(icon("icons/check.svg", p.ink, 16.)))
                        .on_click(Self::on(cx, move |t| {
                            t.change(|c| {
                                if i == HEADSET {
                                    c.studio.choose_output(&id);
                                    return;
                                }
                                let strip = c.studio.strip_mut(i);
                                if source {
                                    strip.source = id.clone()
                                } else {
                                    strip.output = id.clone()
                                }
                                if i == MIC && !source && id != VIRTUAL_MIC {
                                    c.studio.voice.always_stream = false;
                                }
                            });
                            if i == MIC {
                                t.shared.lock().monitor_until = None
                            }
                            t.studio.picker = None;
                        }))
                },
            )))
            .when(!hint.is_empty(), |el| {
                el.child(note(hint, p).mt(px(4.)).pt(px(8.)).pb(px(6.)).px(px(12.)).border_t_1().border_color(p.hi).text_size(px(13.)))
            })
            .with_animation("open", entrance(0.7, 0), |el, t| el.opacity(t).top(px(-6. * (1. - t))))
    }

    // ------------------------------------------------------------ the microphone in the Mixer

    fn mic_now<'a>(&'a self, f: &Frame) -> MicNow<'a> {
        let v = &f.config.studio.voice;
        let mic = &f.config.studio.strips[MIC];
        // Where RustyMix sends the microphone on by itself, that is the level that counts.
        let direct = f.engine[1] != Health::Absent || mic.output.is_empty() && !f.monitor;
        match f.hardware.as_ref().filter(|h| direct && h.0 == mic.source) {
            Some((id, level, muted, peak)) => MicNow {
                slider: &self.studio.hardware,
                device: Some((id.clone(), !*muted)),
                volume: *level,
                muted: *muted,
                peak: *peak,
                note: String::new(),
            },
            None => MicNow {
                slider: &self.studio.sliders[1],
                device: None,
                volume: v.volume,
                muted: v.muted,
                peak: f.mic_peak,
                note: f.status[MIC].clone(),
            },
        }
    }

    fn mic_mute(&self, id: &'static str, now: &MicNow, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let device = now.device.clone();
        mute(id, "the microphone", now.muted, p).on_click(Self::on(cx, move |t| match &device {
            Some((id, on)) => t.shared.lock().mic_request = Some((id.clone(), crate::shared::MicChange::Mute(*on))),
            None => t.change(|c| c.studio.voice.muted = !c.studio.voice.muted),
        }))
    }

    pub(super) fn mic_column(&self, width: f32, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let v = &f.config.studio.voice;
        let color = p.color(Tone::Mic);
        let now = self.mic_now(f);
        let note = if now.note.is_empty() && now.muted { format!("Set to {:.0}%", now.volume * 100.) } else { now.note.clone() };
        let narrow = width < 165.;
        let over = p.hi;
        card(p.tint(Tone::Mic))
            .flex_1()
            .child(self.column_head(
                "Mic",
                self.mic_mute("mute-mic", &now, p, cx),
                self.device_button(MIC, true, f, p, cx),
                (!now.muted).then_some(now.volume),
                note,
                color,
                width,
                p,
            ))
            .child(fader(
                now.slider,
                if now.device.is_some() { "Windows microphone level" } else { "Microphone volume" },
                Level {
                    at: now.volume,
                    live: if now.muted { 0. } else { now.volume * now.peak.sqrt().min(1.) },
                    color,
                    ink: p.ink,
                    off: now.muted,
                },
                4,
                170.,
                p,
            ))
            .child(
                self.tail(4)
                    .text_size(px(14.))
                    .child(
                        wide_toggle("suppression", "Noise cancellation", v.suppression, narrow, p)
                            .on_click(Self::flip(cx, |s| s.voice.suppression = !s.voice.suppression)),
                    )
                    .child(wide_toggle("gate", "Noise gate", v.gate, narrow, p).on_click(Self::flip(cx, |s| s.voice.gate = !s.voice.gate)))
                    .child(
                        press("edit-profile", p)
                            .mx(px(-8.))
                            .px(px(8.))
                            .gap(px(6.))
                            .min_h(px(40.))
                            .rounded(px(12.))
                            .hover(move |s| s.bg(over))
                            .child("EQ")
                            .child(div().flex_1().min_w_0().flex().justify_end().text_color(p.sub).child(
                                div().min_w_0().truncate().child(f.config.studio.strips[MIC].eq.name.clone()),
                            ))
                            .child(icon("icons/chevron-right.svg", p.sub, 14.))
                            .on_click(Self::on(cx, Self::open_mic_eq)),
                    )
                    .child(
                        button("mic-settings", "Mic settings", p)
                            .w_full()
                            .h(px(40.))
                            .px(px(8.))
                            .rounded(px(14.))
                            .on_click(Self::on(cx, |t| t.open(Page::Microphone))),
                    ),
            )
    }

    fn open_mic_eq(&mut self) {
        self.studio.channel = MIC;
        self.studio.band = 0;
        self.open(Page::Equalizer);
    }

    // ------------------------------------------------------------ the Equalizer page

    fn channel_tabs(&self, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const CHANNELS: [usize; 2] = [HEADSET, MIC];
        Segments {
            id: "channel",
            names: CHANNELS.map(|i| NAMES[i]),
            at: (self.studio.channel == MIC) as usize,
            width: 96.,
            back: p.panel,
            fill: p.color(tone(self.studio.channel)),
            ink: p.on,
        }
        .show(p, cx, |t, i, _, cx| {
            if t.studio.channel != CHANNELS[i] {
                let shown = t.studio.gains(&t.shared.lock().config.studio.strip(t.studio.channel).eq, cx).0;
                t.studio.gliding = Some((shown, std::time::Instant::now()));
                t.studio.channel = CHANNELS[i];
            }
        })
    }

    /// Follows the pointer in the graph. A press takes hold of the band under it.
    fn pull_band(&mut self, at: Point<Pixels>, press: bool) {
        let area = self.studio.graph_bounds.get();
        if area.size.width <= px(0.) || area.size.height <= px(0.) {
            return;
        }
        let i = self.studio.channel;
        if press {
            let x = (at.x - area.origin.x) / area.size.width;
            self.studio.band = ((x * 10.).max(0.) as usize).min(9);
            let reach = self.studio.reach(&self.shared.lock().config.studio.strip(i).eq);
            self.studio.held = Some(reach);
            self.studio.gliding = None;
        }
        let (Some(reach), b) = (self.studio.held, self.studio.band) else { return };
        let up = (0.5 - ((at.y - area.origin.y) / area.size.height).clamp(0., 1.)) / PLAY;
        let db = (up * reach * 2.).round().clamp(-reach * 2., reach * 2.) / 2.;
        self.change(|c| {
            let eq = &mut c.studio.strip_mut(i).eq;
            if eq.bands[b].db != db {
                eq.name = "Custom".into();
                eq.bands[b].db = db;
            }
        });
    }

    fn graph(&self, eq: &Equalizer, gains: [f32; 10], reach: f32, color: Hsla, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let mut bands = eq.bands;
        for (band, db) in bands.iter_mut().zip(gains) {
            band.db = db
        }
        let filters = bands.map(Coeff::new);
        let height = move |hz: f32| {
            let db: f32 = filters.iter().map(|c| c.response(hz)).sum();
            0.5 - (db / reach).clamp(-1., 1.) * PLAY
        };
        let selected = self.studio.band;
        let hz = eq.bands[selected].hz;
        let ink = p.ink;
        let edge = |text: String| div().absolute().left(px(10.)).text_size(px(13.)).text_color(p.sub).child(text);
        div()
            .id("graph")
            .relative()
            .flex_1()
            .min_h(px(230.))
            .overflow_hidden()
            .bg(p.well)
            .cursor_pointer()
            .child(measure(self.studio.graph_bounds.clone()))
            .child(h_flex().absolute().top_0().left_0().size_full().items_stretch().gap(px(3.)).children(gains.into_iter().enumerate().map(
                |(b, db)| {
                    let on = b == selected;
                    let part = (db.abs() / reach).min(1.) * PLAY;
                    div().relative().flex_1().min_w_0().when(on, |el| el.bg(p.hi)).child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(relative(if db > 0. { 0.5 - part } else { 0.5 }))
                            .h(relative(part))
                            .bg(color.opacity(if on { 0.8 } else { 0.5 })),
                    )
                },
            )))
            .child(div().absolute().left_0().right_0().top(relative(0.5)).h(px(1.)).bg(p.track))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let mut line = PathBuilder::stroke(px(4.));
                        for j in 0..=160 {
                            let x = j as f32 / 160.;
                            let at = point(
                                bounds.origin.x + bounds.size.width * x,
                                bounds.origin.y + bounds.size.height * height((LOWEST * 2f32.powf(x * 10.)).min(20000.)),
                            );
                            if j == 0 { line.move_to(at) } else { line.line_to(at) }
                        }
                        if let Ok(path) = line.build() {
                            window.paint_path(path, ink)
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(along(hz)))
                    .top(relative(height(hz)))
                    .ml(px(-12.))
                    .mt(px(-12.))
                    .size(px(24.))
                    .rounded_full()
                    .border_3()
                    .border_color(p.bg)
                    .bg(p.ink),
            )
            .child(edge(format!("+{reach} dB")).top(px(8.)))
            .child(edge(format!("−{reach} dB")).bottom(px(8.)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, e: &MouseDownEvent, _, cx| {
                    t.pull_band(e.position, true);
                    cx.notify()
                }),
            )
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, cx| {
                if t.studio.held.is_some() && e.dragging() {
                    t.pull_band(e.position, false);
                    cx.notify()
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|t, _, _, _| t.studio.held = None))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|t, _, _, _| t.studio.held = None))
    }

    pub(super) fn eq_page(&mut self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let i = self.studio.channel;
        let b = self.studio.band;
        let strip = f.config.studio.strip(i);
        let eq = &strip.eq;
        let color = p.color(tone(i));
        let (gains, moving) = self.studio.gains(eq, cx);
        if moving {
            window.request_animation_frame()
        }
        let kinds = [Filter::Peak, Filter::LowShelf, Filter::HighShelf];
        v_flex()
            .flex_1()
            .gap(px(14.))
            .child(
                heading("Equalizer")
                    .child(self.channel_tabs(p, cx))
                    .child(div().flex_1())
                    .child(button("browse", "Browse profiles", p).on_click(Self::on(cx, |t| t.open(Page::Profiles)))),
            )
            .child(self.engine_strip(i, f, p, cx))
            .child(
                card(p.tint(tone(i)))
                    .flex_1()
                    .child(
                        h_flex()
                            .flex_none()
                            .flex_wrap()
                            .gap_x(px(18.))
                            .gap_y(px(10.))
                            .pt(px(16.))
                            .pb(px(14.))
                            .pl(px(20.))
                            .pr(px(18.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .truncate()
                                    .text_size(px(34.))
                                    .line_height(px(40.))
                                    .font_bold()
                                    .text_color(color)
                                    .child(eq.name.clone()),
                            )
                            .child(toggle("bypass", "Bypass EQ", strip.bypass, p).on_click(Self::flip(cx, move |s| {
                                let strip = s.strip_mut(i);
                                strip.bypass = !strip.bypass
                            })))
                            .child(button("save-copy", "Save copy", p).on_click(Self::flip(cx, move |s| {
                                let mut copy = s.strip(i).eq.clone();
                                let number = (1..).find(|j| !s.library.contains_key(&format!("{} mix {j}", NAMES[i]))).unwrap();
                                copy.name = format!("{} mix {number}", NAMES[i]);
                                s.library.insert(copy.name.clone(), copy.clone());
                                s.strip_mut(i).eq = copy;
                            }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .when(strip.bypass, |el| el.opacity(0.3))
                            .child(self.graph(eq, gains, self.studio.reach(eq), color, p, cx)),
                    )
                    .child(h_flex().flex_none().gap(px(3.)).children(eq.bands.iter().enumerate().map(|(j, band)| {
                        let (on, over) = (j == b, p.hi);
                        press(("band", j), p)
                            .aria_label(format!("Band {}, {}", j + 1, hertz(band.hz)))
                            .aria_toggled(if on { Toggled::True } else { Toggled::False })
                            .flex_1()
                            .flex_shrink_1()
                            .min_w_0()
                            .h(px(52.))
                            .flex_col()
                            .text_size(px(14.))
                            .line_height(px(18.))
                            .when(on, |el| el.bg(p.ink).text_color(p.bg))
                            .when(!on, |el| el.hover(move |s| s.bg(over)))
                            .child(div().font_bold().child(signed(band.db)))
                            .child(hertz(band.hz))
                            .on_click(Self::on(cx, move |t| t.studio.band = j))
                    })))
                    .child(
                        h_flex()
                            .flex_none()
                            .flex_wrap()
                            .gap_x(px(26.))
                            .gap_y(px(12.))
                            .pt(px(16.))
                            .px(px(20.))
                            .pb(px(18.))
                            .children((2..6).map(|k| self.param(k, f, color, p, cx)))
                            .child(
                                Segments {
                                    id: "shape",
                                    names: ["Peak", "Low shelf", "High shelf"],
                                    at: kinds.iter().position(|k| *k == eq.bands[b].kind).unwrap_or(0),
                                    width: 90.,
                                    back: p.well,
                                    fill: p.ink,
                                    ink: p.bg,
                                }
                                .show(p, cx, move |t, k, _, _| {
                                    let (i, b) = (t.studio.channel, t.studio.band);
                                    t.change(|c| {
                                        let eq = &mut c.studio.strip_mut(i).eq;
                                        eq.name = "Custom".into();
                                        eq.bands[b].kind = kinds[k]
                                    })
                                }),
                            ),
                    ),
            )
            .when(i != MIC, |el| {
                el.child(
                    panel(p)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(30.))
                        .gap_y(px(12.))
                        .py(px(14.))
                        .px(px(20.))
                        .child(self.param(6, f, color, p, cx))
                        .child(self.param(7, f, color, p, cx))
                        .child(toggle("smart", "Smart volume", strip.smart, p).on_click(Self::flip(cx, move |s| {
                            let strip = s.strip_mut(i);
                            strip.smart = !strip.smart
                        }))),
                )
            })
    }

    /// The engine inside Windows on the headset or the microphone: putting it there, how it is doing, taking it out.
    fn engine_strip(&self, i: usize, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let mic = i == MIC;
        let chosen = if mic { f.config.studio.strips[MIC].source.clone() } else { f.config.studio.headset.output.clone() };
        let what = if mic { "the microphone" } else { "output EQ" };
        let target = f.devices.iter().find(|d| d.id == chosen).or_else(|| {
            chosen.is_empty().then(|| likely(&f.devices, mic)).flatten()
        });
        let others = !mic && f.devices.iter().any(|d| !d.input && d.id != chosen && f.has_engine(&d.id));
        let health = &f.engine[mic as usize];
        // how it is, more about that, and what can be done
        let (light, text, more, action): (_, String, String, Option<String>) = match health {
            _ if f.setting_up => (p.track, "Waiting for Windows".into(), "The sound stops for a few seconds.".into(), None),
            Health::Absent => match target {
                Some(d) => (
                    p.track,
                    "Not set up yet".into(),
                    format!(
                        "Set it up once for {}. {}Windows asks for permission, and the sound stops for a few seconds. \
                         An app that stays silent afterwards needs a restart.",
                        d.name,
                        if others { "Your other outputs keep their EQ. " } else { "" }
                    ),
                    Some(format!("Set up {what}")),
                ),
                None if chosen.is_empty() => {
                    (p.track, format!("Choose your {} first", if mic { "microphone" } else { "output" }), String::new(), None)
                }
                None => (p.track, "Connect the device to set it up".into(), String::new(), None),
            },
            Health::Waiting => (p.ok(), "Set up. It starts with the next sound".into(), String::new(), None),
            Health::Working(s) => (
                p.ok(),
                format!("On, at {} kHz", s.rate as f32 / 1000.),
                if s.lost_effect { "The device's own effect could not be started with it.".into() } else { String::new() },
                None,
            ),
            Health::Outdated => {
                (p.ok(), "On".into(), "This version of RustyMix brings a newer engine.".into(), Some("Update".into()))
            }
            Health::Broken(why) => (p.danger, "Off".into(), format!("{why}."), Some("Set up again".into())),
        };
        let target = target.map(|d| d.id.clone());
        let there = *health != Health::Absent && !f.setting_up;
        let small = |b: Stateful<Div>| b.h(px(40.)).px(px(18.)).rounded(px(20.)).text_size(px(14.));
        panel(p)
            .rounded(px(28.))
            .py(px(8.))
            .pl(px(20.))
            .pr(px(8.))
            .flex()
            .flex_col()
            .child(
                h_flex()
                    .flex_wrap()
                    .min_h(px(40.))
                    .gap_x(px(18.))
                    .gap_y(px(4.))
                    .child(div().font_bold().child(NAMES[i]))
                    // (the Microphone page has its own)
                    .when(self.page == Page::Equalizer, |el| el.child(self.device_button(i, mic, f, p, cx)))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(px(160.))
                            .gap(px(8.))
                            .text_color(p.sub)
                            .child(dot(light))
                            .child(div().min_w_0().truncate().child(text)),
                    )
                    .child(h_flex().flex_none().gap(px(18.)).ml_auto()
                    .when(there, |el| {
                        el.child(
                            toggle("keep", "Keep on when closed", f.config.studio.keep_engine, p)
                                .text_size(px(14.))
                                .on_click(Self::flip(cx, |s| s.keep_engine = !s.keep_engine)),
                        )
                    })
                    .when_some(action, |el, label| {
                        el.child(small(filled(("engine", i), label, p.ink, p.bg, p)).on_click(Self::on(cx, move |t| {
                            let Some(id) = target.clone() else { return };
                            t.change(|c| {
                                let s = &mut c.studio;
                                if !mic {
                                    s.choose_output(&id);
                                    return;
                                }
                                // Discord then hears the microphone itself: nothing to send anywhere.
                                s.strips[MIC].source = id.clone();
                                s.strips[MIC].output.clear();
                                s.voice.muted = false;
                                s.voice.suppression |= !(s.voice.gate || s.voice.compress);
                            });
                            crate::setup::request(t.shared.clone(), id, true)
                        })))
                    })
                    .when(there, |el| {
                        let label = if mic { "Remove from microphone" } else { "Remove output EQ" };
                        el.child(small(button(("engine-out", i), label, p)).on_click(Self::on(cx, move |t| {
                            crate::setup::request(t.shared.clone(), chosen.clone(), false)
                        })))
                    })),
            )
            .when(!more.is_empty(), |el| el.child(note(more, p).pb(px(6.)).pr(px(12.))))
            .when_some(f.setup_error.clone(), |el, e| el.child(note(e, p).text_color(p.danger).pb(px(6.)).pr(px(12.))))
    }

    /// What uninstalling does, asked in place.
    pub(super) fn uninstall_question(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        if f.setting_up {
            return note("Waiting for Windows. RustyMix closes when it is done.", p).pb(px(16.)).into_any_element();
        }
        let missed = crate::uninstall::missed(&self.shared.lock());
        let program = std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_default();
        v_flex()
            .relative()
            .pt(px(4.))
            .pb(px(16.))
            .gap(px(12.))
            .child(note(
                format!(
                    "This deletes the output EQ and microphone processing, your settings, saved EQs and profiles, and {program}. \
                     Every app gets its own output back, and every open one its own volume. If the output EQ or the microphone is set up, Windows asks \
                     for permission and the sound stops for a few seconds."
                ),
                p,
            ))
            .when(!missed.is_empty(), |el| {
                let more = if missed.len() > 6 { format!(" and {} more", missed.len() - 6) } else { String::new() };
                el.child(note(
                    format!(
                        "Not open now: {}{more}. Open them first, or Windows may keep the volume RustyMix gave them. \
                         You can also change it in Windows' Volume mixer later.",
                        missed.iter().take(6).cloned().collect::<Vec<_>>().join(", ")
                    ),
                    p,
                ))
            })
            .when_some(f.setup_error.clone(), |el, e| el.child(note(e, p).text_color(p.danger)))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        filled("uninstall-now", "Uninstall now", look::warning(), white(), p)
                            .on_click(Self::on(cx, |t| crate::uninstall::request(t.shared.clone()))),
                    )
                    .child(button("uninstall-not", "Cancel", p).on_click(Self::on(cx, |t| t.uninstalling = false))),
            )
            .with_animation("ask", entrance(0.7, 0), |el, t| el.opacity(t).top(px(-6. * (1. - t))))
            .into_any_element()
    }

    // ------------------------------------------------------------ the Microphone page

    pub(super) fn mic_page(&self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let voice = &f.config.studio.voice;
        let mic = &f.config.studio.strips[MIC];
        let send = &mic.output;
        let engine = f.engine[1] != Health::Absent;
        let native = send == VIRTUAL_MIC;
        let driver = mic_pair(&f.devices);
        let hint = if engine {
            "In Discord, choose this microphone as usual under Voice & Video and turn Discord’s own noise suppression off.".into()
        } else if native {
            match driver {
                Ok((capture, _)) => format!("Discord → Voice & Video → Input Device → {}", capture.name),
                Err(reason) => format!("{reason}. Send paused. Check the driver or choose a virtual cable."),
            }
        } else if let Some(end) = cable_end(&f.devices, send) {
            format!("In Discord: Settings → Voice & Video → Input Device → {}. Turn Discord’s own noise suppression off.", end.name)
        } else if !send.is_empty() {
            "Select the cable’s recording end as your Discord input. Keep this output dedicated to the mic.".into()
        } else {
            "Discord and other apps hear your microphone as it is. Set it up above and they hear it processed.".into()
        };
        let cabled = cable_end(&f.devices, send).is_some();
        let color = p.color(Tone::Mic);
        let hardware = f.hardware.as_ref().filter(|h| h.0 == mic.source);
        // Windows' own level first: this page is about the device.
        let now = match hardware {
            Some((id, level, muted, peak)) => MicNow {
                slider: &self.studio.hardware,
                device: Some((id.clone(), !*muted)),
                volume: *level,
                muted: *muted,
                peak: *peak,
                note: String::new(),
            },
            None => self.mic_now(f),
        };
        let state = if mic.source.is_empty() {
            "Select a mic to begin".to_string()
        } else if voice.muted {
            "Send muted".into()
        } else {
            f.status[MIC].clone()
        };
        let input = card(p.tint(Tone::Mic))
            .child(
                h_flex()
                    .items_start()
                    .gap(px(12.))
                    .pt(px(16.))
                    .pl(px(20.))
                    .pr(px(16.))
                    .pb(px(12.))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(px(20.)).font_bold().child("Input"))
                            .child(self.device_button(MIC, true, f, p, cx))
                            .child(div().pt(px(6.)).text_size(px(60.)).line_height(px(60.)).font_bold().text_color(color).child(
                                if now.muted { "Muted".to_string() } else { format!("{:.0}", now.volume * 100.) },
                            ))
                            .child(note(state, p).min_h(px(20.))),
                    )
                    .child(self.mic_mute("mute-input", &now, p, cx)),
            )
            .child(
                div().relative().flex_1().min_h(px(120.)).bg(p.well).child(h_flex()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .gap(px(3.))
                    .px(px(12.))
                    .when(now.muted, |el| el.opacity(0.4))
                    .children((0..WAVE).map(|j| {
                        // (the newest at the right)
                        let v = (j + self.studio.peaks.len()).checked_sub(WAVE).and_then(|k| self.studio.peaks.get(k)).copied();
                        let v = v.unwrap_or(0.);
                        div()
                            .flex_1()
                            .min_w(px(1.))
                            .h(relative(0.03 + 0.87 * v.sqrt().min(1.)))
                            .rounded(px(2.))
                            .bg(if v > 0.001 { color } else { p.track })
                    }))),
            )
            .child(
                v_flex()
                    .flex_none()
                    .gap(px(14.))
                    .pt(px(16.))
                    .px(px(20.))
                    .pb(px(18.))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_x(px(26.))
                            .gap_y(px(10.))
                            .when_some(hardware, |el, h| {
                                el.child(named_slider(
                                    "Windows mic level",
                                    format!("{:.0}%", h.1 * 100.),
                                    &self.studio.hardware,
                                    color,
                                    p,
                                    cx,
                                ))
                            })
                            .when(!engine && !send.is_empty(), |el| el.child(self.param(1, f, color, p, cx)))
                            .child(self.param(11, f, color, p, cx)),
                    )
                    .child(
                        h_flex()
                            .gap(px(14.))
                            .child(
                                filled(
                                    "test-mic",
                                    if f.monitor { "Stop test" } else { "Test for 10s" },
                                    if f.monitor { p.ink } else { color },
                                    if f.monitor { p.bg } else { p.on },
                                    p,
                                )
                                .on_click(Self::on(cx, |t| {
                                    let mut s = t.shared.lock();
                                    let now = std::time::Instant::now();
                                    s.monitor_until = if s.monitor_until.is_some_and(|x| x > now) {
                                        None
                                    } else {
                                        Some(now + Duration::from_secs(10))
                                    };
                                })),
                            )
                            .child(note("Plays your microphone on the Windows default output. Use headphones.", p).flex_1().min_w_0()),
                    ),
            );
        let tool = |place: usize, id: &'static str, name: &'static str, k: usize, on: bool, help: &'static str, set: fn(&mut crate::studio::Voice)| {
            let v = values(&f.config.studio, MIC, 0)[k];
            let text = match k {
                9 => format!("{} dB", signed(v)),
                _ => format!("{v}{}", PARAMS[k].4),
            };
            let color = if on { color } else { p.sub };
            card(p.tint(Tone::Mic))
                .flex_1()
                .child(
                    v_flex()
                        .flex_none()
                        .pt(px(16.))
                        .pl(px(20.))
                        .pr(px(12.))
                        .pb(px(14.))
                        .child(
                            h_flex()
                                .gap(px(10.))
                                .min_h(px(46.))
                                .child(div().min_w_0().text_size(px(18.)).line_height(px(21.)).font_bold().child(name))
                                .child(lone_toggle(id, name, on, p).on_click(Self::flip(cx, move |s| set(&mut s.voice)))),
                        )
                        .child(note(PARAMS[k].0, p))
                        .child(
                            div()
                                .pt(px(6.))
                                .text_size(px(40.))
                                .line_height(px(52.))
                                .font_bold()
                                .whitespace_nowrap()
                                .text_color(color)
                                .child(if on { text } else { "Off".into() }),
                        ),
                )
                .child(fader(
                    &self.studio.sliders[k],
                    PARAMS[k].0,
                    Level { at: share(&self.studio.sliders[k], cx), live: 0., color: p.color(Tone::Mic), ink: p.ink, off: !on },
                    place,
                    170.,
                    p,
                ))
                .child(note(help, p).flex_none().min_h(px(72.)).pt(px(14.)).px(px(20.)).pb(px(18.)))
        };
        let tools = h_flex()
            .items_stretch()
            .min_w_0()
            .gap(px(12.))
            .child(tool(0, "suppression", "Noise cancellation", 8, voice.suppression, "Removes fans, keys and other steady noise.", |v| {
                v.suppression = !v.suppression
            }))
            .child(tool(1, "gate", "Noise gate", 9, voice.gate, "Silent until you speak louder than this.", |v| v.gate = !v.gate))
            .child(tool(2, "compress", "Compressor", 10, voice.compress, "Evens out quiet and loud speech.", |v| {
                v.compress = !v.compress
            }));
        let wide = room(window) >= 832.;
        v_flex()
            .flex_1()
            .gap(px(14.))
            .child(
                heading("Microphone").child(div().flex_1()).child(
                    press("edit-profile", p)
                        .h(px(44.))
                        .px(px(16.))
                        .gap(px(8.))
                        .rounded(px(22.))
                        .bg(p.panel)
                        .font_semibold()
                        .hover({
                            let over = p.panel.blend(p.hi);
                            move |s| s.bg(over)
                        })
                        .child(format!("EQ: {}", mic.eq.name))
                        .child(icon("icons/chevron-right.svg", p.ink, 14.))
                        .on_click(Self::on(cx, Self::open_mic_eq)),
                ),
            )
            .when(send.is_empty() || engine, |el| el.child(self.engine_strip(MIC, f, p, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .when(!wide, |el| el.flex_col())
                    .gap(px(12.))
                    .child(input.when(wide, |el| el.flex_basis(px(0.)).flex_grow(2.)))
                    .child(tools.when(wide, |el| el.flex_basis(px(0.)).flex_grow(3.))),
            )
            .child(
                panel(p)
                    .py(px(14.))
                    .px(px(20.))
                    .line_height(relative(1.45))
                    .child(div().text_color(p.sub).child(hint))
                    // Without the engine a virtual cable can carry the microphone.
                    .when(!engine, |el| {
                        el.child(
                            h_flex()
                                .flex_wrap()
                                .gap_x(px(30.))
                                .gap_y(px(4.))
                                .pt(px(6.))
                                .child(
                                    h_flex()
                                        .min_h(px(40.))
                                        .min_w_0()
                                        .gap(px(10.))
                                        .child(div().flex_none().font_semibold().child("Send to"))
                                        .child(self.device_button(MIC, false, f, p, cx)),
                                )
                                .when(!send.is_empty(), |el| {
                                    el.child(
                                        toggle("mute-send", "Mute send", voice.muted, p)
                                            .on_click(Self::flip(cx, |s| s.voice.muted = !s.voice.muted)),
                                    )
                                })
                                .when(cabled || native && driver.is_ok(), |el| {
                                    el.child(
                                        toggle("always-stream", "Always stream", voice.always_stream, p)
                                            .on_click(Self::flip(cx, |s| s.voice.always_stream = !s.voice.always_stream)),
                                    )
                                    .child(note(
                                        if voice.always_stream {
                                            "Your mic stays active even without listeners, including in the tray."
                                        } else {
                                            "Your mic stays off until an app records from the virtual one."
                                        },
                                        p,
                                    ))
                                }),
                        )
                    }),
            )
    }

    // ------------------------------------------------------------ the Profiles page

    pub(super) fn profiles_page(&self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let i = self.studio.channel;
        let tab = self.studio.tab;
        let color = p.color(tone(i));
        let query = self.studio.query.read(cx).value().to_lowercase();
        let query = query.trim();
        let s = &f.config.studio;
        let content = if tab == 1 {
            self.online(i, query, f, p, cx).into_any_element()
        } else {
            let cards: Vec<_> = profiles::builtins()
                .into_iter()
                .chain(s.library.values().cloned())
                .filter(|eq| {
                    eq.name.to_lowercase().contains(query)
                        && match tab {
                            2 => s.favorites.contains(&eq.name),
                            3 => s.library.contains_key(&eq.name),
                            _ => true,
                        }
                })
                .enumerate()
                .map(|(j, eq)| self.profile_card(j, i, eq, f, p, cx))
                .collect();
            if cards.is_empty() {
                nothing(
                    match tab {
                        2 if query.is_empty() => "The star on a profile puts it here",
                        3 if query.is_empty() => "What you save or download is kept here",
                        _ => "No matching profiles",
                    },
                    p,
                )
                .into_any_element()
            } else {
                let across = (((room(window) + 12.) / 272.) as u16).max(1);
                div().grid().grid_cols(across).gap(px(12.)).children(cards).into_any_element()
            }
        };
        v_flex()
            .gap(px(14.))
            .child(
                heading("Profiles")
                    .child(self.channel_tabs(p, cx))
                    .child(div().flex_1())
                    .child(field(&self.studio.query, "Search profiles or headphones", p.panel, true, p, window, cx).w(px(290.))),
            )
            .child(h_flex().flex_wrap().gap(px(6.)).children(
                ["All saved", "Online", "Favorites", "My library"].into_iter().enumerate().map(|(j, label)| {
                    chip(label, label, tab == j, [p.ink, p.bg, p.panel], 40., p).on_click(Self::on(cx, move |t| {
                        t.studio.tab = j;
                        t.studio.offset = 0;
                        // The list of headphones, the first time it is looked at.
                        if j == 1 && t.shared.lock().catalog.entries.is_empty() {
                            profiles::download(t.shared.clone(), None)
                        }
                    }))
                }),
            ))
            .child(content)
            .when(tab == 0 && !query.is_empty(), |el| {
                el.child(
                    div().flex().justify_center().text_color(color).child(note("Headphone corrections are under Online.", p)),
                )
            })
    }

    /// Whether `eq` is what channel `i` plays now.
    fn in_use(s: &Studio, i: usize, eq: &Equalizer) -> bool {
        s.strip(i).eq == *eq && !s.strip(i).bypass
    }

    fn apply_button(&self, id: impl Into<ElementId>, i: usize, eq: Equalizer, f: &Frame, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let name = if Self::in_use(&f.config.studio, i, &eq) { "In use".to_string() } else { format!("Apply to {}", NAMES[i]) };
        let button = if name == "In use" { filled(id, name, p.color(tone(i)), p.on, p) } else { button(id, name, p) };
        button.on_click(Self::on(cx, move |t| {
            t.change(|c| {
                let strip = c.studio.strip_mut(i);
                strip.eq = eq.clone();
                strip.bypass = false
            });
            t.open(Page::Equalizer);
        }))
    }

    fn profile_card(&self, j: usize, i: usize, eq: Equalizer, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let color = p.color(tone(i));
        let favorite = f.config.studio.favorites.contains(&eq.name);
        let name = eq.name.clone();
        let over = p.hi;
        let reach = eq.bands.iter().fold(10f32, |m, b| m.max(b.db.abs()));
        card(p.tint(tone(i)))
            .child(
                h_flex()
                    .gap(px(8.))
                    .pt(px(12.))
                    .pb(px(10.))
                    .pl(px(20.))
                    .pr(px(10.))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(20.)).font_bold().child(eq.name.clone()))
                    .child(
                        press(("favorite", j), p)
                            .aria_label(format!("Favorite: {name}"))
                            .aria_toggled(if favorite { Toggled::True } else { Toggled::False })
                            .size(px(44.))
                            .rounded_full()
                            .hover(move |s| s.bg(over))
                            .child(icon(
                                if favorite { "icons/star-fill.svg" } else { "icons/star.svg" },
                                if favorite { color } else { p.sub },
                                20.,
                            ))
                            .on_click(Self::flip(cx, move |s| {
                                if !s.favorites.remove(&name) {
                                    s.favorites.insert(name.clone());
                                }
                            })),
                    ),
            )
            .child(
                h_flex()
                    .relative()
                    .items_stretch()
                    .gap(px(3.))
                    .h(px(120.))
                    .bg(p.well)
                    .children(eq.bands.iter().map(|b| {
                        let part = b.db.abs() / reach * 0.46;
                        div().relative().flex_1().child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(relative(if b.db > 0. { 0.5 - part } else { 0.5 }))
                                .h(relative(part))
                                .bg(color),
                        )
                    }))
                    .child(div().absolute().left_0().right_0().top(relative(0.5)).h(px(1.)).bg(p.track)),
            )
            .child(
                div()
                    .pt(px(12.))
                    .px(px(14.))
                    .pb(px(14.))
                    .child(self.apply_button(("apply", j), i, eq, f, p, cx).w_full().rounded(px(16.))),
            )
    }

    /// Ready-made corrections for headphones, from AutoEq.
    fn online(&self, i: usize, query: &str, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const PAGE: usize = 10;
        let s = &f.config.studio;
        let (message, busy, loaded, entries, total, offset) = {
            let state = self.shared.lock();
            let cat = &state.catalog;
            let found = cat.entries.iter().filter(|e| e.name.to_lowercase().contains(query));
            let total = found.clone().count();
            let offset = self.studio.offset.min(total.saturating_sub(1) / PAGE * PAGE);
            (cat.message.clone(), cat.busy, !cat.entries.is_empty(), found.skip(offset).take(PAGE).cloned().collect::<Vec<_>>(), total, offset)
        };
        let empty = entries.is_empty();
        v_flex()
            .gap(px(6.))
            .child(
                h_flex()
                    .flex_wrap()
                    .min_h(px(44.))
                    .gap(px(10.))
                    .text_color(p.sub)
                    .child(div().flex_1().min_w(px(260.)).child(if message.is_empty() {
                        "Headphone corrections from AutoEq. Downloads are saved on this PC.".to_string()
                    } else {
                        message
                    }))
                    .when(!busy && !loaded, |el| {
                        el.child(
                            button("fetch", "Load the list", p)
                                .text_color(p.ink)
                                .on_click(Self::on(cx, |t| profiles::download(t.shared.clone(), None))),
                        )
                    })
                    .when(total > PAGE, |el| {
                        el.child(format!("{}–{} of {total}", offset + 1, (offset + PAGE).min(total)))
                            .child(
                                round("previous", "icons/chevron-left.svg", "Previous", p)
                                    .on_click(Self::on(cx, move |t| t.studio.offset = offset.saturating_sub(PAGE))),
                            )
                            .child(round("next", "icons/chevron-right.svg", "Next", p).on_click(Self::on(cx, move |t| {
                                if offset + PAGE < total {
                                    t.studio.offset = offset + PAGE
                                }
                            })))
                    }),
            )
            .children(entries.into_iter().enumerate().map(|(j, e)| {
                let saved = s.library.get(&format!("AutoEq · {}", e.name)).cloned();
                let (name, by) = e.name.split_once(" · ").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((e.name.clone(), String::new()));
                h_flex()
                    .gap(px(14.))
                    .min_h(px(60.))
                    .pl(px(20.))
                    .pr(px(12.))
                    .rounded(px(18.))
                    .bg(p.panel)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.))
                            .child(div().min_w_0().truncate().font_semibold().child(name))
                            .child(div().flex_none().text_color(p.sub).child(by)),
                    )
                    .child(
                        match saved {
                            Some(eq) => self.apply_button(("apply", j), i, eq, f, p, cx),
                            None => button(("get", j), "Download", p)
                                .on_click(Self::on(cx, move |t| profiles::download(t.shared.clone(), Some(e.clone())))),
                        }
                        .h(px(40.))
                        .px(px(18.))
                        .rounded(px(20.))
                        .text_size(px(14.)),
                    )
            }))
            .when(empty && loaded, |el| el.child(nothing("No matching headphones", p)))
    }
}

/// The part of the graph's height, from the middle, that its whole reach takes: a little stays free at the edges.
const PLAY: f32 = 0.48;

fn named_slider(name: &'static str, value: String, state: &Entity<SliderState>, color: Hsla, p: &Palette, cx: &App) -> Div {
    v_flex()
        .flex_basis(px(130.))
        .flex_grow(1.)
        .min_w_0()
        .child(
            h_flex()
                .justify_between()
                .gap(px(8.))
                .text_size(px(14.))
                .child(div().min_w_0().truncate().child(name))
                .child(div().flex_none().font_bold().child(value)),
        )
        .child(div().flex().child(slider(state, name, color, 10., p, cx)))
}

#[cfg(test)]
mod tests {
    use super::along;

    #[test]
    fn each_band_stands_in_the_middle_of_its_own_column() {
        for (i, hz) in rustymix_sound::HZ.into_iter().enumerate() {
            // (within a twentieth of its width: 125 is not quite 4 × 32)
            assert!((along(hz) * 10. - (i as f32 + 0.5)).abs() < 0.05, "{hz} Hz at {}", along(hz));
        }
        assert_eq!((along(1.), along(40000.)), (0., 1.));
    }
}
