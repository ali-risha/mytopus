//! The desktop app: a window of its own around the screens in `ui/app`, an icon next to the clock,
//! and the work in the background. What Mytopus can do is in the package `mytopus-app`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bounds;
#[cfg(all(windows, not(debug_assertions)))]
mod clean_start;
mod closing;
mod commands;
mod dialogs;
mod menu;
mod notes;
mod startup;
#[cfg(debug_assertions)]
mod test_door;
mod texts;
mod tray;
mod window;

use std::env;
use std::ffi::{OsStr, OsString};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use mytopus_app::{App, Places};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

use notes::Notebook;
use startup::{IN_BACKGROUND, Startup};

/// What all parts of the app share.
struct Desktop {
    mytopus: App,
    /// This app, as the system starts it.
    program: PathBuf,
    startup: Startup,
    notebook: Notebook,
    /// Held while a window is being made, so that there is never a second one.
    opening: Mutex<()>,
    is_closing: AtomicBool,
}

fn main() -> ExitCode {
    #[cfg(all(windows, not(debug_assertions)))]
    if let Some(end) = clean_start::start_again() {
        return end;
    }
    let own = env::current_exe().ok();
    let places = own.clone().and_then(|own| {
        // The program that agents start is always installed next to the app.
        let name = if cfg!(windows) {
            "mytopus.exe"
        } else {
            "mytopus"
        };
        Places::of_this_computer(own.with_file_name(name))
    });
    let (Some(own), Some(places)) = (own, places) else {
        dialogs::give_up(texts::NO_HOME);
        return ExitCode::FAILURE;
    };
    match run(own, places) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => {
            dialogs::give_up(texts::NO_WINDOW);
            ExitCode::FAILURE
        }
    }
}

fn run(own: PathBuf, places: Places) -> tauri::Result<()> {
    let mut context = tauri::generate_context!();
    if let Some(home) = made_up_home() {
        // Tests must not meet the app that the person uses, or each other.
        let mark = mark_of(&home);
        context.config_mut().identifier.push_str(&mark);
    }
    let by_the_computer = env::args_os().any(|arg| arg == IN_BACKGROUND);
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::of_mac);
    builder
        // This one has to be the first. It ends the app if Mytopus runs already.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|arg| arg == IN_BACKGROUND) {
                window::open(app);
            }
        }))
        .invoke_handler(tauri::generate_handler![
            commands::call,
            commands::pick_folder,
            commands::save_text,
            commands::start_with_computer,
        ])
        .on_menu_event(|app, event| menu::chosen(app, &event))
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                closing::close(window.app_handle());
            }
            // The computer may be turned off next, and nobody says so in time.
            WindowEvent::Focused(false) => window::remember(window.app_handle()),
            _ => {}
        })
        .setup(move |app| {
            let handle = app.handle();
            begin(handle, own, places, by_the_computer);
            #[cfg(debug_assertions)]
            test_door::open(handle);
            Ok(())
        })
        .build(context)?
        .run(|app, event| match event {
            // The last window is gone, but the icon is still there.
            RunEvent::ExitRequested {
                code: None, api, ..
            } if tray::is_shown(app) => {
                api.prevent_exit();
            }
            RunEvent::Exit => app.state::<Desktop>().mytopus.stop(),
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => window::open(app),
            _ => {}
        });
    Ok(())
}

/// Begins the work, and shows the window unless the computer started the app.
fn begin(app: &AppHandle, own: PathBuf, places: Places, by_the_computer: bool) {
    let program = as_the_system_starts_it(app, own);
    let home = places.home.clone();
    let startup = match made_up_home() {
        Some(_) => Startup::made_up(&home, &program),
        None => Startup::of_the_system(&program, &app.config().identifier),
    };
    let notebook = Notebook::open(&home);
    if startup.repair(&program, notebook.read().starts.as_deref()) {
        notebook.change(|notes| notes.starts = Some(program.clone()));
    }
    let is_on = startup.is_on();
    let desktop = Desktop {
        mytopus: App::new(places),
        program,
        startup,
        notebook,
        opening: Mutex::default(),
        is_closing: AtomicBool::default(),
    };
    desktop.mytopus.start_working();
    app.manage(desktop);
    let has_icon = tray::show(app, is_on);
    if by_the_computer && has_icon {
        #[cfg(target_os = "macos")]
        let _ = app.set_dock_visibility(false);
        return;
    }
    window::open(app);
}

/// An AppImage unpacks itself into a new folder every time. The file that the person has is the one
/// that has to be started.
#[cfg(target_os = "linux")]
fn as_the_system_starts_it(app: &AppHandle, own: PathBuf) -> PathBuf {
    app.env().appimage.map_or(own, PathBuf::from)
}

#[cfg(not(target_os = "linux"))]
fn as_the_system_starts_it(_: &AppHandle, own: PathBuf) -> PathBuf {
    own
}

/// Tests give Mytopus a made-up home, and nothing outside of it may change then.
fn made_up_home() -> Option<OsString> {
    env::var_os("MYTOPUS_USER_HOME").filter(|home| !home.is_empty())
}

fn mark_of(home: &OsStr) -> String {
    let mut hasher = DefaultHasher::new();
    home.hash(&mut hasher);
    format!(".home{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_made_up_home_is_an_app_of_its_own() {
        let mark = mark_of(OsStr::new("/tmp/one"));
        assert_eq!(mark, mark_of(OsStr::new("/tmp/one")));
        assert_ne!(mark, mark_of(OsStr::new("/tmp/two")));
        assert!(
            mark.chars().skip(1).all(|c| c.is_ascii_alphanumeric()),
            "{mark}"
        );
    }
}
