//! rustymix mixes Game, Chat, Media and Aux on any Windows output. Balance Game and Chat with the on-screen slider
//! or a compatible SteelSeries ChatMix wheel. Its window is
//! drawn as rustyfiles draws its own (gpui-kit on rustyfiles' GPUI).
//!
//! `rustymix` opens the window; `rustymix --tray` (how Windows starts it, if asked to) stays in the notification area.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg_attr(not(windows), allow(dead_code))]
mod arctis;
mod look;
#[cfg_attr(not(windows), allow(dead_code))]
mod model;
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
mod tray;

use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

use shared::Shared;

/// What the other threads (the notification-area icon, a second copy started) ask of the app.
pub enum Wake {
    Show,
    Quit,
}

/// The app's own state, beside its window.
struct Rustymix {
    shared: Shared,
    window: Option<AnyWindowHandle>,
    quitting: bool,
}

impl Global for Rustymix {}

#[cfg(windows)]
struct Tray(#[allow(dead_code)] tray_icon::TrayIcon);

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
    let hidden = std::env::args().any(|a| a == "--tray") && config.start_hidden;
    let shared = Shared::new(config);

    start_audio(&shared);
    #[cfg(windows)]
    headset::spawn(shared.clone());

    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        look::load_font(cx);
        cx.set_global(Rustymix { shared: shared.clone(), window: None, quitting: false });

        #[cfg(windows)]
        if let Some(t) = tray::create(tx.clone()) {
            cx.set_global(Tray(t));
        }

        // Closing the window keeps rustymix by the clock, where the wheel keeps working. Without the icon (away from
        // Windows) there is nowhere to come back from, so it quits.
        cx.on_window_closed(|cx, _| {
            cx.global_mut::<Rustymix>().window = None;
            let close_to_tray = cx.global::<Rustymix>().shared.lock().config.close_to_tray;
            if !cfg!(windows) || !cx.has_global::<TrayPresent>() || !close_to_tray {
                shutdown(cx);
            }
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
            open_mixer(cx);
        }

        cx.spawn(async move |cx| {
            while let Some(w) = rx.next().await {
                cx.update(|cx| match w {
                    Wake::Show => open_mixer(cx),
                    Wake::Quit => shutdown(cx),
                });
            }
        })
        .detach();

        // the settings go to disk a second after they change, never from the window's thread
        let shared = shared.clone();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                save_if_changed(&shared, cx.background_executor()).await;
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
    shared.lock().restore_and_stop = true;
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
    }
}

/// Brings the window up, opening it if it is closed.
fn open_mixer(cx: &mut App) {
    if let Some(handle) = cx.global::<Rustymix>().window
        && handle
            .update(cx, |_, window, cx| {
                platform::set_window_visible(window::hwnd_of(window), true);
                window.activate_window();
                cx.activate(true);
            })
            .is_ok()
    {
        return;
    }
    let shared = cx.global::<Rustymix>().shared.clone();
    let base = TitleBar::window_options();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1120.), px(720.)), cx))),
        window_min_size: Some(size(px(860.), px(560.))),
        titlebar: base.titlebar.map(|t| TitlebarOptions { title: Some("rustymix".into()), ..t }),
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some("rustymix".into()),
        ..base
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        let close_shared = shared.clone();
        window.on_window_should_close(cx, move |window, cx| {
            let keep_in_tray = cx.has_global::<TrayPresent>() && close_shared.lock().config.close_to_tray;
            if keep_in_tray {
                // Intercept the close before GPUI destroys the only window; the tray icon can reopen it.
                platform::set_window_visible(window::hwnd_of(window), false);
                false
            } else {
                true
            }
        });
        cx.new(|cx| window::MixerWindow::new(shared, window, cx))
    });
    cx.spawn(async move |cx| match opening.await {
        Ok((handle, _)) => {
            cx.update(|cx| {
                cx.global_mut::<Rustymix>().window = Some(handle);
                cx.activate(true);
            });
        }
        Err(e) => log::error!("the window did not open: {e:#}"),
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
    shared.lock().restore_and_stop = true;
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
/// the window can be tried. `RUSTYMIX_DEMO_ENGINE` pretends that the EQ and the microphone are set up.
#[cfg(not(windows))]
mod demo {
    use crate::shared::{Headset, Health, LiveApp, MicChange, Shared};
    use crate::studio::Device;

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
            {
                let mut s = shared.lock();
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
                    let change = s.mic_request.take();
                    if let Some(mic) = &mut s.hardware {
                        match change {
                            Some((_, MicChange::Level(v))) => mic.1 = v,
                            Some((_, MicChange::Mute(on))) => mic.2 = on,
                            None => {}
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
