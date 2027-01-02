//! The Equalizer, Profiles and Microphone pages, the Mixer's Mic column, and choosing devices.

use super::*;
use gpui_kit::accesskit::Toggled;
use gpui_kit::component::spinner::Spinner;
use crate::shared::Health;
use crate::studio::{DEFAULT, Device, Equalizer, Filter, HEADSET, NAMES, Studio, cable_end};
use crate::paste::{self, Found, Pasted};
use crate::{dsp::Coeff, profiles};

pub(super) struct StudioUi {
    channel: usize,
    band: usize,
    master: Entity<SliderState>,
    /// The microphone's level where RustyMix carries the sound itself, and Windows' own.
    send: Entity<SliderState>,
    hardware: Entity<SliderState>,
    peaks: std::collections::VecDeque<f32>,
    graph_bounds: MeasuredBounds,
    held: Option<Held>,
    /// The gains the bars and the curve are on their way from, and since when.
    gliding: Option<([f32; 10], std::time::Instant)>,
    query: Entity<InputState>,
    tab: usize,
    offset: usize,
    /// The game whose profile was last drawn, and the gains then.
    playing: (Option<AppKey>, [f32; 10]),
    paste: Option<Paste>,
    /// Counts the pastes, so that an answer that comes late is not taken for that of a newer one.
    pastes: usize,
    paste_name: Entity<InputState>,
}

/// What came of a click on Paste.
enum Paste {
    /// The link is being followed.
    Waiting,
    Found(Box<Found>),
    /// Why there is nothing, where more is known than that there is none.
    Nothing(&'static str),
}

/// The tabs of the Profiles page.
const LISTS: [&str; 5] = ["All saved", "Online", "Favorites", "My library", "Games"];
const ONLINE: usize = 1;
const GAMES: usize = 4;
/// The line about the game being played, over the graph, and how much room it takes from that.
const GAME: f32 = 38.;

/// What the pointer has taken hold of.
#[derive(Clone, Copy)]
enum Held {
    /// A band in the graph, and how many dB the graph's height stands for, which must not change under the pointer.
    Band(f32),
    /// A number box, the value it had, and where the pointer took it.
    Number(Knob, f32, Pixels),
}

/// How many of the last levels the Microphone page shows.
const WAVE: usize = 76;
/// How wide the names of the switches on the Microphone page are, so that the switches stand in one column.
const TOOL: f32 = 124.;
/// The graph of the Equalizer.
const GRAPH: f32 = 196.;
/// The part of the graph's height, from the middle, that its whole reach takes: a little stays free at the edges.
const PLAY: f32 = 0.47;

/// The settings with a number box. Those of the EQ are about the shown channel and its chosen band.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Knob {
    Frequency,
    Gain,
    Q,
    Preamp,
    Width,
    Boost,
    Send,
    Suppression,
    Echo,
    Threshold,
    Target,
    Ratio,
    Test,
}

impl Knob {
    fn name(self) -> &'static str {
        match self {
            Knob::Frequency => "Frequency",
            Knob::Gain => "Gain",
            Knob::Q => "Q",
            Knob::Preamp => "Preamp",
            Knob::Width => "Stereo width",
            Knob::Boost => "Volume boost",
            Knob::Send => "Send level",
            Knob::Suppression => "Suppression",
            Knob::Echo => "Attenuation",
            Knob::Threshold => "Threshold",
            Knob::Target => "Loudness",
            Knob::Ratio => "Ratio",
            Knob::Test => "Test volume",
        }
    }

    fn scale(self) -> Scale {
        let (least, most, step) = match self {
            Knob::Frequency => (20., 20000., 1.),
            Knob::Gain => (-24., 24., 0.1),
            Knob::Q => (0.1, 20., 0.05),
            Knob::Preamp => (-30., 12., 0.1),
            Knob::Width => (-100., 100., 1.),
            Knob::Boost => (0., 12., 0.1),
            Knob::Send | Knob::Suppression | Knob::Echo | Knob::Test => (0., 100., 1.),
            Knob::Threshold => (-80., 0., 1.),
            Knob::Target => (-40., -6., 1.),
            Knob::Ratio => (1., 12., 0.5),
        };
        // (what one hears as equal steps of a frequency or a width are equal ratios)
        Scale { least, most, step, ratio: matches!(self, Knob::Frequency | Knob::Q) }
    }

    fn get(self, s: &Studio, channel: usize, band: usize) -> f32 {
        let (strip, voice) = (s.strip(channel), &s.voice);
        let b = &strip.eq.bands[band];
        match self {
            Knob::Frequency => b.hz,
            Knob::Gain => b.db,
            Knob::Q => b.q,
            Knob::Preamp => strip.eq.preamp,
            Knob::Width => strip.width * 100.,
            Knob::Boost => strip.boost,
            Knob::Send => voice.volume * 100.,
            Knob::Suppression => voice.strength * 100.,
            Knob::Echo => voice.echo_amount * 100.,
            Knob::Threshold => voice.threshold,
            Knob::Target => voice.target,
            Knob::Ratio => voice.ratio,
            Knob::Test => voice.monitor * 100.,
        }
    }

    fn set(self, s: &mut Studio, channel: usize, band: usize, v: f32) {
        match self {
            Knob::Send => return s.voice.volume = v / 100.,
            Knob::Suppression => return s.voice.strength = v / 100.,
            Knob::Echo => return s.voice.echo_amount = v / 100.,
            Knob::Threshold => return s.voice.threshold = v,
            Knob::Target => return s.voice.target = v,
            Knob::Ratio => return s.voice.ratio = v,
            Knob::Test => return s.voice.monitor = v / 100.,
            _ => {}
        }
        let strip = s.strip_mut(channel);
        if !matches!(self, Knob::Width | Knob::Boost) {
            strip.eq.name = "Custom".into();
        }
        let b = &mut strip.eq.bands[band];
        match self {
            Knob::Frequency => b.hz = v,
            Knob::Gain => b.db = v,
            Knob::Q => b.q = v,
            Knob::Preamp => strip.eq.preamp = v,
            Knob::Width => strip.width = v / 100.,
            _ => strip.boost = v,
        }
    }

    fn text(self, v: f32) -> String {
        match self {
            Knob::Frequency => hertz(v),
            Knob::Q => format!("{v:.2}"),
            Knob::Gain | Knob::Preamp | Knob::Boost | Knob::Threshold | Knob::Target => format!("{} dB", signed(v)),
            Knob::Ratio => format!("{v}:1"),
            _ => format!("{v:.0}%"),
        }
    }
}

impl StudioUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<MixerWindow>, s: &Studio, subs: &mut Vec<Subscription>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search profiles or headphones"));
        subs.push(cx.subscribe(&query, |this, _, _: &InputEvent, cx| {
            this.studio.offset = 0;
            cx.notify()
        }));
        let [master, send, hardware] = [s.master, s.voice.volume, 0.]
            .map(|v| cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(v * 100.)));
        subs.push(cx.subscribe(&master, |this, _, event: &SliderEvent, cx| {
            this.change(|c| c.studio.master = slider_value(event) / 100.);
            cx.notify()
        }));
        subs.push(cx.subscribe(&send, |this, _, event: &SliderEvent, cx| {
            this.change(|c| c.studio.voice.volume = slider_value(event) / 100.);
            this.column = MIC;
            cx.notify()
        }));
        subs.push(cx.subscribe(&hardware, |this, _, event: &SliderEvent, _| {
            this.column = MIC;
            let mut s = this.shared.lock();
            let id = s.config.studio.strips[MIC].source.clone();
            s.mic_request = Some((id, crate::shared::MicChange::Level(slider_value(event) / 100.)));
        }));
        Self {
            channel: HEADSET,
            band: 0,
            master,
            send,
            hardware,
            peaks: Default::default(),
            graph_bounds: Default::default(),
            held: None,
            gliding: None,
            query,
            tab: 0,
            offset: 0,
            playing: Default::default(),
            paste: None,
            pastes: 0,
            paste_name: cx.new(|cx| InputState::new(window, cx).placeholder("Name")),
        }
    }

    pub(super) fn sync(
        &mut self,
        c: &Config,
        peak: f32,
        hardware: Option<(String, f32, bool, f32)>,
        window: &mut Window,
        cx: &mut Context<MixerWindow>,
    ) {
        let s = &c.studio;
        let (game, gains) = (c.playing.as_ref().map(|p| p.game.clone()), s.headset.eq.bands.map(|b| b.db));
        let before = std::mem::replace(&mut self.playing, (game, gains));
        // A game's profile came or went: the curve moves over to it, and what the pointer holds is no longer there.
        if before.0 != self.playing.0 && self.channel == HEADSET {
            self.held = None;
            self.gliding = Some((before.1, std::time::Instant::now()));
        }
        if self.peaks.len() == WAVE {
            self.peaks.pop_front();
        }
        let hardware = hardware.filter(|h| h.0 == s.strips[MIC].source);
        self.peaks.push_back(peak.max(hardware.as_ref().map_or(0., |h| h.3)));
        let mut follow = |state: &Entity<SliderState>, v: f32, by: f32| {
            if (slider_now(state, cx) - v).abs() > by {
                state.update(cx, |slider, cx| slider.set_value(v, window, cx));
            }
        };
        follow(&self.master, s.master * 100., 0.001);
        follow(&self.send, s.voice.volume * 100., 0.001);
        if let Some((_, level, _, _)) = hardware {
            follow(&self.hardware, level * 100., 0.5);
        }
    }

    pub(super) fn master(&self) -> &Entity<SliderState> {
        &self.master
    }

    pub(super) fn let_go(&mut self) {
        self.held = None;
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
        let t = since.elapsed().as_secs_f32() / TURN.mul_f32(1.6).as_secs_f32();
        (std::array::from_fn(|i| from[i] + (to[i] - from[i]) * settle(t)), t < 1.)
    }

    /// How many dB the graph reaches up and down.
    fn reach(&self, eq: &Equalizer) -> f32 {
        match self.held {
            Some(Held::Band(reach)) => reach,
            _ if eq.bands.iter().any(|b| b.db.abs() > 12.) => 24.,
            _ => 12.,
        }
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
    devices.iter().filter(|d| d.input == input && !d.is_cable()).max_by_key(|d| d.default)
}

/// Where the graph's left edge lies; from there to its right edge are ten octaves, one for each band as they come.
const LOWEST: f32 = 22.6;

fn along(hz: f32) -> f32 {
    ((hz / LOWEST).log2() / 10.).clamp(0., 1.)
}

/// How many dB an EQ adds, from the graph's left edge at 0 to its right one at 1.
fn curve(bands: [crate::studio::Band; 10]) -> impl Fn(f32) -> f32 {
    let filters = bands.map(Coeff::new);
    move |x| filters.iter().map(|c| c.response((LOWEST * 2f32.powf(x * 10.)).min(20000.))).sum()
}

/// A profile as a small line.
fn spark(eq: &Equalizer, color: Hsla, p: &Palette) -> impl IntoElement + use<> {
    line(eq, color, p).flex_none().w(px(84.)).h(px(28.))
}

fn line(eq: &Equalizer, color: Hsla, p: &Palette) -> Canvas<()> {
    let (db, axis) = (curve(eq.bands), p.track);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let Size { width, height } = bounds.size;
            let at = |x: f32, db: f32| {
                let y = 0.5 - (db / 12.).clamp(-1., 1.) * PLAY;
                point(bounds.origin.x + width * x, bounds.origin.y + height * y)
            };
            window.paint_quad(fill(Bounds::new(at(0., 0.), size(width, px(1.))), axis));
            let mut line = PathBuilder::stroke(px(1.5));
            line.move_to(at(0., db(0.)));
            (1..=42).map(|j| j as f32 / 42.).for_each(|x| line.line_to(at(x, db(x))));
            if let Ok(path) = line.build() {
                window.paint_path(path, color)
            }
        },
    )
}

/// `name`, with a number if there is another profile of that name.
fn free_name(s: &Studio, name: &str) -> String {
    let taken = |n: &str| s.library.contains_key(n) || profiles::builtins().iter().any(|eq| eq.name == n);
    if !taken(name) {
        return name.into();
    }
    (2..).map(|j| format!("{name} {j}")).find(|n| !taken(n)).unwrap_or_default()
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

/// How the engine is doing: the colour of its light, a word or two, the same in full, and more about it.
fn engine_state(health: &Health, setting_up: bool, p: &Palette) -> (Hsla, &'static str, String, String) {
    match health {
        _ if setting_up => (p.track, "Waiting for Windows", String::new(), String::new()),
        Health::Absent => (p.track, "Not set up", String::new(), String::new()),
        Health::Waiting => (p.ok(), "On", "Set up. It starts with the next sound".into(), String::new()),
        Health::Working(s) => (
            p.ok(),
            "On",
            format!("On, at {} kHz", s.rate as f32 / 1000.),
            if s.lost_effect { "The device's own effect could not be started with it.".into() } else { String::new() },
        ),
        Health::Outdated => (p.ok(), "On, update ready", "On".into(), "This version of RustyMix brings a newer engine.".into()),
        Health::Broken(why) => (p.danger, "Off", "Off".into(), format!("{why}.")),
    }
}

impl MixerWindow {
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

    // ------------------------------------------------------------ number boxes and the pointer

    fn turn_knob(&self, k: Knob, v: f32) {
        let (channel, band) = (self.studio.channel, self.studio.band);
        self.change(|c| {
            if k.get(&c.studio, channel, band) != v {
                k.set(&mut c.studio, channel, band, v)
            }
        });
    }

    /// The box of one setting. A press changes nothing, pulling it sideways moves on from the value it has.
    fn number_box(&self, k: Knob, f: &Frame, color: Hsla, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let v = k.get(&f.config.studio, self.studio.channel, self.studio.band);
        let el = number(k.name(), k.name(), k.text(v), v, k.scale(), color, p).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |t, e: &MouseDownEvent, _, cx| {
                t.studio.held = Some(Held::Number(k, v, e.position.x));
                cx.notify()
            }),
        );
        let mixer = cx.weak_entity();
        steps(el, move |up, _, cx| {
            let _ = mixer.update(cx, |t, cx| {
                let now = k.get(&t.shared.lock().config.studio, t.studio.channel, t.studio.band);
                t.turn_knob(k, k.scale().next(now, up));
                cx.notify()
            });
        })
    }

    /// While something is held, follows the pointer wherever it goes, also outside the window.
    pub(super) fn follow_pointer(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mixer = self.studio.held.map(|_| cx.weak_entity());
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let Some(mixer) = mixer else { return };
                let release = mixer.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = mixer.update(cx, |t, cx| {
                            t.pointer_moved(e);
                            cx.notify()
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = release.update(cx, |t, cx| {
                            t.studio.held = None;
                            cx.notify()
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn pointer_moved(&mut self, e: &MouseMoveEvent) {
        match self.studio.held {
            _ if !e.dragging() => self.studio.held = None,
            Some(Held::Band(_)) => self.pull_band(e.position, false),
            Some(Held::Number(k, from, x)) => self.turn_knob(k, k.scale().pulled(from, f32::from(e.position.x - x))),
            None => {}
        }
    }

    // ------------------------------------------------------------ devices

    /// The device a strip uses, and the menu to choose another.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn device_button(&self, i: usize, source: bool, what: &str, size: f32, f: &Frame, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let strip = f.config.studio.strip(i);
        let id = if source { &strip.source } else { &strip.output };
        let name = if id == DEFAULT {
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
        self.dropdown(what, name.to_string(), Menu::Device(i, source), size, p, cx)
    }

    pub(super) fn device_menu(&self, i: usize, source: bool, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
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
        for d in &f.devices {
            if d.input != input || (!input && i == MIC && d.default) {
                continue;
            }
            choices.push((d.id.clone(), d.name.clone()))
        }
        v_flex()
            .child(v_flex().id("choices").max_h(px(270.)).overflow_y_scroll().children(choices.into_iter().enumerate().map(|(j, (id, name))| {
                let on = id == *current;
                let equalized = (i == HEADSET || input) && f.has_engine(&id);
                self.item(j, on, p, cx, move |t, _, cx| {
                    let before = t.studio.gains(&t.shared.lock().config.studio.strip(i).eq, cx).0;
                    t.change(|c| {
                        if i == HEADSET {
                            c.choose_output(&id);
                            return;
                        }
                        let strip = c.studio.strip_mut(i);
                        if source {
                            strip.source = id.clone()
                        } else {
                            strip.output = id.clone()
                        }
                        if i == MIC && !source {
                            c.studio.voice.always_stream = false;
                        }
                    });
                    if i == HEADSET {
                        t.studio.gliding = Some((before, std::time::Instant::now()));
                    }
                    if i == MIC {
                        t.shared.lock().monitor = false
                    }
                })
                .child(cut(name).flex_1())
                .when(equalized, |el| el.child(words("EQ", 11., p.dim).flex_none()))
                // (room for the tick)
                .when(on, |el| el.pr(px(28.)))
            })))
            .when(!hint.is_empty(), |el| {
                el.child(words(hint, 11.5, p.sub).mt(px(5.)).pt(px(7.)).pb(px(4.)).px(px(8.)).border_t_1().border_color(p.line))
            })
            .into_any_element()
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
                slider: &self.studio.send,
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

    /// What moves the microphone's level: Windows' own where it can, as the other apps hear it.
    fn mic_level(now: &MicNow, p: &Palette) -> Level {
        Level { at: now.volume, live: Some(now.volume * now.peak.sqrt().min(1.)), color: p.color(Tone::Mic), off: now.muted }
    }

    pub(super) fn mic_column(&self, high: f32, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let now = self.mic_now(f);
        let mute = self.mic_mute("mute-mic", &now, p, cx);
        self.column(MIC, "Mic", now.slider, Self::mic_level(&now, p), false, mute, high, p, cx).into_any_element()
    }

    /// Under the faders, with the microphone chosen.
    pub(super) fn mic_strip(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let voice = &f.config.studio.voice;
        v_flex()
            .child(
                h_flex()
                    .h(px(30.))
                    .gap(px(8.))
                    .child(dot(p.color(Tone::Mic), 8.))
                    .child(words("Input", 12., p.ink).flex_none())
                    .child(words(self.mic_now(f).note, 12., p.dim).flex_1().min_w_0().truncate())
                    .child(self.device_button(MIC, true, "Input", 12., f, p, cx)),
            )
            .child(
                h_flex()
                    .h(px(42.))
                    .pl(px(16.))
                    .gap(px(16.))
                    .justify_between()
                    .child(Switch::small("Noise cancellation", voice.suppression).show("suppression", p).on_click(Self::flip(cx, |s| {
                        s.voice.suppression = !s.voice.suppression
                    })))
                    .child(Switch::small("Noise gate", voice.gate).show("gate", p).on_click(Self::flip(cx, |s| s.voice.gate = !s.voice.gate)))
                    .child(self.mic_eq_link(f, p, cx)),
            )
            .into_any_element()
    }

    /// The microphone's EQ by name, which leads to it.
    fn mic_eq_link(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let name = f.config.studio.strips[MIC].eq.name.clone();
        quiet("mic-eq", p)
            .aria_label(format!("The microphone's EQ: {name}"))
            .flex_shrink_1()
            .min_w_0()
            .h(px(26.))
            .px(px(5.))
            .mx(px(-5.))
            .gap(px(4.))
            .text_size(px(12.))
            .child("EQ")
            .child(cut(name).text_color(p.sub))
            .child(icon("icons/chevron-right.svg", p.sub, 13.))
            .on_click(Self::on(cx, |t| {
                t.studio.channel = MIC;
                t.studio.band = 0;
                t.open(Page::Equalizer);
            }))
    }

    // ------------------------------------------------------------ the Equalizer page

    fn channel_tabs(&self, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        const CHANNELS: [usize; 2] = [HEADSET, MIC];
        Segments { id: "channel", names: CHANNELS.map(|i| NAMES[i]), at: (self.studio.channel == MIC) as usize, width: 136. }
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
            self.studio.held = Some(Held::Band(reach));
            self.studio.gliding = None;
        }
        let Some(Held::Band(reach)) = self.studio.held else { return };
        let b = self.studio.band;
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

    fn graph(&self, eq: &Equalizer, gains: [f32; 10], reach: f32, color: Hsla, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let mut bands = eq.bands;
        for (band, db) in bands.iter_mut().zip(gains) {
            band.db = db
        }
        let db = curve(bands);
        let height = move |db: f32| 0.5 - (db / reach).clamp(-1., 1.) * PLAY;
        let selected = self.studio.band;
        let chosen = &eq.bands[selected];
        // A band that was moved away from its column shows where it works.
        let moved = (chosen.hz / rustymix_sound::HZ[selected]).log2().abs() > 0.12;
        let x = along(chosen.hz);
        let mark = moved.then(|| (x, height(db(x))));
        let (line, axis) = (p.line, p.track);
        let edge = |text: String| words(text, 10.5, p.dim).absolute().left(px(8.));
        let columns = gains.into_iter().enumerate().map(|(b, db)| {
            let on = b == selected;
            let (top, wide) = (height(db), if on { 22. } else { 18. });
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .when(on, |el| el.bg(p.tile))
                .child(
                    div()
                        .absolute()
                        .left(relative(0.5))
                        .ml(px(-1.5))
                        .w(px(3.))
                        .rounded(px(1.5))
                        .top(relative(top.min(0.5)))
                        .h(relative((top - 0.5).abs()))
                        .bg(color.opacity(if on { 1. } else { 0.6 })),
                )
                .child(knob(p).left(relative(0.5)).ml(px(-wide / 2.)).top(relative(top)).mt(px(-4.)).w(px(wide)).h(px(8.)).rounded(px(4.)))
        });
        div()
            .id("graph")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .cursor_ns_resize()
            .child(measure(self.studio.graph_bounds.clone()))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let Size { width, height: tall } = bounds.size;
                        let at = |x: f32, y: f32| point(bounds.origin.x + width * x, bounds.origin.y + tall * y);
                        for (db, color) in [(reach / 2., line), (0., axis), (-reach / 2., line)] {
                            window.paint_quad(fill(Bounds::new(at(0., height(db)), size(width, px(1.))), color));
                        }
                        let points: Vec<_> = (0..=160).map(|j| j as f32 / 160.).map(|x| at(x, height(db(x)))).collect();
                        let mut under = PathBuilder::fill();
                        under.move_to(at(0., 0.5));
                        points.iter().for_each(|to| under.line_to(*to));
                        under.line_to(at(1., 0.5));
                        under.close();
                        let mut over = PathBuilder::stroke(px(1.75));
                        over.move_to(points[0]);
                        points[1..].iter().for_each(|to| over.line_to(*to));
                        for (path, strength) in [(under.build(), 0.13), (over.build(), 1.)] {
                            if let Ok(path) = path {
                                window.paint_path(path, color.opacity(strength))
                            }
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(h_flex().absolute().top_0().left_0().size_full().children(columns))
            .when_some(mark, |el, (x, y)| {
                let dot = div().absolute().left(relative(x)).top(relative(y)).ml(px(-5.)).mt(px(-5.)).size(px(10.));
                el.child(dot.rounded_full().border_2().border_color(color).bg(p.pop))
            })
            .child(edge(format!("+{reach} dB")).top(px(5.)))
            .child(edge(format!("−{reach} dB")).bottom(px(5.)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, e: &MouseDownEvent, _, cx| {
                    t.pull_band(e.position, true);
                    cx.notify()
                }),
            )
    }

    pub(super) fn shape_menu(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let (i, b) = (self.studio.channel, self.studio.band);
        let now = f.config.studio.strip(i).eq.bands[b].kind;
        v_flex()
            .children(KINDS.into_iter().enumerate().map(|(j, (kind, name))| {
                self.item(j, kind == now, p, cx, move |t, _, _| {
                    t.change(|c| {
                        let eq = &mut c.studio.strip_mut(i).eq;
                        if eq.bands[b].kind != kind {
                            eq.name = "Custom".into();
                            eq.bands[b].kind = kind
                        }
                    })
                })
                .child(name)
            }))
            .into_any_element()
    }

    pub(super) fn eq_page(&mut self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let i = self.studio.channel;
        let b = self.studio.band;
        let mic = i == MIC;
        let strip = f.config.studio.strip(i);
        let eq = &strip.eq;
        let color = p.color(tone(i));
        let (gains, moving) = self.studio.gains(eq, cx);
        if moving {
            window.request_animation_frame()
        }
        let there = f.engine[mic as usize] != Health::Absent && !f.setting_up;
        let shape = KINDS.iter().find(|k| k.0 == eq.bands[b].kind).map_or("", |k| k.1);
        let shape = quiet("shape", p)
            .aria_label(format!("Shape: {shape}"))
            .flex_1()
            .min_w_0()
            .h(px(46.))
            .pt(px(4.))
            .pl(px(8.))
            .pr(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .flex_col()
            .items_stretch()
            .child(words("Shape", 11., p.dim))
            .child(
                h_flex()
                    .justify_between()
                    .child(words(shape, 12., p.ink).line_height(px(18.)).font_semibold())
                    .child(icon("icons/chevron-down.svg", p.sub, 12.)),
            );
        let over = p.hover;
        let game = if mic { None } else { self.game_line(f, p, cx) };
        let graph = if game.is_some() { GRAPH - GAME - 4. } else { GRAPH };
        self.scrolling()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(48.))
                    .gap(px(14.))
                    .child(self.channel_tabs(p, cx))
                    .child(div().flex().flex_1().min_w_0().child(self.device_button(i, mic, NAMES[i], 12., f, p, cx)))
                    .child(self.engine_status(i, f, p, cx)),
            )
            .children(game)
            .child(
                h_flex()
                    .flex_none()
                    .h(px(34.))
                    .gap(px(14.))
                    .child(
                        div().flex().flex_1().min_w_0().child(
                            quiet("browse", p)
                                .aria_label(format!("Profiles, now {}", eq.name))
                                .flex_shrink_1()
                                .min_w_0()
                                .h(px(28.))
                                .px(px(5.))
                                .ml(px(-5.))
                                .gap(px(4.))
                                .child(cut(eq.name.clone()).text_size(px(15.)).line_height(px(20.)).font_semibold())
                                .child(icon("icons/chevron-right.svg", p.sub, 14.))
                                .on_click(Self::on(cx, |t| t.open(Page::Profiles))),
                        ),
                    )
                    .child(Switch::small("Bypass EQ", strip.bypass).show("bypass", p).on_click(Self::flip(cx, move |s| {
                        let strip = s.strip_mut(i);
                        strip.bypass = !strip.bypass
                    })))
                    .child(small("save-copy", "Save copy", p).on_click(Self::flip(cx, move |s| {
                        let mut copy = s.strip(i).eq.clone();
                        let number = (1..).find(|j| !s.library.contains_key(&format!("{} mix {j}", NAMES[i]))).unwrap();
                        copy.name = format!("{} mix {number}", NAMES[i]);
                        s.library.insert(copy.name.clone(), copy.clone());
                        s.strip_mut(i).eq = copy;
                    }))),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(px(graph))
                    .mt(px(4.))
                    .rounded(px(9.))
                    .overflow_hidden()
                    .bg(p.well)
                    .child(self.graph(eq, gains, self.studio.reach(eq), color, p, cx).when(strip.bypass || !there, |el| el.opacity(0.32)))
                    .when_some(self.engine_card(i, f, p, cx), |el, card| {
                        // (a click on the card must not reach the graph under it)
                        el.child(h_flex().absolute().top_0().left_0().size_full().justify_center().child(card.id("card").occlude().w(px(350.))))
                    }),
            )
            .child(h_flex().flex_none().mt(px(4.)).children(eq.bands.iter().enumerate().map(|(j, band)| {
                let on = j == b;
                press(("band", j), p)
                    .aria_label(format!("Band {}, {}", j + 1, hertz(band.hz)))
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .flex_1()
                    .flex_shrink_1()
                    .min_w_0()
                    .h(px(38.))
                    .rounded(px(7.))
                    .flex_col()
                    .justify_center()
                    .when(on, |el| el.bg(p.tile))
                    .when(!on, |el| el.hover(move |s| s.bg(over)))
                    .child(words(signed(gains[j]), 12., p.ink).font_semibold())
                    .child(words(hertz(band.hz), 10.5, p.dim))
                    .on_click(Self::on(cx, move |t| t.studio.band = j))
            })))
            .child(
                h_flex()
                    .flex_none()
                    .mt(px(8.))
                    .gap(px(6.))
                    .children([Knob::Frequency, Knob::Gain, Knob::Q].map(|k| self.number_box(k, f, color, p, cx)))
                    .child(self.opens(shape, Menu::Shape, cx))
                    .child(self.number_box(Knob::Preamp, f, color, p, cx)),
            )
            .when(!mic, |el| {
                el.child(
                    h_flex()
                        .flex_none()
                        .mt(px(6.))
                        .gap(px(6.))
                        .children([Knob::Width, Knob::Boost].map(|k| self.number_box(k, f, color, p, cx)))
                        // (as wide as the three boxes above it)
                        .child(div().flex().flex_none().w(px((456. - 4. * 6.) / 5. * 3. + 2. * 6.)).pl(px(9.)).child(
                            Switch::small("Smart volume", strip.smart).show("smart", p).on_click(Self::flip(cx, move |s| {
                                let strip = s.strip_mut(i);
                                strip.smart = !strip.smart
                            })),
                        )),
                )
            })
            .pb(px(8.))
    }

    // ------------------------------------------------------------ the engine inside Windows

    /// Its light and a word or two. Where it is set up they open the menu to turn it off.
    fn engine_status(&self, i: usize, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let health = &f.engine[(i == MIC) as usize];
        let (light, short, _, _) = engine_state(health, f.setting_up, p);
        let there = *health != Health::Absent && !f.setting_up;
        let content = |el: Stateful<Div>| el.h(px(26.)).gap(px(7.)).child(dot(light, 7.)).child(words(short, 12., p.sub));
        if !there {
            return content(div().id("engine").flex().flex_none().items_center()).into_any_element();
        }
        let el = content(quiet("engine", p)).px(px(5.)).mx(px(-5.)).child(icon("icons/chevron-down.svg", p.sub, 12.));
        self.opens(el, Menu::Engine(i), cx).into_any_element()
    }

    pub(super) fn engine_menu(&self, i: usize, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let mic = i == MIC;
        let health = &f.engine[mic as usize];
        let (light, _, full, more) = engine_state(health, f.setting_up, p);
        let again = match health {
            Health::Outdated => Some("Update"),
            Health::Broken(_) => Some("Set up again"),
            _ => None,
        };
        v_flex()
            .items_start()
            .gap(px(7.))
            .pt(px(6.))
            .pb(px(7.))
            .px(px(8.))
            .child(h_flex().gap(px(8.)).child(dot(light, 7.)).child(words(full, 12., p.ink).font_semibold()))
            .when(!more.is_empty(), |el| el.child(words(more, 12., p.sub)))
            .when_some(again, |el, name| el.child(self.set_up_button(i, name.into(), f, p, cx)))
            .child(
                Switch::small("Keep on when closed", f.config.studio.keep_engine)
                    .show("keep", p)
                    .on_click(Self::flip(cx, |s| s.keep_engine = !s.keep_engine)),
            )
            .child(self.remove_button(i, f, p, cx))
            .into_any_element()
    }

    /// The chosen device, or the one in use where none is chosen yet.
    fn engine_target<'a>(&self, i: usize, f: &'a Frame) -> Option<&'a Device> {
        let mic = i == MIC;
        let chosen = if mic { &f.config.studio.strips[MIC].source } else { &f.config.studio.headset.output };
        f.devices.iter().find(|d| d.id == *chosen).or_else(|| chosen.is_empty().then(|| likely(&f.devices, mic)).flatten())
    }

    fn set_up_button(&self, i: usize, name: String, f: &Frame, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let target = self.engine_target(i, f).map(|d| d.id.clone());
        filled(("engine-in", i), name, p.accent, p.on_accent, p).on_click(cx.listener(move |t, _, window, cx| {
            let Some(id) = target.clone() else { return };
            t.close_menu(window, cx);
            t.change(|c| {
                let s = &mut c.studio;
                if i != MIC {
                    s.choose_output(&id);
                    return;
                }
                // Discord then hears the microphone itself: nothing to send anywhere.
                s.strips[MIC].source = id.clone();
                s.strips[MIC].output.clear();
                s.voice.muted = false;
                s.voice.suppression |= !(s.voice.gate || s.voice.compress);
            });
            crate::setup::request(t.shared.clone(), id, true);
            cx.notify()
        }))
    }

    fn remove_button(&self, i: usize, f: &Frame, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let studio = &f.config.studio;
        let chosen = if i == MIC { studio.strips[MIC].source.clone() } else { studio.headset.output.clone() };
        let name = if i == MIC { "Remove from microphone" } else { "Remove output EQ" };
        small(("engine-out", i), name, p).on_click(cx.listener(move |t, _, window, cx| {
            t.close_menu(window, cx);
            crate::setup::request(t.shared.clone(), chosen.clone(), false);
            cx.notify()
        }))
    }

    /// What has to be said or done before the engine works on the output or the microphone, or why it did not.
    fn engine_card(&self, i: usize, f: &Frame, p: &Palette, cx: &Context<Self>) -> Option<Div> {
        let mic = i == MIC;
        let health = &f.engine[mic as usize];
        let what = if mic { "Set up the microphone" } else { "Set up output EQ" };
        let target = self.engine_target(i, f);
        let card = || floating(p).items_start().gap(px(9.)).py(px(13.)).px(px(15.));
        let title = |text: &'static str| words(text, 13., p.ink).font_semibold();
        let ready = || self.set_up_button(i, what.into(), f, p, cx);
        if f.setting_up {
            return Some(card().w_auto().child(
                h_flex()
                    .gap(px(11.))
                    .child(Spinner::new().color(p.accent))
                    .child(v_flex().child(title("Waiting for Windows")).child(words("The sound stops for a few seconds.", 12., p.sub))),
            ));
        }
        if let Some(e) = &f.setup_error {
            return Some(card().child(title("That did not work")).child(words(e.clone(), 12., p.danger)).child(
                h_flex().gap(px(8.)).when(*health == Health::Absent && target.is_some(), |el| el.child(ready())).child(
                    small("engine-ok", "Close", p).h(px(28.)).on_click(Self::on(cx, |t| t.shared.lock().setup_error = None)),
                ),
            ));
        }
        match (health, target) {
            (Health::Broken(why), _) => Some(card().child(title("Off")).child(words(format!("{why}."), 12., p.sub)).child(
                h_flex()
                    .gap(px(8.))
                    .child(self.set_up_button(i, "Set up again".into(), f, p, cx))
                    .child(self.remove_button(i, f, p, cx).h(px(28.))),
            )),
            (Health::Absent, Some(d)) => {
                let others = !mic && f.devices.iter().any(|o| !o.input && o.id != d.id && f.has_engine(&o.id));
                let text = format!(
                    "Set it up once for {}. {}Windows asks for permission, and the sound stops for a few seconds. \
                     An app that stays silent afterwards needs a restart.",
                    d.name,
                    if others { "Your other outputs keep their EQ. " } else { "" }
                );
                Some(card().child(title("Not set up yet")).child(words(text, 12., p.sub)).child(ready()))
            }
            (Health::Absent, None) => {
                let studio = &f.config.studio;
                let none = if mic { studio.strips[MIC].source.is_empty() } else { studio.headset.output.is_empty() };
                let text = match (none, mic) {
                    (false, _) => "Connect the device to set it up",
                    (_, true) => "Choose your microphone first",
                    _ => "Choose your output first",
                };
                Some(card().child(words(text, 12., p.sub)))
            }
            _ => None,
        }
    }

    /// What uninstalling does, asked in place.
    pub(super) fn uninstall_question(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let tile = || v_flex().relative().flex_none().items_start().gap(px(10.)).py(px(12.)).px(px(14.)).rounded(px(9.)).bg(p.tile);
        if f.setting_up {
            return tile().child(words("Waiting for Windows. RustyMix closes when it is done.", 12., p.sub)).into_any_element();
        }
        let missed = crate::uninstall::missed(&self.shared.lock());
        let program = std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_default();
        tile()
            .child(words(
                format!(
                    "This deletes the output EQ and microphone processing, your settings, saved EQs and profiles, and {program}. \
                     Every app gets its own output back, and every open one its own volume. If the output EQ or the microphone is set up, Windows asks \
                     for permission and the sound stops for a few seconds."
                ),
                12.,
                p.sub,
            ))
            .when(!missed.is_empty(), |el| {
                let more = if missed.len() > 6 { format!(" and {} more", missed.len() - 6) } else { String::new() };
                el.child(words(
                    format!(
                        "Not open now: {}{more}. Open them first, or Windows may keep the volume RustyMix gave them. \
                         You can also change it in Windows' Volume mixer later.",
                        missed.iter().take(6).cloned().collect::<Vec<_>>().join(", ")
                    ),
                    12.,
                    p.sub,
                ))
            })
            .when_some(f.setup_error.clone(), |el, e| el.child(words(e, 12., p.danger)))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        filled("uninstall-now", "Uninstall now", look::warning(), white(), p)
                            .on_click(Self::on(cx, |t| crate::uninstall::request(t.shared.clone()))),
                    )
                    .child(small("uninstall-not", "Cancel", p).h(px(28.)).on_click(Self::on(cx, |t| t.uninstalling = false))),
            )
            .with_animation("ask", entrance(0.8), |el, t| el.opacity(t))
            .into_any_element()
    }

    // ------------------------------------------------------------ the Microphone page

    pub(super) fn mic_page(&self, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let voice = &f.config.studio.voice;
        let mic = &f.config.studio.strips[MIC];
        let send = &mic.output;
        let engine = f.engine[1] != Health::Absent;
        let hint = if engine {
            "In Discord, choose this microphone as usual under Voice & Video and turn Discord’s own noise suppression off.".into()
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
        let level = if now.device.is_some() { "Windows mic level" } else { "Microphone volume" };
        let state = if mic.source.is_empty() {
            "Select a mic to begin".to_string()
        } else if voice.muted && !engine && !send.is_empty() {
            "Send muted".into()
        } else {
            f.status[MIC].clone()
        };
        let wave = h_flex()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .gap(px(3.))
            .px(px(3.))
            .when(now.muted, |el| el.opacity(0.4))
            .children((0..WAVE).map(|j| {
                // (the newest at the right)
                let v = (j + self.studio.peaks.len()).checked_sub(WAVE).and_then(|k| self.studio.peaks.get(k)).copied().unwrap_or(0.);
                div()
                    .flex_1()
                    .min_w(px(1.))
                    .h(relative(0.05 + 0.8 * v.sqrt().min(1.)))
                    .rounded(px(1.5))
                    .bg(if v > 0.001 { color } else { p.track })
            }));
        let small_box = |k: Knob| self.number_box(k, f, color, p, cx).flex_none().w(px(104.));
        type Set = fn(&mut crate::studio::Voice);
        let row = |id: &'static str, name: &'static str, on: bool, help: &'static str, set: Set| {
            h_flex()
                .flex_none()
                .h(px(59.))
                .gap(px(12.))
                .border_t_1()
                .border_color(p.line)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Switch { name, on, size: 13., bold: true, wide: Some(TOOL) }
                                .show(id, p)
                                .on_click(Self::flip(cx, move |s| set(&mut s.voice))),
                        )
                        .child(words(help, 12., p.sub)),
                )
        };
        let tool = |id: &'static str, name: &'static str, k: Knob, on: bool, help: &'static str, set: Set| {
            row(id, name, on, help, set).child(small_box(k).when(!on, |el| el.opacity(0.45)))
        };
        self.scrolling()
            .pb(px(10.))
            .child(
                h_flex()
                    .flex_none()
                    .h(px(48.))
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .child(self.device_button(MIC, true, "Input", 13., f, p, cx).font_semibold()),
                    )
                    .child(self.engine_status(MIC, f, p, cx))
                    .child(self.mic_eq_link(f, p, cx).max_w(px(150.))),
            )
            // (with a cable chosen the microphone goes through that instead)
            .when(send.is_empty() || engine || f.setting_up || f.setup_error.is_some(), |el| {
                el.children(self.engine_card(MIC, f, p, cx).map(|card| card.flex_none().w_full().mb(px(12.))))
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(px(64.))
                    .rounded(px(9.))
                    .overflow_hidden()
                    .bg(p.well)
                    .child(wave)
                    .when(!state.is_empty(), |el| el.child(words(state, 10.5, p.dim).absolute().left(px(8.)).top(px(4.)))),
            )
            .child(
                h_flex()
                    .flex_none()
                    .h(px(44.))
                    .gap(px(10.))
                    .child(words(level, 13., p.ink).flex_none().font_semibold())
                    .child(self.mic_mute("mute-input", &now, p, cx))
                    .child(slider(now.slider, level, Self::mic_level(&now, p), p))
                    .child(value(if now.muted { "Off".into() } else { format!("{:.0}", now.volume * 100.) }, 13., p)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(12.))
                    .pb(px(12.))
                    .child(
                        small("test-mic", if f.monitor { "Stop test" } else { "Test" }, p)
                            .w(px(92.))
                            .h(px(28.))
                            .when(f.monitor, |el| el.bg(p.tile))
                            .on_click(Self::on(cx, |t| {
                                let mut s = t.shared.lock();
                                s.monitor = !s.monitor;
                            })),
                    )
                    .child(
                        words(
                            if f.monitor {
                                "You hear yourself until you stop the test or this window closes."
                            } else {
                                "Plays your microphone on the Windows default output. Use headphones."
                            },
                            12.,
                            p.sub,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(small_box(Knob::Test)),
            )
            .child(tool(
                "suppression",
                "Noise cancellation",
                Knob::Suppression,
                voice.suppression,
                "Removes fans, keys and other steady noise.",
                |v| v.suppression = !v.suppression,
            ))
            .when(rustymix_sound::dsp::deep::works(), |el| {
                el.child(row(
                    "deep",
                    "DeepFilterNet",
                    voice.suppression && voice.deep,
                    "Stronger noise cancellation. Uses more of the processor.",
                    // (one of the two ways to cancel noise, so it brings that along)
                    |v| (v.suppression, v.deep) = (true, !(v.suppression && v.deep)),
                ))
            })
            .child(tool("echo", "Echo attenuation", Knob::Echo, voice.echo, "Softens the echo of your room.", |v| v.echo = !v.echo))
            .child(row("low-cut", "Low cut", voice.low_cut, "Removes deep rumble, like a bump on your desk.", |v| v.low_cut = !v.low_cut))
            .child(tool("gate", "Noise gate", Knob::Threshold, voice.gate, "Opens for a voice louder than this, not for keys.", |v| v.gate = !v.gate))
            .child(tool("auto-gain", "Smart gain control", Knob::Target, voice.auto_gain, "Keeps your voice equally loud, near or far.", |v| {
                v.auto_gain = !v.auto_gain
            }))
            .child(tool("compress", "Compressor", Knob::Ratio, voice.compress, "Evens out quiet and loud speech.", |v| {
                v.compress = !v.compress
            }))
            .child(
                v_flex()
                    .flex_none()
                    .pt(px(8.))
                    .gap(px(6.))
                    .border_t_1()
                    .border_color(p.line)
                    // Without the engine a virtual cable can carry the microphone.
                    .when(!engine, |el| {
                        el.child(
                            h_flex()
                                .gap(px(10.))
                                .child(words("Send to", 12., p.ink).flex_none().font_semibold())
                                .child(self.device_button(MIC, false, "Send to", 12., f, p, cx)),
                        )
                        .when(!send.is_empty(), |el| {
                            el.child(
                                h_flex()
                                    .gap(px(12.))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .items_start()
                                            .child(
                                                Switch::new("Mute send", voice.muted)
                                                    .wide(TOOL)
                                                    .show("mute-send", p)
                                                    .on_click(Self::flip(cx, |s| s.voice.muted = !s.voice.muted)),
                                            )
                                            .when(cabled, |el| {
                                                el.child(
                                                    Switch::new("Always stream", voice.always_stream)
                                                        .wide(TOOL)
                                                        .show("always-stream", p)
                                                        .on_click(Self::flip(cx, |s| s.voice.always_stream = !s.voice.always_stream)),
                                                )
                                            }),
                                    )
                                    .child(small_box(Knob::Send)),
                            )
                            .when(cabled, |el| {
                                el.child(words(
                                    if voice.always_stream {
                                        "Your mic stays active even without listeners, including in the tray."
                                    } else {
                                        "Your mic stays off until an app records from the virtual one."
                                    },
                                    12.,
                                    p.sub,
                                ))
                            })
                        })
                    })
                    .child(words(hint, 12., p.sub)),
            )
    }

    // ------------------------------------------------------------ the Profiles page

    pub(super) fn profiles_page(&self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let i = self.studio.channel;
        let tab = self.studio.tab;
        let query = self.studio.query.read(cx).value().to_lowercase();
        let query = query.trim();
        let s = &f.config.studio;
        let list = self.scrolling().h_auto().flex_1().min_h_0().px(px(14.)).pb(px(8.));
        let list = if tab == ONLINE {
            self.online(list, i, query, f, p, cx)
        } else if tab == GAMES {
            self.games_list(list, query, f, p, cx)
        } else {
            let rows: Vec<_> = profiles::builtins()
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
                .map(|(j, eq)| {
                    let name = eq.name.clone();
                    self.profile_row(j, i, name, String::new(), eq, f, p, cx)
                })
                .collect();
            let none = match tab {
                2 if query.is_empty() => "The star on a profile puts it here",
                3 if query.is_empty() => "What you save or download is kept here",
                _ => "No matching profiles",
            };
            list.children(self.paste_card(p, window, cx)).when(rows.is_empty(), |el| el.child(nothing(none, p))).children(rows).when(tab == 0 && !query.is_empty(), |el| {
                el.child(words("Headphone corrections are under Online.", 12., p.sub).py(px(10.)).text_center())
            })
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(48.))
                    .px(px(SIDE))
                    .gap(px(14.))
                    .child(self.channel_tabs(p, cx))
                    .child(field(&self.studio.query, "Search profiles or headphones", true, p, window, cx).flex_1()),
            )
            .child(h_flex().flex_none().h(px(36.)).items_start().px(px(SIDE)).gap(px(6.)).children(
                LISTS.into_iter().enumerate().map(|(j, label)| {
                    chip(label, label, tab == j, p).on_click(Self::on(cx, move |t| {
                        t.studio.tab = j;
                        t.studio.offset = 0;
                        t.scroll.set_offset(Default::default());
                        // The list of headphones, the first time it is looked at.
                        if j == ONLINE && t.shared.lock().catalog.entries.is_empty() {
                            profiles::download(t.shared.clone(), None)
                        }
                    }))
                }),
            ).child(div().flex_1()).child(
                quiet("paste", p)
                    .aria_label("Paste an EQ")
                    .h(px(26.))
                    .pl(px(8.))
                    .pr(px(10.))
                    .gap(px(6.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(p.border)
                    .child(icon("icons/clipboard.svg", p.sub, 13.))
                    .child(words("Paste", 12., p.ink))
                    .on_click(cx.listener(|t, _, window, cx| t.paste(window, cx))),
            ))
            .child(list)
            .when(tab == GAMES, |el| {
                el.child(
                    h_flex()
                        .flex_none()
                        .h(px(52.))
                        .px(px(SIDE))
                        .justify_between()
                        .border_t_1()
                        .border_color(p.line)
                        .child(words("Add a game", 12., p.sub))
                        .child(self.dropdown("Add a game", "Choose a program", Menu::AddGame, 12., p, cx)),
                )
            })
    }

    // ------------------------------------------------------------ an EQ out of copied text

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        if matches!(self.studio.tab, ONLINE | GAMES) {
            self.studio.tab = 0;
        }
        self.scroll.set_offset(Default::default());
        self.studio.pastes += 1;
        match paste::read(&text) {
            Some(Pasted::Eq(found)) => self.pasted(found, window, cx),
            None => self.studio.paste = Some(Paste::Nothing("")),
            Some(Pasted::Link(address)) => {
                self.studio.paste = Some(Paste::Waiting);
                let turn = self.studio.pastes;
                cx.spawn_in(window, async move |this, cx| {
                    let answer = cx.background_executor().spawn(async move { profiles::shared_from_sonar(&address) }).await;
                    let _ = this.update_in(cx, |t, window, cx| {
                        if t.studio.pastes != turn {
                            return;
                        }
                        match answer {
                            Ok(found) => t.pasted(found.into(), window, cx),
                            Err(why) => t.studio.paste = Some(Paste::Nothing(why)),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn pasted(&mut self, found: Box<Found>, window: &mut Window, cx: &mut Context<Self>) {
        let name = if found.eq.name.is_empty() { "Pasted EQ".to_string() } else { found.eq.name.clone() };
        self.studio.paste_name.update(cx, |s, cx| s.set_value(name, window, cx));
        self.studio.paste = Some(Paste::Found(found));
    }

    fn save_paste(&mut self, apply: bool, cx: &mut Context<Self>) {
        let name = paste::name(&self.studio.paste_name.read(cx).value());
        let Some(Paste::Found(found)) = self.studio.paste.take() else { return };
        let i = self.studio.channel;
        self.change(|c| {
            let name = free_name(&c.studio, if name.is_empty() { "Pasted EQ" } else { &name });
            let eq = Equalizer { name: name.clone(), ..found.eq };
            c.studio.library.insert(name, eq.clone());
            if apply {
                let strip = c.studio.strip_mut(i);
                (strip.eq, strip.bypass) = (eq, false);
            }
        });
        if apply {
            self.open(Page::Equalizer);
        } else {
            self.studio.tab = 3;
        }
    }

    fn paste_card(&self, p: &Palette, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let color = p.color(tone(self.studio.channel));
        let close = |t: &mut Self| {
            t.studio.paste = None;
            t.studio.pastes += 1;
        };
        let title = |text: &'static str| words(text, 13., p.ink).font_semibold().flex_1().min_w_0();
        let card = v_flex().flex_none().mx(px(8.)).mb(px(8.)).px(px(13.)).py(px(11.)).gap(px(10.)).rounded(px(9.)).border_1().border_color(p.border).bg(p.tile);
        let shut = || picture("close-paste", "icons/x.svg", "Close", p.sub, p).on_click(Self::on(cx, close));
        Some(match self.studio.paste.as_ref()? {
            Paste::Waiting => card.child(h_flex().h(px(28.)).gap(px(9.)).child(Spinner::new()).child(title("Opening the Sonar link…")).child(shut())),
            Paste::Nothing(why) => card.gap(px(4.)).child(h_flex().child(title(if why.is_empty() { "No EQ found in what you copied" } else { why })).child(shut())).when(
                why.is_empty(),
                |el| {
                    el.child(words("Copy one of these, then click Paste again:", 12., p.sub)).children(
                        ["a Sonar share link", "text from AutoEq or Equalizer APO", "ten numbers, such as 3 4 2 -1 -2 1 2 1 4 0"]
                            .map(|t| words(t, 12., p.sub)),
                    )
                },
            ),
            Paste::Found(found) => card
                .child(h_flex().gap(px(8.)).child(title(found.from)).child(words(found.note.clone(), 12., p.sub).flex_none()))
                .child(div().h(px(84.)).rounded(px(7.)).overflow_hidden().bg(p.well).child(line(&found.eq, color, p).size_full()))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(field(&self.studio.paste_name, "Name", false, p, window, cx).flex_1().min_w_0())
                        .child(quiet("cancel-paste", p).h(px(26.)).px(px(9.)).child(words("Cancel", 12., p.sub)).on_click(Self::on(cx, close)))
                        .child(small("save-paste", "Save", p).on_click(cx.listener(|t, _, _, cx| {
                            t.save_paste(false, cx);
                            cx.notify()
                        })))
                        .child(filled("use-paste", "Save and use", p.accent, p.on_accent, p).h(px(26.)).on_click(cx.listener(|t, _, _, cx| {
                            t.save_paste(true, cx);
                            cx.notify()
                        }))),
                ),
        }
        .into_any_element())
    }

    // ------------------------------------------------------------ games

    /// Over the graph, while a game with a profile is played.
    fn game_line(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let game = f.game.clone().filter(|g| f.config.games.contains_key(g))?;
        let name = f.config.name_of(&game);
        let plays = f.config.playing.as_ref().is_some_and(|p| p.game == game);
        let changed = plays && f.config.game_changed();
        let line = h_flex()
            .flex_none()
            .h(px(GAME))
            .mb(px(4.))
            .pl(px(10.))
            .pr(px(6.))
            .gap(px(10.))
            .rounded(px(8.))
            .bg(p.tile)
            .child(portrait(f.icons.get(&game), &game, &name, 20., p))
            .child(cut(if changed { format!("Keep this for {name}?") } else { format!("{name} is in front") }).text_size(px(12.5)).flex_1());
        Some(
            if changed {
                let (undo, keep) = (game.clone(), game);
                line.child(small("undo", "Undo", p).on_click(Self::on(cx, move |t| {
                    t.change(|c| {
                        if let Some(eq) = c.games.get(&undo) {
                            c.studio.headset.eq = eq.clone()
                        }
                    })
                })))
                .child(filled("keep", "Keep", p.accent, p.on_accent, p).h(px(26.)).on_click(Self::on(cx, move |t| {
                    t.change(|c| {
                        let eq = c.studio.headset.eq.clone();
                        c.set_game(&keep, Some(eq))
                    })
                })))
            } else {
                line.child(
                    quiet("own-eq", p)
                        .h(px(26.))
                        .px(px(9.))
                        .child(words(if plays { "Back to my own" } else { "Use its profile" }, 12., p.sub))
                        .on_click(Self::on(cx, move |t| {
                            let mut s = t.shared.lock();
                            s.own_eq = plays.then(|| game.clone());
                            s.follow_game();
                        })),
                )
            }
            .into_any_element(),
        )
    }

    fn games_list(&self, list: Stateful<Div>, query: &str, f: &Frame, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        // (so that the programs are known by the time the menu opens)
        self.shared.lock().list_programs = true;
        let color = p.color(Tone::Out);
        let mut games: Vec<_> = f.config.games.iter().map(|(key, eq)| (f.config.name_of(key), key, eq)).collect();
        games.retain(|g| g.0.to_lowercase().contains(query));
        games.sort_by_cached_key(|g| g.0.to_lowercase());
        let over = p.hover;
        list.children(games.into_iter().map(|(name, key, eq)| {
            let now = f.game.as_ref() == Some(key);
            let off = key.clone();
            h_flex()
                .flex_none()
                .h(px(54.))
                .px(px(8.))
                .gap(px(12.))
                .rounded(px(8.))
                .hover(move |s| s.bg(over))
                .child(portrait(f.icons.get(key), key, &name, 28., p))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(cut(name.clone()))
                        .when(now, |el| el.child(words("in front now", 11., color))),
                )
                .child(spark(eq, color, p))
                .child(
                    div().flex().flex_none().w(px(116.)).child(
                        self.dropdown(&format!("Profile of {name}"), eq.name.clone(), Menu::Game(key.clone()), 12., p, cx).w_full().justify_between(),
                    ),
                )
                .child(
                    picture(SharedString::from(format!("remove-{key}")), "icons/x.svg", format!("Remove {name}"), p.sub, p)
                        .on_click(Self::on(cx, move |t| t.change(|c| c.set_game(&off, None)))),
                )
        }))
        .child(
            v_flex()
                .px(px(8.))
                .pt(px(12.))
                .child(words("A game's profile plays while the game is in front.", 12., p.sub))
                .child(words("Your own comes back afterwards.", 12., p.sub)),
        )
    }

    /// The profiles, to choose one for a game.
    pub(super) fn game_menu(&self, key: &AppKey, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let now = f.config.games.get(key);
        let all = profiles::builtins().into_iter().chain(f.config.studio.library.values().cloned());
        let rows = all.enumerate().map(|(j, eq)| {
            let (on, key, name) = (now == Some(&eq), key.clone(), eq.name.clone());
            self.item(j, on, p, cx, move |t, _, _| t.change(|c| c.set_game(&key, Some(eq.clone())))).child(cut(name).flex_1()).when(on, |el| el.pr(px(28.)))
        });
        v_flex().id("choices").max_h(px(270.)).overflow_y_scroll().children(rows).into_any_element()
    }

    /// The programs that could be a game: those with a window, then those of the Game group that were seen before.
    pub(super) fn add_game_menu(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let c = &f.config;
        let mut all: Vec<_> = f.open_programs.iter().filter(|a| !c.games.contains_key(&a.0)).cloned().collect();
        let mut before: Vec<_> = c
            .programs
            .iter()
            .filter(|(key, _)| c.category_of(key) == Category::Game && !c.games.contains_key(*key) && !all.iter().any(|a| a.0 == **key))
            .map(|(key, program)| (key.clone(), program.clone()))
            .collect();
        before.sort_by_cached_key(|a| c.name_of(&a.0).to_lowercase());
        all.append(&mut before);
        let empty = all.is_empty();
        v_flex()
            .child(v_flex().id("choices").max_h(px(270.)).overflow_y_scroll().children(all.into_iter().enumerate().map(|(j, (key, program))| {
                let name = if program.name.is_empty() { c.name_of(&key) } else { program.name.clone() };
                let face = portrait(f.icons.get(&key), &key, &name, 17., p);
                self.item(j, false, p, cx, move |t, _, _| {
                    t.change(|c| {
                        // (it starts with the EQ there is, so nothing changes until another is chosen)
                        let own = c.playing.as_ref().map_or(&c.studio.headset.eq, |p| &p.own).clone();
                        if !program.name.is_empty() {
                            c.programs.insert(key.clone(), program.clone());
                        }
                        c.set_game(&key, Some(own));
                    })
                })
                .child(face)
                .child(cut(name).flex_1())
            })))
            .child(
                words(if empty { "Start the game first, then it is listed here." } else { "Not listed? Start the game first." }, 11.5, p.sub)
                    .px(px(8.))
                    .py(px(6.)),
            )
            .into_any_element()
    }

    /// Whether `eq` is what channel `i` plays now.
    fn in_use(s: &Studio, i: usize, eq: &Equalizer) -> bool {
        s.strip(i).eq == *eq && !s.strip(i).bypass
    }

    fn row(p: &Palette) -> Div {
        let over = p.hover;
        h_flex().flex_none().h(px(47.)).px(px(8.)).gap(px(12.)).rounded(px(8.)).hover(move |s| s.bg(over))
    }

    fn named(name: String, by: String, p: &Palette) -> Div {
        h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .child(cut(name))
            .when(!by.is_empty(), |el| el.child(words(by, 11.5, p.dim).flex_none()))
    }

    #[allow(clippy::too_many_arguments)]
    fn profile_row(&self, j: usize, i: usize, name: String, by: String, eq: Equalizer, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let color = p.color(tone(i));
        let key = eq.name.clone();
        let favorite = f.config.studio.favorites.contains(&key);
        let (star, ink) = if favorite { ("icons/star-fill.svg", p.accent) } else { ("icons/star.svg", p.dim) };
        let used = Self::in_use(&f.config.studio, i, &eq);
        Self::row(p)
            .child(spark(&eq, color, p))
            .child(Self::named(name, by, p))
            .child(
                picture(("favorite", j), star, format!("Favorite: {key}"), ink, p)
                    .aria_toggled(if favorite { Toggled::True } else { Toggled::False })
                    .on_click(Self::flip(cx, move |s| {
                        if !s.favorites.remove(&key) {
                            s.favorites.insert(key.clone());
                        }
                    })),
            )
            .child(
                quiet(("apply", j), p)
                    .aria_label(format!("{} {} for the {}", if used { "In use:" } else { "Apply" }, eq.name, NAMES[i].to_lowercase()))
                    .justify_center()
                    .min_w(px(62.))
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if used { transparent_black() } else { p.border })
                    .when(used, |el| el.bg(p.tile))
                    .child(if used { words("In use", 12., color) } else { words("Apply", 12., p.ink) })
                    .on_click(Self::on(cx, move |t| {
                        t.change(|c| {
                            let strip = c.studio.strip_mut(i);
                            strip.eq = eq.clone();
                            strip.bypass = false
                        });
                        t.open(Page::Equalizer);
                    })),
            )
            .into_any_element()
    }

    /// Ready-made corrections for headphones, from AutoEq.
    #[allow(clippy::too_many_arguments)]
    fn online(&self, list: Stateful<Div>, i: usize, query: &str, f: &Frame, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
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
        let message = if message.is_empty() { "Headphone corrections from AutoEq. Downloads are saved on this PC.".to_string() } else { message };
        let turn = |id: &'static str, path: &'static str, name: &'static str, to: Option<usize>| {
            picture(id, path, name, if to.is_some() { p.sub } else { p.track }, p).on_click(Self::on(cx, move |t| {
                if let Some(to) = to {
                    t.studio.offset = to;
                    t.scroll.set_offset(Default::default());
                }
            }))
        };
        list.child(
            h_flex()
                .flex_none()
                .min_h(px(38.))
                .px(px(8.))
                .gap(px(8.))
                .child(words(message, 12., p.sub).flex_1().min_w_0())
                .when(!busy && !loaded, |el| {
                    el.child(
                        filled("fetch", "Load the list", p.accent, p.on_accent, p)
                            .on_click(Self::on(cx, |t| profiles::download(t.shared.clone(), None))),
                    )
                })
                .when(total > PAGE, |el| {
                    el.child(words(format!("{}–{} of {total}", offset + 1, (offset + PAGE).min(total)), 12., p.sub).flex_none())
                        .child(turn("previous", "icons/chevron-left.svg", "Previous", offset.checked_sub(PAGE)))
                        .child(turn("next", "icons/chevron-right.svg", "Next", Some(offset + PAGE).filter(|o| *o < total)))
                }),
        )
        .children(entries.into_iter().enumerate().map(|(j, e)| {
            let (name, by) = e.name.split_once(" · ").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((e.name.clone(), String::new()));
            match s.library.get(&format!("AutoEq · {}", e.name)).cloned() {
                Some(eq) => self.profile_row(j, i, name, by, eq, f, p, cx),
                None => Self::row(p)
                    .child(Self::named(name, by, p))
                    .child(
                        small(("get", j), "Download", p)
                            .on_click(Self::on(cx, move |t| profiles::download(t.shared.clone(), Some(e.clone())))),
                    )
                    .into_any_element(),
            }
        }))
        .when(empty && loaded, |el| el.child(nothing("No matching headphones", p)))
    }
}

const KINDS: [(Filter, &str); 3] = [(Filter::Peak, "Peak"), (Filter::LowShelf, "Low shelf"), (Filter::HighShelf, "High shelf")];

#[cfg(test)]
mod tests {
    use super::{HEADSET, Knob, MIC, Studio, along};

    #[test]
    fn each_number_box_changes_its_own_setting_and_no_other() {
        use Knob::*;
        let all = [Frequency, Gain, Q, Preamp, Width, Boost, Send, Suppression, Echo, Threshold, Target, Ratio, Test];
        for channel in [HEADSET, MIC] {
            let before = Studio::default();
            for k in all {
                let mut s = before.clone();
                let (scale, now) = (k.scale(), k.get(&s, channel, 3));
                assert!((scale.least..=scale.most).contains(&now), "{k:?} starts at {now}");
                let v = scale.next(now, now < scale.most);
                k.set(&mut s, channel, 3, v);
                for other in all {
                    let want = if other == k { v } else { other.get(&before, channel, 3) };
                    assert!((other.get(&s, channel, 3) - want).abs() < 0.001, "{k:?} changed {other:?}");
                }
            }
        }
    }

    #[test]
    fn each_band_stands_in_the_middle_of_its_own_column() {
        for (i, hz) in rustymix_sound::HZ.into_iter().enumerate() {
            // (within a twentieth of its width: 125 is not quite 4 × 32)
            assert!((along(hz) * 10. - (i as f32 + 0.5)).abs() < 0.05, "{hz} Hz at {}", along(hz));
        }
        assert_eq!((along(1.), along(40000.)), (0., 1.));
    }
}
