//! WebView2, which shows the screens on Windows, takes orders from environment variables. With one of
//! them, other programs can open a door into the page and read everything in it. That is made for
//! developers, so the finished app starts without these variables.

use std::env;
use std::ffi::OsString;
use std::process::{Command, ExitCode};

/// Starts the app again without the variables, if there are any. This one ends then.
pub fn start_again() -> Option<ExitCode> {
    let orders: Vec<OsString> = env::vars_os()
        .map(|(name, _)| name)
        .filter(is_order)
        .collect();
    if orders.is_empty() {
        return None;
    }
    let Ok(own) = env::current_exe() else {
        return Some(ExitCode::FAILURE);
    };
    let mut again = Command::new(own);
    again.args(env::args_os().skip(1));
    for order in orders {
        again.env_remove(order);
    }
    Some(match again.spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    })
}

fn is_order(name: &OsString) -> bool {
    name.to_string_lossy()
        .to_uppercase()
        .starts_with("WEBVIEW2_")
}
