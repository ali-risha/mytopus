//! The tools of the shared memory, as an MCP server on standard input and output.

use std::path::PathBuf;
use std::process::ExitCode;

use mytopus_app::{Answer, ApiError, App, Code};

pub fn run(_app: &App, _agent: &str, _folder: Option<PathBuf>) -> Answer<ExitCode> {
    Err(ApiError::new(
        Code::Internal,
        "This command does not exist yet.",
    ))
}
