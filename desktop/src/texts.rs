//! Everything that the app itself says. The screens have their own texts in `ui/app`.
//!
//! For another language, this is the only file of the app to translate.

pub const APP: &str = "Mytopus";

pub const OPEN: &str = "Open Mytopus";
pub const QUIT: &str = "Quit Mytopus";

/// The same words as in the screens, for the same question.
pub const THROW_AWAY: &str = "Throw away what you wrote?";
pub const THROW_AWAY_WHY: &str = "It is not saved yet.";
pub const THROW_AWAY_YES: &str = "Throw it away";
pub const THROW_AWAY_NO: &str = "Keep writing";

pub const STAYS: &str = "Mytopus keeps working";
#[cfg(windows)]
pub const STAYS_WHY: &str = "Mytopus starts with your computer. So it also stays on when you close \
    its window, and your memory stays up to date.\n\nYou find its small icon next to the clock, \
    maybe behind the little arrow. Click it to open Mytopus again. Click it with the right mouse \
    button to quit.";
#[cfg(target_os = "macos")]
pub const STAYS_WHY: &str = "Mytopus starts with your computer. So it also stays on when you close \
    its window, and your memory stays up to date.\n\nYou find its small icon in the bar at the top \
    of the screen. Click it to open Mytopus again, or to quit.";
#[cfg(not(any(windows, target_os = "macos")))]
pub const STAYS_WHY: &str = "Mytopus starts with your computer. So it also stays on when you close \
    its window, and your memory stays up to date.\n\nYou find its small icon in the bar of your \
    desktop. Click it to open Mytopus again, or to quit. If you see no icon there, start Mytopus \
    once more to get its window back.";
pub const FINE: &str = "All right";

pub const NO_HOME: &str = "Mytopus can't find your personal folder on this computer, so it can't \
    keep your memory anywhere.";
pub const NO_WINDOW: &str = "Mytopus can't show its window. Please restart your computer and try \
    again. If that does not help, install Mytopus again. Your memory stays as it is.";

pub const CHOOSE_FOLDER: &str = "Choose a folder";
pub const SAVE: &str = "Save";
pub const TEXT_FILE: &str = "Text";
/// Used if a text comes without a name.
pub const SOME_FILE: &str = "Mytopus.txt";

pub const NOT_UNDERSTOOD: &str = "Mytopus did not understand this request.";
pub const WENT_WRONG: &str = "Something went wrong in Mytopus.";
pub const TRY_AGAIN: &str = "Try it once more. If that does not help, restart Mytopus.";
pub const TOO_LONG: &str = "This text is too long to save it.";
pub const NOT_SAVED: &str = "The file could not be saved there.";
pub const SAVE_ELSEWHERE: &str = "Choose another folder and try again.";
pub const FOLDER_NAME: &str = "Mytopus can't use a folder with this name.";
pub const OTHER_FOLDER: &str = "Please choose another folder.";
pub const START_FAILED: &str = "Your computer did not let Mytopus change this.";
