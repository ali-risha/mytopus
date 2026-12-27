//! The Claude app for the desktop. It takes tool connections from a file, and nothing else.
//! Documentation: <https://modelcontextprotocol.io/docs/develop/connect-local-servers>.

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::tools::{Listing, Tools, Which};
use crate::{Machine, Os};

const FILE: &str = "claude_desktop_config.json";

pub(super) static AGENT: Agent = Agent {
    id: "claude-desktop",
    name: "Claude app",
    folder: |machine| machine.app_config().join("Claude"),
    signs: |machine| store_folder(machine).into_iter().collect(),
    tools: Some(Tools {
        files: |machine, folder| {
            let folders = [Some(folder.to_owned()), store_folder(machine)];
            let folders = folders.into_iter().flatten();
            folders.map(|folder| folder.join(FILE)).collect()
        },
        which: Which::All,
        format: Format::Json,
        listing: Listing::Section("mcpServers"),
        local: |tool| json!({"command": tool.command, "args": tool.args, "env": tool.env}),
        // The file only takes programs. A tool on the web goes through ours.
        web: None,
        reserved: &[],
        longest_name: 40,
    }),
    notes: &[
        "After connecting, close the Claude app completely and open it again.",
        "The Claude app keeps your instructions and skills to itself, so Mytopus can't add yours \
         there. Claude can look them up with the Mytopus tools.",
        "The Claude app asks you before it uses a Mytopus tool for the first time. Choose \"Always \
         allow\" if you don't want to be asked about it again.",
    ],
    ..Agent::EMPTY
};

/// Installed from the Microsoft Store, the app has a folder of its own that Windows shows to the
/// app under the usual name.
fn store_folder(machine: &Machine) -> Option<std::path::PathBuf> {
    let package = "Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude";
    (machine.os == Os::Windows).then(|| machine.app_data().join(package))
}
