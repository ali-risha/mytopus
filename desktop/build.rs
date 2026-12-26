//! Puts the screens, the icon and the list of what the window may ask for into the program.

use tauri_build::{AppManifest, Attributes};

/// Only what `capabilities` allows by name can be asked for.
const COMMANDS: &[&str] = &["call", "pick_folder", "save_text", "start_with_computer"];

fn main() {
    let attributes = Attributes::new().app_manifest(AppManifest::new().commands(COMMANDS));
    if let Err(problem) = tauri_build::try_build(attributes) {
        println!("cargo::error={problem:#}");
    }
}
