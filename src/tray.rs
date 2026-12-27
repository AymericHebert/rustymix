//! The icon in the notification area: a click opens the window just above it or closes it, its menu opens it or quits. The mixer keeps working while
//! the window is closed (that is the point: the wheel turns Game and Chat with no window open).
//!
//! The icon's own window lives on the app's thread and is served by GPUI's message loop; its events only send a word to
//! the app (`main::Wake`), which acts on it on its own time.

use futures::channel::mpsc::UnboundedSender;
use tray_icon::menu::{Menu, MenuEvent, MenuEventHandler, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, Rect, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::Wake;
use crate::corner::{Area, Press};

/// Where the icon is on the screen.
pub fn area(r: Rect) -> Area {
    let (left, top) = (r.position.x.round() as i32, r.position.y.round() as i32);
    Area { left, top, right: left + r.size.width as i32, bottom: top + r.size.height as i32 }
}

/// How the icon looks: on a light taskbar or a dark one, and how many pixels wide.
pub type Look = (bool, u32);

/// The faders in black or white (`icon.rc`), as Windows draws its own icons there.
fn icon((light, size): Look) -> Option<Icon> {
    Icon::from_resource(if light { 3 } else { 2 }, Some((size, size))).ok()
}

/// Draws the icon anew if the taskbar has become light or dark, or its scale is another.
pub fn follow(tray: &TrayIcon, shown: &mut Look) {
    let now = crate::platform::taskbar();
    if *shown != now
        && let Some(icon) = icon(now)
        && tray.set_icon(Some(icon)).is_ok()
    {
        *shown = now;
    }
}

pub fn create(tx: UnboundedSender<Wake>, look: Look) -> Option<TrayIcon> {
    let open = MenuItem::new("Open RustyMix", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append(&open).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;

    let tray = match TrayIconBuilder::new()
        .with_icon(icon(look)?)
        .with_tooltip("RustyMix")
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
        let (press, rect) = match e {
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Down, rect, .. } => (Press::Down, rect),
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } => (Press::Up, rect),
            TrayIconEvent::DoubleClick { button: MouseButton::Left, rect, .. } => (Press::Double, rect),
            _ => return,
        };
        let _ = to_app.unbounded_send(Wake::Icon(press, area(rect)));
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
