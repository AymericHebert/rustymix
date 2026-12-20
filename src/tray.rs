//! The icon in the notification area: a click opens the window, its menu opens it or quits. The mixer keeps working while the
//! window is closed (that is the point: the wheel turns Game and Chat with no window open).

use std::sync::atomic::Ordering;

use eframe::egui;
use tray_icon::menu::{Menu, MenuEvent, MenuEventHandler, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::ui::Requests;

pub fn create(ctx: &egui::Context, requests: &Requests) -> Option<TrayIcon> {
    let open = MenuItem::new("Open mixwheel", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append(&open).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;

    let tray = match TrayIconBuilder::new()
        .with_icon(icon())
        .with_tooltip("mixwheel")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
    {
        Ok(t) => t,
        Err(e) => {
            log::warn!("no notification-area icon: {e}");
            return None;
        }
    };

    // (the handlers run on the window's thread, from its message loop: they only flag and wake the window up, which may be hidden)
    let (c, r) = (ctx.clone(), requests.clone());
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let open = matches!(
            e,
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { .. }
        );
        if open {
            r.show.store(true, Ordering::Relaxed);
            c.request_repaint();
        }
    }));
    let (c, r) = (ctx.clone(), requests.clone());
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    let handler: MenuEventHandler = std::sync::Arc::new(move |e: MenuEvent| {
        if e.id() == &open_id {
            r.show.store(true, Ordering::Relaxed);
        } else if e.id() == &quit_id {
            r.quit.store(true, Ordering::Relaxed);
        }
        c.request_repaint();
    });
    MenuEvent::set_event_handler(Some(handler));
    Some(tray)
}

/// A ring split orange (Game) and blue (Chat) with a white knob: drawn here, so there is no image file to ship.
fn icon() -> Icon {
    const N: u32 = 32;
    let mut rgba = vec![0u8; (N * N * 4) as usize];
    let c = (N as f32 - 1.0) / 2.0;
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = (x as f32 - c, y as f32 - c);
            let d = (dx * dx + dy * dy).sqrt();
            let i = ((y * N + x) * 4) as usize;
            let px = if d <= 4.5 {
                Some([255, 255, 255])
            } else if (10.0..=15.0).contains(&d) {
                Some(if dx < 0.0 { [0xff, 0x7a, 0x3d] } else { [0x4f, 0xc3, 0xf7] })
            } else {
                None
            };
            if let Some([r, g, b]) = px {
                rgba[i..i + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
    }
    Icon::from_rgba(rgba, N, N).expect("a 32×32 icon")
}
