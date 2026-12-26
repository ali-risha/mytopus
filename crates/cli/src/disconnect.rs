//! Give all agents their files back. The uninstaller uses it too.

use std::process::ExitCode;

use mytopus_app::{Answer, App};

pub fn all(app: &App) -> Answer<ExitCode> {
    let problems = app.disconnect_all()?;
    if problems.is_empty() {
        println!("Mytopus is no longer in the files of your agents. Your brain is still there.");
        return Ok(ExitCode::SUCCESS);
    }
    for (agent, problem) in &problems {
        eprintln!("{agent}: {}", problem.message);
        if let Some(hint) = &problem.hint {
            eprintln!("  {hint}");
        }
    }
    Ok(ExitCode::FAILURE)
}
