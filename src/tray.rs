//! The icon in the notification area: a click opens the window, its menu opens it or quits. The mixer keeps working while
//! the window is closed (that is the point: the wheel turns Game and Chat with no window open).
//!
//! The icon's own window lives on the app's thread and is served by GPUI's message loop; its events only send a word to
//! the app (`main::Wake`), which acts on it on its own time.

use futures::channel::mpsc::UnboundedSender;
use tray_icon::menu::{Menu, MenuEvent, MenuEventHandler, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::Wake;

pub fn create(tx: UnboundedSender<Wake>) -> Option<TrayIcon> {
    let open = MenuItem::new("Open rustymix", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append(&open).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;

    let tray = match TrayIconBuilder::new()
        .with_icon(icon())
        .with_tooltip("rustymix")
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

    let to_app = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if matches!(
            e,
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { .. }
        ) {
            let _ = to_app.unbounded_send(Wake::Show);
        }
    }));
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    let handler: MenuEventHandler = std::sync::Arc::new(move |e: MenuEvent| {
        if e.id() == &open_id {
            let _ = tx.unbounded_send(Wake::Show);
        } else if e.id() == &quit_id {
            let _ = tx.unbounded_send(Wake::Quit);
        }
    });
    MenuEvent::set_event_handler(Some(handler));
    Some(tray)
}

/// A ring split orange (Game) and blue (Chat) around a white dot: drawn here, so there is no image file to ship.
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
                Some(if dx < 0.0 { [0xff, 0x9f, 0x5a] } else { [0x60, 0xcd, 0xff] })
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
