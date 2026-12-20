//! mixwheel: a rustyfiles add-on. Puts every app in Game, Chat, Media or Aux, gives each a volume, and lets the SteelSeries
//! Arctis 7+ ChatMix wheel balance Game against Chat, as SteelSeries Sonar does, without its virtual devices.
//!
//! `mixwheel` opens the window; `mixwheel --tray` (how Windows starts it, if asked to) stays in the notification area.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg_attr(not(windows), allow(dead_code))]
mod arctis;
#[cfg_attr(not(windows), allow(dead_code))]
mod model;
mod platform;
mod shared;
mod ui;

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod headset;
#[cfg(windows)]
mod tray;

use std::sync::atomic::Ordering;

use eframe::egui;

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let requests = ui::Requests::default();
    let wake: std::sync::Arc<std::sync::Mutex<Option<egui::Context>>> = Default::default();
    {
        let (show, wake) = (requests.show.clone(), wake.clone());
        let only_copy = platform::single_instance(move || {
            show.store(true, Ordering::Relaxed);
            if let Some(ctx) = wake.lock().unwrap().as_ref() {
                ctx.request_repaint();
            }
        });
        if !only_copy {
            log::info!("already running: its window was asked to come up");
            return Ok(());
        }
    }

    let config = shared::load_config();
    if config.start_with_windows {
        // (the program's folder changes with each update: point Windows at this one)
        let _ = platform::set_start_with_windows(true);
    }
    let hidden = std::env::args().any(|a| a == "--tray") && config.start_hidden;
    let shared = shared::Shared::new(config);

    #[cfg(windows)]
    {
        audio::spawn(shared.clone());
        headset::spawn(shared.clone());
    }
    #[cfg(not(windows))]
    demo::spawn(shared.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("mixwheel")
            .with_app_id("mixwheel")
            .with_inner_size([980.0, 640.0])
            .with_min_inner_size([720.0, 480.0])
            .with_visible(!hidden),
        ..Default::default()
    };
    eframe::run_native(
        "mixwheel",
        options,
        Box::new(move |cc| {
            *wake.lock().unwrap() = Some(cc.egui_ctx.clone());
            Ok(Box::new(ui::App::new(cc, shared, requests)))
        }),
    )
}

/// Away from Windows there is no audio engine: made-up apps and a slowly turning wheel, so the window can be tried.
#[cfg(not(windows))]
mod demo {
    use crate::shared::{Headset, LiveApp, Shared};

    pub fn spawn(shared: Shared) {
        std::thread::spawn(move || {
            let apps = ["cs2.exe", "discord.exe", "spotify.exe", "firefox.exe", "obs64.exe", crate::model::SYSTEM_SOUNDS];
            let wheel = std::env::var_os("MIXWHEEL_DEMO_WHEEL").is_some();
            let mut t = 0.0f32;
            loop {
                {
                    let mut s = shared.lock();
                    if s.restore_and_stop {
                        s.stopped = true;
                        return;
                    }
                    s.apps = apps
                        .iter()
                        .enumerate()
                        .map(|(i, k)| LiveApp {
                            key: k.to_string(),
                            active: i != 4,
                            peak: if i == 4 { 0.0 } else { (0.55 + 0.4 * (t * (1.3 + i as f32) + i as f32).sin()).clamp(0.0, 1.0) },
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
