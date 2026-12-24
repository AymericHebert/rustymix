use super::*;
use crate::studio::{DEFAULT, Equalizer, Filter, MIC, NAMES, Studio, VIRTUAL_MIC, cable, cable_end, mic_pair};
use crate::{dsp::Coeff, profiles};

pub(super) struct StudioUi {
    channel: usize,
    band: usize,
    pub(super) picker: Option<(usize, bool)>,
    sliders: Vec<Entity<SliderState>>,
    hardware: Entity<SliderState>,
    peaks: std::collections::VecDeque<f32>,
    graph_bounds: MeasuredBounds,
    editing: bool,
    query: Entity<InputState>,
    tab: usize,
    offset: usize,
}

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
    let t = &s.strips[i];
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
        let initial = values(s, 0, 0);
        let sliders = PARAMS
            .iter()
            .enumerate()
            .map(|(k, &(_, lo, hi, step, _))| {
                let slider = cx.new(|_| SliderState::new().min(lo).max(hi).step(step).default_value(initial[k]));
                subs.push(cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                    let value = slider_value(event);
                    let i = this.studio.channel;
                    let b = this.studio.band;
                    this.change(|cfg| {
                        let s = &mut cfg.studio;
                        let t = &mut s.strips[i];
                        if (2..=5).contains(&k) {
                            t.eq.name = "Custom".into()
                        }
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
            channel: 0,
            band: 0,
            picker: None,
            sliders,
            query,
            tab: 0,
            offset: 0,
            hardware,
            peaks: Default::default(),
            graph_bounds: Default::default(),
            editing: false,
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
        if self.peaks.len() == 100 {
            self.peaks.pop_front();
        }
        self.peaks.push_back(peak);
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
}
fn accent(i: usize, p: &Palette) -> Hsla {
    if i == MIC { look::hex(if p.dark { 0xff83ab } else { 0xbb2457 }) } else { p.category(Category::ALL[i]) }
}
fn button(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    active: bool,
    p: &Palette,
    cx: &Context<MixerWindow>,
    action: impl Fn(&mut MixerWindow) + 'static,
) -> AnyElement {
    let hover = p.hover;
    div()
        .id(id.into())
        .px_2()
        .py_1p5()
        .rounded(px(6.))
        .cursor_pointer()
        .text_xs()
        .min_w_0()
        .bg(if active { p.accent } else { p.card_bg })
        .text_color(if active { p.accent_text } else { p.text })
        .when(!active, |el| el.hover(move |s| s.bg(hover)))
        .child(div().truncate().child(text.into()))
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this);
            cx.notify()
        }))
        .into_any_element()
}
fn toggle(
    label: &'static str,
    on: bool,
    cx: &Context<MixerWindow>,
    set: impl Fn(&mut Studio, bool) + 'static,
) -> impl IntoElement {
    Switch::new(label).small().checked(on).label(label).on_click(cx.listener(move |this, on: &bool, _, cx| {
        this.change(|cfg| set(&mut cfg.studio, *on));
        cx.notify()
    }))
}
impl MixerWindow {
    fn param(&self, k: usize, f: &Frame, color: Hsla) -> impl IntoElement {
        let (label, _, _, step, unit) = PARAMS[k];
        let v = values(&f.config.studio, self.studio.channel, self.studio.band)[k];
        let precision = if k == 4 {
            2
        } else if step < 1. {
            1
        } else {
            0
        };
        v_flex()
            .flex_1()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .text_xs()
                    .child(label)
                    .child(div().text_color(color).child(format!("{v:.precision$}{unit}"))),
            )
            .child(Slider::new(&self.studio.sliders[k]).accessibility_label(label).bg(color).text_color(white()))
    }
    pub(super) fn device_button(&self, i: usize, source: bool, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let strip = &f.config.studio.strips[i];
        let id = if source { &strip.source } else { &strip.output };
        let name = if id == VIRTUAL_MIC {
            "RustyMix Microphone"
        } else if id == DEFAULT {
            "Windows default"
        } else if id.is_empty() {
            match (i == MIC, source) {
                (true, true) => "Select mic",
                (true, false) => "Send off",
                (false, true) => "Off",
                _ => "App device",
            }
        } else {
            f.devices.iter().find(|d| d.id == *id).map_or("Disconnected", |d| d.name.as_str())
        };
        let hover = p.hover;
        h_flex()
            .id(SharedString::from(format!("device-{i}-{source}")))
            .w_full()
            .min_w_0()
            .h(px(32.))
            .gap_1()
            .px_2()
            .rounded(px(6.))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(div().flex_1().truncate().text_xs().child(name.to_string()))
            .child(icon("icons/chevron-down.svg", p.text_secondary).xsmall())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.studio.picker = Some((i, source));
                cx.notify()
            }))
            .into_any_element()
    }
    pub(super) fn devices_page(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let (i, source) = self.studio.picker.unwrap();
        let input = i == MIC && source;
        let (title, hint) = match (i == MIC, source) {
            (true, true) => {
                ("Microphone input", "Choose your physical microphone. Processing starts during a test or an active send.")
            }
            (true, false) => (
                "Processed mic output",
                "Select the playback end of a virtual cable, such as VB-CABLE. Never select speakers.",
            ),
            (false, true) => (
                "Effects bus",
                "The EQ works with this Off. A silent virtual playback device here keeps apps at full level for programs that capture one app's sound.",
            ),
            _ => (
                "Playback device",
                "Apps using a fixed device may need to switch to Default or restart. System sounds stay on Windows’ output.",
            ),
        };
        let strip = &f.config.studio.strips[i];
        let current = if source { &strip.source } else { &strip.output };
        let mut choices =
            vec![(String::new(), if i == MIC || source { "Off".to_string() } else { "Keep app device".to_string() })];
        if !source && i != MIC {
            choices.push((DEFAULT.into(), "Windows default".into()))
        }
        if i == MIC && !source && mic_pair(&f.devices).is_ok() {
            choices.push((VIRTUAL_MIC.into(), "RustyMix Microphone · for Discord and OBS".into()))
        }
        for d in &f.devices {
            if d.native || d.input != input || (!input && (source || i == MIC) && d.default) {
                continue;
            }
            choices.push((d.id.clone(), d.name.clone()))
        }
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(button("cancel-device", "Back", false, p, cx, |t| t.studio.picker = None))
                    .child(div().text_xl().font_semibold().child(format!("{} · {title}", NAMES[i]))),
            )
            .child(div().text_sm().text_color(p.text_secondary).child(hint))
            .children(choices.into_iter().enumerate().map(|(j, (id, name))| {
                button(format!("endpoint-{j}"), name, id == *current, p, cx, move |t| {
                    t.change(|c| {
                        let strip = &mut c.studio.strips[i];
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
                })
            }))
    }
    pub(super) fn profile_button(&self, i: usize, f: &Frame, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let tint = accent(i, p);
        let eq = &f.config.studio.strips[i].eq;
        h_flex()
            .id(("edit-profile", i))
            .gap_1()
            .cursor_pointer()
            .text_color(tint)
            .child(icon("icons/audio-lines.svg", tint).xsmall())
            .child(div().text_xs().flex_1().truncate().child(eq.name.clone()))
            .child(icon("icons/chevron-right.svg", tint).xsmall())
            .on_click(cx.listener(move |t, _, _, cx| {
                t.studio.channel = i;
                t.page = Page::Equalizer;
                cx.notify()
            }))
            .into_any_element()
    }
    pub(super) fn master_strip(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let on = f.config.studio.muted;
        tile(p)
            .w(relative(0.33))
            .px_3()
            .flex()
            .gap_3()
            .items_center()
            .child(button("master-toggle", if on { "Unmute" } else { "Mute" }, on, p, cx, |t| {
                t.change(|c| c.studio.muted = !c.studio.muted)
            }))
            .child(self.param(0, f, p.accent))
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fader(
        &self,
        slider: &Entity<SliderState>,
        name: &'static str,
        color: Hsla,
        value: f32,
        muted: bool,
        peak: f32,
        note: String,
        p: &Palette,
    ) -> impl IntoElement {
        let meter = if muted { 0. } else { peak.sqrt().clamp(0., 1.) };
        v_flex()
            .items_center()
            .gap_1()
            .child(div().text_2xl().font_semibold().child(if muted {
                "Muted".to_string()
            } else {
                format!("{:.0}%", value * 100.)
            }))
            .child(div().text_xs().text_color(p.text_secondary).h(px(18.)).max_w_full().truncate().child(note))
            .child(
                h_flex()
                    .gap_4()
                    .h(px(148.))
                    .my_2()
                    .justify_center()
                    .child(v_flex().h_full().items_end().justify_between().children(
                        (0..21).map(|j| div().w(px(if j % 5 == 0 { 12. } else { 5. })).h(px(1.)).bg(p.text_tertiary)),
                    ))
                    .child(
                        Slider::new(slider)
                            .vertical()
                            .h_full()
                            .flex_none()
                            .w(px(24.))
                            .bg(color)
                            .text_color(white())
                            .accessibility_label(format!("{name} volume")),
                    )
                    .child(
                        v_flex().h_full().justify_between().children((0..25).rev().map(|j| {
                            div().w(px(9.)).h(px(4.)).bg(if (j as f32) < meter * 25. { color } else { p.track() })
                        })),
                    ),
            )
    }
    pub(super) fn mic_strip(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let v = &f.config.studio.voice;
        let color = accent(MIC, p);
        let mic = &f.config.studio.strips[MIC];
        let hardware = f.hardware.as_ref().filter(|h| mic.output.is_empty() && !f.monitor && h.0 == mic.source);
        let command = hardware.map(|(id, _, muted, _)| (id.clone(), !*muted));
        let (slider, value, muted, peak, note) = match hardware {
            Some((_, level, muted, peak)) => (&self.studio.hardware, *level, *muted, *peak, "Windows mic".to_string()),
            None => (
                &self.studio.sliders[1],
                v.volume,
                v.muted,
                f.mic_peak,
                if f.status[MIC].is_empty() { "Mic send".to_string() } else { f.status[MIC].clone() },
            ),
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .p(px(10.))
            .gap_3()
            .bg(p.tile_bg)
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .shadow(rim(p))
            .child(
                h_flex()
                    .gap_2()
                    .h(px(32.))
                    .child(icon("icons/mic.svg", color))
                    .child(div().flex_1().font_semibold().child("Mic"))
                    .child(button("mic-toggle", if muted { "Unmute" } else { "Mute" }, muted, p, cx, move |t| {
                        if let Some((id, on)) = &command {
                            t.shared.lock().mic_request = Some((id.clone(), crate::shared::MicChange::Mute(*on)));
                        } else {
                            t.change(|c| c.studio.voice.muted = !c.studio.voice.muted)
                        }
                    })),
            )
            .child(self.device_button(MIC, true, f, p, cx))
            .child(self.profile_button(MIC, f, p, cx))
            .child(self.fader(
                slider,
                if hardware.is_some() { "Windows mic" } else { "Mic send" },
                color,
                value,
                muted,
                peak,
                note,
                p,
            ))
            .child(div().h(px(1.)).bg(p.border).mt_1())
            .child(toggle("Suppression", v.suppression, cx, |s, on| s.voice.suppression = on))
            .child(toggle("Noise gate", v.gate, cx, |s, on| s.voice.gate = on))
            .child(button("mic-settings", "Mic settings", false, p, cx, |t| t.page = Page::Microphone))
    }
}

fn graph(eq: &Equalizer, color: Hsla, p: &Palette) -> impl IntoElement {
    let coeff = eq.bands.map(Coeff::new);
    let preamp = eq.preamp;
    let grid = p.border;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let loc =
                |x: f32, y: f32| point(bounds.origin.x + bounds.size.width * x, bounds.origin.y + bounds.size.height * y);
            let mut axes = PathBuilder::stroke(px(1.));
            for j in 0..=10 {
                let x = j as f32 / 10.;
                axes.move_to(loc(x, 0.));
                axes.line_to(loc(x, 1.));
            }
            for j in 0..=4 {
                let y = j as f32 / 4.;
                axes.move_to(loc(0., y));
                axes.line_to(loc(1., y));
            }
            if let Ok(path) = axes.build() {
                window.paint_path(path, grid)
            }
            let mut line = PathBuilder::stroke(px(2.));
            for j in 0..=240 {
                let x = j as f32 / 240.;
                let hz = 20. * 1000f32.powf(x);
                let db = preamp + coeff.iter().map(|c| c.response(hz)).sum::<f32>();
                let pt = loc(x, (0.5 - db / 48.).clamp(0., 1.));
                if j == 0 { line.move_to(pt) } else { line.line_to(pt) }
            }
            if let Ok(path) = line.build() {
                window.paint_path(path, color)
            }
        },
    )
    .size_full()
}
impl MixerWindow {
    fn channel_tabs(&self, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        h_flex().gap_1().children(NAMES.iter().enumerate().map(|(i, name)| {
            button(format!("choose-{i}"), *name, self.studio.channel == i, p, cx, move |t| t.studio.channel = i)
        }))
    }
    fn interactive_graph(&self, eq: &Equalizer, tint: Hsla, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let bounds = self.studio.graph_bounds.clone();
        div()
            .flex_1()
            .h_full()
            .relative()
            .child(measure(bounds))
            .child(graph(eq, tint, p))
            .children(eq.bands.iter().enumerate().map(|(b, band)| {
                let x = (band.hz.clamp(20., 20000.) / 20.).log10() / 3.;
                let y = (0.5 - band.db / 48.).clamp(0., 1.);
                let active = self.studio.band == b;
                div()
                    .id(("eq-node", b))
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .ml(px(-6.))
                    .mt(px(-6.))
                    .size(px(12.))
                    .rounded_full()
                    .border_2()
                    .border_color(tint)
                    .bg(if active { tint } else { p.tile_bg })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |t, _, _, cx| {
                            t.studio.band = b;
                            t.studio.editing = true;
                            cx.notify()
                        }),
                    )
            }))
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, cx| {
                if !t.studio.editing || !e.dragging() {
                    return;
                }
                let rect = t.studio.graph_bounds.get();
                let x = ((e.position.x - rect.origin.x) / rect.size.width).clamp(0., 1.);
                let y = ((e.position.y - rect.origin.y) / rect.size.height).clamp(0., 1.);
                t.change(|c| {
                    let eq = &mut c.studio.strips[t.studio.channel].eq;
                    eq.name = "Custom".into();
                    let band = &mut eq.bands[t.studio.band];
                    band.hz = (20. * 1000f32.powf(x)).round();
                    band.db = ((0.5 - y) * 480.).round() / 10.;
                });
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|t, _, _, _| t.studio.editing = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|t, _, _, _| t.studio.editing = false))
    }
    pub(super) fn eq_page(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let i = self.studio.channel;
        let b = self.studio.band;
        let strip = &f.config.studio.strips[i];
        let eq = &strip.eq;
        let tint = accent(i, p);
        let status = if !f.status[i].is_empty() {
            f.status[i].clone()
        } else if i == MIC {
            "Set up the mic send to hear effects".into()
        } else {
            "Flat · apps play directly".into()
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().text_xl().font_semibold().child("Equalizer"))
                    .child(self.channel_tabs(p, cx))
                    .child(div().flex_1())
                    .child(button("browse", "Profiles", false, p, cx, |t| t.page = Page::Profiles)),
            )
            .child(
                tile(p)
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(div().flex_1().truncate().text_color(tint).font_semibold().child(eq.name.clone()))
                            .child(toggle("Bypass EQ", strip.bypass, cx, move |s, on| s.strips[i].bypass = on))
                            .child(button("save-copy", "Save copy", true, p, cx, move |t| {
                                t.change(|c| {
                                    let s = &mut c.studio;
                                    let mut copy = s.strips[i].eq.clone();
                                    let number =
                                        (1..).find(|j| !s.library.contains_key(&format!("{} mix {j}", NAMES[i]))).unwrap();
                                    copy.name = format!("{} mix {number}", NAMES[i]);
                                    s.library.insert(copy.name.clone(), copy.clone());
                                    s.strips[i].eq = copy;
                                });
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .h(px(148.))
                            .child(
                                v_flex()
                                    .h_full()
                                    .justify_between()
                                    .text_xs()
                                    .text_color(p.text_secondary)
                                    .children(["+24", "+12", "0 dB", "−12", "−24"].map(|s| div().child(s))),
                            )
                            .child(self.interactive_graph(eq, if strip.bypass { p.text_tertiary } else { tint }, p, cx)),
                    )
                    .child(
                        h_flex().ml_10().justify_between().text_xs().text_color(p.text_secondary).children(
                            ["20 Hz", "40", "80", "160", "320", "630", "1k", "2.5k", "5k", "10k", "20 kHz"]
                                .map(|s| div().child(s)),
                        ),
                    )
                    .child(h_flex().gap_1().children(eq.bands.iter().enumerate().map(|(j, band)| {
                        div().flex_1().child(button(
                            format!("band-{j}"),
                            format!("{:.0} Hz", band.hz),
                            j == b,
                            p,
                            cx,
                            move |t| t.studio.band = j,
                        ))
                    })))
                    .child(h_flex().gap_4().children((2..6).map(|k| self.param(k, f, tint))))
                    .child(h_flex().gap_2().child(div().text_xs().child(format!("Band {}", b + 1))).children(
                        [(Filter::Peak, "Peak"), (Filter::LowShelf, "Low shelf"), (Filter::HighShelf, "High shelf")].map(
                            |(kind, label)| {
                                button(label, label, eq.bands[b].kind == kind, p, cx, move |t| {
                                    t.change(|c| {
                                        let eq = &mut c.studio.strips[i].eq;
                                        eq.name = "Custom".into();
                                        eq.bands[b].kind = kind
                                    })
                                })
                            },
                        ),
                    )),
            )
            .when(i != MIC, |el| {
                el.child(
                    tile(p)
                        .p_3()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(self.param(6, f, tint))
                        .child(self.param(7, f, tint))
                        .child(toggle("Smart volume", strip.smart, cx, move |s, on| s.strips[i].smart = on)),
                )
            })
            .child(
                tile(p)
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().text_xs().text_color(p.text_secondary).child(status))
                    .when(i != MIC, |el| {
                        el.child("Bus")
                            .child(div().w(px(196.)).child(self.device_button(i, true, f, p, cx)))
                            .child("Output")
                            .child(div().w(px(196.)).child(self.device_button(i, false, f, p, cx)))
                    })
                    .when(i == MIC, |el| {
                        el.child(button("mic-setup", "Microphone", false, p, cx, |t| t.page = Page::Microphone))
                    }),
            )
            .when(i != MIC && !(f.streams[i].is_empty() && strip.source.is_empty()), |el| {
                el.child(
                    tile(p)
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .when(!strip.source.is_empty(), |panel| {
                            panel.child(toggle("Share this bus with other strips", strip.per_app, cx, move |s, on| {
                                s.strips[i].per_app = on
                            }))
                        })
                        .children(f.streams[i].iter().map(|r| {
                            let level = if r.peak > 0.0001 { 20. * r.peak.log10() } else { -80. };
                            let db = if level <= -80. { "−∞ dB".to_owned() } else { format!("{level:.1} dB") };
                            h_flex()
                                .gap_3()
                                .text_xs()
                                .child(div().w(px(148.)).truncate().child(crate::model::display_name(&r.key)))
                                .child(div().flex_1().child(bar(p.track(), tint, (level + 60.) / 60., px(6.))))
                                .child(div().w(px(68.)).text_color(p.text_secondary).child(db))
                                .child(div().w(px(218.)).truncate().child(r.state.clone()))
                        })),
                )
            })
    }

    pub(super) fn mic_page(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let voice = &f.config.studio.voice;
        let send = &f.config.studio.strips[MIC].output;
        let native = send == VIRTUAL_MIC;
        let driver = mic_pair(&f.devices);
        let hint = if native {
            match driver {
                Ok((capture, _)) => format!("Discord → Voice & Video → Input Device → {}", capture.name),
                Err(reason) => format!("{reason}. Send paused. Check the driver or choose a virtual cable."),
            }
        } else if let Some(end) = cable_end(&f.devices, send) {
            format!("In Discord: Settings → Voice & Video → Input Device → {}. Turn Discord's own noise suppression off.", end.name)
        } else if !send.is_empty() {
            "Select the cable’s recording end as your Discord input. Keep this output dedicated to the mic.".into()
        } else {
            "Discord and other apps still use your microphone directly.".into()
        };
        let feed = cable(&f.devices);
        let cabled = cable_end(&f.devices, send).is_some();
        let tint = accent(MIC, p);
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().text_xl().font_semibold().child("Microphone"))
                    .child(div().flex_1())
                    .child(div().w(px(200.)).child(self.profile_button(MIC, f, p, cx)))
                    .child(toggle("Mute send", voice.muted, cx, |s, on| s.voice.muted = on)),
            )
            .when(send.is_empty(), |el| {
                let row = tile(p).p_4().flex().items_center().gap_4();
                el.child(if feed.is_some() {
                    row.child(div().flex_1().min_w_0().text_sm().child("Clean up your microphone for Discord and other apps."))
                        .child(button("mic-cable", "Turn on noise cancellation", true, p, cx, |t| {
                            let devices = t.shared.lock().devices.clone();
                            t.change(|c| c.studio.send_mic_to_cable(&devices));
                        }))
                } else {
                    row.child(div().flex_1().min_w_0().text_sm().child(
                        "Discord needs a virtual microphone to receive the cleaned-up sound. VB-CABLE is a free one: \
                         run its setup as administrator, restart Windows and come back here.",
                    ))
                    .child(
                        div()
                            .id("get-cable")
                            .flex_none()
                            .px_2()
                            .py_1p5()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_xs()
                            .bg(p.accent)
                            .text_color(p.accent_text)
                            .child("Get VB-CABLE")
                            .on_click(cx.listener(|_, _, _, cx| cx.open_url("https://vb-audio.com/Cable/"))),
                    )
                })
            })
            .when_some(
                f.hardware.clone().filter(|h| h.0 == f.config.studio.strips[MIC].source),
                |el, (id, level, muted, peak)| {
                    el.child(
                        tile(p)
                            .p_3()
                            .flex()
                            .gap_3()
                            .items_center()
                            .child(div().text_sm().child(format!("Windows mic · {:.0}%", level * 100.)))
                            .child(div().flex_1().child(
                                Slider::new(&self.studio.hardware).accessibility_label("Windows microphone level").bg(tint),
                            ))
                            .when(send.is_empty(), |row| {
                                row.child(div().w(px(100.)).child(bar(p.track(), tint, peak.sqrt(), px(6.))))
                            })
                            .child(button(
                                "device-mute",
                                if muted { "Unmute device" } else { "Mute device" },
                                muted,
                                p,
                                cx,
                                move |t| {
                                    t.shared.lock().mic_request = Some((id.clone(), crate::shared::MicChange::Mute(!muted)));
                                },
                            )),
                    )
                },
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        h_flex()
                            .gap_3()
                            .child("Input")
                            .child(div().flex_1().child(self.device_button(MIC, true, f, p, cx)))
                            .child("Send to")
                            .child(div().flex_1().child(self.device_button(MIC, false, f, p, cx))),
                    )
                    .child(div().text_sm().text_color(p.text_secondary).child(hint))
                    .when(cabled || native && driver.is_ok(), |el| {
                        el.child(
                            h_flex()
                                .gap_3()
                                .child(toggle("Always stream", voice.always_stream, cx, |s, on| s.voice.always_stream = on))
                                .child(div().text_xs().text_color(p.text_secondary).child(if voice.always_stream {
                                    "Mic stays active even without listeners, including in the tray."
                                } else {
                                    "Your microphone stays off until an app records from the virtual one."
                                })),
                        )
                    })
                    .child(h_flex().gap_4().child(self.param(1, f, tint)).child(self.param(11, f, tint)).child(button(
                        "test-mic",
                        if f.monitor { "Stop test" } else { "Test for 10s" },
                        f.monitor,
                        p,
                        cx,
                        |t| {
                            let mut s = t.shared.lock();
                            let now = std::time::Instant::now();
                            s.monitor_until = if s.monitor_until.is_some_and(|x| x > now) {
                                None
                            } else {
                                Some(now + Duration::from_secs(10))
                            };
                        },
                    )))
                    .child(h_flex().h(px(64.)).items_center().gap(px(2.)).children(self.studio.peaks.iter().map(|v| {
                        div().flex_1().h(px(2. + 62. * v.sqrt().min(1.))).rounded(px(2.)).bg(if *v > 0.001 {
                            tint
                        } else {
                            p.track()
                        })
                    })))
                    .child(div().text_xs().text_color(p.text_secondary).child(
                        "Test temporarily replaces the send with playback on your Windows default output. Use headphones.",
                    ))
                    .child(div().text_sm().text_color(tint).child(if voice.muted {
                        "Send muted".into()
                    } else if f.config.studio.strips[MIC].source.is_empty() {
                        "Select a mic to begin".into()
                    } else {
                        f.status[MIC].clone()
                    })),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(toggle("RNNoise suppression", voice.suppression, cx, |s, on| s.voice.suppression = on))
                    .child(self.param(8, f, tint)),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(toggle("Noise gate", voice.gate, cx, |s, on| s.voice.gate = on))
                    .child(self.param(9, f, tint)),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(toggle("Compressor", voice.compress, cx, |s, on| s.voice.compress = on))
                    .child(self.param(10, f, tint)),
            )
    }

    pub(super) fn profiles_page(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let i = self.studio.channel;
        let tab = self.studio.tab;
        let query = self.studio.query.read(cx).value().to_lowercase();
        let s = &f.config.studio;
        let mut rows = Vec::new();
        let (msg, busy, entries, total) = {
            let state = self.shared.lock();
            let cat = &state.catalog;
            let filtered = cat.entries.iter().filter(|e| e.name.to_lowercase().contains(query.trim()));
            let count = if tab == 1 { filtered.clone().count() } else { 0 };
            let offset = self.studio.offset.min(count.saturating_sub(1) / 10 * 10);
            (
                cat.message.clone(),
                cat.busy,
                if tab == 1 { filtered.skip(offset).take(10).cloned().collect() } else { Vec::new() },
                count,
            )
        };
        let offset = self.studio.offset.min(total.saturating_sub(1) / 10 * 10);
        let mut choices: Vec<_> = if tab == 1 {
            entries
                .into_iter()
                .map(|e| {
                    let name = format!("AutoEq · {}", e.name);
                    (name.clone(), s.library.get(&name).cloned(), Some(e))
                })
                .collect()
        } else {
            profiles::builtins()
                .into_iter()
                .chain(s.library.values().cloned())
                .filter(|eq| {
                    eq.name.to_lowercase().contains(query.trim())
                        && match tab {
                            2 => s.favorites.contains(&eq.name),
                            3 => s.library.contains_key(&eq.name),
                            _ => true,
                        }
                })
                .map(|eq| (eq.name.clone(), Some(eq), None))
                .collect()
        };
        for (j, (name, eq, entry)) in choices.drain(..).enumerate() {
            let mut row = tile(p)
                .p_2()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().text_sm().truncate().child(name.clone()));
            if let Some(eq) = eq {
                let favorite = s.favorites.contains(&name);
                let active = s.strips[i].eq == eq && !s.strips[i].bypass;
                row = row
                    .child(div().w(px(148.)).h(px(34.)).child(graph(&eq, accent(i, p), p)))
                    .child(button(format!("fav-{j}"), if favorite { "★" } else { "☆" }, favorite, p, cx, move |t| {
                        t.change(|c| {
                            if !c.studio.favorites.remove(&name) {
                                c.studio.favorites.insert(name.clone());
                            }
                        })
                    }))
                    .child(button(
                        format!("apply-{j}"),
                        if active { "Applied".to_string() } else { format!("Apply to {}", NAMES[i]) },
                        active,
                        p,
                        cx,
                        move |t| {
                            t.change(|c| {
                                c.studio.strips[i].eq = eq.clone();
                                c.studio.strips[i].bypass = false
                            });
                            t.page = Page::Equalizer;
                        },
                    ));
            } else if let Some(e) = entry {
                row = row.child(button(format!("get-{j}"), "Download", false, p, cx, move |t| {
                    profiles::download(t.shared.clone(), Some(e.clone()))
                }));
            }
            rows.push(row);
        }
        v_flex()
            .gap_3()
            .child(h_flex().gap_3().child(div().text_xl().font_semibold().child("Profiles")).child(self.channel_tabs(p, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .children(["All saved", "Online", "Favorites", "My library"].into_iter().enumerate().map(
                        |(j, label)| {
                            button(label, label, tab == j, p, cx, move |t| {
                                t.studio.tab = j;
                                t.studio.offset = 0
                            })
                        },
                    ))
                    .child(div().flex_1().child(Input::new(&self.studio.query).small().cleanable(true))),
            )
            .when(tab == 1, |el| {
                el.child(
                    h_flex()
                        .gap_2()
                        .child(button("fetch", "Load AutoEq index", !busy, p, cx, |t| {
                            profiles::download(t.shared.clone(), None)
                        }))
                        .child(div().flex_1().text_xs().text_color(p.text_secondary).child(msg))
                        .when(total > 10, |r| {
                            r.child(button("prev", "Previous", false, p, cx, move |t| {
                                t.studio.offset = offset.saturating_sub(10)
                            }))
                            .child(format!("{}–{} of {total}", offset + 1, (offset + 10).min(total)))
                            .child(button("next", "Next", false, p, cx, move |t| {
                                if offset + 10 < total {
                                    t.studio.offset = offset + 10
                                }
                            }))
                        }),
                )
            })
            .when(rows.is_empty(), |el| {
                el.child(div().text_sm().text_color(p.text_secondary).child(if tab == 1 {
                    "Load the online index and search for your headphone model. Downloads are saved locally."
                } else {
                    "No matching profiles"
                }))
            })
            .children(rows)
    }
}
