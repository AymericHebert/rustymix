//! rustymix mixes Game, Chat, Media and Aux on any Windows output. Balance Game and Chat with the on-screen slider
//! or a compatible SteelSeries ChatMix wheel. Its small window is
//! drawn as rustyfiles draws its own (gpui-kit on rustyfiles' GPUI).
//!
//! The program lives in the notification area, and its window opens just above the icon there. `rustymix` opens it at once;
//! `rustymix --tray` (how Windows starts it, if asked to) waits for a click on the icon.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg_attr(not(windows), allow(dead_code))]
mod arctis;
#[cfg_attr(not(windows), allow(dead_code))]
mod corner;
#[cfg_attr(not(windows), allow(dead_code))]
mod glass;
#[cfg_attr(not(windows), allow(dead_code))]
mod games;
#[cfg_attr(not(windows), allow(dead_code))]
mod hold;
#[cfg_attr(not(windows), allow(dead_code))]
mod icon;
mod link;
mod look;
#[cfg_attr(not(windows), allow(dead_code))]
mod model;
mod paste;
mod platform;
mod shared;
mod studio;
mod uninstall;
mod profiles;
mod window;

use rustymix_sound::dsp;

#[cfg(windows)]
mod setup;
#[cfg(not(windows))]
mod setup {
    pub fn request(_: crate::shared::Shared, _: String, _: bool) {}
    pub fn remove_all() -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod headset;
#[cfg(windows)]
mod programs;
#[cfg(windows)]
mod tray;

use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::*;

use shared::Shared;

/// What the other threads (the notification-area icon, a second copy started) ask of the app.
pub enum Wake {
    Show,
    /// The left button on the icon, and where the icon is.
    #[cfg_attr(not(windows), allow(dead_code))]
    Icon(corner::Press, corner::Area),
    Quit,
}

/// The app's own state, beside its window.
struct Rustymix {
    shared: Shared,
    window: Option<(AnyWindowHandle, Entity<window::MixerWindow>)>,
    /// The window is being made.
    opening: bool,
    clicks: corner::Clicks,
    /// When the window went because something else was clicked.
    left: Option<Instant>,
    quitting: bool,
}

impl Global for Rustymix {}

#[cfg(windows)]
struct Tray(tray_icon::TrayIcon, tray::Look);

#[cfg(windows)]
impl Global for Tray {}

fn main() {
    // Started by the app itself, as administrator, to change what Windows runs on a device.
    #[cfg(windows)]
    if let [_, flag, devices @ ..] = std::env::args().collect::<Vec<_>>().as_slice()
        && flag == "--engine"
    {
        std::process::exit(setup::main(devices));
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let (tx, mut rx) = mpsc::unbounded::<Wake>();
    {
        let tx = tx.clone();
        if !platform::single_instance(move || {
            let _ = tx.unbounded_send(Wake::Show);
        }) {
            log::info!("already running: its window was asked to come up");
            return;
        }
    }

    if std::env::args().nth(1).as_deref() == Some("--uninstall") {
        std::process::exit(uninstall_now());
    }

    let config = shared::load_config();
    if config.start_with_windows {
        // (the program's folder changes with each update: point Windows at this one)
        let _ = platform::set_start_with_windows(true);
    }
    let hidden = std::env::args().any(|a| a == "--tray");
    let shared = Shared::new(config);

    start_audio(&shared);
    #[cfg(windows)]
    {
        headset::spawn(shared.clone());
        programs::spawn(shared.clone());
    }
    link::spawn(shared.clone());

    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        cx.set_global(Rustymix {
            shared: shared.clone(),
            window: None,
            opening: false,
            clicks: Default::default(),
            left: None,
            quitting: false,
        });

        #[cfg(windows)]
        {
            let look = platform::taskbar();
            if let Some(t) = tray::create(tx.clone(), look) {
                cx.set_global(Tray(t, look));
            }
        }

        // The window is only ever hidden while there is an icon to bring it back (see `open_mixer`), so once it is closed for
        // good the program ends.
        cx.on_window_closed(|cx, _| {
            cx.global_mut::<Rustymix>().window = None;
            shutdown(cx);
        })
        .detach();
        // Whatever ends the program, the apps get their sound back first: Quit has done so already, but the last window can close
        // without the icon, or Windows shut down.
        {
            let shared = shared.clone();
            cx.on_app_quit(move |_| {
                give_back(&shared);
                async {}
            })
            .detach();
        }
        #[cfg(windows)]
        if cx.has_global::<Tray>() {
            cx.set_global(TrayPresent);
        }

        if !hidden {
            open_mixer(None, cx);
        }

        cx.spawn(async move |cx| {
            while let Some(w) = rx.next().await {
                cx.update(|cx| match w {
                    Wake::Show => open_mixer(None, cx),
                    Wake::Icon(press, icon) => icon_pressed(press, icon, cx),
                    Wake::Quit => shutdown(cx),
                });
            }
        })
        .detach();

        // the settings go to disk a second after they change, never from the window's thread; the icon follows the taskbar
        let shared = shared.clone();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                save_if_changed(&shared, cx.background_executor()).await;
                #[cfg(windows)]
                cx.update(|cx| {
                    if cx.has_global::<Tray>() {
                        let Tray(icon, look) = cx.global_mut::<Tray>();
                        tray::follow(icon, look);
                    }
                });
                if shared.lock().uninstalled {
                    cx.update(shutdown);
                    return;
                }
            }
        })
        .detach();
    });
}

fn start_audio(shared: &Shared) {
    #[cfg(windows)]
    audio::spawn(shared.clone());
    #[cfg(not(windows))]
    demo::spawn(shared.clone());
}

/// `rustymix --uninstall`: what the button in Settings does, for when the window does not open. Gives the exit code.
fn uninstall_now() -> i32 {
    let shared = Shared::new(shared::load_config());
    // (it only gives the volumes back)
    shared.lock().restore_and_stop = true;
    start_audio(&shared);
    match uninstall::begin(&shared) {
        Ok(()) => {
            uninstall::erase();
            0
        }
        Err(e) => {
            platform::tell(&format!("RustyMix is not uninstalled. {e}."));
            1
        }
    }
}

/// Has the audio thread give everything back, if it has not yet, and saves what that changed.
fn give_back(shared: &Shared) {
    if shared.lock().uninstalled {
        return;
    }
    shared.lock().stop();
    let since = Instant::now();
    while !shared.lock().stopped && since.elapsed() < Duration::from_millis(1500) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let config = {
        let mut s = shared.lock();
        std::mem::take(&mut s.dirty).then(|| s.config.clone())
    };
    if let Some(Err(e)) = config.map(|c| shared::save_config(&c)) {
        log::warn!("settings not saved: {e}");
    }
}

/// Marks that the notification-area icon exists (closing the window then keeps the program).
struct TrayPresent;

impl Global for TrayPresent {}

async fn save_if_changed(shared: &Shared, executor: &BackgroundExecutor) {
    let config = {
        let mut s = shared.lock();
        if !s.dirty || s.uninstalled {
            return;
        }
        s.dirty = false;
        s.config.clone()
    };
    let saved = executor.spawn(async move { shared::save_config(&config) }).await;
    if let Err(e) = saved {
        log::warn!("settings not saved: {e}");
        // (tried again in a second)
        shared.lock().dirty = true;
    }
}

/// How shortly after the window has lost the focus a press on the icon counts as the one that took it.
const JUST_NOW: Duration = Duration::from_millis(400);

/// A click on the icon opens the window or closes it.
fn icon_pressed(press: corner::Press, icon: corner::Area, cx: &mut App) {
    let state = cx.global::<Rustymix>();
    let left = state.left.is_some_and(|t| t.elapsed() < JUST_NOW);
    let window = state.window.clone();
    let up = window.as_ref().is_some_and(|(handle, _)| {
        handle.update(cx, |_, window, _| platform::window_visible(window::hwnd_of(window))).unwrap_or(false)
    });
    match cx.global_mut::<Rustymix>().clicks.turn(press, up || left) {
        Some(true) => open_mixer(Some(icon), cx),
        Some(false) => {
            if let Some((handle, _)) = window {
                let _ = handle.update(cx, |_, window, cx| hide_mixer(window, false, cx));
            }
        }
        None => {}
    }
}

/// Puts the window away, while the icon can bring it back. `left` if it goes because the user went to something else.
pub fn hide_mixer(window: &mut Window, left: bool, cx: &mut App) {
    let hwnd = window::hwnd_of(window);
    if !cx.has_global::<TrayPresent>() || !platform::window_visible(hwnd) {
        return;
    }
    let state = cx.global_mut::<Rustymix>();
    state.left = left.then(Instant::now);
    // Without the window nothing would show that the microphone is still open.
    state.shared.lock().monitor = false;
    platform::set_window_visible(hwnd, false);
}

/// Where the window goes, for GPUI, and on which screen.
fn beside(icon: Option<corner::Area>, _cx: &App) -> Option<(Bounds<Pixels>, DisplayId)> {
    #[cfg(windows)]
    let icon = icon.or_else(|| _cx.try_global::<Tray>().and_then(|t| t.0.rect()).map(tray::area));
    let (monitor, screen, work, scale) = platform::screen(icon)?;
    let a = corner::place(icon, screen, work, scale);
    let real = |v: i32| px(v as f32 / scale);
    let bounds = Bounds { origin: point(real(a.left), real(a.top)), size: size(real(a.right - a.left), real(a.bottom - a.top)) };
    Some((bounds, DisplayId::new(monitor)))
}

/// Brings the window up beside the icon, making it the first time.
fn open_mixer(icon: Option<corner::Area>, cx: &mut App) {
    let spot = beside(icon, cx);
    if let Some((handle, view)) = cx.global::<Rustymix>().window.clone()
        && handle
            .update(cx, |_, window, cx| {
                let hwnd = window::hwnd_of(window);
                if let Some((bounds, display)) = spot
                    && !platform::window_visible(hwnd)
                {
                    window.set_bounds(bounds, Some(display));
                    view.update(cx, |view, cx| view.came_up(window, cx));
                }
                // (`set_bounds` waits for its turn too, and the window should not be seen moving)
                window
                    .spawn(cx, async move |cx| {
                        let _ = cx.update(|window, cx| {
                            platform::set_window_visible(hwnd, true);
                            window.activate_window();
                            cx.activate(true);
                            view.update(cx, |view, cx| view.is_up(window, cx));
                        });
                    })
                    .detach();
            })
            .is_ok()
    {
        return;
    }
    if std::mem::replace(&mut cx.global_mut::<Rustymix>().opening, true) {
        return;
    }
    let shared = cx.global::<Rustymix>().shared.clone();
    let size = size(px(corner::SIZE[0]), px(corner::SIZE[1]));
    let bounds = spot.map_or_else(|| Bounds::centered(None, size, cx), |s| s.0);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: spot.map(|s| s.1),
        titlebar: Some(TitlebarOptions { title: Some("rustymix".into()), appears_transparent: true, traffic_light_position: None }),
        // (above everything, and without a place in the taskbar)
        kind: if cfg!(windows) { WindowKind::PopUp } else { WindowKind::Normal },
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some("rustymix".into()),
        ..Default::default()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.on_window_should_close(cx, move |window, cx| {
            // Hidden before GPUI destroys the only window; the icon brings it back.
            hide_mixer(window, false, cx);
            !cx.has_global::<TrayPresent>()
        });
        cx.new(|cx| window::MixerWindow::new(shared, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let state = cx.global_mut::<Rustymix>();
            state.opening = false;
            match opened {
                Ok(made) => {
                    state.window = Some(made.clone());
                    let _ = made.0.update(cx, |_, window, _| window.activate_window());
                    cx.activate(true);
                }
                Err(e) => log::error!("the window did not open: {e:#}"),
            }
        });
    })
    .detach();
}

/// Gives every app its own volume back (without the categories and the wheel), saves, and ends the program.
pub fn shutdown(cx: &mut App) {
    let state = cx.global_mut::<Rustymix>();
    if state.quitting {
        return;
    }
    state.quitting = true;
    let shared = state.shared.clone();
    shared.lock().stop();
    cx.spawn(async move |cx| {
        let since = Instant::now();
        while !shared.lock().stopped && since.elapsed() < Duration::from_millis(1500) {
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
        if shared.lock().uninstalled {
            cx.background_executor().spawn(async { uninstall::erase() }).await;
        } else {
            shared.lock().dirty = true;
            save_if_changed(&shared, cx.background_executor()).await;
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Away from Windows there is no audio engine: made-up apps and devices and, with `RUSTYMIX_DEMO_WHEEL`, a pretend headset, so
/// the window can be tried. `RUSTYMIX_DEMO_ENGINE` pretends that the EQ and the microphone are set up, `RUSTYMIX_DEMO_GAME` that a
/// game with a profile is in front, and `RUSTYMIX_DEMO_SONAR` that Sonar runs too.
#[cfg(not(windows))]
mod demo {
    use crate::shared::{Headset, Health, LiveApp, MicChange, Shared};
    use crate::studio::Device;

    /// A made-up icon: a rounded tile of one colour with a shape on it.
    fn icon([r, g, b]: [u8; 3], shape: fn(f32, f32) -> bool) -> Option<crate::shared::Icons> {
        const SIDE: u32 = 64;
        let pixel = |i: u32| {
            let at = |v: u32| (v as f32 + 0.5) / SIDE as f32 * 2. - 1.;
            let (x, y) = (at(i % SIDE), at(i / SIDE));
            let out = ((x.abs() - 0.6).max(0.)).hypot((y.abs() - 0.6).max(0.));
            if out > 0.36 { [0; 4] } else if shape(x, y) { [255; 4] } else { [b, g, r, 255] }
        };
        crate::icon::icons(SIDE, &(0..SIDE * SIDE).flat_map(pixel).collect::<Vec<_>>())
    }

    /// The programs: their names, and icons for some.
    fn programs(s: &mut crate::shared::State) {
        let ring = |x: f32, y: f32| (0.3..0.46).contains(&x.hypot(y)) || (x.abs() < 0.07 || y.abs() < 0.07) && x.hypot(y) < 0.62;
        let all = [
            ("cs2.exe", "Counter-Strike 2", icon([214, 140, 40], ring)),
            ("steam.exe", "Steam", icon([38, 88, 140], |x, y| (x - 0.2).hypot(y + 0.2) < 0.26 || (x + 0.3).hypot(y - 0.3) < 0.17)),
            ("discord.exe", "Discord", icon([88, 101, 242], |x, y| (x.abs() - 0.22).hypot(y) < 0.14)),
            ("spotify.exe", "Spotify", icon([30, 170, 80], |x, y| [-0.3, 0., 0.28].iter().any(|t| (y - t - x * x * 0.3).abs() < 0.07) && x.abs() < 0.5)),
            ("firefox.exe", "Firefox", icon([230, 100, 40], |x, y| x.hypot(y) < 0.48 && (x - 0.2).hypot(y + 0.2) > 0.36)),
            ("obs64.exe", "OBS", icon([70, 72, 80], |x, y| (0.34..0.5).contains(&x.hypot(y)))),
            ("rocketleague.exe", "Rocket League", icon([190, 50, 50], |x, y| x.abs() + y.abs() < 0.48)),
            ("eldenring.exe", "Elden Ring", None),
            ("bg3.exe", "Baldur's Gate 3", None),
        ];
        for (key, name, icons) in all {
            let program = crate::games::Program { name: name.into(), path: String::new() };
            if let Some(icons) = icons {
                std::sync::Arc::make_mut(&mut s.icons).insert(key.into(), icons);
            }
            match key {
                "eldenring.exe" | "bg3.exe" | "obs64.exe" => s.open_programs.push((key.into(), program)),
                _ => _ = s.config.programs.insert(key.into(), program),
            }
        }
        s.config.programs.insert("obs64.exe".into(), crate::games::Program { name: "OBS".into(), ..Default::default() });
    }

    pub fn spawn(shared: Shared) {
        std::thread::spawn(move || {
            let apps = ["cs2.exe", "steam.exe", "discord.exe", "spotify.exe", "firefox.exe", "obs64.exe", crate::model::SYSTEM_SOUNDS];
            let wheel = std::env::var_os("RUSTYMIX_DEMO_WHEEL").is_some();
            let engine = std::env::var_os("RUSTYMIX_DEMO_ENGINE").is_some();
            let devices = [("phones", "Headset (Arctis 7+)"), ("speakers", "Speakers (Realtek(R) Audio)"), ("mic", "Microphone (Arctis 7+)")];
            let devices = devices.map(|(id, name)| Device {
                id: id.into(),
                name: name.into(),
                input: id == "mic",
                default: id != "speakers",
                ..Default::default()
            });
            let game = std::env::var_os("RUSTYMIX_DEMO_GAME").is_some();
            {
                let mut s = shared.lock();
                programs(&mut s);
                s.sonar = std::env::var_os("RUSTYMIX_DEMO_SONAR").is_some();
                if game {
                    for (key, eq) in [("cs2.exe", 1), ("rocketleague.exe", 2)] {
                        s.config.games.insert(key.into(), crate::profiles::builtins()[eq].clone());
                    }
                }
                s.devices = devices.to_vec();
                s.config.studio.strips[crate::studio::MIC].source = "mic".into();
                s.hardware = Some(("mic".into(), 0.85, false, 0.));
                if engine {
                    s.config.studio.headset.output = "phones".into();
                    let status = rustymix_sound::place::Status { rate: 48000, ..Default::default() };
                    s.engine = [Health::Working(status.clone()), Health::Working(status)];
                    s.engine_on = vec!["phones".into(), "mic".into()];
                }
            }
            let mut t = 0.0f32;
            loop {
                {
                    let mut s = shared.lock();
                    if engine {
                        let on = s.config.studio.headset.output == "phones";
                        s.engine[0] = if on { s.engine[1].clone() } else { Health::Absent };
                    }
                    s.game = Some("cs2.exe".to_string()).filter(|k| game && s.config.games.contains_key(k));
                    s.follow_game();
                    let changes = std::mem::take(&mut s.mic_request);
                    if let Some(mic) = &mut s.hardware {
                        for (_, change) in changes {
                            match change {
                                MicChange::Level(v) => mic.1 = v,
                                MicChange::Mute(on) => mic.2 = on,
                            }
                        }
                        mic.3 = if mic.2 { 0. } else { (0.3 * (t * 2.3).sin() * (t * 7.1).sin()).abs() };
                    }
                    if s.restore_and_stop {
                        s.stopped = true;
                        return;
                    }
                    s.apps = apps
                        .iter()
                        .enumerate()
                        .map(|(i, k)| LiveApp {
                            key: k.to_string(),
                            active: i != 5,
                            peak: if i == 5 { 0.0 } else { (0.55 + 0.4 * (t * (1.3 + i as f32) + i as f32).sin()).clamp(0.0, 1.0) },
                            ..Default::default()
                        })
                        .collect();
                    if wheel {
                        s.headset = Some(Headset { name: "Arctis 7+".into(), game: 55, chat: 100, battery: Some(75), charging: false });
                    }
                }
                t += 0.05;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
    }
}
