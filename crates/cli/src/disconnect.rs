//! Give all agents their files back. The uninstaller uses it too.

use std::process::ExitCode;

use mytopus_app::{Answer, ApiError, App, Code};

use crate::status::for_terminal;
use crate::ui::is_agent;

pub fn all(app: &App) -> Answer<ExitCode> {
    // The uninstaller has no terminal, so a missing one does not mean that nobody wants this.
    if is_agent(|name| std::env::var_os(name).is_some()) {
        let message = "Please do this yourself, in the Mytopus app or in a terminal window.";
        return Err(ApiError::new(Code::NotAllowed, message)
            .hint("Agents can't do that for you, because it changes what they know."));
    }
    let problems = app.disconnect_all()?;
    if problems.is_empty() {
        println!("Mytopus is no longer in the files of your agents. Your brain is still there.");
        return Ok(ExitCode::SUCCESS);
    }
    for (agent, problem) in &problems {
        eprintln!(
            "{}: {}",
            for_terminal(agent),
            for_terminal(&problem.message)
        );
        if let Some(hint) = &problem.hint {
            eprintln!("  {}", for_terminal(hint));
        }
    }
    Ok(ExitCode::FAILURE)
}
