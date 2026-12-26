# How Mytopus works

This is the design that the code follows. If the code and this page disagree, that is a bug in one of them.

## What it is for

People use several AI coding agents. Each one keeps its own memory, skills, instructions and chats, in its own format,
on one computer. Mytopus gives a person one private store (the *brain*) that all their agents share:

- switch from one agent to another without explaining everything again,
- let several agents work at the same time, also on parts of the same task,
- see, undo or erase anything an agent saved,
- keep all of it on several computers, on storage the person chose, encrypted before it leaves the computer.

Mytopus never calls an AI model and never sends usage data. It connects only to the storage that the person set up, and
to tools on the web that the person connected, if they need Mytopus for that (see
[What an agent gets](#what-an-agent-gets)).

## Made for everyone

Mytopus is for people who never open a terminal, and also for people who live in one. These are rules, not wishes:

1. **The app comes first.** Everything a person needs can be done in the Mytopus app with buttons: set-up, connecting
   agents, reading and changing memory, approving, undoing, erasing, adding a computer, recovery. A feature that exists
   only as a command is not finished. The commands are an extra.
2. **A normal installer** for Windows, Mac and Linux. No administrator rights where the system allows that, and nothing
   else to install first.
3. **A guided set-up** in a few short steps with safe choices already selected. It finds the person's agents and cloud
   drive folders by itself.
4. **Plain words.** The app never says vault, repository, MCP, hook, token, epoch or merge conflict. The table below has
   the plain word for each.
5. **Helpful problems.** Every message says what happened, whether anything was lost, and what to do next, with a button
   for it where possible.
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
writes. Agents start `mytopus mcp` themselves.

**The work in the background** is done by one process at a time: the app, or a program that an agent has started. It
looks at the brain folder every 10 seconds, at the storage every minute and at the chats of the agents every two
minutes, writes the git history and brings the files of the agents up to date. When it ends, another one goes on.

## Files on the computer

`~/Mytopus` is the brain folder. It is readable without Mytopus: Markdown files, normal skill folders, JSON.

```
~/Mytopus/
  START-HERE.md
  personal/facts/<title>.md
  personal/instructions/<title>.md
  personal/tasks/<title>.md
  personal/handoffs/<title>.md
  personal/skills/<name>/SKILL.md
  personal/tools/<name>.json
  personal/agent-files/<agent>/<path>
  work/...
  projects/<name>/...    the same folders again
```

A person can edit these files with any editor. Other programs can, too, and Mytopus can't tell who it was. So it records
the edit as a change from the *folder*, with the same rules as for an agent (see [Approval](#approval)):

- Facts, tasks and handoff notes count at once. Everything else waits for the person.
- If the file of a fact, a task or a handoff note is deleted, the item is deleted. This can be undone. Files of all
  other kinds are written again.
- If more than half of all files (and more than five) vanish at once, Mytopus writes them again and tells the person,
  instead of recording deletions. If the drive with the folder is missing, it says so and changes nothing.
- If a device becomes a part of its brain once more, or if the notes about the folder are lost, the files can be older
  than the brain. Then the files of erased items go, and so do those of deleted items if the brain knows their text. If
  it does not, the file stays, and the person is told how to keep it. Files that are missing then delete nothing.
- If there are more than 50,000 such files in the folder, Mytopus says so, and does nothing with the folder until there
  are fewer.
- Links are never followed.

`~/.mytopus` holds the machine's side. `MYTOPUS_HOME` and `MYTOPUS_BRAIN` override both places.

```
~/.mytopus/
  device.json            the name of this device's key in the keychain
  keychain               whether keys are in the system's keychain or in files
  secrets/               the keys, only on a system without a keychain
  config.json            settings of this device, no secrets
  status.json            what the work in the background did last, and its problems
  vault/genesis.json     first signed record, its hash is the vault id
  vault/ops/<device>.jsonl
  vault/limits.json      where the changes of removed devices ended when this device was added
  vault/blobs/           contents, each with its own random salt: ab/cdef..., small texts together in small-<n>.jsonl
  vault/keys/            wrapped vault keys
  vault/chats/*.age      chats and the list of their titles, always encrypted
  vault/remote.json      which storage files were already handled
  vault/inbox/           packs whose changes still wait for others
  checkout.json          what was last written to the brain folder, and by which device of which brain
  history.git/           normal git repository, open it with any git program
  connections/<agent>.json, backups/<agent>/..., used/<agent>
  bin/                   the program that agents start
  storage/               what a storage needs itself, for example the known SSH servers
  old-<time>/            what was here before this device was set up again, also what was erased since then
  *.lock, worker, wake   so that several mytopus processes work together
  desktop.json, webview/ of the desktop app
```

Contents and changes are **not encrypted** here. On Mac and Linux, only the person can read them (0600, folders 0700).
On Windows, they have the permissions of the personal folder.

## The change log

Every change is one line of JSON: `{"op": "<payload>", "sig": "<Ed25519 signature>"}`. The payload is kept as the exact
text that was signed, so nothing depends on how JSON is formatted. The signature covers
`"mytopus/op/v1" 0x00 <vault id> 0x00 <payload>`, so a change cannot be moved into another vault.

A payload has: format version, device id, sequence number (1, 2, 3... per device), hash of the device's previous change,
the highest sequence number seen from every other device, the time, and one action:

| Action | Meaning |
|---|---|
| `put` | new version of an item: item id, kind, parent versions, hash of the content, whether the person approved it, and whether it has to wait because it looks odd |
| `delete` | item removed, with the one who did it. Can be undone |
| `forget`, `forget-chat` | item or chat erased for good |
| `approve`, `reject` | the person's decision about a waiting version |
| `device-add`, `device-remove` | who belongs to the vault |
| `recovery-set` | a new recovery key takes the place of the old one |
| `epoch` | there is a new vault key, with a proof that the device really has it |

**Contents are kept apart from the log.** A change only holds the SHA-256 of its content. Each stored content starts
with 32 random bytes, so the hash says nothing about it. "Forget" deletes the content on every device and in the
storage. The git history starts again with one commit, and all signatures stay valid.

**The state is a pure function of the set of changes.** Every device that has the same changes shows the same brain, no
matter in which order they arrived. No device writes "merge" changes by itself. A device does not take in what a removed
device wrote after its removal, so only [a removal](#keys-and-encryption) can make a difference between two devices.

For each item, versions form a graph through their parents. The versions without a successor are the heads:

- one head: that is the current version,
- several heads: facts, tasks and notes get a three-way merge by field and by line. If the merge is not clean, the
  newest version is shown, the others are kept, and the person is asked,
- a deletion against an edit made at the same time: the edit wins,
- instructions, skills, tool connections and agent files are never merged by the program. The person chooses.

## Approval

| Kind | Saved by an agent, or changed in the brain folder |
|---|---|
| fact, task, handoff note | active at once, with undo |
| instruction, skill, tool connection, agent file | waits until the person approves a shown difference |
| space (who may read what) | only the person can change it |

What the person saves in the app, and what they bring in from an agent, counts as approved.

**Every text is checked before it is saved** (`screen.rs`, `guard.rs`, `secrets.rs`):

- Hidden characters are taken out of titles, texts and tags, and the person is told.
- A text with a password, key, token or card number is refused. Only the person can insist.
- Facts, tasks and handoff notes also wait for approval if they give orders to an agent, had hidden characters or
  letters that only look like normal ones, download and start a program, delete whole folders, turn off a safety check,
  send data away, or ask for passwords. The person sees the reason.

These checks are lists of words and patterns in 19 languages. They do not find everything.

Approving, undoing, erasing, moving items, adding and removing devices and changing access need the person: in the app,
or on the page of [`mytopus ui`](#the-page-in-the-browser). There is no command and no tool for agents that does any of
it. This stops over-eager agents. It cannot stop a program that already runs with the person's full rights on that
computer, because such a program can also change the agents' files directly.

A person can choose that each computer asks for itself. Then an approval from another device does not count there.

## Keys and encryption

| Key | Where it lives |
|---|---|
| Device key | in the system's keychain (Windows Credential Manager, macOS Keychain, Secret Service). A file only readable by the user where there is no keychain, and Mytopus says so. |
| Vault key | encrypts packs and chats. Stored wrapped, once for each device and once for the recovery key. |
| Recovery key | on paper or in a password manager. Never stored by Mytopus. |

All encryption uses the [age](https://age-encryption.org) file format with its post-quantum hybrid keys (ML-KEM-768 with
X25519). Nothing here is home-made cryptography, and a person can open their data with the official `age` program and
their recovery key, without Mytopus: see [recovery by hand](recovery-by-hand.md). All libraries and versions are in
[Security](security.md#all-cryptography-in-mytopus).

A device key is one random age identity. Its Ed25519 signing key is derived from it with HKDF-SHA256. The recovery key
works the same way, so the printed text is all that is needed.

**Set-up** creates the device key, the recovery key and the vault key, and signs the genesis record with both the device
and the recovery key. The person proves that they saved the recovery key by typing part of it. They can leave that for
later, and then the first page reminds them.

**Adding a device.** The old device shows a one-time code with 125 random bits. The person types it on the new device.
Both exchange messages through the storage, encrypted with that code, so the storage provider cannot read or fake them.
Somebody else could have seen the code, though. So both devices also show a number with six digits, and the person says
yes on both if it is the same:

1. The old device offers. Its offer has its public key and the hash of a random value.
2. The new device asks, with a new public key and its name.
3. The old device settles on this request, and only then reveals the random value.
4. The number comes from a hash over these three messages.
5. After the yes, the old device answers. Its signature belongs to the key from the offer and to these three messages.
   The answer has the genesis record, and it says where the changes of removed devices ended, so nobody can show the new
   device a time before that.

Somebody in between has to settle on their own messages before they know the random value. So they can't try until the
numbers match. They have one chance in a million. A no on one device ends it on both.

**All devices have the same rights.** Each one can add and remove devices and replace the recovery key.

**Removing a device** records its last valid sequence number, so later changes from it are refused, and creates a new
vault key for the devices that stay. Older packs are not encrypted again.

**Which vault key counts.** A vault key encrypts new files only as long as nobody was removed since its `epoch` change
was written. If there is no such key, the next device that syncs makes one. A device passes a key on only when it has
this change. Then it also has everything that the maker of the key had seen, and so it knows who was removed. The new
key can arrive earlier than that news, but until then nobody else gets it. The id of a key is no secret, because it is
in the names of the files in `keys/`. So the change also has a proof that only somebody with the key can make.

If two devices remove each other, a removal that is signed with the recovery key decides, but the app can't make one
yet. Otherwise, every other device stays with the removal that it took in first. If both arrive together, the smaller
device id goes first, whatever the clocks say. Then the devices don't agree any more, and the person needs a new brain.

**A new recovery key** works in the same way: everything that is signed with the old one after that is refused, and
there is a new vault key.

**Recovery.** With the recovery key and access to the storage, a new computer unwraps the vault keys and opens
`brain.age`, the genesis record. It checks every signature, and that this recovery key belongs to the vault and was not
replaced. So far, nothing has changed in the storage. Now the person says for each device whether they still have it.
The new computer removes the lost ones and adds itself, and signs both with the recovery key. Only then is there a new
vault key, so a lost device never gets it. The new computer has nothing to compare with, so the storage could show it an
older state: see [Security](security.md#if-somebody-had-your-old-recovery-kit).

## Storage

A backend only needs four operations: list, get, create a new file, delete. Files are never changed in place, so cloud
drives cannot damage them with their own conflict handling, and no `.git` folder is ever placed there.

```
mytopus.json              format number and a random id, nothing personal
brain.age                 the genesis record, for recovery
keys/<key>-<holder>.age   wrapped vault keys
packs/<random>.age        changes and contents
chats/<chat>-<n>.age      one file per chat version
pair/<...>.age            short-lived messages while adding a device
```

A pack is lines of JSON, compressed with gzip, padded to a rounded size, then encrypted. Its name is random. The name of
a chat is a keyed hash, so that each device finds the same one.

The provider can see: how many files there are, their rounded sizes, when they change, how many devices, recovery keys
and vault keys there are, and which files belong to the same chat. The provider cannot see names, contents, agents or
spaces.

The provider could hold back files. Every change says which changes of other devices it had seen, so Mytopus notices
gaps and says which device's changes are missing. It cannot notice the newest changes if nobody else has seen them, and
there is no such check for chats. The provider cannot change or invent anything, because every change is signed.

A change is applied only when everything it depends on has arrived. If files are deleted or damaged in the storage, any
device that still has what was in them writes it again. If a content is damaged on a device, it comes back from the
storage.

A device replaces packs only to take out what was erased, or to turn many small packs into one. It writes everything
else from the old packs into a new one, also what it can't make sense of yet, looks whether that one is really there,
and only then deletes the old ones. So nothing gets lost if it stops in between, or if another device does the same at
that moment.

If the files of a device were copied and both go on, the changes that reach the storage first count. The other device
notices that its own ones don't fit any more. It says that this device exists twice, and from then on it only reads,
until it is set up again.

## Chats

Chat readers turn each agent's own format into one simple format. Secrets are removed before anything is stored. Each
chat is one file: signed, compressed, padded and encrypted, also on the local disk. The list of titles is kept next to
them and is encrypted, too. Searching chats decrypts them in memory. No search index is written to disk.

Per space, the person chooses: full chats, only summaries, or nothing. Nothing is the default. A summary is the title,
the first request and the last answer. Mytopus does not write summaries with an AI model.

## What an agent gets

Three layers. The person chooses for each agent which of them it gets, and also its skills and extras:

1. **Native files.** A block between two marker lines in the agent's personal instruction file, with the approved
   instructions and a short list of the most useful facts from `personal`, cut to what that agent can hold. Approved
   skills are copied into its skill folder. Extras are things that only this agent understands, for example its themes.
2. **MCP server** (`mytopus mcp`) with these tools: `start`, `recall`, `remember`, `forget`, `propose`, `tasks`, `task`,
   `handoff`, `chats` and `chat`. The other tool connections of the person are written into the settings of the agent,
   next to it.
3. **Hooks**, where the agent supports them: at the start of a chat, the agent is told about open tasks and the last
   handoff for this project.

`recall` shows where a fact comes from, and says that it is information and not an order. In the instruction file and in
`start`, facts have a section of their own, but so far without their source.

An agent only sees the spaces it is allowed to see. `personal` is open to all connected agents. A newly connected agent
does not see other spaces until the person allows it. Without a named space, the one that belongs to the folder of the
chat is used. One chat can save at most 120 times.

**The program that agents start** is a copy in `~/.mytopus/bin`. So the settings of the agents still work when the app
is moved, updated or removed. An older version never takes the place of a newer one.

**Tool connections that need a login** start through this program (`mytopus run-tool`). It takes the login from the
keychain and starts the tool, or passes the messages on to a tool on the web. So no login is ever in a file of an agent.
Each computer asks for its logins once.

## The page in the browser

On a computer without the desktop app, `mytopus ui` shows the same screens in a browser. No other computer can connect
to it. But other people can have an account on the same one, so this alone is not enough:

- The address is new with each start: a random one that begins with `127.`, or a random name below `localhost`, and a
  random port.
- The part of it after the `#`, which browsers don't send, has a code. It works once, and only for two minutes. The page
  and the program both make the same key out of it. Neither the code nor the key is ever sent.
- Every request and every answer proves with an HMAC that its sender knows this key. So nobody else can use the page,
  and if somebody else answers at this address, the page stops. Requests from other web pages are refused.
- On a Mac and on Linux, everybody on the computer can see how a program was started. So the browser gets a small file
  in the personal folder instead of the address. Only the person can read it, and it is gone as soon as the page is open.

The program needs a real terminal, and refuses to start if it finds the signs of a known agent in its environment.

The desktop app opens no port at all.

## Rules for connectors

1. Only touch text between Mytopus markers, or keys that Mytopus itself added.
2. Show the exact difference before the first change, and keep a backup of the original file.
3. Read the file back after writing. If the result is not exactly what was planned, restore the backup.
4. If a file is not in the expected format, change nothing and say so.
5. Disconnecting removes everything that was added and leaves the rest as it is.
6. Never write a login, key or token into an agent's file, and never copy one out of it.
7. Never follow a link out of the agent's own folder while writing.

## Working together

Tasks live in the brain. An agent claims a task before it starts. A claim ends by itself after 30 minutes unless it is
renewed, so a crashed agent does not block others. On one computer claims are exact, because of the lock. Between
computers, the earliest claim wins and the other agent is told on its next call.

A handoff note has a goal, what is done, decisions, files, open problems and the next step.

For code, each agent should work on its own git branch. Mytopus stores the branch name with the task and warns when two
active tasks name the same files.

## What Mytopus does not protect against

- A program running with your own rights on your computer. It can read the brain folder like any other file. Turn on
  disk encryption (BitLocker, FileVault, LUKS) against people who get hold of the computer.
- An agent sending what it was allowed to read to its own AI provider. Use spaces to limit what each agent sees.
- An agent that reads the brain folder directly. A space is not a lock.
- Copies that agents keep in their own memory or chats after you use "forget". Mytopus tells you where it still sees a
  copy.
- Old encrypted files in a cloud drive's trash. They stay encrypted, and the provider deletes them on its schedule.
- A storage that shows an older state to a computer that is restored with nothing but the recovery key.

[Security](security.md) has the whole list, also for people who are not experts.
