//! The `mytopus` program. Agents start it by themselves, and people can use it on computers
//! without the desktop app.

mod disconnect;
mod hook;
mod mcp;
mod page;
mod run_tool;
mod status;
mod ui;

use std::env;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use mytopus_app::{Answer, ApiError, App, Code, Places};

#[derive(Parser)]
#[command(
    name = "mytopus",
    version,
    about = "One private memory for all your AI agents",
    after_help = "Most people use the Mytopus app and never need these commands."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Open Mytopus in your web browser, for computers without the app
    Ui {
        /// Only print the address, for example to open it from another computer through SSH
        #[arg(long)]
        no_browser: bool,
    },
    /// Show whether everything works
    Status,
    /// Take back everything that Mytopus wrote into the files of your agents
    Disconnect {
        /// All agents. This is needed, so that nobody does it by accident.
        #[arg(long, required = true)]
        all: bool,
    },
    /// Used by agents: the tools of the shared memory, as an MCP server
    #[command(hide = true)]
    Mcp {
        /// Id of the agent
        #[arg(long)]
        agent: String,
        /// The folder the agent works in, if it is not the current one
        #[arg(long)]
        folder: Option<PathBuf>,
    },
    /// Used by agents: a note for the start of a chat
    #[command(hide = true)]
    Hook { agent: String, event: Event },
    /// Used by agents: a tool that needs a login from the keychain of this computer
    #[command(hide = true)]
    RunTool {
        /// Id of the agent
        #[arg(long)]
        agent: String,
        name: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Event {
    SessionStart,
}

fn app() -> Answer<App> {
    let program = env::current_exe().ok();
    let places = program.and_then(Places::of_this_computer);
    let places = places.ok_or_else(|| {
        ApiError::new(Code::Internal, "Mytopus can't find your personal folder.")
            .hint("Set MYTOPUS_USER_HOME to its full path.")
    })?;
    Ok(App::new(places))
}

fn run(command: Command) -> Answer<ExitCode> {
    match command {
        Command::Ui { no_browser } => ui::run(app()?, !no_browser),
        Command::Status => status::run(&app()?),
        Command::Disconnect { all: _ } => disconnect::all(&app()?),
        Command::Mcp { agent, folder } => mcp::run(&app()?, &agent, folder),
        Command::Hook {
            agent,
            event: Event::SessionStart,
        } => Ok(hook::session_start(&agent)),
        Command::RunTool { agent, name } => run_tool::run(&app()?, &agent, &name),
    }
}

fn main() -> ExitCode {
    // Some older agents leave out the arguments of a program that they start by themselves. That
    // must not disturb them. A person in front of a terminal gets the help instead.
    let is_seen = io::stdin().is_terminal() || io::stdout().is_terminal();
    if env::args_os().len() < 2 && !is_seen {
        return ExitCode::SUCCESS;
    }
    match run(Cli::parse().command) {
        Ok(code) => code,
        Err(problem) => {
            eprintln!("{}", status::for_terminal(&problem.message));
            if let Some(hint) = problem.hint {
                eprintln!("{}", status::for_terminal(&hint));
            }
            ExitCode::FAILURE
        }
    }
}
