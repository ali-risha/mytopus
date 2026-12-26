# How Mytopus works

This is the design that the code follows. If the code and this page disagree, that is a bug in one of them.

## What it is for

People use several AI coding agents. Each one keeps its own memory, skills, instructions and chats, in its own
format, on one computer. Mytopus gives a person one private store (the *brain*) that all their agents share:

- switch from one agent to another without explaining everything again,
- let several agents work at the same time, also on parts of the same task,
- see, undo or erase anything an agent saved,
- keep all of it on several computers, on storage the person chose, encrypted before it leaves the computer.

Mytopus never calls an AI model, never sends usage data, and makes no network connection except to the storage
the person set up.

## Made for everyone

Mytopus is for people who never open a terminal, and also for people who live in one. These are rules, not wishes:

1. **The app comes first.** Everything a person needs can be done in the Mytopus app with buttons: set-up, connecting
   agents, reading and changing memory, approving, undoing, erasing, adding a computer, recovery. A feature that
   exists only as a command is not finished. The commands are an extra.
2. **A normal installer** for Windows, Mac and Linux. No administrator rights where the system allows that, and
   nothing else to install first.
3. **A guided set-up** in a few short steps with safe choices already selected. It finds the person's agents and
   cloud drive folders by itself.
4. **Plain words.** The app never says vault, repository, MCP, hook, token, epoch or merge conflict. The table below
   has the plain word for each.
5. **Helpful problems.** Every message says what happened, whether anything was lost, and what to do next, with a
   button for it where possible.
6. **No traps.** Everything can be undone except erasing for good, and that is said before it happens.
7. **For all abilities and languages.** Keyboard, screen readers, large text, dark mode and right-to-left layout work.
   All texts of the app are in one file, so that it can be translated.
8. **Quiet afterwards.** After set-up, saving, copying between computers and updating the agents happen by themselves.

| In the code and for developers | In the app |
|---|---|
| vault, store | your brain |
| space | area |
| remote, backend | where your copy is kept |
| sync | keep up to date |
| MCP server entry | connection to a tool |
| pending version | waiting for your OK |
| conflict | two different versions |
| recovery key | recovery kit |
| device | computer |

## Words used here

| Word | Meaning |
|---|---|
| Brain | Everything one person stored. Also called the vault in the code. |
| Item | One fact, instruction, skill, tool connection, task, handoff note, agent file or space. |
| Space | A separate part of the brain: `personal`, `work`, `projects/<name>`, or any name the person picks. |
| Device | One computer with its own keys. |
| Change | One signed record in the log (an *op* in the code). |
| Pack | One encrypted file in the storage that carries changes. |
| Connector | The part that knows one agent's files. |

## The parts

```
 agents            connectors            core                          storage
+-------------+   +------------+   +-------------------------+   +------------------+
| Claude Code |<->| native     |   | signed change log       |   | folder / cloud   |
| Codex       |   | files      |<->| merge, spaces, approval |<->| drive folder     |
| Antigravity |   +------------+   | readable brain folder   |   | WebDAV           |
| Hermes      |   | MCP server |   | git history             |   | S3-compatible    |
| dsh, ...    |<->| hooks      |   | encrypted chats, sync   |   | SFTP             |
+-------------+   +------------+   +-------------------------+   +------------------+
```

| Crate | Contains |
|---|---|
| `crates/core` | keys, log, merge, local store, brain folder, git history, chats, sync, pairing. No network code. |
| `crates/storage` | the storage backends |
| `crates/agents` | one connector per agent, file editors, chat readers |
| `crates/app` | everything a person or an agent can do, as one library. The commands, the MCP server and the app all call it, so they behave the same. |
| `crates/cli` | the `mytopus` program: commands, MCP server, hooks |
| `ui` | the screens of the app: plain HTML, CSS and JavaScript, no framework, nothing loaded from the internet |
| `desktop` | the Mytopus app: a window and a tray icon around `ui`, made with Tauri, and the installers. A separate workspace, so its many libraries stay out of the program that agents start. |

There is no service that must always run. Each process works on the same local store and takes a file lock while it
writes. Agents start `mytopus mcp` themselves, and that process also syncs in the background while the agent is open.
The app does the same while it is open.

## Files on the computer

`~/Mytopus` is the brain folder. It is readable without Mytopus: Markdown files, normal skill folders, JSON.

```
~/Mytopus/
  START-HERE.md
  personal/facts/<title>.md
  personal/instructions/<title>.md
  personal/skills/<name>/SKILL.md
  personal/tools/<name>.json
  work/...
  projects/<name>/facts/... tasks/... handoffs/...
```

A person can edit these files with any editor. Mytopus notices the edit the next time it runs and records it as a
change made by the person. If most files vanish at once (for example an unplugged drive), it stops and asks
instead of recording deletions.

`~/.mytopus` holds the machine's side. `MYTOPUS_HOME` and `MYTOPUS_BRAIN` override both places.

```
~/.mytopus/
  config.json            settings of this device, no secrets
  lock                   lock file shared by all mytopus processes
  vault/genesis.json     first signed record, its hash is the vault id
  vault/ops/<device>.jsonl
  vault/blobs/ab/cdef... contents, each with its own random salt
  vault/keys/            wrapped vault keys
  vault/chats/*.age      chats, always encrypted
  vault/remote.json      which storage files were already handled
  checkout.json          what was last written to the brain folder
  history.git/           normal git repository, open it with any git program
  connections/<agent>.json, backups/<agent>/...
```

## The change log

Every change is one line of JSON: `{"op": "<payload>", "sig": "<Ed25519 signature>"}`. The payload is kept as the
exact text that was signed, so nothing depends on how JSON is formatted. The signature covers
`"mytopus/op/v1" 0x00 <vault id> 0x00 <payload>`, so a change cannot be moved into another vault.

A payload has: format version, device id, sequence number (1, 2, 3... per device), hash of the device's previous
change, the highest sequence number seen from every other device, the time, and one action:

| Action | Meaning |
|---|---|
| `put` | new version of an item: item id, kind, parent versions, hash of the content, whether the person approved it |
| `delete` | item removed, can be undone |
| `forget` | item or chat erased for good |
| `approve`, `reject` | the person's decision about a waiting version |
| `device-add`, `device-remove` | who belongs to the vault |
| `epoch` | a new vault key is in use |

**Contents are kept apart from the log.** A change only holds the SHA-256 of its content. Each stored content
starts with 32 random bytes, so the hash says nothing about it. "Forget" deletes the content on every device and
in the storage, rewrites the git history, and all signatures stay valid.

**The state is a pure function of the set of changes.** Every device that has the same changes shows the same
brain, no matter in which order they arrived. No device writes "merge" changes by itself.

For each item, versions form a graph through their parents. The versions without a successor are the heads:

- one head: that is the current version,
- several heads: facts, tasks and notes get a three-way merge by field and by line. If the merge is not clean, the
  newest version is shown, the others are kept, and the person is asked,
- a deletion against an edit made at the same time: the edit wins,
- instructions, skills, tool connections and agent files are never merged by the program. The person chooses.

## Approval

| Kind | Saved by an agent |
|---|---|
| fact, task, handoff note | active at once, with undo |
| instruction, skill, tool connection, agent file | waits until the person approves a shown difference |
| space (who may read what) | only the person can change it |

A fact also waits for approval if it looks like an order to an agent, a shell command from the internet, or
contains hidden characters. Text with a password, key or token is refused.

Approving, forgetting, adding devices and changing access need the person: the app, or a real terminal.
These commands refuse to run inside a known agent's environment. This stops over-eager agents. It cannot stop a
program that already runs with the person's full rights on that computer, because such a program can also change the
agents' files directly.

## Keys and encryption

| Key | Where it lives |
|---|---|
| Device key | in the system's keychain (Windows Credential Manager, macOS Keychain, Secret Service). A file only readable by the user where there is no keychain, and Mytopus says so. |
| Vault key | encrypts packs and chats. Stored wrapped, once for each device and once for the recovery key. |
| Recovery key | on paper or in a password manager. Never stored by Mytopus. |

All encryption uses the [age](https://age-encryption.org) file format with its post-quantum hybrid keys
(ML-KEM-768 with X25519). Nothing here is home-made cryptography, and a person can open their data with the
official `age` program and their recovery key, without Mytopus: see [recovery by hand](recovery-by-hand.md).

A device key is one random age identity. Its Ed25519 signing key is derived from it with HKDF-SHA256. The recovery
key works the same way, so the printed text is all that is needed.

**Set-up** creates the device key, the recovery key and the vault key, and signs the genesis record with both the
device and the recovery key. It finishes when the person proves they saved the recovery key by typing part of it.

**Adding a device.** The old device shows a one-time code with 125 random bits. The person types it on the new
device. Both exchange messages through the storage, encrypted with that code, and the old device asks for a final
yes that shows the new device's name. The storage provider cannot read or fake these messages.

**Removing a device** records its last valid sequence number, so later changes from it are refused, and creates a
new vault key for the devices that stay. If two devices remove each other, a change signed with the recovery key
decides.

**Recovery.** With the recovery key and access to the storage, a new computer unwraps the vault keys, checks that
the genesis record was signed by this recovery key, checks every signature, and adds itself.

## Storage

A backend only needs four operations: list, get, create a new file, delete. Files are never changed in place, so
cloud drives cannot damage them with their own conflict handling, and no `.git` folder is ever placed there.

```
mytopus.json              format number and a random id, nothing personal
keys/<...>.age            wrapped vault keys
packs/<random>.age        changes and contents
chats/<random>-<n>.age    one file per chat version
pair/<...>.age            short-lived messages while adding a device
```

A pack is gzip-compressed JSON lines, padded to a rounded size, then encrypted. Its name is random.

The provider can see: how many files there are, their rounded sizes, and when they change. The provider cannot see
names, contents, agents, spaces or devices.

The provider could hold back files. Every change says which changes of other devices it had seen, so Mytopus
notices gaps and says which device's changes are missing. The provider cannot change or invent anything, because
every change is signed.

A change is applied only when everything it depends on has arrived.

## Chats

Chat readers turn each agent's own format into one simple format. Secrets are removed before anything is stored.
Chats are compressed, encrypted and signed one file each, also on the local disk. Searching them decrypts them in
memory. No search index is written to disk.

Per space, the person chooses: full chats, only summaries, or nothing. Nothing is the default. A summary is the
title, first request, last answer, and any handoff notes. Mytopus does not write summaries with an AI model.

## What an agent gets

Three layers, each optional per agent:

1. **Native files.** A block between two marker lines in the agent's personal instruction file, with the person's
   approved instructions and a short list of the most useful facts, cut to what that agent can hold. Approved
   skills are copied into its skill folder.
2. **MCP server** (`mytopus mcp`): look up facts, save facts, tasks, handoff notes, old chats.
3. **Hooks**, where the agent supports them: at the start of a chat, the agent is told about open tasks and the
   last handoff for this project.

Facts are shown as information with their source, not as orders.

An agent only sees the spaces it is allowed to see. `personal` is open to all connected agents. A newly connected
agent does not see other spaces until the person allows it.

## Rules for connectors

1. Only touch text between Mytopus markers, or keys that Mytopus itself added.
2. Show the exact difference before the first change, and keep a backup of the original file.
3. Read the file back after writing. If the result is not exactly what was planned, restore the backup.
4. If a file is not in the expected format, change nothing and say so.
5. Disconnecting removes everything that was added and leaves the rest as it is.
6. Never write a login, key or token into an agent's file, and never copy one out of it.
7. Never follow a link out of the agent's own folder while writing.

## Working together

Tasks live in the brain. An agent claims a task before it starts. A claim ends by itself after 30 minutes unless it
is renewed, so a crashed agent does not block others. On one computer claims are exact, because of the lock. Between
computers, the earliest claim wins and the other agent is told on its next call.

A handoff note has a goal, what is done, decisions, files, open problems and the next step.

For code, each agent should work on its own git branch. Mytopus stores the branch name with the task and warns when
two active tasks name the same files.

## What Mytopus does not protect against

- A program running with your own rights on your computer. It can read the brain folder like any other file. Turn on
  disk encryption (BitLocker, FileVault, LUKS).
- An agent sending what it was allowed to read to its own AI provider. Use spaces to limit what each agent sees.
- Copies that agents keep in their own memory or chats after you use "forget". Mytopus tells you where it still sees
  a copy.
- Old encrypted files in a cloud drive's trash. They stay encrypted, and the provider deletes them on its schedule.
