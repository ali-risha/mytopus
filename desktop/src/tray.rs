//! The small icon next to the clock. It is there while Mytopus starts with the computer, so that
//! the person can reach the app when its window is closed.

use std::sync::mpsc;

use tauri::menu::MenuBuilder;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, include_image};

use crate::{closing, texts, window};

const ID: &str = "mytopus";
const OPEN: &str = "open";
const QUIT: &str = "quit";

/// Shows the icon, or takes it away. Returns whether it is there now: a computer can have no place
/// for such icons.
pub fn show(app: &AppHandle, wanted: bool) -> bool {
    let (send, done) = mpsc::channel();
    let handle = app.clone();
    // Systems want everything about the icon to happen in the main thread.
    let result = app.run_on_main_thread(move || {
        let is_there = handle.tray_by_id(ID).is_some();
        if wanted && !is_there {
            // If that fails, the next line sees it.
            let _ = create(&handle);
        } else if !wanted && is_there {
            drop(handle.remove_tray_by_id(ID));
        }
        let _ = send.send(handle.tray_by_id(ID).is_some());
    });
    result.is_ok() && done.recv().unwrap_or(false)
}

/// Only for the main thread.
pub fn is_shown(app: &AppHandle) -> bool {
    app.tray_by_id(ID).is_some()
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let menu = MenuBuilder::new(app)
        .text(OPEN, texts::OPEN)
        .text(QUIT, texts::QUIT)
        .build()?;
    TrayIconBuilder::with_id(ID)
        .icon(include_image!("icons/tray.png"))
        .tooltip(texts::APP)
        .menu(&menu)
        // On a Mac, a click on such an icon always opens its menu. On Windows it opens the app.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| match event.id().as_ref() {
            OPEN => window::open(app),
            QUIT => closing::quit(app),
            _ => {}
        })
        .on_tray_icon_event(|icon, event| {
            let is_click = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            );
            if is_click && cfg!(windows) {
                window::open(icon.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
