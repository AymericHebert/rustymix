//! The window: its frame and tabs, and the Mixer, Apps and Settings pages. The rest is in `studio_ui`.
//!
//! It is small and has no title bar: `main.rs` opens it beside the icon in the notification area, and it goes when something else is
//! clicked. Nothing here waits: the engine and the headset reader run on their own threads and meet the window in `Shared`, which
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
use gpui_kit::component::{Icon, IconName, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::glass::{Glass, Poll};
use crate::look::{self, Palette, Sources, Tone};
use crate::model::{AppKey, Balance, Category, Config, ThemeChoice};
use crate::shared::{AppFilter, Headset, LiveApp, Shared};
use crate::studio::MIC;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Mixer,
    Equalizer,
    Profiles,
    Microphone,
    Apps,
    Settings,
}

impl Page {
    /// The pages as their tabs stand, with the width each tab takes.
    const ALL: [(Page, &'static str, f32); 6] = [
        (Page::Mixer, "Mixer", 56.),
        (Page::Equalizer, "Equalizer", 82.),
        (Page::Profiles, "Profiles", 70.),
        (Page::Microphone, "Microphone", 94.),
        (Page::Apps, "Apps", 52.),
        (Page::Settings, "Settings", 72.),
    ];

    fn place(self) -> usize {
        Page::ALL.iter().position(|p| p.0 == self).unwrap_or(0)
    }
}

/// The height of the row of tabs.
const TABS: f32 = 44.;
/// What a page leaves free at both sides.
const SIDE: f32 = 22.;
/// How wide the names of the switches in Settings are, so that the switches stand in one column.
const SETTING: f32 = 218.;

/// How much lower the window is than it was drawn for, on a small screen.
fn missing(window: &Window) -> f32 {
    (crate::corner::SIZE[1] - f32::from(window.viewport_size().height)).max(0.)
}

// Read where something was laid out, including scroll offsets, without a hitbox.
type MeasuredBounds = Rc<Cell<Bounds<Pixels>>>;

fn measure(bounds: MeasuredBounds) -> impl IntoElement {
    canvas(move |rect, _, _| bounds.set(rect), |_, _, _, _| {})
        .absolute().top_0().left_0().size_full()
}

/// A menu that drops down from what was clicked.
#[derive(Clone, Debug, PartialEq)]
enum Menu {
    /// A strip's device: its source, or its output.
    Device(usize, bool),
    /// The shape of the chosen band.
    Shape,
    /// The engine on the output or the microphone.
    Engine(usize),
    NewApps,
    /// The group of an app.
    App(AppKey),
    /// The profile of a game, and the programs to add to the games.
    Game(AppKey),
    AddGame,
}

struct Open {
    menu: Menu,
    /// What it hangs from.
    at: Bounds<Pixels>,
    /// Where the keyboard was, and goes again.
    back: Option<FocusHandle>,
}

/// An app being dragged to another group.
#[derive(Clone)]
struct DraggedApp {
    key: AppKey,
}

/// What follows the pointer meanwhile.
struct DragPreview {
    name: SharedString,
    palette: Palette,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // (it is outside the window's root, which would give it the font)
        let text = words(self.name.clone(), 12., self.palette.ink).font_family(look::font(cx)).whitespace_nowrap();
        floating(&self.palette).rounded(px(7.)).h(px(26.)).px(px(10.)).justify_center().child(text)
    }
}

/// The open apps of a group, as the Mixer shows them.
fn group(config: &Config, apps: &[LiveApp], c: Category) -> Vec<LiveApp> {
    apps.iter().filter(|a| config.category_of(&a.key) == c && !config.hidden_apps.contains(&a.key)).cloned().collect()
}

/// The one of them whose volume shows: the last one chosen, else the first.
fn chosen<'a>(here: &'a [LiveApp], lit: Option<&AppKey>) -> Option<&'a LiveApp> {
    here.iter().find(|a| Some(&a.key) == lit).or(here.first())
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
    /// The game being played that has a profile.
    game: Option<AppKey>,
    icons: std::sync::Arc<HashMap<AppKey, crate::shared::Icons>>,
    open_programs: Vec<(AppKey, crate::games::Program)>,
    sonar: bool,
}

pub struct MixerWindow {
    studio: StudioUi,
    shared: Shared,
    page: Page,
    /// Counts the pages opened, so that each comes in anew, and from which side the last one did.
    turn: usize,
    from_right: bool,
    /// Counts how often the window came up.
    shown: usize,
    scroll: ScrollHandle,
    focus: FocusHandle,
    menu: Option<Open>,
    menu_focus: FocusHandle,
    /// The uninstall button was clicked, and what it does is being shown.
    uninstalling: bool,
    /// The chosen column of the Mixer, `MIC` for the microphone, and the chosen app of each group.
    column: usize,
    lit: [Option<AppKey>; 4],
    sources: Sources,
    look: Palette,
    glass: Glass,
    /// The glass did run on this PC, so it is worth another try after it broke.
    glass_ran: bool,
    /// Windows gives the window round corners.
    round: bool,
    /// Windows was asking for permission the last time we looked.
    asked: bool,
    categories: [Entity<SliderState>; 4],
    apps: HashMap<AppKey, Entity<SliderState>>,
    wheel: Entity<SliderState>,
    new_rule: Entity<InputState>,
    search: Entity<InputState>,
    filter: AppFilter,
    /// The volumes the sliders were last set to from `Shared`, to tell a change made elsewhere (the engine learning a
    /// volume set in Windows' mixer) from one the user is making.
    volumes: HashMap<AppKey, f32>,
    _subscriptions: Vec<Subscription>,
}

impl MixerWindow {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = shared.lock().config.clone();
        let categories =
            Category::ALL.map(|c| cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(config.channel(c).volume * 100.)));
        let wheel = cx.new(|_| SliderState::new().min(-100.).max(100.).step(1.).default_value(config.manual_chatmix * 100.));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search apps"));
        let new_rule = cx.new(|cx| InputState::new(window, cx).placeholder("Program to add"));

        let mut subscriptions = Vec::new();
        for (i, state) in categories.iter().enumerate() {
            let c = Category::ALL[i];
            subscriptions.push(cx.subscribe(state, move |this, _, e: &SliderEvent, cx| {
                let v = slider_value(e) / 100.;
                this.change(|cfg| cfg.channel_mut(c).volume = v);
                this.column = i;
                cx.notify();
            }));
        }
        subscriptions.push(cx.subscribe(&wheel, |this, _, e: &SliderEvent, cx| {
            let v = slider_value(e) / 100.;
            this.change(|cfg| cfg.turn_chatmix(v));
            cx.notify();
        }));
        subscriptions.push(cx.subscribe_in(&new_rule, window, |this, state, e: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.add_rule(state, window, cx);
            }
        }));
        subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| this.refresh_look(window, cx)));
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            // Something else was clicked. Windows' question about the setup also takes the focus, but the window waits for that.
            if !window.is_window_active() && !this.shared.lock().setting_up {
                crate::hide_mixer(window, true, cx);
            }
        }));

        let sources = Sources::default();
        let look = look::resolve(&sources, config.theme.is_dark(look::is_dark(window.appearance())), None);
        look::apply(&look, window, cx);

        let studio = StudioUi::new(window, cx, &config.studio, &mut subscriptions);
        let mut this = MixerWindow {
            studio,
            shared,
            page: Page::Mixer,
            turn: 0,
            from_right: true,
            shown: 0,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            menu: None,
            menu_focus: cx.focus_handle(),
            uninstalling: false,
            column: 0,
            lit: Default::default(),
            sources,
            look,
            glass: Glass::default(),
            glass_ran: false,
            round: crate::platform::round_corners(hwnd_of(window)),
            asked: false,
            categories,
            apps: HashMap::new(),
            wheel,
            new_rule,
            search,
            filter: AppFilter::All,
            volumes: HashMap::new(),
            _subscriptions: subscriptions,
        };
        this.focus.focus(window, cx);
        this.start_glass(window, cx);
        this.follow_sources(window, cx);
        this.tick(window, cx);
        this
    }

    /// The window is about to show again.
    pub fn came_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown += 1;
        self.menu = None;
        self.uninstalling = false;
        self.studio.let_go();
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The window shows again, and what is behind it may be something else now.
    pub fn is_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.glass_ran && self.glass.failure().is_some() {
            self.start_glass(window, cx);
        }
        self.glass.refresh();
    }

    /// Goes to a page, which comes in from the side its tab lies on.
    fn open(&mut self, page: Page) {
        self.menu = None;
        if page == self.page {
            return;
        }
        self.from_right = page.place() > self.page.place();
        self.turn += 1;
        self.uninstalling = false;
        self.scroll.set_offset(Default::default());
        self.page = page;
        self.studio.opened(page);
    }

    /// Changes the config and marks it for saving.
    fn change(&self, f: impl FnOnce(&mut Config)) {
        self.shared.lock().change(f);
    }

    // ------------------------------------------------------------ the look

    fn dark(&self, window: &Window) -> bool {
        self.shared.lock().config.theme.is_dark(look::is_dark(window.appearance()))
    }

    fn refresh_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = look::resolve(&self.sources, self.dark(window), self.glass.behind());
        if next != self.look {
            let through = next.bg.a < 1.;
            if through != (self.look.bg.a < 1.) {
                look::see_through(through, window);
            }
            self.look = next;
            look::apply(&next, window, cx);
        }
        self.glass.set_dark(next.dark);
        cx.notify();
    }

    fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.change(|c| c.theme = theme);
        self.refresh_look(window, cx);
    }

    fn set_glass(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change(|c| c.hyperglass_enabled = on);
        if on {
            self.start_glass(window, cx);
        } else {
            self.glass.stop();
            self.refresh_look(window, cx);
        }
        cx.notify();
    }

    /// Puts HyperGlass behind the window. The window stays plain until the glass draws, and where it cannot.
    fn start_glass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shared.lock().config.hyperglass_enabled {
            return;
        }
        Glass::set_look(self.sources.rustyfiles.hg);
        if !self.glass.start(hwnd_of(window), self.look.dark) {
            log::warn!("HyperGlass did not start: {}", self.glass.failure().unwrap_or_default());
            return;
        }
        let turn = self.glass.generation();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(shown) = this.update(cx, |t, _| t.glass.shown()) else { break };
                cx.background_executor().timer(Duration::from_millis(if shown { 200 } else { 50 })).await;
                let go_on = this.update_in(cx, |t, window, cx| match t.glass.poll(turn) {
                    Poll::Stop => false,
                    Poll::Starting => true,
                    Poll::Running { news } => {
                        if news {
                            t.glass_ran = true;
                            t.refresh_look(window, cx);
                        }
                        true
                    }
                    Poll::Failed => {
                        log::warn!("HyperGlass stopped: {}", t.glass.failure().unwrap_or_default());
                        t.refresh_look(window, cx);
                        false
                    }
                });
                if !go_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// rustyfiles' accent and glass, read now and every few seconds (off this thread), so a change made in
    /// rustyfiles' Settings shows here too.
    fn follow_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let sources = cx.background_executor().spawn(async { look::read_sources() }).await;
                let go_on = this.update_in(cx, |t, window, cx| {
                    if t.sources != sources {
                        t.sources = sources;
                        Glass::set_look(t.sources.rustyfiles.hg);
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
                let go_on = this.update_in(cx, |t, window, cx| {
                    if !crate::platform::window_visible(hwnd_of(window)) {
                        return;
                    }
                    t.sync_sliders(window, cx);
                    let asking = t.shared.lock().setting_up;
                    if std::mem::replace(&mut t.asked, asking) && !asking && !window.is_window_active() {
                        // Windows' question had the focus until now
                        window.activate_window();
                    }
                });
                if go_on.is_err() {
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
        self.studio.sync(&config, peak, hardware, window, cx);
        for (state, channel) in self.categories.iter().zip(&config.channels) {
            let v = channel.volume * 100.;
            if (slider_now(state, cx) - v).abs() > 0.5 {
                state.update(cx, |s, cx| s.set_value(v, window, cx));
            }
        }
        for app in &apps {
            let v = config.app_volume(&app.key) * 100.;
            let state = self.app_slider(&app.key, v, cx);
            if self.volumes.get(&app.key).is_none_or(|old| (old - v).abs() > 0.5) {
                state.update(cx, |s, cx| s.set_value(v, window, cx));
                self.volumes.insert(app.key.clone(), v);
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
            this.volumes.insert(k.clone(), v);
            this.change(|cfg| {
                cfg.app_volume.insert(k.clone(), v / 100.);
            });
            cx.notify();
        });
        self._subscriptions.push(sub);
        self.volumes.insert(key.clone(), value);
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
            monitor: s.monitor,
            config: s.config.clone(),
            apps: s.apps.clone(),
            headset: s.headset.clone(),
            balance: s.balance(),
            engine_error: s.engine_error.clone(),
            game: s.game.clone(),
            icons: s.icons.clone(),
            open_programs: s.open_programs.clone(),
            sonar: s.sonar,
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
        let f = self.frame();
        let p = self.look;
        let page = match self.page {
            Page::Mixer => self.mixer_page(&f, &p, window, cx).into_any_element(),
            Page::Equalizer => self.eq_page(&f, &p, window, cx).into_any_element(),
            Page::Profiles => self.profiles_page(&f, &p, window, cx).into_any_element(),
            Page::Microphone => self.mic_page(&f, &p, cx).into_any_element(),
            Page::Apps => self.apps_page(&f, &p, window, cx).into_any_element(),
            Page::Settings => self.settings_page(&f, &p, cx).into_any_element(),
        };
        let from = if self.from_right { 14. } else { -14. };
        let radius = px(if self.round { 8. } else { 0. });
        let content = v_flex()
            .absolute()
            .left_0()
            .size_full()
            .child(self.tabs(&p, cx))
            .when_some(f.engine_error.clone(), |el, e| {
                el.child(words(format!("The audio engine stopped: {e}"), 12., p.danger).px(px(SIDE)).py(px(6.)))
            })
            .child(div().relative().flex_1().min_h_0().overflow_hidden().child(
                div().id(("page", self.turn)).absolute().top_0().size_full().child(page).with_animation("enter", entrance(1.), move |el, t| {
                    el.left(px(from * (1. - t))).opacity(t)
                }),
            ));
        div()
            .id("window")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .font_family(look::font(cx))
            .bg(p.bg)
            .text_color(p.ink)
            .text_size(px(13.))
            .line_height(px(18.))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                cx.stop_propagation();
                if this.menu.is_some() {
                    this.close_menu(window, cx);
                } else if cx.has_active_drag() {
                    cx.stop_active_drag(window);
                } else {
                    crate::hide_mixer(window, false, cx);
                }
                cx.notify();
            }))
            // (a new name each time the window comes up, so that it slides in again)
            .child(content.with_animation(("up", self.shown), entrance(1.), |el, t| el.top(px(14. * (1. - t))).opacity(t)))
            .child(self.follow_pointer(cx))
            // the window's own thin line, over everything it holds
            .child(div().absolute().top_0().left_0().size_full().rounded(radius).border_1().border_color(p.border))
            .children(self.open_menu(&f, &p, cx))
    }
}

impl MixerWindow {
    fn tabs(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        const EDGE: f32 = 14.;
        let gap = (crate::corner::SIZE[0] - 2. * EDGE - Page::ALL.iter().map(|t| t.2).sum::<f32>()) / (Page::ALL.len() - 1) as f32;
        let at = self.page.place();
        let left = EDGE + Page::ALL[..at].iter().map(|t| t.2 + gap).sum::<f32>();
        h_flex()
            .id("tabs")
            .relative()
            .flex_none()
            .h(px(TABS))
            .pt(px(2.))
            .px(px(EDGE))
            .gap(px(gap))
            .border_b_1()
            .border_color(p.line)
            .children(Page::ALL.into_iter().map(|(page, name, wide)| {
                let (on, ink) = (page == self.page, p.ink);
                press(name, p)
                    .role(Role::Tab)
                    .aria_selected(on)
                    .justify_center()
                    .w(px(wide))
                    .h(px(36.))
                    .text_color(if on { p.ink } else { p.sub })
                    .when(on, |el| el.font_semibold())
                    .hover(move |s| s.text_color(ink))
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open(page);
                        cx.notify();
                    }))
            }))
            .child(div().absolute().bottom(px(3.)).w(px(18.)).h(px(2.)).rounded(px(1.)).bg(p.accent).with_spring(
                "mark",
                slide(left + Page::ALL[at].2 / 2. - 9.),
                |el, x| el.left(px(x)),
            ))
    }

    /// The part of a page that scrolls.
    fn scrolling(&self) -> Stateful<Div> {
        v_flex().id("scroll").size_full().overflow_y_scroll().track_scroll(&self.scroll).px(px(SIDE))
    }

    // ------------------------------------------------------------ menus

    /// Makes `el` open a menu under it.
    fn opens(&self, el: Stateful<Div>, menu: Menu, cx: &Context<Self>) -> Stateful<Div> {
        let at = MeasuredBounds::default();
        let open = self.menu.as_ref().is_some_and(|m| m.menu == menu);
        el.relative().aria_expanded(open).child(measure(at.clone())).on_click(cx.listener(move |t, _, window, cx| {
            let back = window.focused(cx);
            t.menu = Some(Open { menu: menu.clone(), at: at.get(), back });
            t.menu_focus.focus(window, cx);
            cx.notify()
        }))
    }

    /// Words with a small arrow that open a menu.
    fn dropdown(&self, name: &str, text: impl Into<SharedString>, menu: Menu, size: f32, p: &Palette, cx: &Context<Self>) -> Stateful<Div> {
        let text: SharedString = text.into();
        let id = SharedString::from(format!("{menu:?}"));
        let el = quiet(id, p)
            .aria_label(format!("{name}: {text}"))
            .flex_shrink_1()
            .min_w_0()
            .h(px(26.))
            .px(px(5.))
            .mx(px(-5.))
            .gap(px(4.))
            .text_size(px(size))
            .child(cut(text))
            .child(icon("icons/chevron-down.svg", p.sub, 12.));
        self.opens(el, menu, cx)
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(back) = self.menu.take().and_then(|m| m.back) {
            back.focus(window, cx);
        }
    }

    /// The open menu, over everything, and what catches a click beside it.
    fn open_menu(&self, f: &Frame, p: &Palette, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Open { menu, at, .. } = self.menu.as_ref()?;
        let (wide, content) = match menu {
            Menu::Device(i, source) => (264., self.device_menu(*i, *source, f, p, cx)),
            Menu::Shape => (140., self.shape_menu(f, p, cx)),
            Menu::Engine(i) => (252., self.engine_menu(*i, f, p, cx)),
            Menu::Game(key) => (190., self.game_menu(key, f, p, cx)),
            Menu::AddGame => (230., self.add_game_menu(f, p, cx)),
            Menu::NewApps => (150., self.group_menu(f.config.unassigned, p, cx, |c, to| c.unassigned = to)),
            Menu::App(key) => {
                let k = key.clone();
                (150., self.group_menu(f.config.category_of(key), p, cx, move |c, to| {
                    c.assign.insert(k.clone(), to);
                }))
            }
        };
        // under the right end of what is near the right side of the window
        let right = f32::from(at.center().x) > crate::corner::SIZE[0] / 2.;
        let (under, corner) = if right { (Anchor::BottomRight, Anchor::TopRight) } else { (Anchor::BottomLeft, Anchor::TopLeft) };
        let list = floating(p)
            .id("menu")
            .track_focus(&self.menu_focus)
            .on_key_down(|e, window, cx| match e.keystroke.key.as_str() {
                "down" => window.focus_next(cx),
                "up" => window.focus_prev(cx),
                _ => {}
            })
            .occlude()
            .w(px(wide))
            .p(px(5.))
            .child(content)
            .with_animation(SharedString::from(format!("{menu:?}")), entrance(0.65), |el, t| el.opacity(t).mt(px(-5. * (1. - t))));
        Some(
            deferred(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|t, _, window, cx| {
                            t.close_menu(window, cx);
                            cx.notify()
                        }),
                    )
                    .child(
                        anchored()
                            .attach(*at, under)
                            .anchor(corner)
                            .offset(point(px(0.), px(4.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(list),
                    ),
            )
            .with_priority(1),
        )
    }

    /// One line of a menu. `act` runs when it is chosen, and the menu closes.
    fn item(&self, id: usize, on: bool, p: &Palette, cx: &Context<Self>, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> Stateful<Div> {
        quiet(("item", id), p)
            .aria_toggled(if on { accesskit::Toggled::True } else { accesskit::Toggled::False })
            .w_full()
            .h(px(30.))
            .px(px(8.))
            .gap(px(8.))
            .text_size(px(12.))
            .when(on, |el| el.child(div().absolute().right(px(8.)).child(icon("icons/check.svg", p.ink, 14.))))
            .relative()
            .on_click(cx.listener(move |t, _, window, cx| {
                t.close_menu(window, cx);
                act(t, window, cx);
                cx.notify()
            }))
    }

    /// Game, Chat, Media and Aux, to choose one.
    fn group_menu(&self, now: Category, p: &Palette, cx: &Context<Self>, set: impl Fn(&mut Config, Category) + Clone + 'static) -> AnyElement {
        v_flex()
            .children(Category::ALL.into_iter().enumerate().map(|(i, c)| {
                let set = set.clone();
                self.item(i, c == now, p, cx, move |t, _, _| t.change(|cfg| set(cfg, c)))
                    .child(dot(p.color(Tone::Group(c)), 8.))
                    .child(c.name())
            }))
            .into_any_element()
    }

    // ------------------------------------------------------------ the Mixer page

    fn mixer_page(&mut self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const GAP: f32 = 4.;
        const EDGE: f32 = 12.;
        let width = (crate::corner::SIZE[0] - 2. * EDGE - 4. * GAP) / 5.;
        let sonar = f.sonar && !f.config.sonar_is_fine;
        const NOTE: f32 = 32.;
        let high = (FADER - missing(window) - if sonar { NOTE } else { 0. }).max(70.);
        let mut columns: Vec<AnyElement> = Category::ALL.into_iter().map(|c| self.group_column(c, high, f, p, cx)).collect();
        columns.push(self.mic_column(high, f, p, cx));
        let studio = &f.config.studio;
        // the loudest thing that plays, as the master volume lets it through
        let sound = Category::ALL.map(|c| crate::shared::group_sound(&f.config, &f.apps, c, f.balance)).into_iter().fold(0., f32::max);
        // the wheel turns it: drawn, not a control
        let turned = f.config.use_wheel && f.headset.is_some();
        let middle = f.balance == Balance::NEUTRAL;
        let balance = balance_look(f.balance.position(), p);
        v_flex()
            .size_full()
            .when(sonar, |el| {
                el.child(
                    h_flex()
                        .flex_none()
                        .h(px(NOTE))
                        .pl(px(SIDE))
                        .pr(px(SIDE - 6.))
                        .gap(px(8.))
                        .bg(p.tile)
                        .child(icon("icons/info.svg", p.accent, 14.))
                        .child(words("SteelSeries Sonar is running too. Close it so they don't clash.", 12., p.ink).flex_1().min_w_0())
                        .child(picture("sonar-fine", "icons/x.svg", "Hide this", p.sub, p).on_click(cx.listener(|t, _, _, cx| {
                            t.change(|c| c.sonar_is_fine = true);
                            cx.notify()
                        }))),
                )
            })
            .child(
                h_flex()
                    .flex_none()
                    .h(px(46.))
                    .px(px(SIDE))
                    .gap(px(10.))
                    .child(words("Game", 12., p.sub))
                    .child(if turned {
                        div().relative().flex_1().min_w_0().h(px(24.)).child(balance)
                    } else {
                        pull_row(&self.wheel, "ChatMix balance", balance, p)
                    })
                    .child(words("Chat", 12., p.sub))
                    // (always there, so that the slider never changes its length)
                    .child(
                        picture("center-chatmix", "icons/rotate-ccw.svg", "ChatMix back to the middle", if middle { p.track } else { p.sub }, p)
                            .ml(px(-6.))
                            .on_click(cx.listener(|t, _, _, cx| {
                                t.shared.lock().center_chatmix();
                                cx.notify()
                            })),
                    )
                    .child(div().flex_none().mr(px(4.)).w(px(1.)).h(px(18.)).bg(p.line))
                    .child(mute("mute-master", "everything", studio.muted, p).on_click(cx.listener(|t, _, _, cx| {
                        t.change(|c| c.studio.muted = !c.studio.muted);
                        cx.notify()
                    })))
                    .child(words("Master", 13., p.ink).font_semibold())
                    .child(slider(
                        self.studio.master(),
                        "Master volume",
                        Level { at: studio.master, live: Some(sound), color: p.accent, off: studio.muted },
                        p,
                    ))
                    .child(value(if studio.muted { "Off".into() } else { format!("{:.0}", studio.master * 100.) }, 13., p)),
            )
            .child(
                h_flex()
                    .relative()
                    .flex_none()
                    .items_stretch()
                    .h(px(high + 98.))
                    .px(px(EDGE))
                    .gap(px(GAP))
                    .child(div().absolute().top_0().h_full().w(px(width)).rounded(px(8.)).bg(p.tile).with_spring(
                        "column",
                        slide(EDGE + self.column as f32 * (width + GAP)),
                        |el, x| el.left(px(x)),
                    ))
                    .children(columns),
            )
            .child(
                v_flex()
                    .flex_none()
                    .mt(px(6.))
                    .pt(px(8.))
                    .px(px(SIDE))
                    .border_t_1()
                    .border_color(p.line)
                    .child(match Category::ALL.get(self.column) {
                        Some(c) => self.group_strip(*c, f, p, cx),
                        None => self.mic_strip(f, p, cx),
                    }),
            )
    }

    /// A column of the Mixer: a name and a number that choose it, the fader, and the mute button.
    #[allow(clippy::too_many_arguments)]
    fn column(
        &self,
        place: usize,
        name: &'static str,
        state: &Entity<SliderState>,
        level: Level,
        trouble: bool,
        mute: impl IntoElement,
        high: f32,
        p: &Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let number = if level.off { "Off".into() } else { format!("{:.0}", level.at * 100.) };
        v_flex()
            .id(("column", place))
            .relative()
            .flex_1()
            .min_w_0()
            .items_center()
            .pt(px(4.))
            .px(px(4.))
            .rounded(px(8.))
            .child(
                quiet(("choose", place), p)
                    .aria_label(format!("{name}, {number}"))
                    .aria_toggled(if self.column == place { accesskit::Toggled::True } else { accesskit::Toggled::False })
                    .w_full()
                    .h(px(46.))
                    .flex_col()
                    .justify_center()
                    .child(words(name, 13., p.ink).font_semibold())
                    .child(
                        h_flex()
                            .gap(px(5.))
                            .when(trouble, |el| el.child(icon("icons/triangle-alert.svg", p.danger, 12.)))
                            .child(words(number, 12., p.sub)),
                    )
                    .on_click(cx.listener(move |t, _, _, cx| {
                        t.column = place;
                        cx.notify()
                    })),
            )
            .child(div().pt(px(6.)).pb(px(7.)).child(fader(state, format!("{name} volume"), level, high, p)))
            .child(mute)
    }

    fn group_column(&mut self, c: Category, high: f32, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let i = c.index();
        let ch = f.config.channel(c);
        let live = crate::shared::group_sound(&f.config, &f.apps, c, f.balance);
        let color = p.color(Tone::Group(c));
        let mute = mute(("mute", i), c.name(), ch.muted, p).on_click(cx.listener(move |this, _, _, cx| {
            this.change(|cfg| {
                let m = &mut cfg.channel_mut(c).muted;
                *m = !*m;
            });
            cx.notify();
        }));
        let level = Level { at: ch.volume, live: Some(live), color, off: ch.muted };
        let here = vec![BoxShadow { color, offset: Default::default(), blur_radius: px(0.), spread_radius: px(1.5), inset: true }];
        let tile = p.tile;
        self.column(i, c.name(), &self.categories[i], level, !f.status[i].is_empty(), mute, high, p, cx)
            .drag_over::<DraggedApp>(move |s, _, _, _| s.bg(tile).shadow(here.clone()))
            .on_drop(cx.listener(move |this, d: &DraggedApp, _, cx| {
                this.change(|cfg| cfg.put_in(d.key.clone(), c));
                this.column = i;
                this.lit[i] = Some(d.key.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    /// Under the faders: the open apps of the chosen group, its output, and the volume of one app.
    fn group_strip(&mut self, c: Category, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let i = c.index();
        let here = group(&f.config, &f.apps, c);
        let one = chosen(&here, self.lit[i].as_ref()).cloned();
        let chips: Vec<_> = here
            .iter()
            .map(|a| {
                let name: SharedString = f.config.name_of(&a.key).into();
                let face = portrait(f.icons.get(&a.key), &a.key, &name, 17., p);
                let on = one.as_ref().is_some_and(|o| o.key == a.key);
                let (key, palette, shown) = (a.key.clone(), *p, name.clone());
                quiet(SharedString::from(format!("app-{}", a.key)), p)
                    .h(px(26.))
                    .pl(px(6.))
                    .pr(px(9.))
                    .gap(px(7.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(transparent_black())
                    .bg(p.tile)
                    .child(face)
                    .child(words(name, 12., p.ink))
                    .when(!on, |el| el.bg(transparent_black()).border_color(p.border))
                    .aria_toggled(if on { accesskit::Toggled::True } else { accesskit::Toggled::False })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.lit[i] = Some(key.clone());
                        cx.notify();
                    }))
                    .on_drag(DraggedApp { key: a.key.clone() }, move |_, _, _, cx| {
                        cx.new(|_| DragPreview { name: shown.clone(), palette })
                    })
            })
            .collect();
        let empty = chips.is_empty();
        let trouble = &f.status[i];
        let color = p.color(Tone::Group(c));
        v_flex()
            .child(
                h_flex()
                    .h(px(30.))
                    .gap(px(8.))
                    .child(dot(color, 8.))
                    .child(
                        h_flex()
                            .id(("apps", i))
                            .flex_1()
                            .min_w_0()
                            .h(px(30.))
                            .gap(px(6.))
                            .overflow_x_scroll()
                            .when(empty, |el| el.child(words("No apps here now", 12., p.dim)))
                            .children(chips),
                    )
                    .child(if trouble.is_empty() { words("Output", 12., p.dim) } else { words(trouble.clone(), 12., p.danger) }.flex_none())
                    .child(self.device_button(i, false, "Output", 12., f, p, cx).flex_none().max_w(px(150.))),
            )
            .when_some(one, |el, a| {
                let volume = f.config.app_volume(&a.key);
                let name = f.config.name_of(&a.key);
                let state = self.app_slider(&a.key, volume * 100., cx);
                el.child(
                    h_flex()
                        .h(px(42.))
                        .pl(px(16.))
                        .gap(px(12.))
                        .child(words(name.clone(), 12., p.sub).max_w(px(120.)).truncate())
                        .child(slider(&state, format!("{name} volume"), Level { at: volume, live: None, color, off: false }, p))
                        .child(value(format!("{:.0}", volume * 100.), 12., p)),
                )
            })
            .into_any_element()
    }

    // ------------------------------------------------------------ Apps

    fn apps_page(&mut self, f: &Frame, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let rows = self.filter.rows(&f.config, &f.apps, &self.search.read(cx).value());
        let to = f.config.unassigned;
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(48.))
                    .px(px(SIDE))
                    .gap(px(14.))
                    .child(field(&self.search, "Search apps", true, p, window, cx).flex_1())
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .child(words("New apps go to", 12., p.sub))
                            .child(dot(p.color(Tone::Group(to)), 8.))
                            .child(self.dropdown("New apps go to", to.name(), Menu::NewApps, 12., p, cx)),
                    ),
            )
            .child(h_flex().flex_none().h(px(36.)).items_start().px(px(SIDE)).gap(px(5.)).children(AppFilter::OPTIONS.into_iter().map(
                |(choice, label)| {
                    chip(label, label, self.filter == choice, p).on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = choice;
                        this.scroll.set_offset(Default::default());
                        cx.notify();
                    }))
                },
            )))
            .child(
                self.scrolling()
                    .h_auto()
                    .flex_1()
                    .min_h_0()
                    .px(px(14.))
                    .pb(px(6.))
                    .when(rows.is_empty(), |el| el.child(nothing("No apps match this search and filter.", p)))
                    .children(rows.into_iter().map(|(key, playing)| self.app_row(key, playing, f, p, cx))),
            )
            .child(
                h_flex()
                    .flex_none()
                    .h(px(52.))
                    .px(px(SIDE))
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(words("Hidden apps are muted and removed from the Mixer.", 12., p.sub).flex_1().min_w_0())
                    .child(field(&self.new_rule, "Program to add", false, p, window, cx).w(px(142.)))
                    .child(small("add-rule", "Add", p).on_click(cx.listener(|this, _, window, cx| {
                        let state = this.new_rule.clone();
                        this.add_rule(&state, window, cx);
                    }))),
            )
    }

    fn app_row(&self, key: AppKey, playing: bool, f: &Frame, p: &Palette, cx: &Context<Self>) -> impl IntoElement + use<> {
        let c = f.config.category_of(&key);
        let hidden = f.config.hidden_apps.contains(&key);
        let name = f.config.name_of(&key);
        let program = if key == crate::model::SYSTEM_SOUNDS { "Windows" } else { &key };
        let about = match (hidden, playing) {
            (true, _) => format!("{program} · muted"),
            _ if f.apps.iter().any(|a| a.key == key && a.own_volume) => format!("{program} · sets its own volume"),
            (_, true) => format!("{program} · playing"),
            _ => program.to_string(),
        };
        let over = p.hover;
        let to = quiet(SharedString::from(format!("group-{key}")), p)
            .aria_label(format!("Group of {name}: {}", c.name()))
            .w(px(84.))
            .h(px(28.))
            .px(px(7.))
            .gap(px(7.))
            .text_size(px(12.))
            .child(dot(p.color(Tone::Group(c)), 8.))
            .child(div().flex_1().child(c.name()))
            .child(icon("icons/chevron-down.svg", p.sub, 12.));
        let (path, does) = if hidden { ("icons/eye-off.svg", "Show") } else { ("icons/eye.svg", "Hide") };
        let (hide, forget) = (key.clone(), key.clone());
        h_flex()
            .id(SharedString::from(format!("row-{key}")))
            .flex_none()
            .h(px(47.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(8.))
            .hover(move |s| s.bg(over))
            .child(div().flex_none().mr(px(5.)).when(hidden, |el| el.opacity(0.5)).child(portrait(f.icons.get(&key), &key, &name, 28., p)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when(hidden, |el| el.opacity(0.5))
                    .child(words(name.clone(), 13., p.ink).truncate())
                    .child(words(about, 11.5, p.dim).truncate()),
            )
            .child(self.opens(to, Menu::App(key.clone()), cx))
            .child(picture(SharedString::from(format!("hide-{key}")), path, format!("{does} {name}"), p.sub, p).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.change(|cfg| {
                        if !cfg.hidden_apps.remove(&hide) {
                            cfg.hidden_apps.insert(hide.clone());
                        }
                    });
                    cx.notify();
                },
            )))
            // (its place stays, or the rows would not line up)
            .child(div().flex_none().size(px(28.)).when(f.config.assign.contains_key(&key), |el| {
                let does = format!("Forget the group of {name}");
                el.child(picture(SharedString::from(format!("forget-{key}")), "icons/x.svg", does, p.dim, p).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.change(|cfg| {
                            cfg.assign.remove(&forget);
                        });
                        cx.notify();
                    },
                )))
            }))
    }

    // ------------------------------------------------------------ Settings

    fn settings_page(&self, f: &Frame, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let part = |name: &'static str| words(name, 12., p.dim).font_semibold().pt(px(14.)).pb(px(3.));
        let row = |name: AnyElement, about: &str, end: AnyElement, line: bool| {
            h_flex()
                .flex_none()
                .min_h(px(if about.is_empty() { 38. } else { 54. }))
                .gap(px(14.))
                .when(line, |el| el.border_t_1().border_color(p.line))
                .child(
                    v_flex().flex_1().min_w_0().child(name).when(!about.is_empty(), |el| {
                        el.pt(px(6.)).pb(px(8.)).child(words(about.to_string(), 12., p.sub))
                    }),
                )
                .child(end)
        };
        let title = |name: &'static str| words(name, 13., p.ink).into_any_element();
        let none = || div().into_any_element();
        let switch = |id: &'static str, name: &'static str, on: bool, set: fn(&mut Config, bool)| {
            Switch::new(name, on).wide(SETTING).show(id, p).on_click(cx.listener(move |this, _, _, cx| {
                this.change(|c| set(c, !on));
                cx.notify();
            })).into_any_element()
        };

        let c = &f.config;
        let theme = Segments {
            id: "theme",
            names: ThemeChoice::ALL.map(ThemeChoice::name),
            at: ThemeChoice::ALL.iter().position(|t| *t == c.theme).unwrap_or(0),
            width: 204.,
        }
        .show(p, cx, |t, i, window, cx| t.set_theme(ThemeChoice::ALL[i], window, cx));
        let themed = match c.theme {
            ThemeChoice::System => "Follows Windows",
            ThemeChoice::Light => "Always light",
            ThemeChoice::Dark => "Always dark",
        };
        let glass = c.hyperglass_enabled;
        // Where it does not run there is nothing to switch: the reason, and another try.
        let glass = match self.glass.failure().filter(|_| glass) {
            None => row(
                Switch::new("HyperGlass", glass)
                    .wide(SETTING)
                    .show("hyperglass", p)
                    .on_click(cx.listener(move |t, _, window, cx| t.set_glass(!glass, window, cx)))
                    .into_any_element(),
                "Clear glass that bends what is behind the window.",
                none(),
                true,
            ),
            Some(why) => row(
                Switch::new("HyperGlass", false)
                    .wide(SETTING)
                    .show("hyperglass", p)
                    .aria_disabled(true)
                    .tab_stop(false)
                    .cursor_default()
                    .opacity(0.45)
                    .into_any_element(),
                &format!("HyperGlass does not work on this PC, so the window stays plain ({why})."),
                small("glass-again", "Try again", p).on_click(cx.listener(|t, _, window, cx| t.set_glass(true, window, cx))).into_any_element(),
                true,
            ),
        };

        let headset = f.headset.as_ref().filter(|_| c.use_wheel);
        let status = match headset {
            Some(h) => format!("{} connected", h.name),
            None if c.use_wheel => "No SteelSeries wheel found".into(),
            None => "Wheel not in use".into(),
        };
        let battery = headset.map(|h| match h.battery {
            None => words("Headset off", 12., p.sub),
            Some(level) => h_flex()
                .gap(px(7.))
                .child(words(format!("{} {level}%", if h.charging { "Charging," } else { "Battery" }), 12., p.sub))
                .child(div().relative().w(px(20.)).h(px(10.)).rounded(px(3.)).border_1().border_color(p.dim).child(
                    div()
                        .absolute()
                        .left(px(1.))
                        .top(px(1.))
                        .bottom(px(1.))
                        .w(px(16. * f32::from(level.min(100)) / 100.))
                        .rounded(px(1.))
                        .bg(if level > 15 || h.charging { p.ok() } else { p.danger }),
                )),
        });
        let start = c.start_with_windows;

        self.scrolling()
            .pb(px(14.))
            .child(part("Look"))
            .child(row(title("Theme"), themed, theme.into_any_element(), false))
            .child(glass)
            .child(part("Headset"))
            .child(
                h_flex()
                    .flex_none()
                    .h(px(36.))
                    .gap(px(9.))
                    .child(dot(if headset.is_some() { p.ok() } else { p.track }, 7.))
                    .child(cut(status).flex_1())
                    .children(battery),
            )
            .child(row(
                switch("use-wheel", "Use the SteelSeries ChatMix wheel", c.use_wheel, |c, on| c.use_wheel = on),
                "The wheel then moves the ChatMix slider in the Mixer.",
                none(),
                true,
            ))
            .child(row(switch("wheel-media", "Toward Chat also lowers Media", c.wheel_moves_media, |c, on| c.wheel_moves_media = on), "", none(), true))
            .child(row(switch("wheel-aux", "Toward Chat also lowers Aux", c.wheel_moves_aux, |c, on| c.wheel_moves_aux = on), "", none(), true))
            .child(part("RustyMix"))
            .child(row(
                Switch::new("Start with Windows", start)
                    .wide(SETTING)
                    .show("start", p)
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
                "RustyMix waits by the clock until you click it.",
                none(),
                false,
            ))
            .child(row(
                switch("rustydeck", "Let rustydeck control RustyMix", c.rustydeck, |c, on| c.rustydeck = on),
                "For the Mixer on an iPad. Only the rustydeck on this PC can connect.",
                none(),
                true,
            ))
            .child(row(
                title("Quit RustyMix"),
                "Apps get their own volume and output back.",
                small("quit", "Quit", p).on_click(|_, _, cx| crate::shutdown(cx)).into_any_element(),
                true,
            ))
            .child(row(
                title("Uninstall RustyMix"),
                "Take RustyMix and everything it has added to Windows off this PC.",
                if self.uninstalling {
                    none()
                } else {
                    small("uninstall", "Uninstall…", p)
                        .on_click(cx.listener(|t, _, _, cx| {
                            t.uninstalling = true;
                            t.scroll.scroll_to_bottom();
                            cx.notify()
                        }))
                        .into_any_element()
                },
                true,
            ))
            .when(self.uninstalling, |el| el.child(self.uninstall_question(f, p, cx)))
    }
}

/// The number at the right end of a slider.
fn value(text: String, size: f32, p: &Palette) -> Div {
    words(text, size, p.sub).flex_none().w(px(26.)).text_right()
}

#[cfg(test)]
mod tests {
    // (not everything: gpui has a `test` of its own)
    use super::{Category, Config, LiveApp, Page, chosen, group};
    use Category::{Game, Media};

    #[test]
    fn the_mixer_shows_the_open_apps_of_a_group_in_their_order() {
        let apps = ["steam.exe", "cs2.exe", "firefox.exe"].map(|k| LiveApp { key: k.into(), active: true, ..Default::default() });
        let mut config = Config::default();
        config.assign.insert("firefox.exe".into(), Media);
        let names = |config: &Config, c| group(config, &apps, c).into_iter().map(|a| a.key).collect::<Vec<_>>();
        assert_eq!(names(&config, Game), ["steam.exe", "cs2.exe"]);
        assert_eq!(names(&config, Media), ["firefox.exe"]);
        // moved over, as a drop or the menu does it
        config.assign.insert("firefox.exe".into(), Game);
        assert_eq!(names(&config, Game), ["steam.exe", "cs2.exe", "firefox.exe"]);
        assert!(names(&config, Media).is_empty());
        config.hidden_apps.insert("cs2.exe".into());
        assert_eq!(names(&config, Game), ["steam.exe", "firefox.exe"]);
    }

    #[test]
    fn the_app_whose_volume_shows_is_the_chosen_one_while_it_is_there() {
        let apps = ["steam.exe", "cs2.exe"].map(|k| LiveApp { key: k.into(), active: true, ..Default::default() });
        let shown = |lit: Option<&str>| chosen(&apps, lit.map(String::from).as_ref()).map(|a| a.key.clone());
        assert_eq!(shown(None).as_deref(), Some("steam.exe"));
        assert_eq!(shown(Some("cs2.exe")).as_deref(), Some("cs2.exe"));
        assert_eq!(shown(Some("gone.exe")).as_deref(), Some("steam.exe"));
        assert!(chosen(&[], None).is_none());
    }

    #[test]
    fn the_tabs_fit_beside_each_other() {
        let tabs: f32 = Page::ALL.iter().map(|t| t.2).sum();
        assert!(tabs + 28. <= crate::corner::SIZE[0]);
        assert!(Page::ALL.iter().enumerate().all(|(i, t)| t.0.place() == i));
    }
}
