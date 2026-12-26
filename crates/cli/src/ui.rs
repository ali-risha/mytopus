//! The screens of the app as a web page, only for this computer.

use std::process::ExitCode;

use mytopus_app::{Answer, ApiError, App, Code};

pub fn run(_app: App, _open_browser: bool) -> Answer<ExitCode> {
    Err(ApiError::new(
        Code::Internal,
        "This command does not exist yet.",
    ))
}
