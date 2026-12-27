# Add an agent

Mytopus describes every agent in one small table: where it keeps its files, how they are written, and how much text it
can take. The careful work is the same for all agents and already done: changing only our own part, checking the result,
undoing it. So a new agent is mostly looking things up, and then about 60 lines.

## Without programming

- **Use your agent now.** In the app, open *Agents* and go to *Use another agent*. You get a short text to copy into the
  settings of your agent, where its tools are listed. After that, the agent can use your brain.
- **Does your agent read the folder `.agents` in your home folder?** Then also connect *Other agents* in the app. It
  puts your instructions and skills there. It is offered as soon as this folder exists.
- **Does it keep everything in one folder?** *Use another agent* also takes this folder. Mytopus then looks for skills,
  instructions, memories and commands in it and in all folders below, and can put your instructions and skills there.
- **Get it into the list.** Open an issue with the name of the agent and the address of its documentation. That is all
  we need. Please never send us the settings files of your agent, because there can be passwords in them.

The rest of this page is for people who write the code.

## 1. Look it up

Only the official documentation counts, or the agent's own published source code. Forum posts don't, and neither does
what you see on your own computer, because other versions and systems may do it differently.

**If the documentation does not say something clearly, leave that part out** and tell the person in a note. A missing
feature is better than an entry that keeps the agent from starting.

| Find out | Goes into |
|---|---|
| In which folder does the agent keep its settings? Can a variable move it? | `folder` |
| Which other files or folders show that it is installed? | `signs` |
| Which file with the person's own instructions does it read in every chat, and how much of it? | `text`, `limits` |
| Where are its tool connections (MCP servers), and what does an entry look like? | `tools` |
| Can it run a program when a chat starts, and read what the program prints? | `hook` |
| Does it ask before it uses a tool? In which file can the person allow all tools of one connection, and only those? | `permission` |
| From which folders does it take skills (folders with a `SKILL.md`)? Where are those of plugins and of the account? | `skills` |
| Which other files can the person write for it: rules, commands, helpers, colours? | `rules`, `extras` |
| Which of these files are ready-made commands, so texts that the person starts by their name? | `commands` |
| Does it remember things on its own, in files that can be read? | `memories` |
| What does it read in the folder of a project? | `project` |
| What does the person have to do after connecting? | `notes` |

## 2. Write the table

Make a file in `crates/agents/src/connectors/agents/`. This is a made-up agent that has nearly everything:

```rust
//! Otter. Documentation: <https://otter.example/docs>, pages `tools`, `hooks` and `skills`.

use serde_json::json;

use super::super::agent::Agent;
use super::super::edit::Format;
use super::super::hooks::{Hook, Runner};
use super::super::permission::{Entry, Permission};
use super::super::project::Project;
use super::super::skills::{Folder, Skills, Whose};
use super::super::text::Text;
use super::super::tools::{Listing, Tools, Which};
use crate::Limits;

pub(super) static AGENT: Agent = Agent {
    id: "otter",
    name: "Otter",
    folder: |machine| machine.dir("OTTER_HOME", ".otter"),
    limits: Limits {
        bytes: 8_000,
        lines: 120,
    },
    text: Some(Text {
        files: &["OTTER.md"],
        largest: 32 * 1024,
        ..Text::SIMPLE
    }),
    tools: Some(Tools {
        files: |_, folder| vec![folder.join("tools.json")],
        which: Which::One,
        format: Format::Json,
        listing: Listing::Section("mcpServers"),
        local: |tool| json!({"command": tool.command, "args": tool.args, "env": tool.env}),
        web: Some(|tool| json!({"url": tool.url, "headers": tool.headers})),
        reserved: &[],
        longest_name: 40,
    }),
    hook: Some(Hook {
        file: "hooks.json",
        format: Format::Json,
        list: &["hooks", "chatStart"],
        grouped: false,
        version: None,
        runner: Runner::Program,
        entry: |start| json!({"command": start.program, "args": start.args}),
        output: |text| json!({"context": text}),
    }),
    permission: Some(Permission {
        file: |_, folder| Some(folder.join("settings.json")),
        format: Format::Json,
        place: &["permissions", "allow"],
        entry: Entry::Item(|name| format!("{name}/*")),
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        also: &["skills"],
        added: &[("plugins/*", Whose::Plugin)],
        ..Skills::SIMPLE
    }),
    extras: &["commands/**/*.md", "colors/*.json"],
    commands: &["commands/**/*.md"],
    project: Project {
        instructions: &["AGENTS.md"],
        rules: &[".otter/rules/**/*.md"],
        skills: &[".otter/skills", ".agents/skills"],
        commands: &[".otter/commands/**/*.md"],
    },
    notes: &["Otter reads its settings only when it starts. Close it and open it again."],
    ..Agent::EMPTY
};
```

The first lines name the pages that confirm what is in the table. Whatever you leave out comes from `Agent::EMPTY`.

Then add the agent to `agents/mod.rs` next to it: a `mod` line, and an entry in `ALL`, which has the order that people
see in the app. The number in the type of `ALL` goes up by one.

## 3. The parts one by one

**`id`** has only small letters and `-`. It never changes, because connections are remembered under it. If Mytopus can
also read the old chats of the agent (`crates/agents/src/chats`), it is the same id there.

**`folder` and `signs`** get the computer as `machine`. Never ask the system directly, so that tests can use a made-up
computer. `machine.dir("OTTER_HOME", ".otter")` is the folder in the variable, or else the one in the home folder. If
another program also keeps something in this folder, its names go into `of_others`, as in `grok.rs`.

**`text`**: our part goes to the end of the first of the `files` that has something in it. If there is none, the last
one is made. The agent does not read further than `largest`, so Mytopus leaves its part out before the file gets longer
than that. `limits` says how long our part can be: at most half of `largest`, because the person's own text needs room,
too. If the agent reads all files of a folder, our part gets a file of its own there, as in `grok.rs`. For special
cases, see `hermes.rs` (`never_new`), `opencode.rs` (`instead`) and `antigravity.rs` (`others`).

**`tools`**: `local` describes a program on this computer, and `web` an address on the web, both in the agent's own
words. An empty part such as `"env": {}` is left out by itself. If the agent can't open addresses, `web` is `None`, and
Mytopus does that for it. `Format::Json` is for agents that accept nothing but plain JSON, and `Format::Jsonc` for those
that also allow comments. Take 40 for `longest_name` unless the documentation says less.

**`hook`** is the start note: it tells the agent about open tasks when a chat starts. `list` is the way to the list in
the file. `runner` is what the agent starts programs with on Windows (on Mac and Linux, it is always `sh`). Use
`Runner::Program` if the agent can do it without a shell, because then no space or sign in the name of a folder does any
harm. `entry` can use `start.program` and `start.args`, or `start.line`, which is both in one line with the right quotes
for the shell. `output` is what Mytopus has to print so that the agent reads the text. The file can be the same as the
one for the tools. Only TOML does not work here yet: in such a file, Mytopus can add to a list in brackets, but not to
one of tables such as `[[hooks]]`.

**`permission`** lets the agent use Mytopus without asking, if the person ticks that. `place` is the way to it in the
file. `Entry::Item` is for a list of all that is allowed, and gets the name of our connection. `Entry::Value` is for a
single value in the settings of our own connection, as in `codex.rs`. If only one of several programs reads the file,
`file` is `None` as long as this program is not there, as in `antigravity.rs`. **The entry must not allow anything but
the tools of Mytopus.** Leave this part out if the file would replace a list that the person has in the app, or if the
agent does not ask anyway. If the person can allow it in the agent themselves, say how in `notes`.

**`skills`**: take `Folder::Shared` if the agent reads `~/.agents/skills`, so that all agents use the same copy.
Otherwise it is `Folder::Own` with a folder of the agent. `also` names every other folder that the agent reads, so that
nobody gets a skill twice. In its own folders, Mytopus finds skills at any depth.

**`added`** in `skills` are more folders with skills, as patterns, and whose they are: `Whose::Plugin` if each of the
folders is a plugin with this name, `Whose::Account` if they come with the account at the maker, and `Whose::Person` for
the person's own. The person decides about them separately, and the agent never gets a second copy. If a pattern is not
enough, for example because old versions of plugins stay on the disk, write a function for `more`, as in
`claude_code.rs`. Skills that came with the agent itself must not be found: leave their folder out, or name their list
in `list_of_built_in`. Folders with names such as `cache`, `logs` or `sessions` are never opened during the search
(`is_storage` in `folders.rs` has all of them).

**`rules` and `extras`** are patterns. `*` is any part of one name, and `**` any number of folders. `rules` are files
with instructions. Those that always count can come into the brain as instructions, and those for only some files stay
files of this agent. `extras` are files that only this agent understands, such as commands or key bindings. Mytopus may
bring both to another computer. **So never add a file that runs by itself, gives permissions, can hold logins, or that
one of the other parts changes.** Somebody could use it to get into the person's other computers.

**`commands`** are those of the `extras` that are ready-made commands in Markdown. Other agents get them as skills. The
name comes from the part of the path that the pattern leaves open: `commands/team/deploy.md` becomes `team-deploy`.

**`project`** says what the agent reads in the folder of a project. Mytopus only looks at these places and never
searches the rest of the project. `skills` are folders, all others are patterns. Leave out files that are meant for one
person alone, such as `CLAUDE.local.md`. Start from `..Project::NOTHING` if the agent does not have all four.

**`memories`** is a function that reads what the agent has remembered. `codex.rs` is a short example. `sections` makes
one note of each heading in a Markdown file, and `remembered` reads files with one memory each.

**`notes`** are for the person, so write one or two plain sentences: what to do after connecting, or what does not work
with this agent. No technical words. A test looks for the usual ones.

## 4. What Mytopus writes into the agent's files

You get these commands ready to use. Never change the order of their parts:

| Command | What it is for |
|---|---|
| `mytopus mcp --agent <agent id>` | The connection to the brain. It is called `mytopus` in every agent. |
| `mytopus run-tool --agent <agent id> <tool name>` | A tool that needs a login, or that the agent can't open. Mytopus adds the login when the tool starts, so it is never in a file of the agent. |
| `mytopus hook <agent id> session-start` | The start note. |

Mytopus also has to recognize entries, its own and those of the person. If your agent uses other keys than these, add
them:

| Where | Keys it knows |
|---|---|
| `command_of` in `tools.rs` | `command` (a text, or a list with the arguments in it), `args` |
| `read_tool` in `logins.rs` | the same, and `env`, `environment`, `url`, `serverUrl`, `headers`, `http_headers`, `env_http_headers`, `bearer_token_env_var` |
| `starts_us` in `hooks.rs` | `command`, `commandWindows`, `bash`, `powershell`, `args` |

## 5. Test it

The tests use a made-up computer in a temporary folder. **Never use the files of an agent that you work with**, not even
to look something up, and never copy them into a test. All samples are invented. `login(1)` makes up a login while the
test runs, so that nobody takes it for a real one.

Copy the tests of an agent that is similar, for example `crates/agents/tests/connect_agents/cursor.rs`, and add your
file to `main.rs` there. It needs four tests, one for each of these functions:

| Function | What it checks |
|---|---|
| `check_agent` | Somebody already uses the agent. Only our part may change, and after disconnecting every byte is as before. It also runs with the line ends of Windows. Fill the samples with what real people have: comments, odd spaces, other languages. |
| `check_new` | Nobody has used the agent yet: which files are made, and that they are gone after disconnecting. |
| `check_refused` | Damaged files, and files in another format. They have to stay as they are. |
| `check_found` | What Mytopus finds in the agent, without its own things and without any login. |

In the expected texts, `PROGRAM` stands for the Mytopus program. The constant `PART` is our part of the file with the
instructions.

Then add the agent to the lists that go through all agents:

| File | List |
|---|---|
| `connect_agents/overview.rs` | `all_agents_are_known_by_their_id`, `installed_agents_are_seen`, `moved_folders_are_found` (if a variable can move the folder), `the_start_note_has_the_form_that_each_agent_reads` |
| `connect_agents/unasked.rs` | `CASES` (if it has a `permission`) |
| `connect_agents/skills.rs` | `every_agent_gets_them_where_it_looks_for_them` (if it has skills) |
| `connect_agents/plugins.rs` | `other_agents_have_plugins_too` (if it has plugins) |
| `connect_agents/commands.rs` | `every_agent_with_commands_offers_them` (if it has commands) |
| `connect_agents/projects.rs` | `every_agent_has_its_places` |
| `connect_start_note.rs` | `check` and `shells` (only if the agent starts programs with `cmd.exe`) |
| `crates/app/tests/real_agents.rs` | `agents` |

Run this before you send your change:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p mytopus-agents
cargo test -p mytopus-app --test real_agents
```

These tests show that Mytopus writes what you planned. They can't show that the agent understands it. If you have the
agent, try it as another user of your computer or in a virtual machine, and say in your change what you tried. If you
don't have it, say that instead.

## What you get without doing anything

- Everything outside our part stays, byte for byte: comments, order, spaces and line ends.
- A file in an unknown format is not touched, and the person reads why.
- Each file is read again after writing, and if something is wrong, everything is put back. As long as the agent is
  connected, Mytopus also keeps a copy of every file from before.
- Mytopus never writes a login that it recognizes into an agent's file. When a tool connection goes into the brain, a
  label takes the place of every login that Mytopus recognizes.
- A skill, a file or a tool connection from Mytopus that the person changes is theirs from then on. Only the text
  between our two marker lines is always replaced, and the first of these lines says so.
- Links inside of the agent's folder are never followed while writing. The folder itself may be a link.
