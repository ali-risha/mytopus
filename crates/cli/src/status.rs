//! Whether everything works, in a few plain sentences.

use std::process::ExitCode;

use mytopus_app::{Answer, App};
use serde_json::{Value, json};

pub fn run(app: &App) -> Answer<ExitCode> {
    let state = app.call("state", json!({}))?;
    print!("{}", sentences(&state));
    let is_fine = matches!(state["phase"].as_str(), Some("new" | "ready"));
    Ok(if is_fine {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Names of files and computers can hold signs that change colours, move the cursor or turn the
/// direction of the text around. Then the terminal would show something else than what is there.
pub fn for_terminal(text: &str) -> String {
    let is_odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars()
        .map(|c| if is_odd(c) { '\u{fffd}' } else { c })
        .collect()
}

fn sentences(state: &Value) -> String {
    let text = |value: &Value| for_terminal(value.as_str().unwrap_or_default());
    let mut lines = vec![format!("Mytopus {}", text(&state["version"]))];
    match state["phase"].as_str() {
        Some("ready") => lines.push(format!(
            "This computer is “{}”.",
            text(&state["computer"]["name"])
        )),
        Some("new") => {
            lines.push("Nothing is set up here yet. Open the Mytopus app to start.".into())
        }
        _ => {}
    }
    let copy = &state["copy"];
    if copy["on"] == true {
        lines.push(format!(
            "The encrypted copy is kept here: {}.",
            text(&copy["label"])
        ));
    } else if state["phase"] == "ready" {
        lines.push("There is no encrypted copy yet. Your brain is only on this computer.".into());
    }
    let mut problems = vec![&copy["problem"]];
    problems.extend(state["notices"].as_array().into_iter().flatten());
    for problem in problems.into_iter().filter(|p| p["message"].is_string()) {
        lines.push(text(&problem["message"]));
        if let Some(hint) = problem["hint"].as_str() {
            lines.push(format!("  {}", for_terminal(hint)));
        }
    }
    match state["waiting"].as_u64() {
        None | Some(0) => {}
        Some(1) => lines.push("One thing waits for your OK in the app.".into()),
        Some(n) => lines.push(format!("{n} things wait for your OK in the app.")),
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_in_plain_words() {
        let state = json!({
            "version": "0.1.0", "phase": "ready", "computer": {"id": "x", "name": "Laptop"}, "waiting": 2,
            "copy": {"on": true, "label": "OneDrive", "problem": {"code": "offline", "message": "No internet.", "hint": "Wait."}},
            "notices": [{"id": "a", "level": "info", "message": "Something else.", "hint": null}],
        });
        let expected = "Mytopus 0.1.0\nThis computer is “Laptop”.\nThe encrypted copy is kept here: OneDrive.\n\
                        No internet.\n  Wait.\nSomething else.\n2 things wait for your OK in the app.\n";
        assert_eq!(sentences(&state), expected);
        // A computer with a strange name can't take over the terminal.
        let odd = json!({"version": "0.1.0", "phase": "ready", "computer": {"name": "A\u{1b}[2J\u{202e}\nB"}});
        let line = sentences(&odd).lines().nth(1).unwrap().to_owned();
        assert_eq!(line, "This computer is “A\u{fffd}[2J\u{fffd}\u{fffd}B”.");
        let new = json!({"version": "0.1.0", "phase": "new", "copy": {"on": false}, "notices": [], "waiting": 0});
        assert_eq!(sentences(&new).lines().count(), 2);
    }
}
