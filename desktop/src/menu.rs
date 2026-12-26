//! The menus: the one of the icon next to the clock, and on a Mac the one at the top of the screen.

use tauri::menu::{Menu, MenuBuilder, MenuEvent};
#[cfg(target_os = "macos")]
use tauri::menu::{MenuItem, MenuItemKind};
use tauri::{AppHandle, Wry};

use crate::{closing, texts, window};

const OPEN: &str = "open";
const QUIT: &str = "quit";

/// The person chose something in one of the menus.
pub fn chosen(app: &AppHandle, event: &MenuEvent) {
    match event.id().as_ref() {
        OPEN => window::open(app),
        QUIT => closing::quit(app),
        _ => {}
    }
}

pub fn of_icon(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    MenuBuilder::new(app)
        .text(OPEN, texts::OPEN)
        .text(QUIT, texts::QUIT)
        .build()
}

/// The usual menu of a Mac. Only its last line, for quitting, is our own. The usual one does not ask
/// whether something that is not saved may be thrown away.
#[cfg(target_os = "macos")]
pub fn of_mac(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::default(app)?;
    if let Some(MenuItemKind::Submenu(first)) = menu.items()?.first() {
        let last = first.items()?.len().saturating_sub(1);
        first.remove_at(last)?;
        let quit = MenuItem::with_id(app, QUIT, texts::QUIT, true, Some("CmdOrCtrl+Q"))?;
        first.append(&quit)?;
    }
    Ok(menu)
}
