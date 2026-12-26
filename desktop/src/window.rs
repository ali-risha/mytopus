//! The one window of the app. It shows the screens from `ui/app`, which are part of the program,
//! and nothing else.

use std::sync::PoisonError;
use std::thread;

use mytopus_app::{Config, Theme as Wish};
use tauri::webview::{NewWindowResponse, PermissionResponse};
use tauri::window::Color;
use tauri::{
    AppHandle, LogicalSize, Manager, Monitor, PhysicalPosition, Theme, Url, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

use crate::bounds::{self, Bounds, SMALLEST, Screen, Size};
#[cfg(debug_assertions)]
use crate::test_door;
use crate::{Desktop, dialogs, texts};

pub const MAIN: &str = "main";

/// The colors behind the screens, as in `ui/app/css`. So nothing flashes while they load.
const LIGHT: Color = Color(0xf6, 0xf9, 0xf9, 0xff);
const DARK: Color = Color(0x0f, 0x1b, 0x1f, 0xff);

/// The menu of a browser, with "Reload" and the like, has no meaning here. The one for copying and
/// pasting stays.
const NO_BROWSER_MENU: &str = "
addEventListener('contextmenu', (event) => {
  const field = event.target instanceof Element
    && event.target.closest('input, textarea, [contenteditable]');
  if (!field && getSelection().isCollapsed) event.preventDefault();
});";

/// Shows the window, and makes it first if there is none.
pub fn open(app: &AppHandle) {
    let app = app.clone();
    // On Windows, a window can't be made while the system is still telling the app about a click.
    thread::spawn(move || {
        let desktop = app.state::<Desktop>();
        let one_at_a_time = desktop
            .opening
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(window) = app.get_webview_window(MAIN) {
            bring_to_front(&window);
            return;
        }
        if create(&app, &desktop).is_ok() {
            return;
        }
        drop(one_at_a_time);
        dialogs::tell(&app, texts::APP, texts::NO_WINDOW);
        if app.webview_windows().is_empty() {
            app.exit(1);
        }
    });
}

pub fn bring_to_front(window: &WebviewWindow) {
    // If the system refuses one of these, the others can still help.
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

/// Takes the window away, while the app goes on. That gives back most of the memory.
pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.destroy();
    }
    #[cfg(target_os = "macos")]
    let _ = app.set_dock_visibility(false);
}

fn create(app: &AppHandle, desktop: &Desktop) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    app.set_dock_visibility(true)?;

    let wish = wished_theme(desktop);
    let page = WebviewUrl::App("index.html".into());
    let builder = WebviewWindowBuilder::new(app, MAIN, page)
        .title(texts::APP)
        .visible(false)
        .min_inner_size(SMALLEST.width, SMALLEST.height)
        .theme(wish)
        // Nothing that the screens show may stay behind in the files of a browser.
        .incognito(true)
        .data_directory(desktop.mytopus.places().home.join("webview"))
        .general_autofill_enabled(false)
        .devtools(cfg!(debug_assertions))
        .zoom_hotkeys_enabled(true)
        .initialization_script(NO_BROWSER_MENU)
        .on_navigation(is_ours)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .on_permission_request(|_, _| PermissionResponse::Deny);
    #[cfg(debug_assertions)]
    let builder = test_door::collect_problems(builder);
    let window = builder.build()?;

    // Only now it is known whether the system is dark.
    let theme = wish.or_else(|| window.theme().ok());
    window.set_background_color(Some(color(theme)))?;

    let place = bounds::choose(desktop.notebook.read().window, &screens(&window));
    if let Some(place) = place {
        window.set_position(PhysicalPosition::new(place.x, place.y))?;
        window.set_size(LogicalSize::new(place.size.width, place.size.height))?;
        if place.is_maximized {
            window.maximize()?;
        }
        // A maximized window does not tell its size any more.
        desktop.notebook.change(|notes| notes.window = Some(place));
    }
    window.show()?;
    window.set_focus()
}

/// Only the pages in this program. Everything else stays closed, whoever asks for it.
fn is_ours(address: &Url) -> bool {
    let (scheme, host) = if cfg!(windows) {
        ("http", "tauri.localhost")
    } else {
        ("tauri", "localhost")
    };
    address.scheme() == scheme && address.host_str() == Some(host) && address.port().is_none()
}

/// The monitors, the main one first.
fn screens(window: &WebviewWindow) -> Vec<Screen> {
    let main = window.primary_monitor().ok().flatten();
    let all = window.available_monitors().unwrap_or_default();
    main.iter().chain(&all).map(screen).collect()
}

fn screen(monitor: &Monitor) -> Screen {
    let area = monitor.work_area();
    Screen {
        x: area.position.x,
        y: area.position.y,
        width: area.size.width,
        height: area.size.height,
        scale: monitor.scale_factor(),
    }
}

/// Notes where the window is, for the next start.
pub fn remember(app: &AppHandle) {
    let desktop = app.state::<Desktop>();
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let last = desktop.notebook.read().window;
    if let Some(bounds) = current(&window, last) {
        desktop.notebook.change(|notes| notes.window = Some(bounds));
    }
}

/// `None` if there is nothing to note now, for example because the window is minimized.
fn current(window: &WebviewWindow, last: Option<Bounds>) -> Option<Bounds> {
    if window.is_minimized().ok()? || window.is_fullscreen().ok()? || !window.is_visible().ok()? {
        return None;
    }
    if window.is_maximized().ok()? {
        // Keep the size that it gets back afterwards.
        return last.map(|last| Bounds {
            is_maximized: true,
            ..last
        });
    }
    let corner = window.outer_position().ok()?;
    let size = window
        .inner_size()
        .ok()?
        .to_logical::<f64>(window.scale_factor().ok()?);
    let size = Size {
        width: size.width,
        height: size.height,
    };
    Some(Bounds {
        x: corner.x,
        y: corner.y,
        size,
        is_maximized: false,
    })
}

/// The person chose light or dark in the settings. Then the bar of the window has to follow.
pub fn follow_theme(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let wish = wished_theme(&app.state::<Desktop>());
    let _ = window.set_theme(wish);
    let theme = wish.or_else(|| window.theme().ok());
    let _ = window.set_background_color(Some(color(theme)));
}

/// `None` means that the system decides.
fn wished_theme(desktop: &Desktop) -> Option<Theme> {
    match Config::load(&desktop.mytopus.places().home).map(|config| config.theme) {
        Ok(Wish::Light) => Some(Theme::Light),
        Ok(Wish::Dark) => Some(Theme::Dark),
        Ok(Wish::System) | Err(_) => None,
    }
}

fn color(theme: Option<Theme>) -> Color {
    if theme == Some(Theme::Dark) {
        DARK
    } else {
        LIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_its_own_pages() {
        let own = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        for path in ["", "/", "/index.html", "/index.html#/items/1"] {
            assert!(is_ours(&format!("{own}{path}").parse().unwrap()), "{path}");
        }
    }

    #[test]
    fn shows_nothing_else() {
        for address in [
            "https://example.com/",
            "http://example.com/",
            "http://tauri.localhost.example.com/",
            "http://tauri.localhost:8080/",
            "https://tauri.localhost/",
            "http://tauri.localhost@example.com/",
            "http://localhost/",
            "tauri://example.com/",
            "file:///C:/Windows/win.ini",
            "about:blank",
            "data:text/html,hello",
            "javascript:alert(1)",
            "ipc://localhost/call",
            "http://ipc.localhost/call",
        ] {
            assert!(!is_ours(&address.parse().unwrap()), "{address}");
        }
    }
}
