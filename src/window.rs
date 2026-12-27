//! The window: its frame and navigation, and the Mixer, Apps, Headset and Settings pages. The rest is in `studio_ui`.
//!
//! Nothing here waits: the engine and the headset reader run on their own threads and meet the window in `Shared`, which
//! is held only to copy in or out.

mod parts;
mod studio_ui;
use parts::*;
use studio_ui::StudioUi;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{Icon, IconName, StyledExt as _, TITLE_BAR_HEIGHT, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::look::{self, Palette, Sources, Tone};
use crate::model::{AppKey, Balance, Category, Config, ThemeChoice, display_name};
use crate::shared::{AppFilter, Headset, LiveApp, Shared};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Mixer,
    Equalizer,
    Profiles,
    Microphone,
    Apps,
    Headset,
    Settings,
}

impl Page {
    const ALL: [Page; 7] = [Page::Mixer, Page::Equalizer, Page::Profiles, Page::Microphone, Page::Apps, Page::Headset, Page::Settings];

    fn label(self) -> &'static str {
        match self {
            Page::Mixer => "Mixer",
            Page::Equalizer => "Equalizer",
            Page::Profiles => "Profiles",
            Page::Microphone => "Microphone",
            Page::Apps => "Apps",
            Page::Headset => "Headset",
            Page::Settings => "Settings",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::Mixer => "icons/sliders-vertical.svg",
            Page::Equalizer => "icons/audio-lines.svg",
            Page::Profiles => "icons/library.svg",
            Page::Microphone => "icons/mic.svg",
            Page::Apps => "icons/layout-grid.svg",
            Page::Headset => "icons/headphones.svg",
            Page::Settings => "icons/settings.svg",
        }
    }
}

/// What the window's own frame leaves to a page: the width without the navigation and the margins.
fn room(window: &Window) -> f32 {
    f32::from(window.viewport_size().width) - NAVIGATION - 44.
}
const NAVIGATION: f32 = 84.;

/// An app being dragged to another category.
#[derive(Clone)]
struct DraggedApp {
    key: AppKey,
}

// Read the laid-out row and drop slot, including scroll offsets, without a hitbox.
type MeasuredBounds = Rc<Cell<Bounds<Pixels>>>;

fn measure(bounds: MeasuredBounds) -> impl IntoElement {
    canvas(move |rect, _, _| bounds.set(rect), |_, _, _, _| {})
        .absolute().top_0().left_0().size_full()
}

struct CardDrag {
    key: AppKey,
    size: Size<Pixels>,
    grab: Point<Pixels>,
    target: Option<Category>,
    slot: MeasuredBounds,
}

#[derive(Debug, PartialEq, Eq)]
enum RowPlacement {
    App,
    Origin,
    Destination,
}

// Keep the live session order so a drop replaces the slot without reordering the column.
fn placement(config: &Config, key: &str, column: Category, drag: Option<&CardDrag>) -> Option<RowPlacement> {
    if config.hidden_apps.contains(key) {
        return None;
    }
    let home = config.category_of(key) == column;
    match drag.filter(|d| d.key == key) {
        Some(d) if d.target == Some(column) => Some(RowPlacement::Destination),
        Some(_) => home.then_some(RowPlacement::Origin),
        None => home.then_some(RowPlacement::App),
    }
}

const SETTLE: Duration = Duration::from_millis(220);

struct Landing {
    key: AppKey,
    delta: Point<Pixels>,
    started: std::time::Instant,
}

#[derive(Clone)]
struct AppCard {
    name: SharedString,
    category: Category,
    active: bool,
    volume: f32,
    palette: Palette,
}

impl AppCard {
    fn row(&self, slider: impl IntoElement) -> Div {
        let p = self.palette;
        v_flex()
            .pt(px(2.))
            .child(
                h_flex()
                    .gap(px(8.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .child(div().flex_1().min_w_0().truncate().text_color(if self.active { p.ink } else { p.sub }).child(self.name.clone()))
                    .child(div().text_color(p.sub).child(format!("{:.0}%", self.volume * 100.))),
            )
            .child(slider)
    }
}

struct DragPreview {
    card: AppCard,
    size: Size<Pixels>,
    grab_y: Pixels,
}

// GPUI paints the preview above the normal page clip, including over window controls.
fn drag_top(pointer_y: Pixels, grab_y: Pixels) -> Pixels {
    (pointer_y - grab_y).max(TITLE_BAR_HEIGHT + px(8.))
}

impl Render for DragPreview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.card.palette;
        // Passive, to keep the preview out of slider focus and pointer handling.
        let bar = thin(self.card.volume.clamp(0., 1.), p.color(Tone::Group(self.card.category)), &p);
        let (size, grab_y, pointer_y) = (self.size, self.grab_y, window.mouse_position().y);
        // (it is outside the window's root, which would give it the font)
        let preview = self.card.row(bar).absolute().font_family(look::FONT).rounded(px(16.)).bg(p.pop).text_color(p.ink).shadow_lg();
        // The root follows the pointer. Position the child within it to respect the title bar.
        div().w(size.width).h(size.height).child(preview.with_animation("lift", entrance(0.7, 0), move |row, t| {
            let (wide, high) = (px(12. * t), px(6. * t));
            let top = drag_top(pointer_y, grab_y + high) - (pointer_y - grab_y);
            row.left(-wide).top(top).px(wide).pt(px(2.) + high).w(size.width + wide * 2.).h(size.height + high * 2.)
        }))
    }
}

impl Frame {
    /// Whether the engine is on this device, whichever is chosen.
    fn has_engine(&self, id: &str) -> bool {
        let id = id.to_ascii_lowercase();
        self.engine_on.iter().any(|guid| id.ends_with(guid))
    }
}
/// What the window draws, copied out of `Shared` once per frame.
struct Frame {
    devices: Vec<crate::studio::Device>,
    engine: [crate::shared::Health; 2],
    engine_on: Vec<String>,
    setting_up: bool,
    setup_error: Option<String>,
    status: [String; 5],
    mic_peak: f32,
    hardware: Option<(String, f32, bool, f32)>,
    monitor: bool,
    config: Config,
    apps: Vec<LiveApp>,
    headset: Option<Headset>,
    balance: Balance,
    engine_error: Option<String>,
}

pub struct MixerWindow {
    studio: StudioUi,
    shared: Shared,
    page: Page,
    /// Counts the pages opened, so that each comes in anew, and from which side the last one did.
    turn: usize,
    from_below: bool,
    scroll: ScrollHandle,
    /// The uninstall button was clicked, and what it does is being shown.
    uninstalling: bool,
    drag: Option<CardDrag>,
    landing: Option<Landing>,
    columns: [MeasuredBounds; 4],
    sources: Sources,
    look: Palette,
    categories: [Entity<SliderState>; 4],
    apps: HashMap<AppKey, Entity<SliderState>>,
    wheel: Entity<SliderState>,
    new_rule: Entity<InputState>,
    search: Entity<InputState>,
    filter: AppFilter,
    /// The volumes the sliders were last set to from `Shared`, to tell a change made elsewhere (the engine learning a
    /// volume set in Windows' mixer) from one the user is making.
    shown: HashMap<AppKey, f32>,
    _subscriptions: Vec<Subscription>,
}

impl MixerWindow {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = shared.lock().config.clone();
        let categories =
            Category::ALL.map(|c| cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(config.channel(c).volume * 100.)));
        let wheel = cx.new(|_| SliderState::new().min(-100.).max(100.).step(1.).default_value(config.manual_chatmix * 100.));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search apps"));
        let new_rule = cx.new(|cx| InputState::new(window, cx).placeholder("game.exe"));

        let mut subscriptions = Vec::new();
        for (i, state) in categories.iter().enumerate() {
            let c = Category::ALL[i];
            subscriptions.push(cx.subscribe(state, move |this, _, e: &SliderEvent, cx| {
                let v = slider_value(e) / 100.;
                this.change(|cfg| cfg.channel_mut(c).volume = v);
                cx.notify();
            }));
        }
        subscriptions.push(cx.subscribe(&wheel, |this, _, e: &SliderEvent, cx| {
            let v = slider_value(e) / 100.;
            // (it snaps to the middle, where Game and Chat are both full)
            this.change(|cfg| cfg.manual_chatmix = if v.abs() < 0.04 { 0. } else { v });
            cx.notify();
        }));
        subscriptions.push(cx.subscribe_in(&new_rule, window, |this, state, e: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.add_rule(state, window, cx);
            }
        }));
        subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| this.refresh_look(window, cx)));

        let sources = Sources::default();
        let look = look::resolve(&sources, config.theme.is_dark(look::is_dark(window.appearance())));
        look::apply(&look, window, cx);

        let studio = StudioUi::new(&config.studio, window, cx, &mut subscriptions);
        let mut this = MixerWindow {
            studio,
            shared,
            page: Page::Mixer,
            turn: 0,
            from_below: true,
            scroll: ScrollHandle::new(),
            uninstalling: false,
            drag: None,
            landing: None,
            columns: Default::default(),
            sources,
            look,
            categories,
            apps: HashMap::new(),
            wheel,
            new_rule,
            search,
            filter: AppFilter::All,
            shown: HashMap::new(),
            _subscriptions: subscriptions,
        };
        this.follow_sources(window, cx);
        this.tick(window, cx);
        this
    }

    /// Goes to a page, which comes in from the side it lies on in the navigation.
    fn open(&mut self, page: Page) {
        self.studio.picker = None;
        if page == self.page {
            return;
        }
        let place = |p: Page| Page::ALL.iter().position(|x| *x == p);
        self.from_below = place(page) > place(self.page);
        self.turn += 1;
        self.uninstalling = false;
        self.scroll.set_offset(Default::default());
        self.page = page;
        self.studio.opened(page);
    }

    /// Changes the config and marks it for saving.
    fn change(&self, f: impl FnOnce(&mut Config)) {
        let mut s = self.shared.lock();
        let before = s.config.clone();
        f(&mut s.config);
        if s.config != before {
            s.dirty = true;
        }
    }

    // ------------------------------------------------------------ the look

    fn dark(&self, window: &Window) -> bool {
        self.shared.lock().config.theme.is_dark(look::is_dark(window.appearance()))
    }

    fn refresh_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = look::resolve(&self.sources, self.dark(window));
        if next != self.look {
            self.look = next;
            look::apply(&next, window, cx);
        }
        cx.notify();
    }

    fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.change(|c| c.theme = theme);
        self.refresh_look(window, cx);
    }

    /// rustyfiles' accent, read now and every few seconds (off this thread), so a change made in
    /// rustyfiles' Settings shows here too.
    fn follow_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let sources = cx.background_executor().spawn(async { look::read_sources() }).await;
                let go_on = this.update_in(cx, |t, window, cx| {
                    if t.sources != sources {
                        t.sources = sources;
                        t.refresh_look(window, cx);
                    }
                });
                if go_on.is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(4)).await;
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ keeping up with the engine

    /// Twenty times a second: the meters move and the wheel turns. Sliders follow volumes changed elsewhere.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                if this.update_in(cx, |t, window, cx| t.sync_sliders(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn sync_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (config, apps, headset_live, peak, hardware) = {
            let s = self.shared.lock();
            (s.config.clone(), s.apps.clone(), s.config.use_wheel && s.headset.is_some(), s.mic_peak, s.hardware.clone())
        };
        self.studio.sync(&config.studio, peak, hardware, window, cx);
        for app in &apps {
            let v = config.app_volume(&app.key) * 100.;
            let state = self.app_slider(&app.key, v, cx);
            if self.shown.get(&app.key).is_none_or(|old| (old - v).abs() > 0.5) {
                state.update(cx, |s, cx| s.set_value(v, window, cx));
                self.shown.insert(app.key.clone(), v);
            }
        }
        if !headset_live {
            let v = config.manual_chatmix * 100.;
            if (slider_now(&self.wheel, cx) - v).abs() > 0.5 {
                self.wheel.update(cx, |s, cx| s.set_value(v, window, cx));
            }
        }
        cx.notify();
    }

    /// The slider of an app's own volume, made the first time the app plays.
    fn app_slider(&mut self, key: &AppKey, value: f32, cx: &mut Context<Self>) -> Entity<SliderState> {
        if let Some(s) = self.apps.get(key) {
            return s.clone();
        }
        let state = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(value));
        let k = key.clone();
        let sub = cx.subscribe(&state, move |this, _, e: &SliderEvent, cx| {
            let v = slider_value(e);
            this.shown.insert(k.clone(), v);
            this.change(|cfg| {
                cfg.app_volume.insert(k.clone(), v / 100.);
            });
            cx.notify();
        });
        self._subscriptions.push(sub);
        self.shown.insert(key.clone(), value);
        self.apps.insert(key.clone(), state.clone());
        state
    }

    fn add_rule(&mut self, state: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let text = state.read(cx).value().trim().to_lowercase();
        if text.is_empty() {
            return;
        }
        let key = if text.ends_with(".exe") { text } else { format!("{text}.exe") };
        self.change(|c| {
            let to = c.unassigned;
            c.assign.insert(key, to);
        });
        state.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn frame(&self) -> Frame {
        let s = self.shared.lock();
        Frame {
            hardware: s.hardware.clone(),
            devices: s.devices.clone(),
            engine: s.engine.clone(),
            engine_on: s.engine_on.clone(),
            setting_up: s.setting_up,
            setup_error: s.setup_error.clone(),
            status: s.status.clone(),
            mic_peak: s.mic_peak,
            monitor: s.monitor_until.is_some_and(|t| t > std::time::Instant::now()),
            config: s.config.clone(),
            apps: s.apps.clone(),
            headset: s.headset.clone(),
            balance: s.balance(),
            engine_error: s.engine_error.clone(),
        }
    }
}

fn slider_value(e: &SliderEvent) -> f32 {
    match e {
        SliderEvent::Change(v) | SliderEvent::Release(v) => v.start(),
    }
}

fn slider_now(state: &Entity<SliderState>, cx: &App) -> f32 {
    match state.read(cx).value() {
        SliderValue::Single(v) => v,
        SliderValue::Range(_, v) => v,
    }
}

/// The window's HWND (0 elsewhere or without one).
pub(crate) fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

impl Render for MixerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.drag = None;
        } else if let Some(drag) = &mut self.drag {
            drag.target = Category::ALL.into_iter()
                .find(|c| self.columns[c.index()].get().contains(&window.mouse_position()));
        }
        if self.landing.as_ref().is_some_and(|l| l.started.elapsed() >= SETTLE) {
            self.landing = None;
        }
        let f = self.frame();
        let p = self.look;
        let page = match self.page {
            Page::Mixer => self.mixer_page(&f, &p, window, cx),
            Page::Equalizer => self.eq_page(&f, &p, window, cx),
            Page::Profiles => self.profiles_page(&f, &p, window, cx),
            Page::Microphone => self.mic_page(&f, &p, window, cx),
            Page::Apps => self.apps_page(&f, &p, window, cx),
            Page::Headset => self.headset_page(&f, &p, window, cx),
            Page::Settings => self.settings_page(&f, &p, cx),
        };
        let from = if self.from_below { 16. } else { -16. };
        v_flex()
            .size_full()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.studio.picker.take().is_some() {
                    cx.stop_propagation();
                    cx.notify();
                } else if event.keystroke.key == "escape" && this.drag.take().is_some() {
                    cx.stop_active_drag(window);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .bg(p.bg)
            .text_color(p.ink)
            .text_size(px(15.))
            .child(
                TitleBar::new()
                    .bg(p.bg)
                    .border_color(p.bg)
                    .text_color(p.sub)
                    .child(div().pl(px(6.)).text_size(px(14.)).font_semibold().text_color(p.ink).child("RustyMix")),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .gap(px(12.))
                    .pt(px(4.))
                    .pl(px(10.))
                    .child(self.navigation(&p, cx))
                    .child(
                        div()
                            .id(("page", self.turn))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                v_flex()
                                    .relative()
                                    .min_h_full()
                                    .gap(px(14.))
                                    // (the first two leave room for the ring around what the keyboard is on)
                                    .pt(px(4.))
                                    .pl(px(4.))
                                    .pr(px(18.))
                                    .pb(px(18.))
                                    .when_some(f.engine_error.clone(), |el, e| {
                                        el.child(div().text_color(p.danger).child(format!("The audio engine stopped: {e}")))
                                    })
                                    .child(page)
                                    .with_animation("enter", entrance(1., 0), move |el, t| {
                                        el.top(px(from * (1. - t))).opacity(0.25 + 0.75 * t)
                                    }),
                            ),
                    ),
            )
            // a click anywhere else closes an open menu, and does nothing more
            .when(self.studio.picker.is_some(), |el| {
                el.child(
                    deferred(div().absolute().left_0().right_0().bottom_0().top(TITLE_BAR_HEIGHT).occlude().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|t, _, _, cx| {
                            t.studio.picker = None;
                            cx.notify()
                        }),
                    ))
                    .with_priority(1),
                )
            })
    }
}

impl MixerWindow {
    fn navigation(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        const STEP: f32 = 66.;
        let at = Page::ALL.iter().position(|x| *x == self.page).unwrap_or(0);
        let ring = ring(p);
        v_flex()
            .id("navigation")
            .relative()
            .flex_none()
            .w(px(NAVIGATION))
            .mt(px(4.))
            .gap(px(4.))
            .overflow_y_scroll()
            .child(div().absolute().left_0().w(px(NAVIGATION)).h(px(62.)).rounded(px(18.)).bg(p.ink).with_spring(
                "place",
                slide(at as f32 * STEP),
                |el, y| el.top(px(y)),
            ))
            .children(Page::ALL.into_iter().map(|page| {
                let (on, over, ring) = (page == self.page, p.panel, ring.clone());
                let ink = if on { p.bg } else { p.sub };
                press(page.label(), p)
                    .role(Role::Tab)
                    .relative()
                    .flex_col()
                    .gap(px(5.))
                    .w(px(NAVIGATION))
                    .h(px(62.))
                    .rounded(px(18.))
                    .text_size(px(12.))
                    .line_height(px(15.))
                    .text_color(ink)
                    .when(on, |el| el.font_semibold())
                    .when(!on, |el| el.hover(move |s| s.bg(over)))
                    .focus_visible(move |s| s.shadow(ring.into_iter().map(|r| BoxShadow { inset: true, ..r }).collect()))
                    .child(icon(page.icon(), ink, 20.))
                    .child(page.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open(page);
                        cx.notify();
                    }))
            }))
    }

    // ------------------------------------------------------------ the Mixer page

    fn mixer_page(&mut self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let width = (room(window) - 48.) / 5.;
        let mut columns: Vec<AnyElement> =
            Category::ALL.into_iter().map(|c| self.category_column(c, width, f, p, cx).into_any_element()).collect();
        columns.push(self.mic_column(width, f, p, cx).into_any_element());
        let master = f.config.studio.master;
        let muted = f.config.studio.muted;
        v_flex()
            .flex_1()
            .gap(px(14.))
            .child(
                h_flex()
                    .gap(px(12.))
                    .child(self.chatmix(f, p))
                    .child(
                        h_flex()
                            .flex_basis(px(0.))
                            .flex_grow(3.)
                            .min_w_0()
                            .gap(px(12.))
                            .pl(px(20.))
                            .child(mute("mute-master", "everything", muted, p).on_click(cx.listener(|t, _, _, cx| {
                                t.change(|c| c.studio.muted = !c.studio.muted);
                                cx.notify()
                            })))
                            .child(div().font_bold().child("Master"))
                            .child(slider(
                                self.studio.master(),
                                "Master volume",
                                if muted { p.ink.opacity(0.25) } else { p.ink },
                                14.,
                                p,
                                cx,
                            ))
                            .child(div().w(px(42.)).flex().justify_end().font_bold().child(format!("{:.0}%", master * 100.))),
                    ),
            )
            .child(h_flex().flex_1().items_stretch().gap(px(12.)).children(columns))
    }

    fn chatmix(&self, f: &Frame, p: &Palette) -> impl IntoElement {
        let (game, chat) = (p.color(Tone::Group(Category::Game)), p.color(Tone::Group(Category::Chat)));
        let side = |name: &str, color, v: f32| {
            div().flex_none().font_bold().text_color(color).child(format!("{name} {:.0}%", v * 100.))
        };
        // -1 is all Game, 1 all Chat
        let at = f.balance.position().clamp(-1., 1.);
        let look = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(8.))
                    .h(px(14.))
                    .rounded(px(7.))
                    .bg(p.track)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .h_full()
                            .left(relative(0.5 + at.min(0.) / 2.))
                            .w(relative(at.abs() / 2.))
                            .bg(if at > 0. { chat } else { game }),
                    )
                    .child(div().absolute().top_0().h_full().left(relative(0.5)).ml(px(-1.)).w(px(2.)).bg(p.sub)),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(relative((at + 1.) / 2.))
                    .ml(px(-8.))
                    .w(px(16.))
                    .rounded(px(6.))
                    .border_x_3()
                    .border_color(p.bg)
                    .bg(p.ink),
            );
        // the wheel turns it: drawn, not a control
        let live = f.config.use_wheel && f.headset.is_some();
        h_flex()
            .flex_basis(px(0.))
            .flex_grow(2.)
            .min_w_0()
            .gap(px(12.))
            .child(side("Game", game, f.balance.game))
            .child(div().relative().flex_1().min_w_0().h(px(30.)).map(|el| {
                if live { el.child(look) } else { el.child(self.chatmix_pull(px(7.), look.into_any_element(), p)) }
            }))
            .child(side("Chat", chat, f.balance.chat))
    }

    fn chatmix_pull(&self, radius: Pixels, look: AnyElement, p: &Palette) -> Pull {
        Pull { state: self.wheel.clone(), axis: Axis::Horizontal, name: "ChatMix balance".into(), ring: p.accent, radius, look }
    }

    fn category_column(&mut self, c: Category, width: f32, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let tone = Tone::Group(c);
        let color = p.color(tone);
        let ch = f.config.channel(c).clone();
        let level = f.config.category_level(c, f.balance);
        let said = &f.status[c.index()];
        let note = if !said.is_empty() {
            said.clone()
        } else if ch.muted {
            format!("Set to {:.0}%", ch.volume * 100.)
        } else if (level - ch.volume).abs() > 0.005 {
            format!("{:.0}% effective", level * 100.)
        } else {
            String::new()
        };
        let mut rows = Vec::new();
        for app in &f.apps {
            let drag = self.drag.as_ref();
            match (placement(&f.config, &app.key, c, drag), drag) {
                (Some(RowPlacement::App), _) => rows.push(self.app_row(app, c, f, p, cx)),
                (Some(slot), Some(drag)) => {
                    let target = slot == RowPlacement::Destination;
                    rows.push(div().relative().h(drag.size.height).flex_none().rounded(px(12.))
                        .border_1().border_dashed().border_color(if target { color } else { p.track })
                        .when(target, |el| el.bg(color.opacity(0.12)).child(measure(drag.slot.clone())))
                        .into_any_element());
                }
                _ => {}
            }
        }
        // The loudest app here, after its own volume: it moves within what the fader lets through.
        let sound = f.apps.iter()
            .filter(|a| f.config.category_of(&a.key) == c && !f.config.hidden_apps.contains(&a.key))
            .map(|a| a.peak * f.config.app_volume(&a.key))
            .fold(0., f32::max);
        let empty = rows.is_empty();
        let lit = p.lit(tone);
        card(p.tint(tone))
            .id(("card", c as usize))
            .relative()
            .flex_1()
            .child(measure(self.columns[c.index()].clone()))
            .drag_over::<DraggedApp>(move |s, _, _, _| s.bg(lit))
            .on_drop(cx.listener(move |this, d: &DraggedApp, window, cx| {
                if let Some(drag) = this.drag.take()
                    && drag.target == Some(c) && !cx.reduce_motion()
                {
                    let pointer = window.mouse_position();
                    let origin = point(pointer.x - drag.grab.x, drag_top(pointer.y, drag.grab.y));
                    this.landing = Some(Landing {
                        key: d.key.clone(),
                        delta: origin - drag.slot.get().origin,
                        started: std::time::Instant::now(),
                    });
                }
                this.change(|cfg| {
                    if cfg.category_of(&d.key) != c {
                        cfg.assign.insert(d.key.clone(), c);
                    }
                });
                cx.notify();
            }))
            .child(
                self.column_head(
                    c.name(),
                    mute(("mute", c as usize), c.name(), ch.muted, p).on_click(cx.listener(move |this, _, _, cx| {
                        this.change(|cfg| {
                            let m = &mut cfg.channel_mut(c).muted;
                            *m = !*m;
                        });
                        cx.notify();
                    })),
                    self.device_button(c.index(), false, f, p, cx),
                    if ch.muted { None } else { Some(ch.volume) },
                    note,
                    color,
                    width,
                    p,
                ),
            )
            .child(fader(
                &self.categories[c.index()],
                format!("{} volume", c.name()),
                Level {
                    at: ch.volume,
                    live: if ch.muted { 0. } else { level.min(ch.volume) * sound.sqrt().min(1.) },
                    color,
                    ink: p.ink,
                    off: ch.muted,
                },
                c.index(),
                170.,
                p,
            ))
            .child(
                self.tail(c.index())
                    .when(empty, |el| el.child(note_line("Drag an app here", p)))
                    .children(rows),
            )
    }

    /// The name, the mute button, the device and the big number that head a column of the Mixer.
    #[allow(clippy::too_many_arguments)]
    fn column_head(
        &self,
        name: &'static str,
        mute: impl IntoElement,
        device: impl IntoElement,
        volume: Option<f32>,
        note: String,
        color: Hsla,
        width: f32,
        p: &Palette,
    ) -> Div {
        let (text, size) = match volume {
            Some(v) => (format!("{:.0}", v * 100.), (width * 0.28).clamp(44., 60.)),
            None => ("Muted".into(), (width * 0.22).clamp(30., 48.)),
        };
        v_flex()
            .flex_none()
            .pt(px(16.))
            .pl(px(18.))
            .pr(px((width * 0.085).min(16.)))
            .pb(px(12.))
            .child(h_flex().gap(px(4.)).child(div().flex_1().min_w_0().truncate().text_size(px(20.)).font_bold().child(name)).child(mute))
            .child(device)
            .child(div().pt(px(6.)).text_color(color).text_size(px(size)).line_height(px(60.)).font_bold().whitespace_nowrap().child(text))
            .child(div().h(px(20.)).truncate().text_size(px(14.)).line_height(px(20.)).text_color(p.sub).child(note))
    }

    /// The part of a column under its fader.
    fn tail(&self, place: usize) -> Stateful<Div> {
        v_flex().id(("tail", place)).flex_none().h(px(188.)).overflow_y_scroll().pt(px(12.)).px(px(18.)).pb(px(10.))
    }

    fn app_row(&mut self, a: &LiveApp, c: Category, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let volume = f.config.app_volume(&a.key);
        let card = AppCard { name: display_name(&a.key).into(), category: c, active: a.active, volume, palette: *p };
        let state = self.app_slider(&a.key, volume * 100., cx);
        let bounds = MeasuredBounds::default();
        let mixer = cx.weak_entity();
        let row = card.row(div().relative().h(px(26.)).child(Pull {
                state,
                axis: Axis::Horizontal,
                name: format!("{} volume", card.name).into(),
                ring: p.accent,
                radius: px(8.),
                look: thin(volume.clamp(0., 1.), p.color(Tone::Group(c)), p).into_any_element(),
            }))
            .id(SharedString::from(format!("app-{}", a.key)))
            .relative()
            .flex_none()
            .child(measure(bounds.clone()))
            .cursor_grab()
            .on_drag(DraggedApp { key: a.key.clone() }, move |app, grab, _, cx| {
                let size = bounds.get().size;
                let _ = mixer.update(cx, |this, cx| {
                    this.landing = None;
                    this.drag = Some(CardDrag {
                        key: app.key.clone(), size, grab, target: None, slot: Default::default(),
                    });
                    cx.notify();
                });
                cx.new(|_| DragPreview { card: card.clone(), size, grab_y: grab.y })
            });
        if let Some(landing) = self.landing.as_ref().filter(|l| l.key == a.key) {
            let delta = landing.delta;
            return deferred(row.with_animation("settle", Animation::new(SETTLE), move |row, t| {
                let remaining = 1. - settle(t);
                row.left(delta.x * remaining).top(delta.y * remaining)
            })).into_any_element();
        }
        row.into_any_element()
    }

    // ------------------------------------------------------------ Apps

    fn apps_page(&mut self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let pp = *p;
        let rows = self.filter.rows(&f.config, &f.apps, &self.search.read(cx).value());
        let filter = self.filter;
        v_flex()
            .gap(px(14.))
            .child(
                heading("Apps")
                    .child(div().flex_1().min_w(px(180.)).text_color(p.sub).child("Hidden apps are muted and removed from the Mixer."))
                    .child(field(&self.search, "Search apps", p.panel, true, p, window, cx).w(px(280.))),
            )
            .child(
                panel(p)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(14.))
                    .gap_y(px(10.))
                    .py(px(10.))
                    .pl(px(20.))
                    .pr(px(12.))
                    .child(div().font_semibold().child("New apps go to"))
                    .child(self.category_chips("new", f.config.unassigned, p, cx, |cfg, c| cfg.unassigned = c))
                    .child(div().flex_1())
                    .child(field(&self.new_rule, "Program to add", p.hi, false, p, window, cx).w(px(170.)))
                    .child(button("add-rule", "Add", p).on_click(cx.listener(|this, _, window, cx| {
                        let state = this.new_rule.clone();
                        this.add_rule(&state, window, cx);
                    }))),
            )
            .child(h_flex().flex_wrap().gap(px(6.)).children(AppFilter::OPTIONS.into_iter().map(|(choice, label)| {
                chip(label, label, filter == choice, [p.ink, p.bg, p.panel], 40., p).on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = choice;
                    cx.notify();
                }))
            })))
            .when(rows.is_empty(), |el| el.child(nothing("No apps match this search and filter.", p)))
            .child(v_flex().gap(px(6.)).children(rows.into_iter().map(|(k, playing)| {
                let c = f.config.category_of(&k);
                let has_rule = f.config.assign.contains_key(&k);
                let hidden = f.config.hidden_apps.contains(&k);
                let name = display_name(&k);
                let (key, hide_key, forget_key) = (k.clone(), k.clone(), k.clone());
                h_flex()
                    .items_stretch()
                    .min_h(px(64.))
                    .rounded(px(20.))
                    .bg(pp.panel)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .w(px(64.))
                            .rounded_l(px(20.))
                            .bg(pp.color(Tone::Group(c)))
                            .text_color(pp.on)
                            .text_size(px(24.))
                            .font_bold()
                            .when(hidden, |el| el.opacity(0.35))
                            .child(name.chars().next().map(String::from).unwrap_or_default()),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(14.))
                            .pl(px(14.))
                            .pr(px(12.))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().font_semibold().child(name.clone()))
                                    .child(div().truncate().text_size(px(14.)).text_color(pp.sub).child(if hidden {
                                        format!("{k} · muted")
                                    } else if playing {
                                        format!("{k} · playing")
                                    } else {
                                        k.clone()
                                    })),
                            )
                            .child(self.category_chips(SharedString::from(format!("rule-{k}")), c, &pp, cx, move |cfg, c| {
                                cfg.assign.insert(key.clone(), c);
                            }))
                            .child(
                                toggle(SharedString::from(format!("hidden-{k}")), "Hidden", hidden, &pp)
                                    .ml(px(8.))
                                    .text_size(px(14.))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.change(|cfg| {
                                            if !cfg.hidden_apps.remove(&hide_key) {
                                                cfg.hidden_apps.insert(hide_key.clone());
                                            }
                                        });
                                        cx.notify();
                                    })),
                            )
                            // (its place stays, or the rows would not line up)
                            .child(div().flex_none().size(px(44.)).when(has_rule, |el| {
                                let over = pp.hi;
                                el.child(
                                    press(SharedString::from(format!("forget-{k}")), &pp)
                                        .aria_label(format!("Forget the group of {name}"))
                                        .size(px(44.))
                                        .rounded_full()
                                        .hover(move |s| s.bg(over))
                                        .child(icon("icons/x.svg", pp.sub, 16.))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.change(|cfg| {
                                                cfg.assign.remove(&forget_key);
                                            });
                                            cx.notify();
                                        })),
                                )
                            })),
                    )
            })))
    }

    /// Game · Chat · Media · Aux, the chosen one in its colour.
    fn category_chips(
        &self,
        id: impl Into<SharedString>,
        current: Category,
        p: &Palette,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Config, Category) + Clone + 'static,
    ) -> impl IntoElement {
        let id: SharedString = id.into();
        h_flex().flex_none().gap(px(4.)).children(Category::ALL.into_iter().map(|c| {
            let set = set.clone();
            chip(
                SharedString::from(format!("{id}-{}", c.name())),
                c.name(),
                c == current,
                [p.color(Tone::Group(c)), p.on, p.hi],
                36.,
                p,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change(|cfg| set(cfg, c));
                cx.notify();
            }))
        }))
    }

    // ------------------------------------------------------------ Headset

    fn headset_page(&self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let live = f.headset.as_ref().filter(|_| f.config.use_wheel);
        let (status, help) = match (live, f.config.use_wheel) {
            (Some(h), _) => (
                format!("{} connected", h.name),
                "Turn the ChatMix wheel on your headset to balance Game and Chat.",
            ),
            (None, true) => (
                "No SteelSeries wheel found".into(),
                "Drag here, or use the ChatMix slider on the Mixer page. It works with any headset or speakers.",
            ),
            (None, false) => (
                "Wheel not in use".into(),
                "Drag here, or use the ChatMix slider on the Mixer page. It works with any headset or speakers.",
            ),
        };
        let percent = |v: f32| format!("{:.0}%", v * 100.);
        let level = |name: &'static str, c: Category, text: String, under: &'static str, v: f32, place: usize| {
            let color = p.color(Tone::Group(c));
            card(p.tint(Tone::Group(c)))
                .flex_1()
                .child(
                    v_flex()
                        .pt(px(20.))
                        .px(px(20.))
                        .pb(px(12.))
                        .child(div().text_size(px(20.)).font_bold().child(name))
                        .child(div().pt(px(4.)).text_size(px(52.)).line_height(px(60.)).font_bold().whitespace_nowrap().text_color(color).child(text))
                        .child(div().h(px(20.)).text_size(px(14.)).line_height(px(20.)).text_color(p.sub).child(under)),
                )
                .child(div().relative().flex_1().min_h(px(200.)).rounded_b(px(26.)).bg(p.well).child(
                    // The colour is as tall as the well and only its lower part shows, so that it keeps the card's round corners.
                    div().absolute().left_0().right_0().bottom_0().overflow_hidden().with_animation(
                        ("grow", place),
                        entrance(1.7, place),
                        move |el, t| {
                            let part = (v * t).clamp(0.001, 1.);
                            el.h(relative(part)).child(
                                div().absolute().left_0().right_0().bottom_0().h(relative(1. / part)).rounded_b(px(26.)).bg(color),
                            )
                        },
                    ),
                ))
        };
        let at = f.balance.position().clamp(-1., 1.);
        let dial = panel(p)
            .rounded(px(26.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .p(px(24.))
            .child(
                div()
                    .relative()
                    .size(px(300.))
                    .child({
                        let look = div().absolute().top_0().left_0().size_full().child(dial(at, p)).child(
                            v_flex()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .child(div().text_size(px(26.)).line_height(px(32.)).font_bold().child("ChatMix"))
                                .child(div().text_color(p.sub).child(if at.abs() < 0.005 {
                                    "Balanced"
                                } else if at > 0. {
                                    "Toward Chat"
                                } else {
                                    "Toward Game"
                                })),
                        );
                        if live.is_some() {
                            look.into_any_element()
                        } else {
                            self.chatmix_pull(px(150.), look.into_any_element(), p).into_any_element()
                        }
                    }),
            )
            .child(div().max_w(px(340.)).text_center().line_height(relative(1.45)).text_color(p.sub).child(help));
        let levels = h_flex()
            .items_stretch()
            .gap(px(12.))
            .min_w_0()
            .child(level("Game", Category::Game, percent(f.balance.game), "", f.balance.game, 0))
            .child(level("Chat", Category::Chat, percent(f.balance.chat), "", f.balance.chat, 1))
            .when_some(live, |el, h| {
                let (text, under) = match h.battery {
                    Some(b) => (format!("{b}%"), if h.charging { "Charging" } else { "" }),
                    None => ("–".into(), "Headset off"),
                };
                el.child(level("Battery", Category::Aux, text, under, f32::from(h.battery.unwrap_or(0)) / 100., 2))
            });
        let wide = room(window) >= 792.;
        let switch = |id: &'static str, name: &'static str, on: bool, set: fn(&mut Config, bool)| {
            toggle(id, name, on, p).on_click(cx.listener(move |this, _, _, cx| {
                this.change(|c| set(c, !on));
                cx.notify();
            }))
        };
        v_flex()
            .flex_1()
            .gap(px(14.))
            .child(heading("Headset").child(
                h_flex().gap(px(8.)).text_color(p.sub).child(dot(if live.is_some() { p.ok() } else { p.track })).child(status),
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .when(!wide, |el| el.flex_col())
                    .gap(px(12.))
                    .child(dial.when(wide, |el| el.flex_basis(px(0.)).flex_grow(2.)))
                    .child(levels.when(wide, |el| el.flex_basis(px(0.)).flex_grow(3.)).when(!wide, |el| el.min_h(px(320.)))),
            )
            .child(
                panel(p)
                    .flex()
                    .flex_wrap()
                    .gap_x(px(44.))
                    .gap_y(px(4.))
                    .py(px(12.))
                    .px(px(20.))
                    .child(switch("use-wheel", "Use the SteelSeries ChatMix wheel", f.config.use_wheel, |c, on| c.use_wheel = on))
                    .child(switch("wheel-media", "Toward Chat also lowers Media", f.config.wheel_moves_media, |c, on| {
                        c.wheel_moves_media = on
                    }))
                    .child(switch("wheel-aux", "Toward Chat also lowers Aux", f.config.wheel_moves_aux, |c, on| c.wheel_moves_aux = on)),
            )
    }

    // ------------------------------------------------------------ Settings

    fn settings_page(&self, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> Div {
        let (tray, start, start_hidden) = (f.config.close_to_tray, f.config.start_with_windows, f.config.start_hidden);
        let words = |name: &'static str, about: &'static str| {
            v_flex().flex_1().min_w_0().child(div().font_semibold().child(name)).child(note(about, p))
        };
        let row = |name: &'static str, about: &'static str, control: AnyElement| {
            h_flex().gap(px(16.)).min_h(px(66.)).py(px(8.)).child(words(name, about)).child(control)
        };
        v_flex()
            .w_full()
            .max_w(px(730.))
            .gap(px(14.))
            .child(heading("Settings"))
            .child(
                panel(p)
                    .rounded(px(26.))
                    .py(px(6.))
                    .px(px(20.))
                    .child(row(
                        "Theme",
                        match f.config.theme {
                            ThemeChoice::System => "Follows Windows",
                            ThemeChoice::Light => "Always light",
                            ThemeChoice::Dark => "Always dark",
                        },
                        Segments {
                            id: "theme",
                            names: ThemeChoice::ALL.map(ThemeChoice::name),
                            at: ThemeChoice::ALL.iter().position(|t| *t == f.config.theme).unwrap_or(0),
                            width: 80.,
                            back: p.hi,
                            fill: p.ink,
                            ink: p.bg,
                        }
                        .show(p, cx, |t, i, window, cx| t.set_theme(ThemeChoice::ALL[i], window, cx))
                        .into_any_element(),
                    ))
                    .child(
                        row(
                            "Close to tray",
                            "Keep RustyMix running in the notification area when the window is closed.",
                            lone_toggle("close-to-tray", "Close to tray", tray, p)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change(|c| c.close_to_tray = !tray);
                                    cx.notify();
                                }))
                                .into_any_element(),
                        )
                        .border_t_1()
                        .border_color(p.hi),
                    )
                    .child(
                        row(
                            "Start with Windows",
                            "RustyMix is ready as soon as you sign in.",
                            lone_toggle("start", "Start with Windows", start, p)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let on = !start;
                                    this.change(|c| c.start_with_windows = on);
                                    // the Run key, off this thread
                                    cx.background_executor()
                                        .spawn(async move {
                                            if let Err(e) = crate::platform::set_start_with_windows(on) {
                                                log::warn!("start with Windows: {e}");
                                            }
                                        })
                                        .detach();
                                    cx.notify();
                                }))
                                .into_any_element(),
                        )
                        .border_t_1()
                        .border_color(p.hi),
                    )
                    .child(
                        row(
                            "Start hidden",
                            "Start in the notification area, without the window.",
                            lone_toggle("start-hidden", "Start hidden", start_hidden, p)
                                .when(start, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        this.change(|c| c.start_hidden = !start_hidden);
                                        cx.notify();
                                    }))
                                })
                                .when(!start, |el| el.tab_stop(false).cursor_default())
                                .into_any_element(),
                        )
                        .border_t_1()
                        .border_color(p.hi)
                        .when(!start, |el| el.opacity(0.4)),
                    ),
            )
            .child(
                panel(p)
                    .rounded(px(26.))
                    .py(px(6.))
                    .px(px(20.))
                    .child(row(
                        "Quit RustyMix",
                        "Apps get their own volume and output back. Closing the window keeps RustyMix running by the clock.",
                        button("quit", "Quit", p).on_click(|_, _, cx| crate::shutdown(cx)).into_any_element(),
                    ))
                    .child(
                        row(
                            "Uninstall RustyMix",
                            "Take RustyMix and everything it has added to Windows off this PC.",
                            if self.uninstalling {
                                div().into_any_element()
                            } else {
                                button("uninstall", "Uninstall…", p)
                                    .on_click(cx.listener(|t, _, _, cx| {
                                        t.uninstalling = true;
                                        t.scroll.scroll_to_bottom();
                                        cx.notify()
                                    }))
                                    .into_any_element()
                            },
                        )
                        .border_t_1()
                        .border_color(p.hi),
                    )
                    .when(self.uninstalling, |el| el.child(self.uninstall_question(f, p, cx))),
            )
    }
}

fn note_line(text: &'static str, p: &Palette) -> Div {
    div().py(px(10.)).text_size(px(14.)).text_color(p.sub).child(text)
}

/// Where a list has nothing to show.
fn nothing(text: impl Into<SharedString>, p: &Palette) -> Div {
    div().py(px(40.)).flex().justify_center().text_center().text_color(p.sub).child(text.into())
}

/// The ChatMix wheel: 270° around, Game on the left, Chat on the right, `at` from -1 to 1.
fn dial(at: f32, p: &Palette) -> impl IntoElement {
    let (game, chat) = (p.color(Tone::Group(Category::Game)), p.color(Tone::Group(Category::Chat)));
    let (hi, ink) = (p.hi, p.ink);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let unit = f32::from(bounds.size.width) / 200.;
            let center = bounds.center();
            // (0° points up)
            let around = |degrees: f32, radius: f32| {
                let (sin, cos) = degrees.to_radians().sin_cos();
                point(center.x + px(radius * unit * sin), center.y - px(radius * unit * cos))
            };
            let mut arc = |from: f32, to: f32, color: Hsla| {
                let mut path = PathBuilder::stroke(px(20. * unit));
                path.move_to(around(from, 80.));
                path.arc_to(point(px(80. * unit), px(80. * unit)), px(0.), (to - from).abs() > 180., to > from, around(to, 80.));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color)
                }
            };
            arc(-135., 0., game.opacity(0.28));
            arc(0., 135., chat.opacity(0.28));
            if at.abs() > 0.005 {
                arc(0., 135. * at, if at > 0. { chat } else { game });
            }
            let inner = px(58. * unit);
            let disc = Bounds { origin: center - point(inner, inner), size: size(inner * 2., inner * 2.) };
            window.paint_quad(fill(disc, hi).corner_radii(inner));
            let mut needle = PathBuilder::stroke(px(7. * unit));
            needle.move_to(around(135. * at, 91.));
            needle.line_to(around(135. * at, 69.));
            if let Ok(path) = needle.build() {
                window.paint_path(path, ink)
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::{CardDrag, Category, Config, RowPlacement, TITLE_BAR_HEIGHT, drag_top, placement, px};

    #[test]
    fn dragged_card_stays_below_the_title_bar() {
        assert_eq!(drag_top(px(200.), px(50.)), px(150.));
        assert_eq!(drag_top(px(12.), px(80.)), TITLE_BAR_HEIGHT + px(8.));
    }
    use Category::{Game, Media};
    use RowPlacement::{App as Card, Destination, Origin};

    #[test]
    fn drag_slots_match_the_committed_order_and_cancel_restores_the_card() {
        let mut config = Config::default();
        let key = "firefox.exe";
        config.assign.insert(key.into(), Media);
        let drag = CardDrag {
            key: key.into(),
            size: Default::default(),
            grab: Default::default(),
            target: Some(Game),
            slot: Default::default(),
        };
        let rows = |cfg: &Config, column, drag: Option<&CardDrag>| {
            ["cs2.exe", key, "steam.exe"].into_iter()
                .filter_map(|k| placement(cfg, k, column, drag)).collect::<Vec<_>>()
        };
        assert_eq!(rows(&config, Media, Some(&drag)), [Origin]);
        assert_eq!(rows(&config, Game, Some(&drag)), [Card, Destination, Card]);
        assert_eq!(rows(&config, Media, None), [Card]);
        assert_eq!(rows(&config, Game, None), [Card, Card]);
        config.assign.insert(key.into(), Game);
        assert_eq!(rows(&config, Game, None), [Card, Card, Card]);
        assert_eq!(rows(&config, Game, Some(&drag)), [Card, Destination, Card]);
        config.hidden_apps.insert(key.into());
        assert_eq!(rows(&config, Game, Some(&drag)), [Card, Card]);
    }
}
