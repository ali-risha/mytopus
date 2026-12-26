//! Questions and messages in windows of the system. The functions here wait for the person, so
//! never call them in the main thread.

use std::path::PathBuf;
use std::sync::mpsc;

use rfd::{
    AsyncFileDialog, AsyncMessageDialog, MessageButtons, MessageDialog, MessageDialogResult,
    MessageLevel,
};
use tauri::{AppHandle, Manager};

use crate::texts;
use crate::window::MAIN;

/// Asks something that can be answered with yes or no. Closing the question means no.
pub fn ask(app: &AppHandle, question: &str, why: &str, yes: &str, no: &str) -> bool {
    let buttons = MessageButtons::OkCancelCustom(yes.into(), no.into());
    let dialog = message(MessageLevel::Warning, question, why, buttons);
    match wait_for(app, move |app| over_window(app, dialog).show()) {
        Some(MessageDialogResult::Ok | MessageDialogResult::Yes) => true,
        Some(MessageDialogResult::Custom(answer)) => answer == yes,
        _ => false,
    }
}

pub fn tell(app: &AppHandle, title: &str, text: &str) {
    let buttons = MessageButtons::OkCustom(texts::FINE.into());
    let dialog = message(MessageLevel::Info, title, text, buttons);
    let _ = wait_for(app, move |app| over_window(app, dialog).show());
}

/// Says that the app can't start. For the time before there is an app.
pub fn give_up(why: &str) {
    MessageDialog::new()
        .set_level(MessageLevel::Error)
        .set_title(texts::APP)
        .set_description(why)
        .show();
}

pub fn pick_folder(app: &AppHandle) -> Option<PathBuf> {
    let picked = wait_for(app, |app| {
        let dialog = AsyncFileDialog::new().set_title(texts::CHOOSE_FOLDER);
        match app.get_webview_window(MAIN) {
            Some(window) => dialog.set_parent(&window),
            None => dialog,
        }
        .pick_folder()
    });
    picked.flatten().map(|folder| folder.path().into())
}

/// Lets the person choose where to save a file with this name.
pub fn choose_file(app: &AppHandle, name: String) -> Option<PathBuf> {
    let ending = name
        .rsplit_once('.')
        .map_or("txt", |(_, ending)| ending)
        .to_owned();
    let chosen = wait_for(app, move |app| {
        let dialog = AsyncFileDialog::new()
            .set_title(texts::SAVE)
            .add_filter(texts::TEXT_FILE, &[ending])
            .set_file_name(name);
        match app.get_webview_window(MAIN) {
            Some(window) => dialog.set_parent(&window),
            None => dialog,
        }
        .save_file()
    });
    chosen.flatten().map(|file| file.path().into())
}

fn message(
    level: MessageLevel,
    title: &str,
    text: &str,
    buttons: MessageButtons,
) -> AsyncMessageDialog {
    AsyncMessageDialog::new()
        .set_level(level)
        .set_title(title)
        .set_description(text)
        .set_buttons(buttons)
}

fn over_window(app: &AppHandle, dialog: AsyncMessageDialog) -> AsyncMessageDialog {
    match app.get_webview_window(MAIN) {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}

/// Some systems only show a dialog if it begins in the main thread. The answer comes here.
fn wait_for<F>(
    app: &AppHandle,
    begin: impl FnOnce(&AppHandle) -> F + Send + 'static,
) -> Option<F::Output>
where
    F: Future + Send + 'static,
{
    let (send, begun) = mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = send.send(begin(&handle));
    })
    .ok()?;
    let dialog = begun.recv().ok()?;
    Some(tauri::async_runtime::block_on(dialog))
}
