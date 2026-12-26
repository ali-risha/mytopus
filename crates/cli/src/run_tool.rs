//! Starts a tool with the logins from the keychain of this computer.

use std::process::ExitCode;

use mytopus_app::{Answer, ApiError, App, Code};

pub fn run(_app: &App, _agent: &str, _name: &str) -> Answer<ExitCode> {
    Err(ApiError::new(
        Code::Internal,
        "This command does not exist yet.",
    ))
}
