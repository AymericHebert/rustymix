//! The pieces every page is built from: buttons, switches, sliders and the ways they move.

use super::*;
use gpui_kit::accesskit::Toggled;
use gpui_kit::base;

/// How long a page takes to come in. Everything else is measured against it.
pub(super) const TURN: Duration = Duration::from_millis(170);

/// What slides to a new place (the pill in the navigation, a switch's knob) gets there in about [`TURN`], without overshooting.
const SLIDE: SpringConfig = SpringConfig::new(1100., 66., 1.);

/// Fast at first, then settling.
pub(super) fn settle(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// An entrance of `turns` times [`TURN`], the `place`th of a row that starts one after the other.
pub(super) fn entrance(turns: f32, place: usize) -> Animation {
    let (own, wait) = (TURN.mul_f32(turns), TURN.mul_f32(place as f32 / 8.));
    let (all, part) = (own + wait, wait.as_secs_f32() / (own + wait).as_secs_f32());
    Animation::new(all).with_easing(move |t| settle((t - part) / (1. - part)))
}

pub(super) fn slide(to: f32) -> SpringAnimation<f32> {
    SpringAnimation::new(SLIDE).to(to)
}

pub(super) fn ring(p: &Palette) -> Vec<BoxShadow> {
    vec![BoxShadow { color: p.accent, offset: Default::default(), blur_radius: px(0.), spread_radius: px(2.), inset: false }]
}

pub(super) fn icon(path: &'static str, color: Hsla, size: f32) -> Icon {
    Icon::new(IconName::Info).path(path).size(px(size)).flex_none().text_color(color)
}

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
        .justify_center()
        .cursor_pointer()
        .whitespace_nowrap()
        .focus_visible(move |s| s.shadow(ring))
}

/// A button with words on it, on any surface.
pub(super) fn button(id: impl Into<ElementId>, text: impl Into<SharedString>, p: &Palette) -> Stateful<Div> {
    worded(id, text, [p.hi, p.ink, p.track], p)
}

/// The same, filled with a colour.
pub(super) fn filled(id: impl Into<ElementId>, text: impl Into<SharedString>, fill: Hsla, ink: Hsla, p: &Palette) -> Stateful<Div> {
    worded(id, text, [fill, ink, fill.opacity(0.85)], p)
}

fn worded(id: impl Into<ElementId>, text: impl Into<SharedString>, [fill, ink, over]: [Hsla; 3], p: &Palette) -> Stateful<Div> {
    press(id, p)
        .h(px(44.))
        .px(px(20.))
        .rounded(px(22.))
        .bg(fill)
        .text_color(ink)
        .font_semibold()
        .hover(move |s| s.bg(over))
        .child(text.into())
}

/// A round button with a picture on it.
pub(super) fn round(id: impl Into<ElementId>, path: &'static str, name: impl Into<SharedString>, p: &Palette) -> Stateful<Div> {
    let over = p.track;
    press(id, p).aria_label(name).size(px(40.)).rounded_full().bg(p.hi).hover(move |s| s.bg(over)).child(icon(path, p.ink, 18.))
}

pub(super) fn mute(id: impl Into<ElementId>, what: &str, muted: bool, p: &Palette) -> Stateful<Div> {
    let (path, does) = if muted { ("icons/volume-x.svg", "Unmute") } else { ("icons/volume-2.svg", "Mute") };
    round(id, path, format!("{does} {what}"), p).aria_toggled(if muted { Toggled::True } else { Toggled::False })
}

/// One of several to choose from. `fill` and `ink` are for the chosen one.
pub(super) fn chip(id: impl Into<ElementId>, text: &'static str, on: bool, colors: [Hsla; 3], height: f32, p: &Palette) -> Stateful<Div> {
    let [fill, ink, back] = colors;
    let over = back.blend(p.hi);
    press(id, p)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .h(px(height))
        .px(px(14.))
        .rounded(px(height / 2.))
        .text_size(px(14.))
        .font_semibold()
        .bg(if on { fill } else { back })
        .text_color(if on { ink } else { p.ink })
        .when(!on, |el| el.hover(move |s| s.bg(over)))
        .child(text)
}

fn knob(on: bool, p: &Palette) -> impl IntoElement {
    div().relative().flex_none().w(px(44.)).h(px(26.)).rounded(px(13.)).bg(if on { p.ink } else { p.track }).child(
        div().absolute().top(px(3.)).size(px(20.)).rounded_full().bg(if on { p.bg } else { white() }).with_spring(
            "knob",
            slide(if on { 21. } else { 3. }),
            |el, x| el.left(px(x)),
        ),
    )
}

/// A switch with its name right before it. The caller adds what a click does.
pub(super) fn toggle(id: impl Into<ElementId>, name: &'static str, on: bool, p: &Palette) -> Stateful<Div> {
    bare_toggle(id, name, on, p).gap(px(12.)).child(div().min_w_0().line_height(relative(1.2)).child(name)).child(knob(on, p))
}

/// The switch at the right end of the space it is given, or under its name where that is too narrow for both.
pub(super) fn wide_toggle(id: impl Into<ElementId>, name: &'static str, on: bool, narrow: bool, p: &Palette) -> Stateful<Div> {
    bare_toggle(id, name, on, p)
        .w_full()
        .gap(px(if narrow { 4. } else { 10. }))
        .when(narrow, |el| el.flex_col().items_start().pb(px(8.)))
        .child(div().when(!narrow, |el| el.flex_1()).min_w_0().line_height(relative(1.2)).child(name))
        .child(knob(on, p))
}

/// Only the switch, for a name written elsewhere.
pub(super) fn lone_toggle(id: impl Into<ElementId>, name: &'static str, on: bool, p: &Palette) -> Stateful<Div> {
    bare_toggle(id, name, on, p).child(knob(on, p))
}

fn bare_toggle(id: impl Into<ElementId>, name: &'static str, on: bool, p: &Palette) -> Stateful<Div> {
    let ring = ring(p);
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(name)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .min_h(px(40.))
        .rounded(px(13.))
        .cursor_pointer()
        .focus_visible(move |s| s.shadow(ring))
}

/// Two or three choices in a row, with a pill that slides behind the chosen one.
pub(super) struct Segments<const N: usize> {
    pub id: &'static str,
    pub names: [&'static str; N],
    pub at: usize,
    pub width: f32,
    pub back: Hsla,
    pub fill: Hsla,
    pub ink: Hsla,
}

impl<const N: usize> Segments<N> {
    pub fn show(
        self,
        p: &Palette,
        cx: &Context<MixerWindow>,
        pick: impl Fn(&mut MixerWindow, usize, &mut Window, &mut Context<MixerWindow>) + Clone + 'static,
    ) -> impl IntoElement {
        let width = self.width;
        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_none()
            .p(px(4.))
            .rounded(px(22.))
            .bg(self.back)
            .child(div().absolute().top(px(4.)).w(px(width)).h(px(36.)).rounded(px(18.)).bg(self.fill).with_spring(
                "pill",
                slide(self.at as f32),
                move |el, at| el.left(px(4. + at * width)),
            ))
            .children(self.names.into_iter().enumerate().map(|(i, name)| {
                let (on, pick) = (i == self.at, pick.clone());
                press(name, p)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .relative()
                    .w(px(width))
                    .h(px(36.))
                    .rounded(px(18.))
                    .text_size(px(14.))
                    .font_semibold()
                    .text_color(if on { self.ink } else { p.ink })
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
    pub radius: Pixels,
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
                el.child(
                    div().absolute().top_0().left_0().size_full().rounded(self.radius).border_2().border_color(self.ring),
                )
            })
    }
}

/// How far along a slider stands, 0..=1.
pub(super) fn share(state: &Entity<SliderState>, cx: &App) -> f32 {
    state.read(cx).percentage().end.clamp(0., 1.)
}

/// A bar that fills up, 30 px high to take hold of.
pub(super) fn slider(
    state: &Entity<SliderState>,
    name: impl Into<SharedString>,
    color: Hsla,
    thick: f32,
    p: &Palette,
    cx: &App,
) -> impl IntoElement {
    let bar = div().absolute().left_0().right_0().top(px(15. - thick / 2.)).h(px(thick)).rounded(px(thick / 2.)).bg(p.track);
    div().relative().flex_1().min_w_0().h(px(30.)).child(Pull {
        state: state.clone(),
        axis: Axis::Horizontal,
        name: name.into(),
        ring: p.accent,
        radius: px(8.),
        look: bar.child(div().h_full().rounded(px(thick / 2.)).bg(color).w(relative(share(state, cx)))).into_any_element(),
    })
}

/// The thin line and round knob of one app's volume.
pub(super) fn thin(at: f32, color: Hsla, p: &Palette) -> Div {
    div()
        .relative()
        .w_full()
        .h(px(26.))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(11.))
                .h(px(4.))
                .rounded(px(2.))
                .bg(p.track)
                .child(div().h_full().rounded(px(2.)).bg(color).w(relative(at))),
        )
        .child(div().absolute().top(px(6.)).left(relative(at)).ml(px(-7.)).size(px(14.)).rounded_full().bg(p.ink))
}

/// What stands in the sunken part of a column.
#[derive(Clone, Copy)]
pub(super) struct Level {
    /// Where the line is, 0..=1.
    pub at: f32,
    /// The sound just now, at most `at`.
    pub live: f32,
    pub color: Hsla,
    pub ink: Hsla,
    pub off: bool,
}

/// A fader across the whole width of its column. It grows from the bottom as its page comes in.
pub(super) fn fader(
    state: &Entity<SliderState>,
    name: impl Into<SharedString>,
    level: Level,
    place: usize,
    least: f32,
    p: &Palette,
) -> impl IntoElement {
    let Level { at, live, color, ink, off } = level;
    let block = |height: f32| div().absolute().left_0().right_0().bottom_0().h(relative(height.clamp(0., 1.)));
    let look = div().absolute().top_0().left_0().size_full().with_animation(("grow", place), entrance(1.7, place), move |el, t| {
        el.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when(off, |el| el.opacity(0.25))
                .child(block(at * t).bg(color.opacity(0.45)))
                // (it stays in sight at the very bottom)
                .child(div().absolute().left_0().right_0().top_0().bottom(px(6.)).child(
                    div().absolute().left_0().right_0().h(px(6.)).bg(ink).top(relative((1. - at * t).clamp(0., 1.))),
                )),
        )
        .child(block(live * t).bg(color))
    });
    div().relative().flex_1().min_h(px(least)).overflow_hidden().bg(p.well).child(Pull {
        state: state.clone(),
        axis: Axis::Vertical,
        name: name.into(),
        ring: p.accent,
        radius: px(0.),
        look: look.into_any_element(),
    })
}

// ---------------------------------------------------------------- text and surfaces

pub(super) fn title(text: &'static str) -> Div {
    div().flex_none().text_size(px(28.)).font_bold().line_height(relative(1.2)).child(text)
}

/// The top row of a page.
pub(super) fn heading(text: &'static str) -> Div {
    h_flex().flex_wrap().items_center().gap_x(px(18.)).gap_y(px(10.)).min_h(px(44.)).child(title(text))
}

pub(super) fn panel(p: &Palette) -> Div {
    div().rounded(px(22.)).bg(p.panel)
}

/// A card in the tint of what it is about.
pub(super) fn card(tint: Hsla) -> Div {
    v_flex().min_w_0().rounded(px(26.)).bg(tint).overflow_hidden()
}

pub(super) fn note(text: impl Into<SharedString>, p: &Palette) -> Div {
    div().text_size(px(14.)).line_height(relative(1.4)).text_color(p.sub).child(text.into())
}

pub(super) fn dot(color: Hsla) -> Div {
    div().flex_none().size(px(10.)).rounded_full().bg(color)
}

/// A search or text field.
pub(super) fn field(state: &Entity<InputState>, name: &'static str, back: Hsla, search: bool, p: &Palette, window: &Window, cx: &App) -> Div {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    h_flex()
        .h(px(44.))
        .px(px(if search { 14. } else { 6. }))
        .gap(px(2.))
        .rounded(px(22.))
        .bg(back)
        .when(focused, |el| el.shadow(ring(p)))
        .when(search, |el| el.child(icon("icons/search.svg", p.sub, 18.)))
        .child(Input::new(state).aria_label(name).appearance(false).cleanable(search).text_size(px(15.)).flex_1())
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
    use super::{Duration, entrance, hertz, signed};

    #[test]
    fn numbers_read_as_people_write_them() {
        assert_eq!([signed(3.), signed(-1.55), signed(0.04), signed(-0.04)], ["+3", "−1.6", "0", "0"]);
        assert_eq!([hertz(32.), hertz(999.6), hertz(1000.), hertz(2530.)], ["32 Hz", "1000 Hz", "1 kHz", "2.5 kHz"]);
    }

    #[test]
    fn a_later_place_in_a_row_starts_later_and_all_end_whole() {
        let (first, last) = (entrance(1.7, 0), entrance(1.7, 4));
        assert_eq!(((first.easing)(0.), (first.easing)(1.)), (0., 1.));
        assert_eq!(((last.easing)(0.1), (last.easing)(1.)), (0., 1.));
        assert!(last.duration > first.duration && last.duration < Duration::from_millis(500));
    }
}
