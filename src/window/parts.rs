//! The pieces every page is built from: buttons, switches, sliders, number boxes, menus and the ways they move.

use super::*;
use gpui_kit::accesskit::{Action, Toggled};
use gpui_kit::base;
use gpui_kit::component::tooltip::Tooltip;

/// How long a page takes to come in. Everything else is measured against it.
pub(super) const TURN: Duration = Duration::from_millis(200);

/// What slides to a new place (the mark under a page's name, a switch's knob) gets there in about [`TURN`], without overshooting.
const SLIDE: SpringConfig = SpringConfig::new(1100., 66., 1.);

/// Fast at first, then settling.
pub(super) fn settle(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// An entrance of `turns` times [`TURN`].
pub(super) fn entrance(turns: f32) -> Animation {
    Animation::new(TURN.mul_f32(turns)).with_easing(settle)
}

pub(super) fn slide(to: f32) -> SpringAnimation<f32> {
    SpringAnimation::new(SLIDE).to(to)
}

pub(super) fn ring(p: &Palette) -> Vec<BoxShadow> {
    vec![BoxShadow { color: p.accent, offset: Default::default(), blur_radius: px(0.), spread_radius: px(2.), inset: true }]
}

pub(super) fn icon(path: &'static str, color: Hsla, size: f32) -> Icon {
    Icon::new(IconName::Info).path(path).size(px(size)).flex_none().text_color(color)
}

/// Text of a size, with the line under it as high as the mockups have it.
pub(super) fn words(text: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div().text_size(px(size)).line_height(px((size * 1.35).round())).text_color(color).child(text.into())
}

pub(super) fn cut(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

pub(super) fn dot(color: Hsla, size: f32) -> Div {
    div().flex_none().size(px(size)).rounded_full().bg(color)
}

pub(super) fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

// ---------------------------------------------------------------- buttons

/// Something to click, or to reach with Tab and press with Enter or Space.
pub(super) fn press(id: impl Into<ElementId>, p: &Palette) -> Stateful<Div> {
    let ring = ring(p);
    div()
        .id(id)
        .role(Role::Button)
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .cursor_pointer()
        .whitespace_nowrap()
        .rounded(px(6.))
        .focus_visible(move |s| s.shadow(ring))
}

/// The same with a faint tile under the pointer.
pub(super) fn quiet(id: impl Into<ElementId>, p: &Palette) -> Stateful<Div> {
    let over = p.hover;
    press(id, p).hover(move |s| s.bg(over))
}

/// A button with a thin line around it.
pub(super) fn small(id: impl Into<ElementId>, text: impl Into<SharedString>, p: &Palette) -> Stateful<Div> {
    quiet(id, p).justify_center().h(px(26.)).px(px(10.)).rounded(px(7.)).border_1().border_color(p.border).child(words(text, 12., p.ink))
}

/// The one button a card is about, filled with a colour.
pub(super) fn filled(id: impl Into<ElementId>, text: impl Into<SharedString>, fill: Hsla, ink: Hsla, p: &Palette) -> Stateful<Div> {
    let over = fill.opacity(0.86);
    press(id, p)
        .justify_center()
        .h(px(28.))
        .px(px(13.))
        .rounded(px(7.))
        .bg(fill)
        .hover(move |s| s.bg(over))
        .child(words(text, 12., ink).font_semibold())
}

/// A picture to click. Its name shows under the pointer.
pub(super) fn picture(id: impl Into<ElementId>, path: &'static str, name: impl Into<SharedString>, color: Hsla, p: &Palette) -> Stateful<Div> {
    let name: SharedString = name.into();
    let tip = name.clone();
    quiet(id, p)
        .aria_label(name)
        .justify_center()
        .size(px(28.))
        .child(icon(path, color, 15.))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}

pub(super) fn mute(id: impl Into<ElementId>, what: &str, muted: bool, p: &Palette) -> Stateful<Div> {
    let (path, does) = if muted { ("icons/volume-x.svg", "Unmute") } else { ("icons/volume-2.svg", "Mute") };
    picture(id, path, format!("{does} {what}"), p.sub, p).aria_toggled(toggled(muted))
}

/// One of several to choose from.
pub(super) fn chip(id: impl Into<ElementId>, text: impl Into<SharedString>, on: bool, p: &Palette) -> Stateful<Div> {
    quiet(id, p)
        .aria_toggled(toggled(on))
        .h(px(26.))
        .px(px(9.))
        .rounded(px(7.))
        .border_1()
        .border_color(if on { transparent_black() } else { p.border })
        .when(on, |el| el.bg(p.tile))
        .child(words(text, 12., if on { p.ink } else { p.sub }))
}

/// A switch right after its name. `wide` is how much room the name gets, so that the switches of a page stand under each other.
pub(super) struct Switch {
    pub name: &'static str,
    pub on: bool,
    pub size: f32,
    pub bold: bool,
    pub wide: Option<f32>,
}

impl Switch {
    pub fn new(name: &'static str, on: bool) -> Self {
        Self { name, on, size: 13., bold: false, wide: None }
    }
    pub fn small(name: &'static str, on: bool) -> Self {
        Self { size: 12., ..Self::new(name, on) }
    }
    pub fn wide(self, wide: f32) -> Self {
        Self { wide: Some(wide), ..self }
    }

    /// The caller adds what a click does.
    pub fn show(self, id: impl Into<ElementId>, p: &Palette) -> Stateful<Div> {
        let on = self.on;
        let name = words(self.name, self.size, p.ink).when(self.bold, |el| el.font_semibold());
        press(id, p)
            .role(Role::Switch)
            .aria_label(self.name)
            .aria_toggled(toggled(on))
            .h(px(26.))
            .gap(px(9.))
            .child(name.flex_none().when_some(self.wide, |el, w| el.w(px(w))))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(28.))
                    .h(px(16.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.dim })
                    .when(on, |el| el.bg(p.accent))
                    .child(div().absolute().top(px(2.)).size(px(10.)).rounded_full().bg(if on { p.on_accent } else { p.sub }).with_spring(
                        "knob",
                        slide(if on { 14. } else { 2. }),
                        |el, x| el.left(px(x)),
                    )),
            )
    }
}

/// Two or three choices in a row, with a pill that slides behind the chosen one.
pub(super) struct Segments<const N: usize> {
    pub id: &'static str,
    pub names: [&'static str; N],
    pub at: usize,
    pub width: f32,
}

impl<const N: usize> Segments<N> {
    pub fn show(
        self,
        p: &Palette,
        cx: &Context<MixerWindow>,
        pick: impl Fn(&mut MixerWindow, usize, &mut Window, &mut Context<MixerWindow>) + Clone + 'static,
    ) -> impl IntoElement {
        let part = self.width / N as f32;
        let edge = vec![BoxShadow { color: p.line, offset: Default::default(), blur_radius: px(0.), spread_radius: px(1.), inset: false }];
        let pill = div().absolute().top(px(2.)).w(px(part - 4.)).h(px(24.)).rounded(px(6.)).bg(p.seg).shadow(edge);
        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_none()
            .w(px(self.width))
            .h(px(28.))
            .rounded(px(8.))
            .bg(p.tile)
            .child(pill.with_spring("pill", slide(self.at as f32), move |el, at| el.left(px(2. + at * part))))
            .children(self.names.into_iter().enumerate().map(|(i, name)| {
                let (on, ink, pick) = (i == self.at, p.ink, pick.clone());
                press(name, p)
                    .aria_toggled(toggled(on))
                    .relative()
                    .justify_center()
                    .w(px(part))
                    .h(px(28.))
                    .text_size(px(12.))
                    .text_color(if on { p.ink } else { p.sub })
                    .when(on, |el| el.font_semibold())
                    .hover(move |s| s.text_color(ink))
                    .child(name)
                    .on_click(cx.listener(move |t, _, window, cx| {
                        pick(t, i, window, cx);
                        cx.notify()
                    }))
            }))
    }
}

// ---------------------------------------------------------------- sliders

/// The behaviour of a slider (dragging, clicking, the arrow keys) over whatever it looks like. It fills its parent.
#[derive(IntoElement)]
pub(super) struct Pull {
    pub state: Entity<SliderState>,
    pub axis: Axis,
    pub name: SharedString,
    pub ring: Hsla,
    pub look: AnyElement,
}

impl RenderOnce for Pull {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state(("pull", self.state.entity_id()), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let ringed = focus.is_focused(window) && window.last_input_was_keyboard();
        base::Slider::new(&self.state)
            .axis(self.axis)
            .accessibility_label(self.name)
            .track_focus(&focus.tab_index(0).tab_stop(true))
            .relative()
            .size_full()
            .child(
                base::SliderTrack::new(&self.state)
                    .axis(self.axis)
                    .relative()
                    .size_full()
                    .cursor_pointer()
                    .child(base::SliderIndicator::new(&self.state).absolute().top_0().left_0().size_full())
                    .child(self.look),
            )
            .when(ringed, |el| {
                el.child(div().absolute().top_0().left(px(-8.)).right(px(-8.)).h_full().rounded(px(6.)).border_2().border_color(self.ring))
            })
    }
}

/// What a slider shows.
#[derive(Clone, Copy)]
pub(super) struct Level {
    /// Where the knob is, 0..=1.
    pub at: f32,
    /// The sound just now, at most `at`. `None` where there is none to show.
    pub live: Option<f32>,
    pub color: Hsla,
    pub off: bool,
}

impl Level {
    /// The strength of the coloured part under the knob: the sound itself is drawn over it at full strength.
    fn soft(&self) -> f32 {
        match (self.off, self.live) {
            (true, _) => 0.22,
            (_, Some(_)) => 0.45,
            _ => 1.,
        }
    }
    fn sound(&self) -> f32 {
        if self.off { 0. } else { self.live.unwrap_or(0.).clamp(0., self.at) }
    }
}

/// The white part to take hold of.
pub(super) fn knob(p: &Palette) -> Div {
    let shadow = |color, blur, down, spread| BoxShadow {
        color,
        offset: point(px(0.), px(down)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    div().absolute().bg(white()).shadow(vec![shadow(p.edge, 0., 0., 1.), shadow(black().opacity(0.35), 3., 1., 0.)])
}

/// The thin line and round knob of a volume, 24 px high to take hold of.
pub(super) fn slider(state: &Entity<SliderState>, name: impl Into<SharedString>, level: Level, p: &Palette) -> Div {
    let bar = |color, wide: f32| div().absolute().left_0().top(px(10.5)).h(px(3.)).rounded(px(1.5)).bg(color).w(relative(wide));
    let at = level.at.clamp(0., 1.);
    let look = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(bar(p.track, 1.))
        .child(bar(level.color.opacity(level.soft()), at))
        .child(bar(level.color, level.sound()))
        .child(knob(p).top(px(6.)).left(relative(at)).ml(px(-6.)).size(px(12.)).rounded_full());
    pull_row(state, name, look.into_any_element(), p)
}

/// Any look with a slider's behaviour in a row.
pub(super) fn pull_row(state: &Entity<SliderState>, name: impl Into<SharedString>, look: AnyElement, p: &Palette) -> Div {
    let pull = Pull { state: state.clone(), axis: Axis::Horizontal, name: name.into(), ring: p.accent, look };
    div().relative().flex_1().min_w_0().h(px(24.)).child(pull)
}

/// The slider between Game and Chat: its colour starts in the middle.
pub(super) fn balance_look(at: f32, p: &Palette) -> AnyElement {
    let at = at.clamp(-1., 1.);
    let bar = || div().absolute().top(px(10.5)).h(px(3.)).rounded(px(1.5));
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(bar().left_0().right_0().bg(p.track))
        .child(div().absolute().left(relative(0.5)).top(px(7.)).w(px(1.)).h(px(10.)).bg(p.dim))
        .child(bar().left(relative(0.5 + at.min(0.) / 2.)).w(relative(at.abs() / 2.)).bg(p.accent))
        .child(knob(p).top(px(6.)).left(relative((at + 1.) / 2.)).ml(px(-6.)).size(px(12.)).rounded_full())
        .into_any_element()
}

/// The height of a fader in the Mixer.
pub(super) const FADER: f32 = 208.;

/// A thin upright fader.
pub(super) fn fader(state: &Entity<SliderState>, name: impl Into<SharedString>, level: Level, high: f32, p: &Palette) -> Div {
    let bar = |color, tall: f32| div().absolute().left(px(20.)).w(px(4.)).bottom_0().rounded(px(2.)).bg(color).h(relative(tall));
    let at = level.at.clamp(0., 1.);
    let look = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(bar(p.track, 1.))
        .child(bar(level.color.opacity(level.soft()), at))
        .child(bar(level.color, level.sound()))
        .child(knob(p).left(px(9.)).bottom(relative(at)).mb(px(-5.)).w(px(26.)).h(px(10.)).rounded(px(5.)));
    div().relative().flex_none().w(px(44.)).h(px(high)).child(Pull {
        state: state.clone(),
        axis: Axis::Vertical,
        name: name.into(),
        ring: p.accent,
        look: look.into_any_element(),
    })
}

// ---------------------------------------------------------------- number boxes

/// What a number box changes: from `least` to `most` in steps of `step`.
#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub least: f32,
    pub most: f32,
    pub step: f32,
    /// Equal ways along it are equal ratios, as one hears a frequency.
    pub ratio: bool,
}

/// How far to pull a number box from its least to its most.
const WAY: f32 = 200.;
/// A hand never holds quite still during a click.
const STILL: f32 = 3.;

impl Scale {
    /// How far along `v` is, 0..=1.
    pub fn share(&self, v: f32) -> f32 {
        let part = if self.ratio { (v / self.least).ln() / (self.most / self.least).ln() } else { (v - self.least) / (self.most - self.least) };
        part.clamp(0., 1.)
    }

    fn at(&self, share: f32) -> f32 {
        let share = share.clamp(0., 1.);
        let v = if self.ratio { self.least * (self.most / self.least).powf(share) } else { self.least + share * (self.most - self.least) };
        // (nobody reads a single hertz at 5 kHz)
        let step = if self.ratio && v >= 1000. { self.step * 10. } else { self.step };
        ((v / step).round() * step).clamp(self.least, self.most)
    }

    /// The value after pulling a box that had `from` by `way` to the right. A press alone changes nothing, and the pull moves
    /// on from the value there was.
    pub fn pulled(&self, from: f32, way: f32) -> f32 {
        if way.abs() <= STILL { from } else { self.at(self.share(from) + (way - STILL.copysign(way)) / WAY) }
    }

    /// One press on an arrow key.
    pub fn next(&self, from: f32, up: bool) -> f32 {
        let way = if up { 1. } else { -1. };
        if self.ratio { self.at(self.share(from) + way / WAY) } else { ((from / self.step + way).round() * self.step).clamp(self.least, self.most) }
    }
}

/// A box with a name, a number and a thin line that says how far along it is. The caller adds what pulling it does.
pub(super) fn number(id: impl Into<ElementId>, name: &'static str, text: String, v: f32, scale: Scale, color: Hsla, p: &Palette) -> Stateful<Div> {
    let ring = ring(p);
    let over = p.hover;
    div()
        .id(id)
        .role(Role::Slider)
        .aria_label(name)
        .aria_value(text.clone())
        .aria_numeric_value(v.into())
        .aria_min_numeric_value(scale.least.into())
        .aria_max_numeric_value(scale.most.into())
        .tab_index(0)
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(46.))
        .pt(px(4.))
        .pl(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.line)
        .cursor_ew_resize()
        .hover(move |s| s.bg(over))
        .focus_visible(move |s| s.shadow(ring))
        .child(words(name, 11., p.dim).whitespace_nowrap())
        .child(words(text, 13., p.ink).font_semibold().whitespace_nowrap())
        // (short of the round corners)
        .child(
            div().absolute().left(px(5.)).right(px(5.)).bottom_0().h(px(2.)).child(
                div().h_full().rounded(px(1.)).bg(color.opacity(0.85)).w(relative(scale.share(v))),
            ),
        )
}

/// Lets a screen reader change a number box too.
pub(super) fn steps(el: Stateful<Div>, step: impl Fn(bool, &mut Window, &mut App) + Clone + 'static) -> Stateful<Div> {
    let (keys, less) = (step.clone(), step.clone());
    el.on_key_down(move |e, window, cx| {
        let up = match e.keystroke.key.as_str() {
            "right" | "up" => true,
            "left" | "down" => false,
            _ => return,
        };
        cx.stop_propagation();
        keys(up, window, cx)
    })
    .on_a11y_action(Action::Increment, move |_, window, cx| step(true, window, cx))
    .on_a11y_action(Action::Decrement, move |_, window, cx| less(false, window, cx))
}

// ---------------------------------------------------------------- the rest

/// What floats over a page: a menu, or a card that asks for something.
pub(super) fn floating(p: &Palette) -> Div {
    let shade = BoxShadow {
        color: black().opacity(if p.dark { 0.45 } else { 0.18 }),
        offset: point(px(0.), px(8.)),
        blur_radius: px(22.),
        spread_radius: px(0.),
        inset: false,
    };
    v_flex().rounded(px(9.)).bg(p.pop).border_1().border_color(p.border).shadow(vec![shade])
}

/// A search or text field.
pub(super) fn field(state: &Entity<InputState>, name: &'static str, search: bool, p: &Palette, window: &Window, cx: &App) -> Div {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    h_flex()
        .h(px(28.))
        .pl(px(if search { 9. } else { 1. }))
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .when(focused, |el| el.shadow(ring(p)))
        .when(search, |el| el.child(icon("icons/search.svg", p.dim, 13.)))
        .child(Input::new(state).aria_label(name).appearance(false).cleanable(search).text_size(px(12.)).px(px(7.)).h(px(26.)).flex_1())
}

/// An app's own icon, or the first letter of its name while there is none.
pub(super) fn portrait(icons: Option<&crate::shared::Icons>, key: &str, name: &str, size: f32, p: &Palette) -> AnyElement {
    if let Some([large, little]) = icons {
        return img(if size > 20. { large.clone() } else { little.clone() }).flex_none().size(px(size)).into_any_element();
    }
    let tile = div().flex().flex_none().items_center().justify_center().size(px(size)).rounded(px(size * 0.22)).bg(p.track);
    if key == crate::model::SYSTEM_SOUNDS {
        return tile.child(icon("icons/volume-2.svg", p.ink, size * 0.6)).into_any_element();
    }
    let letter = name.chars().next().map(String::from).unwrap_or_default();
    tile.child(words(letter, size * 0.5, p.ink).font_semibold()).into_any_element()
}

/// Where a list has nothing to show.
pub(super) fn nothing(text: impl Into<SharedString>, p: &Palette) -> Div {
    div().py(px(44.)).flex().justify_center().text_center().child(words(text, 12., p.sub))
}

/// "+3", "−1.5", "0": how sound people write a gain.
pub(super) fn signed(v: f32) -> String {
    let v = (v * 10.).round() / 10.;
    format!("{}{}", if v > 0. { "+" } else if v < 0. { "−" } else { "" }, v.abs())
}

pub(super) fn hertz(hz: f32) -> String {
    if hz >= 1000. { format!("{} kHz", (hz / 100.).round() / 10.) } else { format!("{hz:.0} Hz") }
}

#[cfg(test)]
mod tests {
    use super::{Scale, hertz, signed};

    #[test]
    fn numbers_read_as_people_write_them() {
        assert_eq!([signed(3.), signed(-1.55), signed(0.04), signed(-0.04)], ["+3", "−1.6", "0", "0"]);
        assert_eq!([hertz(32.), hertz(999.6), hertz(1000.), hertz(2530.)], ["32 Hz", "1000 Hz", "1 kHz", "2.5 kHz"]);
    }

    const GAIN: Scale = Scale { least: -24., most: 24., step: 0.1, ratio: false };
    const HERTZ: Scale = Scale { least: 20., most: 20000., step: 1., ratio: true };

    #[test]
    fn a_click_on_a_number_box_changes_nothing() {
        // (also not a value between two steps)
        for (scale, v) in [(GAIN, 3.33), (GAIN, -24.), (HERTZ, 1234.), (HERTZ, 20.)] {
            for way in [0., 1., -3., 3.] {
                assert_eq!(scale.pulled(v, way), v);
            }
        }
    }

    #[test]
    fn pulling_a_number_box_moves_on_from_its_value() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.001, "{a} {b}");
        near(GAIN.pulled(3., 3. + 25.), 9.);
        near(GAIN.pulled(3., -3. - 25.), -3.);
        near(GAIN.pulled(3., 1000.), 24.);
        near(GAIN.pulled(3., -1000.), -24.);
        near(HERTZ.pulled(20., 203.), 20000.);
        near(HERTZ.pulled(1000., -3. - 200. / 3.), 100.);
    }

    #[test]
    fn the_arrow_keys_take_one_step() {
        assert!((GAIN.next(3., true) - 3.1).abs() < 0.001 && (GAIN.next(-24., false) + 24.).abs() < 0.001);
        assert!(HERTZ.next(1000., true) > 1000. && HERTZ.next(32., false) < 32. && HERTZ.next(20000., true) == 20000.);
        assert!((HERTZ.share(HERTZ.pulled(500., 103.)) - HERTZ.share(500.) - 0.5).abs() < 0.001);
    }
}
