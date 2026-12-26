//! What the screens can ask this app for. Nothing else is allowed, see `capabilities`.
//!
//! The answers are described in `docs/app-api.md`. Every problem is an [`ApiError`], also if the
//! request itself makes no sense.

use mytopus_app::{Answer, ApiError, Code};
use mytopus_core::files;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::{Desktop, dialogs, texts, tray, window};

/// More than any recovery kit or list needs.
const LONGEST_TEXT: usize = 16 * 1024 * 1024;
/// In characters. Systems allow 255 bytes, and the person may want to add something.
const LONGEST_NAME: usize = 80;

/// Everything about the brain.
#[tauri::command]
pub async fn call(app: AppHandle, method: Option<Value>, params: Option<Value>) -> Answer<Value> {
    let method = text(method)?;
    let params = params.unwrap_or_default();
    elsewhere(app, move |app| {
        let answer = app.state::<Desktop>().mytopus.call(&method, params)?;
        if method == "settings.set" {
            window::follow_theme(app);
        }
        Ok(answer)
    })
    .await
}

/// Lets the person choose a folder. Its path, or nothing.
#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Answer<Option<String>> {
    elsewhere(app, |app| match dialogs::pick_folder(app) {
        None => Ok(None),
        Some(folder) => folder
            .into_os_string()
            .into_string()
            .map(Some)
            .map_err(|_| {
                ApiError::new(Code::Invalid, texts::FOLDER_NAME).hint(texts::OTHER_FOLDER)
            }),
    })
    .await
}

/// Lets the person save a text as a file. Whether they did.
#[tauri::command]
pub async fn save_text(app: AppHandle, name: Option<Value>, text: Option<Value>) -> Answer<bool> {
    let name = file_name(&self::text(name)?);
    let text = self::text(text)?;
    if text.len() > LONGEST_TEXT {
        return Err(ApiError::new(Code::TooLarge, texts::TOO_LONG));
    }
    elsewhere(app, move |app| {
        let Some(file) = dialogs::choose_file(app, name) else {
            return Ok(false);
        };
        files::replace(&file, text.as_bytes())
            .map(|()| true)
            .map_err(|_| {
                ApiError::new(Code::Internal, texts::NOT_SAVED).hint(texts::SAVE_ELSEWHERE)
            })
    })
    .await
}

/// Whether Mytopus starts with the computer. With `on`, change it first.
#[tauri::command]
pub async fn start_with_computer(app: AppHandle, on: Option<Value>) -> Answer<bool> {
    let on = match on {
        None | Some(Value::Null) => None,
        Some(Value::Bool(on)) => Some(on),
        Some(_) => return Err(not_understood()),
    };
    elsewhere(app, move |app| {
        let desktop = app.state::<Desktop>();
        if let Some(on) = on {
            desktop.startup.set(on)?;
            let program = on.then(|| desktop.program.clone());
            desktop.notebook.change(|notes| notes.starts = program);
        }
        let is_on = desktop.startup.is_on();
        tray::show(app, is_on);
        Ok(is_on)
    })
    .await
}

/// Runs something that can take long, so that the window goes on working. It is also a border: if
/// there is a bug behind it, the person gets a message and the app goes on.
async fn elsewhere<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&AppHandle) -> Answer<T> + Send + 'static,
) -> Answer<T> {
    let result = tauri::async_runtime::spawn_blocking(move || work(&app)).await;
    result.unwrap_or_else(|_| {
        Err(ApiError::new(Code::Internal, texts::WENT_WRONG).hint(texts::TRY_AGAIN))
    })
}

fn text(value: Option<Value>) -> Answer<String> {
    match value {
        Some(Value::String(text)) => Ok(text),
        _ => Err(not_understood()),
    }
}

fn not_understood() -> ApiError {
    ApiError::new(Code::Invalid, texts::NOT_UNDERSTOOD)
}

/// A name that every system takes. It only fills the field in the dialog, where the person can
/// change it. It never decides about the folder.
fn file_name(wish: &str) -> String {
    let is_fine = |c: char| !c.is_control() && !r#"<>:"/\|?*"#.contains(c) && !is_invisible(c);
    let name: String = wish
        .chars()
        .filter(|c| is_fine(*c))
        .take(LONGEST_NAME)
        .collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() {
        texts::SOME_FILE.into()
    } else {
        name.into()
    }
}

/// Marks that change the order of letters can hide what a name really ends with.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_normal_name() {
        for name in [
            "Mytopus recovery kit.txt",
            "Mein Schlüssel.txt",
            "مفتاح.txt",
            "鍵.txt",
        ] {
            assert_eq!(file_name(name), name);
        }
    }

    #[test]
    fn never_lets_a_name_choose_a_folder() {
        assert_eq!(file_name("../../evil.txt"), "evil.txt");
        assert_eq!(file_name(r"..\..\evil.txt"), "evil.txt");
        assert_eq!(file_name("/etc/passwd"), "etcpasswd");
        assert_eq!(file_name(r"C:\Windows\a.txt"), "CWindowsa.txt");
        assert_eq!(file_name("a.txt:hidden"), "a.txthidden");
    }

    #[test]
    fn repairs_names_that_systems_refuse() {
        assert_eq!(file_name("a\u{0}b\n\r\t.txt"), "ab.txt");
        assert_eq!(file_name("name. . "), "name");
        assert_eq!(file_name("kit\u{202E}txt.exe"), "kittxt.exe");
        for empty in ["", " ", "..", "///", "\u{0}", "\u{200B}"] {
            assert_eq!(file_name(empty), "Mytopus.txt", "{empty:?}");
        }
        assert_eq!(file_name(&"ö".repeat(5000)).chars().count(), 80);
    }

    #[test]
    fn wants_a_text() {
        assert_eq!(text(Some("a".into())), Ok("a".into()));
        for wrong in [
            None,
            Some(Value::Null),
            Some(1.into()),
            Some(vec!["a"].into()),
        ] {
            assert_eq!(text(wrong).unwrap_err().code, Code::Invalid);
        }
    }
}
