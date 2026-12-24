//! Mixer, app assignments, headset controls and settings in the rustyfiles window frame.
//!
//! Nothing here waits: the engine and the headset reader run on their own threads and meet the window in `Shared`, which
//! is held only to copy in or out.

mod studio_ui;
use studio_ui::StudioUi;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::glass::{Glass, Poll};
use crate::look::{self, Look, Palette, Sources};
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
            Page::Mixer => "icons/sliders-horizontal.svg",
            Page::Equalizer => "icons/audio-lines.svg",
            Page::Profiles => "icons/library.svg",
            Page::Microphone => "icons/mic.svg",
            Page::Apps => "icons/layout-grid.svg",
            Page::Headset => "icons/headset.svg",
            Page::Settings => "icons/settings.svg",
        }
    }
}

fn category_icon(c: Category) -> &'static str {
    match c {
        Category::Game => "icons/gamepad-2.svg",
        Category::Chat => "icons/headset.svg",
        Category::Media => "icons/music.svg",
        Category::Aux => "icons/sliders-vertical.svg",
    }
}

fn theme_icon(t: ThemeChoice) -> &'static str {
    match t {
        ThemeChoice::System => "icons/monitor.svg",
        ThemeChoice::Light => "icons/sun.svg",
        ThemeChoice::Dark => "icons/moon.svg",
    }
}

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
    peak: f32,
    palette: Palette,
}

impl AppCard {
    fn row(&self, slider: impl IntoElement) -> Div {
        let (p, c, vol, name) = (self.palette, self.category, self.volume, &self.name);
        let color = p.category(c);
        v_flex()
            .gap(px(7.))
            .px(px(10.))
            .py(px(9.))
            .rounded(px(6.))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .child(
                h_flex()
                    .gap(px(9.))
                    .items_center()
                    .child(
                        div()
                            .size(px(22.))
                            .flex_none()
                            .rounded(px(6.))
                            .bg(p.category_soft(c))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_bold()
                            .text_color(color)
                            .child(name.chars().next().map(String::from).unwrap_or_default()),
                    )
                    .child(div().flex_1().min_w_0().text_sm().truncate().text_color(if self.active { p.text } else { p.text_secondary }).child(name.clone()))
                    .child(div().text_xs().text_color(p.text_secondary).child(format!("{:.0}%", vol * 100.))),
            )
            .child(slider)
            .child(bar(p.track(), color, self.peak, px(3.)))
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
        let color = p.category(self.card.category);
        let volume = self.card.volume.clamp(0., 1.);
        // Passive controls keep the preview out of slider focus and pointer handling.
        let slider = div().relative().flex().items_center().h_6().w_full()
            .child(bar(p.track(), color, volume, px(6.)))
            .child(div().absolute().left(relative(volume)).ml(-px(7.)).size(px(14.))
                .rounded_full().border_1().border_color(color).bg(white()));
        let size = self.size;
        let pointer_y = window.mouse_position().y;
        let grab_y = self.grab_y;
        let preview = self.card.row(slider)
            .relative()
            .border_color(color)
            .text_color(p.text)
            .shadow_lg();
        // The root follows the pointer. Position the child within it to respect the title bar.
        div().w(size.width).h(size.height).child(
            preview.absolute().with_animation("lift", Animation::new(Duration::from_millis(110)), move |row, t| {
                let grow = size.width * (0.022 * t);
                let top = drag_top(pointer_y, grab_y + px(3.) * t) - (pointer_y - grab_y);
                row.left(-grow).top(top).w(size.width + grow * 2.).h(size.height + px(4.) * t)
            }),
        )
    }
}

/// What the window draws, copied out of `Shared` once per frame.
struct Frame {
    devices: Vec<crate::studio::Device>,
    engine: [crate::shared::Health; 2],
    setting_up: bool,
    setup_error: Option<String>,
    status: [String; 5],
    streams: [Vec<crate::shared::StreamRow>; 4],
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
    /// The uninstall button was clicked, and what it does is being shown.
    uninstalling: bool,
    drag: Option<CardDrag>,
    landing: Option<Landing>,
    columns: [MeasuredBounds; 4],
    sources: Sources,
    look: Look,
    glass: Glass,
    glass_shown: bool,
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
        let base_look = look::resolve(&sources, config.theme.is_dark(look::is_dark(window.appearance())));
        let look = if config.hyperglass_enabled { base_look } else { look::opaque(base_look) };
        look::apply(&look, window, cx);

        let studio = StudioUi::new(&config.studio, window, cx, &mut subscriptions);
        let mut this = MixerWindow {
            studio,
            shared,
            page: Page::Mixer,
            uninstalling: false,
            drag: None,
            landing: None,
            columns: Default::default(),
            sources,
            look,
            glass: Glass::default(),
            glass_shown: false,
            categories,
            apps: HashMap::new(),
            wheel,
            new_rule,
            search,
            filter: AppFilter::All,
            shown: HashMap::new(),
            _subscriptions: subscriptions,
        };
        this.start_glass(window, cx);
        this.follow_sources(window, cx);
        this.tick(window, cx);
        this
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
        let base = look::resolve(&self.sources, self.dark(window));
        let hyperglass_enabled = self.shared.lock().config.hyperglass_enabled;
        let next = if self.glass_shown {
            look::over_glass(base, self.sources.rf.hg[4])
        } else if !hyperglass_enabled {
            look::opaque(base)
        } else {
            base
        };
        if next != self.look {
            self.look = next;
            look::apply(&next, window, cx);
        }
        self.glass.set_dark(next.palette.dark);
        cx.notify();
    }

    fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.change(|c| c.theme = theme);
        self.refresh_look(window, cx);
    }

    fn set_hyperglass(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change(|c| c.hyperglass_enabled = enabled);
        if enabled {
            self.refresh_look(window, cx);
            self.start_glass(window, cx);
        } else {
            self.glass.stop();
            self.glass_shown = false;
            self.refresh_look(window, cx);
        }
        cx.notify();
    }

    /// rustyfiles' accent and HyperGlass look, read now and every few seconds (off this thread), so a change made in
    /// rustyfiles' Settings shows here too.
    fn follow_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let sources = cx.background_executor().spawn(async { look::read_sources() }).await;
                let go_on = this.update_in(cx, |t, window, cx| {
                    if t.sources != sources {
                        Glass::set_look(sources.rf.hg, sources.rf.hg_freeze_behind);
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

    /// HyperGlass, as rustyfiles and HyperTask start it: Mica while the engine starts, transparent with rustyfiles' washes
    /// once it draws, Mica for good if it fails.
    fn start_glass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shared.lock().config.hyperglass_enabled
            || !Glass::AVAILABLE
            || std::env::var_os("RUSTYFILES_NO_BACKDROP").is_some()
        {
            return;
        }
        Glass::set_look(self.sources.rf.hg, self.sources.rf.hg_freeze_behind);
        if !self.glass.start(hwnd_of(window), self.look.palette.dark) {
            log::warn!("HyperGlass did not start: {}", self.glass.failure().unwrap_or_default());
            return;
        }
        let generation = self.glass.generation();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(shown) = this.update(cx, |t, _| t.glass.shown()) else { break };
                cx.background_executor().timer(Duration::from_millis(if shown { 500 } else { 50 })).await;
                let Ok(go_on) = this.update_in(cx, |t, window, cx| match t.glass.poll(generation) {
                    Poll::Stop => false,
                    Poll::Starting => true,
                    Poll::Running { first } => {
                        if first {
                            t.glass_shown = true;
                            t.refresh_look(window, cx);
                        }
                        true
                    }
                    Poll::Failed => {
                        t.glass_shown = false;
                        // "Transparent" turns on an accent policy the Mica calls don't turn off: clear it first
                        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
                        t.look.material = WindowBackgroundAppearance::Opaque;
                        t.refresh_look(window, cx);
                        false
                    }
                }) else {
                    break;
                };
                if !go_on {
                    break;
                }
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
            setting_up: s.setting_up,
            setup_error: s.setup_error.clone(),
            status: s.status.clone(),
            streams: s.streams.clone(),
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

/// The window's HWND (0 elsewhere or without one), for HyperGlass.
pub(crate) fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// rustyfiles' rim light: a 1 px bright line along the top edge of a piece of glass.
fn rim(p: &Palette) -> Vec<BoxShadow> {
    vec![BoxShadow { color: p.rim(), offset: point(px(0.), px(1.)), blur_radius: px(0.), spread_radius: px(0.), inset: true }]
}

/// A tile: one piece of glass on the page.
fn tile(p: &Palette) -> Div {
    div().rounded(px(8.)).bg(p.tile_bg).border_1().border_color(p.border).shadow(rim(p))
}

fn icon(path: &'static str, color: Hsla) -> Icon {
    Icon::new(IconName::Info).path(path).small().text_color(color)
}

fn logo() -> impl IntoElement {
    use std::sync::{Arc, LazyLock};
    static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(ImageFormat::PNG, include_bytes!("../docs/icon.png").to_vec()))
    });
    img(Arc::clone(&LOGO)).size(px(20.)).flex_none()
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
        let p = self.look.palette;
        let page = if self.studio.picker.is_some() {
            self.devices_page(&f, &p, cx).into_any_element()
        } else {
            match self.page {
                Page::Equalizer => self.eq_page(&f, &p, cx).into_any_element(),
                Page::Profiles => self.profiles_page(&f, &p, cx).into_any_element(),
                Page::Microphone => self.mic_page(&f, &p, cx).into_any_element(),
                Page::Mixer => self.mixer_page(&f, &p, cx).into_any_element(),
                Page::Apps => self.apps_page(&f, &p, cx).into_any_element(),
                Page::Headset => self.headset_page(&f, &p, cx).into_any_element(),
                // (alone, or it would open below the edge of the window)
                Page::Settings if self.uninstalling => self.uninstall_tile(&f, &p, cx).into_any_element(),
                Page::Settings => self.settings_page(&f, &p, window, cx).into_any_element(),
            }
        };
        v_flex()
            .size_full()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.studio.picker.take().is_some() {
                    cx.notify();
                } else if event.keystroke.key == "escape" && this.drag.take().is_some() {
                    cx.stop_active_drag(window);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .bg(p.window_bg)
            .text_color(p.text)
            .child(TitleBar::new().bg(p.titlebar_bg).border_color(p.divider).child(self.title_bar()))
            .child(self.navigation(&p, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .id("page")
                            .flex_1()
                            .min_w_0()
                            .mx_2()
                            .my_2()
                            .rounded(px(8.))
                            .bg(p.content_bg)
                            .border_1()
                            .border_color(p.border)
                            .px(px(16.))
                            .py(px(12.))
                            .gap(px(18.))
                            .overflow_y_scroll()
                            .when_some(f.engine_error.clone(), |el, e| {
                                el.child(div().text_sm().text_color(p.danger).child(format!("The audio engine stopped: {e}")))
                            })
                            .child(page),
                    ),
            )
    }
}

impl MixerWindow {
    fn title_bar(&self) -> impl IntoElement {
        h_flex()
            .w_full()
            .h_full()
            .pl_1()
            .pr_2()
            .gap_2p5()
            .items_center()
            .child(logo())
            .child(div().text_sm().font_semibold().child("rustymix"))
            .child(div().flex_1())
    }

    /// System · Light · Dark, as a segmented control in Settings.
    fn theme_switch(&self, current: ThemeChoice, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let pp = *p;
        h_flex()
            .p(px(3.))
            .gap(px(2.))
            .rounded(px(8.))
            .bg(p.tile_bg)
            .border_1()
            .border_color(p.border)
            .children(ThemeChoice::ALL.into_iter().map(move |t| {
                let on = t == current;
                div()
                    .id(("theme", t as usize))
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .text_color(if on { pp.text } else { pp.text_secondary })
                    .when(on, |el| el.bg(pp.tab_active).border_1().border_color(pp.border).shadow(rim(&pp)))
                    .when(!on, |el| el.hover(|s| s.bg(pp.hover)))
                    .child(icon(theme_icon(t), if on { pp.text } else { pp.text_secondary }).xsmall())
                    .child(t.name())
                    .on_click(cx.listener(move |this, _, window, cx| this.set_theme(t, window, cx)))
            }))
    }

    fn navigation(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let pp = *p;
        h_flex().flex_none().justify_center().px_2().py_1().gap_1()
            .bg(p.sidebar_bg)
            .children(Page::ALL.into_iter().map(|page| {
                let on = page == self.page;
                div()
                    .id(page.label())
                    .relative()
                    .h(px(36.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_xs()
                    .when(on, |el| {
                        // rustyfiles' selection: a raised pill of glass with the accent bar at its left edge
                        el.bg(pp.tab_active).border_1().border_color(pp.border).shadow(rim(&pp)).child(
                            div().absolute().left(px(0.)).top(px(10.)).bottom(px(10.)).w(px(3.)).rounded(px(1.5)).bg(pp.accent),
                        )
                    })
                    .when(!on, |el| el.hover(|s| s.bg(pp.hover)))
                    .child(icon(page.icon(), if on { pp.accent } else { pp.text_secondary }))
                    .child(page.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.studio.picker = None;
                        this.page = page;
                        cx.notify();
                    }))
            }))
    }

    fn headset_card(&self, f: &Frame, p: &Palette) -> impl IntoElement {
        let (title, line, battery, dot) = match (&f.headset, f.config.use_wheel) {
            (Some(h), true) => {
                let line = match (h.battery, h.charging) {
                    (Some(b), true) => format!("Wheel connected · {b}% charging"),
                    (Some(b), false) => format!("Wheel connected · {b}%"),
                    (None, _) => "Wheel connected · headset off".into(),
                };
                (h.name.clone(), line, h.battery, p.ok())
            }
            _ => ("Manual balance".to_string(), "ChatMix is on screen".to_string(), None, p.text_tertiary),
        };
        tile(p)
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(h_flex().gap_2().items_center().text_sm().font_semibold().child(div().size(px(8.)).rounded_full().bg(dot)).child(title))
            .child(div().text_xs().text_color(p.text_secondary).child(line))
            .when_some(battery, |el, b| el.child(bar(p.track(), p.ok(), f32::from(b) / 100., px(4.))))
    }

    // ------------------------------------------------------------ the Mixer page

    fn mixer_page(&mut self, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let playing = f.apps.iter().filter(|a| a.active && !f.config.hidden_apps.contains(&a.key)).count();
        let mut cards: Vec<AnyElement> = Category::ALL.into_iter().map(|c| self.category_card(c, f, p, cx).into_any_element()).collect();
        cards.push(self.mic_strip(f, p, cx).into_any_element());
        v_flex()
            .gap(px(12.))
            .min_h_full()
            .child(
                h_flex()
                    .items_baseline()
                    .gap_3()
                    .child(div().text_xl().font_semibold().child("Mixer"))
                    .child(div().text_sm().text_color(p.text_secondary).child(match playing {
                        0 => "Nothing playing".to_string(),
                        1 => "1 app playing".to_string(),
                        n => format!("{n} apps playing"),
                    }))
                    .child(div().flex_1())
                    .when_some(f.headset.as_ref(), |el, h| el.child(div().text_xs().text_color(p.ok()).child(format!("{} connected", h.name)))),
            )
            .child(h_flex().gap_3().items_stretch()
                .child(self.master_strip(f, p, cx))
                .child(div().flex_1().child(self.chatmix_strip(f,p))))
            .child(h_flex().items_stretch().gap_2().children(cards))
    }

    fn chatmix_strip(&self, f: &Frame, p: &Palette) -> impl IntoElement {
        let live = f.config.use_wheel && f.headset.is_some();
        let (game, chat) = (p.category(Category::Game), p.category(Category::Chat));
        let side = |label: &'static str, color: Hsla, value: f32, right: bool| {
            v_flex()
                .w(px(64.))
                .gap_0p5()
                .when(right, |el| el.items_end())
                .child(div().text_xs().font_semibold().text_color(color).child(label))
                .child(div().text_lg().font_semibold().child(format!("{:.0}%", value * 100.)))
        };
        let middle = if live {
            // the wheel turns it: drawn, not a control
            let pos = (f.balance.position() + 1.) / 2.;
            div()
                .relative()
                .h(px(20.))
                .w_full()
                .child(
                    h_flex()
                        .absolute()
                        .top(px(7.))
                        .left_0()
                        .right_0()
                        .h(px(6.))
                        .rounded_full()
                        .overflow_hidden()
                        .child(div().h_full().w(relative(0.5)).bg(game))
                        .child(div().h_full().w(relative(0.5)).bg(chat)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .left(relative(pos))
                        .ml(px(-10.))
                        .size(px(20.))
                        .rounded_full()
                        .bg(white())
                        .border_4()
                        .border_color(if f.balance.position() > 0. { chat } else { game })
                        .shadow_md(),
                )
                .into_any_element()
        } else {
            Slider::new(&self.wheel).bg(p.accent).text_color(white()).accessibility_label("ChatMix balance").into_any_element()
        };
        tile(p)
            .px(px(18.))
            .py(px(14.))
            .flex()
            .items_center()
            .gap_4()
            .child(side("GAME", game, f.balance.game, false))
            .child(
                v_flex()
                    .flex_1()
                    .gap_1p5()
                    .child(div().text_xs().text_color(p.text_secondary).text_center().child(if live {
                        "ChatMix · following your headset’s wheel"
                    } else {
                        "ChatMix · drag to balance Game and Chat"
                    }))
                    .child(middle),
            )
            .child(side("CHAT", chat, f.balance.chat, true))
    }

    fn category_card(&mut self, c: Category, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let pp = *p;
        let color = p.category(c);
        let ch = f.config.channel(c).clone();
        let level = f.config.category_level(c, f.balance);
        let note = if ch.muted {
            "Muted".to_string()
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
                    rows.push(div().relative().h(drag.size.height).flex_none().rounded(px(6.))
                        .border_1().border_dashed().border_color(if target { color } else { p.border })
                        .when(target, |el| el.bg(p.category_soft(c)).child(measure(drag.slot.clone())))
                        .into_any_element());
                }
                _ => {}
            }
        }
        let empty = rows.is_empty();
        v_flex()
            .id(("card", c as usize))
            .relative()
            .child(measure(self.columns[c.index()].clone()))
            .flex_1()
            .min_w_0()
            .gap_3()
            .p(px(10.))
            .rounded(px(8.))
            .bg(p.tile_bg)
            .border_1()
            .border_color(p.border)
            .shadow(rim(p))
            .drag_over::<DraggedApp>(move |s, _, _, _| s.border_color(color).bg(pp.tile_hover))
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
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .child(div().size(px(32.)).rounded(px(8.)).bg(p.category_soft(c)).flex().items_center().justify_center().child(icon(category_icon(c), color)))
                    .child(div().flex_1().text_base().font_semibold().child(c.name()))
                    .child(
                        div()
                            .id(("mute", c as usize))
                            .size(px(32.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .when(ch.muted, |el| el.bg(pp.category_soft(c)))
                            .when(!ch.muted, |el| el.hover(|s| s.bg(pp.hover)))
                            .child(icon(if ch.muted { "icons/volume-x.svg" } else { "icons/volume-2.svg" }, if ch.muted { color } else { pp.text_secondary }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(|cfg| {
                                    let m = &mut cfg.channel_mut(c).muted;
                                    *m = !*m;
                                });
                                cx.notify();
                            })),
                    ),
            )
            .child(self.device_button(c.index(), false, f, p, cx))
            .child(self.profile_button(c.index(), f, p, cx))
            .child(self.fader(
                &self.categories[c.index()], c.name(), color, ch.volume, ch.muted,
                f.apps.iter()
                    .filter(|a| f.config.category_of(&a.key) == c && !f.config.hidden_apps.contains(&a.key))
                    .map(|a| a.peak * level * f.config.app_volume(&a.key))
                    .fold(0., f32::max),
                if f.status[c.index()].is_empty() { note } else { f.status[c.index()].clone() },
                p,
            ))
            .child(div().h(px(1.)).bg(p.border).mt_1())
            .when(empty, |el| el.child(div().py_2().text_sm().text_color(pp.text_secondary).child("Drag an app here")))
            .children(rows)
    }

    fn app_row(&mut self, a: &LiveApp, c: Category, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let volume = f.config.app_volume(&a.key);
        let card = AppCard {
            name: display_name(&a.key).into(),
            category: c,
            active: a.active,
            volume,
            peak: (a.peak * f.config.category_level(c, f.balance) * volume).clamp(0., 1.),
            palette: *p,
        };
        let slider = self.app_slider(&a.key, volume * 100., cx);
        let bounds = MeasuredBounds::default();
        let mixer = cx.weak_entity();
        let row = card.row(Slider::new(&slider).bg(p.category(c)).text_color(white())
                .accessibility_label(format!("{} volume", card.name)))
            .id(SharedString::from(format!("app-{}", a.key)))
            .relative()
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
                let remaining = (1. - t).powi(3);
                row.left(delta.x * remaining).top(delta.y * remaining)
                    .when(t < 0.8, |el| el.shadow_lg())
            })).into_any_element();
        }
        row.into_any_element()
    }

    // ------------------------------------------------------------ Apps

    fn apps_page(&mut self, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let pp = *p;
        let rows = self.filter.rows(&f.config, &f.apps, &self.search.read(cx).value());
        let filter = self.filter;
        let unassigned = f.config.unassigned;
        v_flex()
            .gap_4()
            .child(div().text_xl().font_semibold().child("Apps"))
            .child(div().text_sm().text_color(p.text_secondary).child(
                "Hidden apps are muted and removed from the Mixer. Show them again to restore their volume.",
            ))
            .child(
                tile(p)
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_sm().child("New apps go to"))
                    .child(self.category_chips("new", unassigned, p, cx, |cfg, c| cfg.unassigned = c))
                    .child(div().flex_1())
                    .child(div().w(px(200.)).child(Input::new(&self.new_rule).small()))
                    .child(
                        div()
                            .id("add-rule")
                            .px_3()
                            .h(px(28.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .text_sm()
                            .cursor_pointer()
                            .bg(p.accent)
                            .text_color(p.accent_text)
                            .child("Add")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let state = this.new_rule.clone();
                                this.add_rule(&state, window, cx);
                            })),
                    ),
            )
            .child(
                h_flex().gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.search).small().cleanable(true)))
                    .children(AppFilter::OPTIONS.into_iter().map(|(choice, label)| {
                        div().id(label).px_2().py_1().rounded(px(6.)).text_xs().cursor_pointer()
                            .when(filter == choice, |el| el.bg(pp.accent).text_color(pp.accent_text))
                            .when(filter != choice, |el| el.text_color(pp.text_secondary).hover(|s| s.bg(pp.hover)))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.filter = choice;
                                cx.notify();
                            }))
                    })),
            )
            .when(rows.is_empty(), |el| el.child(div().text_sm().text_color(pp.text_secondary).child("No apps match this search and filter.")))
            .children(rows.into_iter().map(|(k, playing)| {
                let c = f.config.category_of(&k);
                let has_rule = f.config.assign.contains_key(&k);
                let hidden = f.config.hidden_apps.contains(&k);
                let hide_key = k.clone();
                let key = k.clone();
                let forget_key = k.clone();
                tile(&pp)
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(display_name(&k)))
                            .child(div().text_xs().text_color(pp.text_secondary).truncate().child(if hidden { format!("{k} · muted") } else if playing { format!("{k} · playing") } else { k.clone() })),
                    )
                    .child(self.category_chips(SharedString::from(format!("rule-{k}")), c, &pp, cx, move |cfg, c| {
                        cfg.assign.insert(key.clone(), c);
                    }))
                    .child(Switch::new(SharedString::from(format!("hidden-{k}"))).small().checked(hidden).label("Hidden")
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.change(|cfg| {
                                if *on {
                                    cfg.hidden_apps.insert(hide_key.clone());
                                } else {
                                    cfg.hidden_apps.remove(&hide_key);
                                }
                            });
                            cx.notify();
                        })))
                    .child(
                        div()
                            .id(SharedString::from(format!("forget-{k}")))
                            .size(px(28.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(has_rule, |el| {
                                el.cursor_pointer().hover(|s| s.bg(pp.hover)).child(icon("icons/x.svg", pp.text_secondary)).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let k = forget_key.clone();
                                        this.change(|cfg| {
                                            cfg.assign.remove(&k);
                                        });
                                        cx.notify();
                                    },
                                ))
                            }),
                    )
            }))
    }

    /// Game · Chat · Media · Aux as chips, the chosen one lit in its colour.
    fn category_chips(
        &self,
        id: impl Into<SharedString>,
        current: Category,
        p: &Palette,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Config, Category) + Clone + 'static,
    ) -> impl IntoElement {
        let id: SharedString = id.into();
        let pp = *p;
        h_flex().gap_1().children(Category::ALL.into_iter().map(move |c| {
            let on = c == current;
            let set = set.clone();
            div()
                .id(SharedString::from(format!("{id}-{}", c.name())))
                .h(px(26.))
                .px_2p5()
                .rounded(px(13.))
                .flex()
                .items_center()
                .text_xs()
                .cursor_pointer()
                .border_1()
                .when(on, |el| el.bg(pp.category_soft(c)).border_color(pp.category(c)).text_color(pp.category(c)).font_semibold())
                .when(!on, |el| el.border_color(pp.border).text_color(pp.text_secondary).hover(|s| s.bg(pp.hover)))
                .child(c.name())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(|cfg| set(cfg, c));
                    cx.notify();
                }))
        }))
    }

    // ------------------------------------------------------------ Headset

    fn headset_page(&self, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (game, chat) = (p.category(Category::Game), p.category(Category::Chat));
        let status = match (&f.headset, f.config.use_wheel) {
            (Some(h), true) => format!("{} connected. Turn the ChatMix wheel to balance Game and Chat.", h.name),
            (None, true) => "No compatible SteelSeries wheel detected. Use the ChatMix slider on the Mixer page with any headset.".into(),
            (_, false) => "Use the ChatMix slider on the Mixer page with any headset or speakers.".into(),
        };
        v_flex()
            .gap_4()
            .child(div().text_xl().font_semibold().child("Headset"))
            .child(self.headset_card(f,p))
            .child(div().text_sm().text_color(p.text_secondary).child(status))
            .child(
                h_flex()
                    .gap_3()
                    .child(tile(p).flex_1().p_4().flex().flex_col().gap_1().child(div().text_xs().font_semibold().text_color(game).child("GAME")).child(div().text_3xl().font_semibold().child(format!("{:.0}%", f.balance.game * 100.))))
                    .child(tile(p).flex_1().p_4().flex().flex_col().gap_1().child(div().text_xs().font_semibold().text_color(chat).child("CHAT")).child(div().text_3xl().font_semibold().child(format!("{:.0}%", f.balance.chat * 100.))))
                    .when(f.config.use_wheel && f.headset.is_some(), |el| el.child(
                        tile(p).flex_1().p_4().flex().flex_col().gap_2().child(div().text_xs().font_semibold().text_color(p.text_secondary).child("BATTERY")).child(div().text_3xl().font_semibold().child(match f.headset.as_ref().and_then(|h| h.battery) {
                            Some(b) => format!("{b}%"),
                            None => "–".into(),
                        })),
                    )),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(Switch::new("use-wheel").checked(f.config.use_wheel).label("Use the SteelSeries ChatMix wheel").on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.change(|c| c.use_wheel = on);
                        cx.notify();
                    })))
                    .child(Switch::new("wheel-media").checked(f.config.wheel_moves_media).label("Turning it toward Chat also lowers Media").on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.change(|c| c.wheel_moves_media = on);
                        cx.notify();
                    })))
                    .child(Switch::new("wheel-aux").checked(f.config.wheel_moves_aux).label("Turning it toward Chat also lowers Aux").on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.change(|c| c.wheel_moves_aux = on);
                        cx.notify();
                    }))),
            )
    }

    // ------------------------------------------------------------ Settings

    fn settings_page(&self, f: &Frame, p: &Palette, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = f.config.start_with_windows;
        let hyperglass = f.config.hyperglass_enabled;
        let glass_note = if hyperglass && (!Glass::AVAILABLE || self.glass.failure().is_some()
            || std::env::var_os("RUSTYFILES_NO_BACKDROP").is_some()) {
            "HyperGlass is unavailable. Using the standard background. Toggle off and on to retry."
        } else {
            "Use the built-in frosted-glass backdrop. No separate installation is needed."
        };
        let close_to_tray = f.config.close_to_tray;
        v_flex()
            .gap_4()
            .child(div().text_xl().font_semibold().child("Settings"))
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(v_flex().flex_1().child(div().text_sm().child("Theme")).child(div().text_xs().text_color(p.text_secondary).child("System follows Windows’ light or dark mode")))
                    .child(self.theme_switch(f.config.theme, p, cx)),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(v_flex().flex_1().child(div().text_sm().child("HyperGlass")).child(div().text_xs().text_color(p.text_secondary).child(glass_note)))
                    .child(Switch::new("hyperglass").checked(hyperglass).on_click(cx.listener(|this, on: &bool, window, cx| {
                        this.set_hyperglass(*on, window, cx);
                    }))),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(v_flex().flex_1().child(div().text_sm().child("Close to tray")).child(div().text_xs().text_color(p.text_secondary).child("Keep rustymix running in the notification area when the window is closed.")))
                    .child(Switch::new("close-to-tray").checked(close_to_tray).on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.change(|c| c.close_to_tray = on);
                        cx.notify();
                    }))),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(Switch::new("start").checked(start).label("Start with Windows").on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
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
                    })))
                    .child(Switch::new("start-hidden").checked(f.config.start_hidden).disabled(!start).label("…in the notification area, without the window").on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.change(|c| c.start_hidden = on);
                        cx.notify();
                    }))),
            )
            .child(
                tile(p)
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(v_flex().flex_1().child(div().text_sm().child("Quit rustymix")).child(div().text_xs().text_color(p.text_secondary).child("Every app gets its own volume back. Closing the window keeps rustymix running by the clock.")))
                    .child(
                        div()
                            .id("quit")
                            .px_4()
                            .h(px(32.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .text_sm()
                            .cursor_pointer()
                            .border_1()
                            .border_color(p.border)
                            .hover(|s| s.bg(p.hover))
                            .child("Quit")
                            .on_click(|_, _, cx| crate::shutdown(cx)),
                    ),
            )
            .child(self.uninstall_tile(f, p, cx))
    }
}

/// A thin bar: `track` with `fill` for `value` (0..=1) of its width.
fn bar(track: Hsla, fill: Hsla, value: f32, height: Pixels) -> impl IntoElement {
    div()
        .w_full()
        .h(height)
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(div().h_full().w(relative(value.clamp(0., 1.))).rounded_full().bg(fill))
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
