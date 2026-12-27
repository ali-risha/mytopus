//! What happens when the person closes the window or quits.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewWindow};

use crate::{Desktop, dialogs, texts, tray, window};

/// How long the screens may take to say whether something is not saved. A page that hangs must not
/// keep the window open for ever.
const PATIENCE: Duration = Duration::from_secs(3);

/// The screens say no to this event if the person wrote something that is not saved yet. That is
/// how pages in a browser do it too.
const MAY_LEAVE: &str = "window.dispatchEvent(new Event('beforeunload', { cancelable: true }))";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    End,
    Stay,
    /// Stay, and explain it. A person would not expect that a closed app still runs.
    StayAndTell,
}

/// Without the icon, nobody could reach an app that has no window.
fn after_closing(has_icon: bool, was_told: bool) -> After {
    match (has_icon, was_told) {
        (false, _) => After::End,
        (true, true) => After::Stay,
        (true, false) => After::StayAndTell,
    }
}

/// The person closed the window.
pub fn close(app: &AppHandle) {
    leave(app, |app, desktop| {
        // The setting may have been changed outside of the app.
        let has_icon = tray::show(app, desktop.startup.is_on());
        let after = after_closing(has_icon, desktop.notebook.read().told_that_it_stays);
        if after == After::End {
            end(app);
            return;
        }
        if after == After::StayAndTell {
            dialogs::tell(app, texts::STAYS, texts::STAYS_WHY);
            desktop
                .notebook
                .change(|notes| notes.told_that_it_stays = true);
        }
        window::close(app);
    });
}

/// The person wants the app to end.
pub fn quit(app: &AppHandle) {
    leave(app, |app, _| end(app));
}

/// The window goes first. If WebView2 only notices that the app is gone, it sometimes hangs for a
/// while, and then the next start has to wait for it.
fn end(app: &AppHandle) {
    window::close(app);
    app.exit(0);
}

/// Goes on with `then`, unless there is something unsaved that the person wants to keep.
fn leave(app: &AppHandle, then: impl FnOnce(&AppHandle, &Desktop) + Send + 'static) {
    let app = app.clone();
    // This waits for the page and for the person. Meanwhile the window has to work.
    thread::spawn(move || {
        let desktop = app.state::<Desktop>();
        if desktop.is_closing.swap(true, Ordering::SeqCst) {
            // The question is open already.
            return;
        }
        if may_leave(&app) {
            window::remember(&app);
            then(&app, &desktop);
        }
        desktop.is_closing.store(false, Ordering::SeqCst);
    });
}

fn may_leave(app: &AppHandle) -> bool {
    let window = app.get_webview_window(window::MAIN);
    let Some(window) = window.filter(has_unsaved) else {
        return true;
    };
    // Somebody who quits with the icon may not see the window.
    window::bring_to_front(&window);
    dialogs::ask(
        app,
        texts::THROW_AWAY,
        texts::THROW_AWAY_WHY,
        texts::THROW_AWAY_YES,
        texts::THROW_AWAY_NO,
    )
}

fn has_unsaved(window: &WebviewWindow) -> bool {
    let (send, answer) = mpsc::channel();
    let asked = window.eval_with_callback(MAY_LEAVE, move |answer| {
        let _ = send.send(answer);
    });
    asked.is_ok()
        && answer
            .recv_timeout(PATIENCE)
            .is_ok_and(|answer| answer == "false")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_unless_it_starts_with_the_computer() {
        assert_eq!(after_closing(false, false), After::End);
        assert_eq!(after_closing(false, true), After::End);
    }

    #[test]
    fn stays_and_explains_it_once() {
        assert_eq!(after_closing(true, false), After::StayAndTell);
        assert_eq!(after_closing(true, true), After::Stay);
    }
}
