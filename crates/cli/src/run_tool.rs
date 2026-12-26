//! Starts a tool with the logins from the keychain of this computer. So a login never has to be in
//! a file of an agent.

mod events;
mod headers;
mod http;
mod logins;
mod program;
mod web;

use std::process::ExitCode;

use mytopus_agents::connectors::secrets::Ready;
use mytopus_app::{Answer, App};

pub fn run(app: &App, agent: &str, name: &str) -> Answer<ExitCode> {
    match app.ready_tool(agent, name)? {
        Ready::Program { command, args, env } => program::run(name, &command, &args, &env),
        Ready::Web {
            url,
            headers,
            logins,
        } => web::run(name, &url, &headers, &logins),
    }
}
