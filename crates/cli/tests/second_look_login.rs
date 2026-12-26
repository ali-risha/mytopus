//! A second look at the logins of tools on the web. Each test says what should be true, and shows a
//! problem as long as it fails.

mod common;
#[allow(dead_code)]
#[path = "../src/run_tool/web/pretend.rs"]
mod pretend;

use common::{AGENT, Computer, Running, ask, call, stateless};
use pretend::Pretend;
use serde_json::json;

/// An invented login, put together here so that no scanner mistakes it for a real one.
fn login() -> String {
    "s3".repeat(12)
}

/// Whether the agent reads the login when a server answers with this status and an error that
/// repeats it.
fn agent_reads_the_login(status: u16) -> bool {
    let pc = Computer::ready();
    let web = Pretend::new(move |request, reply| {
        let why = format!(
            "This login is not valid: {}",
            request.header("authorization")
        );
        let error = json!({"code": -32600, "message": why});
        let id = &request.message()["id"];
        let answer = json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string();
        reply.send(status, &[("Content-Type", "application/json")], &answer);
    });
    let headers = json!({"Authorization": "Bearer ${secret:web/Authorization}"});
    let tool = json!({"type": "http", "url": web.url, "headers": headers});
    pc.save("tool", "web", &tool.to_string());
    let secret = json!({"name": "web/Authorization", "value": login()});
    ask(&pc.app(), "secrets.set", secret);

    let mut tool = Running::new(pc.program(&["run-tool", "--agent", AGENT, "web"]));
    let answer = tool.ask(&stateless(call(1, "find", json!({}))));
    assert!(answer["error"]["message"].is_string(), "{status}: {answer}");
    let seen = web.seen();
    let mut logins = seen.iter().map(|request| request.header("authorization"));
    assert!(
        logins.any(|found| found.contains(&login())),
        "{status}: the server has not seen the login, so this shows nothing: {answer}"
    );
    answer.to_string().contains(&login())
}

/// Some servers repeat a login that they don't accept, so that people find their mistake. What the
/// agent gets is in its chat, and from there it goes to the company that runs its model.
#[test]
fn an_error_of_the_server_does_not_repeat_the_login() {
    let mut told = vec![200, 400, 401, 403, 500];
    told.retain(|status| agent_reads_the_login(*status));
    assert!(
        told.is_empty(),
        "the agent has read the login after an answer with one of these numbers: {told:?}"
    );
}
