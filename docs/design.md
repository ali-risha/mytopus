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
6. **No traps.** What agents save can be undone. Where something can't, that is said before it happens.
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
minutes, looks every minute for what is new in the files of the agents, writes the git history and brings these files up
to date. When it ends, another one goes on.

**What is new at the agents** (`sync.rs`) comes in through the same way as what the person brings in by hand. The file
`taken.json` says for each place in the files of an agent what was there, what became of it in the brain, and which
version says the same. So a change becomes a new version of the same item, based on the one that the agent had, and is
merged with what others changed since then. Something counts as new only if two looks a few seconds apart find the same,
because the agent may still be writing. What was once in the brain, also if it was deleted or refused, is not new. The
file belongs to one brain on one computer. Without it, the person has to look at each agent once more.

A thing is only tied to an item in the same area and from the same source (the person or the agent, the account, one
certain plugin, a ready-made command, a project). If the item has moved, or this agent may not see it, a change waits
for the person. Two computers can bring in the same before they hear of each other. Then it is there twice. Mytopus
flags what says the same in one area, and the person keeps one of them or all. It never deletes anything by itself, and
it checks once more that the others say the same before they go. Files that a deleted one came from belong to the one
that stays, so they still get what is new. An earlier text of something in the brain does not come in as a second one.

The files of an agent are only brought up to date where the brain has exactly their content in a version that was used,
or that the person said yes to with other words. If another proposal has taken the place of such a content, nobody has
seen it, and the file stays as it is.

In a file with instructions, only the text of the person is replaced. The Mytopus part, settings at the top and the kind
of line ends stay. The new text must not contain an import (`@file`) that the old one did not have, because the person
said yes to a text and not to another file. If anything is unclear, the file stays, and the agent's page says so. The
rule is then in the Mytopus part, so the agent has the new text in any case.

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
  vault/local-id         a random name of the brain in this folder, another one after each set-up
  vault/ops/<device>.jsonl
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
  setting-up/            a brain that is not complete yet
  moving.json            only while a new brain takes the place of another one: how it was before
  config.damaged.json, status.damaged.json   settings that could not be read, kept for the person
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

A payload has: format version, device id, sequence number (1, 2, 3... per device), the hash of the device's previous
change, the hashes of the newest changes that it has seen from others, the time, and one action:

| Action | Meaning |
|---|---|
| `put` | new version of an item: item id, kind, parent versions, hash of the content, whether the person approved it, and whether it has to wait because it looks odd |
| `delete` | item removed, with the one who did it. Can be undone |
| `forget`, `forget-chat` | item or chat erased for good |
| `approve`, `reject` | the person's decision about a waiting version |
| `device-add` | a new device: its public key and its name |
| `device-remove` | a device does not belong any more, and which of its changes were the last ones that count |
| `recovery-set` | a new recovery key: its public key, a proof that it was made for this vault, and which changes of the earlier ones were the last ones that count |
| `epoch` | there is a new vault key, with a proof that the device really has it |

**Contents are kept apart from the log.** A change only holds the SHA-256 of its content. Each stored content starts
with 32 random bytes, so the hash says nothing about it. "Forget" deletes the content on every device and in the
storage. The git history starts again with one commit, and all signatures stay valid.

**The state is a pure function of the set of changes.** Every device that has the same changes shows the same brain, no
matter in which order they arrived. No device writes "merge" changes by itself. A device also takes in what a removed
device writes, and then works out [what counts](#who-belongs-to-the-brain).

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

This is how it is at first. For facts, instructions, skills, tool connections and agent files, the person can choose per
computer that they count at once, wait, or are refused (`sync` in `config.json`). What looks odd, and what builds on
something that waits, always waits. Unless facts count at once, changes of facts in the brain folder wait too, because
agents can write there as well. Then an agent can't delete facts either.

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
   The answer has the genesis record and names the newest changes that the old device knows. The new device is only
   ready when it has all of them, so nobody can show it an earlier time, for example one before a removal.

Somebody in between has to settle on their own messages before they know the random value. So they can't try until the
numbers match. They have one chance in a million. A no on one device ends it on both.

**All devices have the same rights.** Each one can add and remove devices and replace the recovery key.

**Removing a device** names the last changes of it that still count. Whatever it signs later does not count any more,
and the devices that stay get a new vault key. Older packs are not encrypted again. **A new recovery key** does the same
with the earlier ones. The exact rules are in [Who belongs to the brain](#who-belongs-to-the-brain).

**Recovery.** With the recovery key and access to the storage, a new computer unwraps the vault keys and opens
`brain.age`, the genesis record. It checks every signature, and that this recovery key belongs to the vault and was not
replaced. So far, nothing has changed in the storage. Now the person says which devices are lost, and whether one that
is out was shut out by mistake or by a thief and has to be in again. The new computer removes the lost ones and adds
itself, and signs both with the recovery key. Only then is there a new vault key, so a lost device never gets it. The
new computer has nothing to compare with, so the storage could show it an older state: see
[Security](security.md#if-somebody-had-your-old-recovery-kit).

To bring a device back, the new computer also removes whoever has shut it out, with a `last` from before that. This can
make other removals void that came later. So it also removes, in the same step, everybody who would come in again
without a word of the person, and everybody who would still be out but of whom more would count than before. Of all who
don't stay, nothing begins to count that did not count when the person looked. In the end exactly these belong: the
devices that belonged and are not lost, those that the person has brought back, and the new one. If the answers don't
allow that, for example because a device that stays has shut out one that has to come back, nothing is signed, and the
person hears of it.

While the person thinks, a device that is lost or out can still add another one or make a kit. With that, it can shut
out somebody who stays, or somebody through whom they were brought in. The person has never seen the new one. So the new
computer removes whoever has brought it in, and `last` has only what counted when the person looked. Then nothing is
left on which the new one stands, however many there are, and the person does not have to look again because of it.

## Who belongs to the brain

This follows from the signed changes alone. All devices have to come to the same result, also when somebody with a
stolen computer tries to confuse them. The aim:

**A device that an honest device or the valid recovery kit has removed never gets a new vault key, whatever arrives, in
whatever order.** Where the rules can't tell who is honest, everybody in the quarrel stays out until the person decides.
To be locked out is the lesser evil, because whoever can write to the storage could also delete all of it. There is no
majority and no "the older one wins": a thief can add friends and choose dates.

### The rules

**1. Signers.** A *signer* is a device or a recovery kit. Its id is a hash of its public key. A kit has another hash
than a device, so somebody who uses one key for both is two signers. The genesis record brings in the first device and
the first kit. `device-add` brings in a device, and `recovery-set` brings in a kit. The *log* of a signer is everything
that it signed. A log has branches if the files of a device were copied or came back from a backup, or if a kit is used
on two computers at the same time.

**2. What a change has seen.** A change names others by their hashes: in `prev` the last ones in the log of its author,
in `seen` the last ones of all others, in `last` and `old` those of rule 4. The *past* of a change is everything that it
names, and the past of all that. It *has seen* what is in its past.

**3. What is taken in.** A device takes in every change as soon as all of its past is here, no matter who signed it. It
throws a change away for good

- if it is not readable, if its payload has more than 1,048,576 bytes, if its number is not between 1 and 2^40, or if
  its time is not between 0 and 253402300799999, which is the end of the year 9999 in milliseconds,
- if its author is not from the genesis record, and nothing in its past brings the author in,
- if the signature is not right,
- if `prev` names a change of somebody else, if `seen` names one of its own author, or if `seen`, `last` or `old` name
  one under the id of somebody who did not sign it,
- if its number is not one more than the highest number in `prev`, or not 1 without a `prev`,
- if the key in a `device-add` or a `recovery-set` can't be one, or if the proof of the new kit is wrong.

All of this can be told from the change and its past. So two devices that got the same files have the same changes. An
action that only a newer Mytopus knows is taken in, but does nothing. In the same way, everything that a kit has signed
is taken in, whatever the action is. Most of it does nothing, see rule 7.

Every version of Mytopus has to refuse exactly the same changes of format 1. Whatever names a refused change can't be
taken in either, so two versions that don't agree would have different changes for good. Whoever wants to refuse
something else needs a new format number. A change in a newer format has to wait, and so has everything that names it.
If its signature is right and its author belongs, Mytopus asks for an update.

**4. Cuts.** A `device-remove` and a `recovery-set` are *cuts*. A `device-remove` *names* one device, and says in `last`
which changes of it were the last ones that count. A `recovery-set` does the same in `old` for any number of kits,
normally for all earlier ones. A kit in the place of a device means nobody, and so does a device in the place of a kit.
For each signer that it names, a cut *hits* everything in the log of that signer, apart from the changes that it gives
as the last ones and those before them in the same log, which means along `prev`. And it never hits itself.

**5. What stands.** Apply some of the cuts. Then a change *stands* if none of them hits it, and if its author is from
the genesis record or is brought in by a change in its past that stands as well.

**6. What is taken back.** Is a cut taken back? To find out, apply all cuts that count by rule 7 and that either have
seen this one or are signed with a kit. If it does not stand any more, it is *taken back*. Otherwise it *holds*, even if
it does not count itself.

**7. What counts.** A change *counts* if its author is from the genesis record or is brought in by a change in its past
that counts, and if every cut that hits it is taken back. If it is signed with a kit, it also has to be a `device-add`,
a `device-remove` or a `recovery-set`. Nothing else that a kit signs ever counts, so an `epoch` by a kit announces
nothing. Rules 6 and 7 need each other. So start with nothing that counts, and use them in turn until nothing new comes
in. This can only add changes, so there is one result, whatever is looked at first.

**8. Who belongs.** A signer *belongs* if it is from the genesis record or is brought in by a change that counts, and if
no cut that holds names it. Otherwise it is *out*. The reasons for that are all cuts that hold and name it. If no change
that brings it in counts, then the cuts that hold and hit one of these changes are reasons, too, and so are those that
hit a change through which the authors of these changes were brought in. An author from the genesis record needs no such
change. So there is always at least one reason. If none of them counts, the signer is *contested*. The state is made of
the changes that count and of no others, also for contents, approvals and erasing.

**9. Vault keys.** A vault key is one of the brain if the genesis record names it, or if an `epoch` that counts
announces it with the right proof. A device that belongs gives all such keys that it has to everybody who belongs, and
to nobody else. It can only do that when it has the announcement, and then it also has everything that this change has
seen. The id of a key is no secret, because it is in the names of the files in `keys/`. So the proof is something that
only somebody with the key can make.

New files are only encrypted with a key that is *clean*, which means that nobody who is out can have got it from one of
the others. To find that out, take the cuts that hold and that the announcement has not seen. The genesis record has
seen none. Work out rules 6 to 8 once more, but now these cuts hit and name nobody in rules 7 and 8. In rule 6 they work
as always. If somebody belongs now who is out in truth, the key is not clean. If several announcements of a key count,
all of them have to pass, also those with a wrong proof. So everybody whose changes count can make a key unclean, with
an announcement that has not seen a removal. That costs one more key and nothing else, whether the proof is right or
wrong. A device that belongs and has no clean key makes a new one at the next sync.

Only the five newest announcements that count can pass, because it takes a while to work this out, and a thief could
sign thousands. The genesis record is the oldest one. Of two others, the one that has seen more announcements that count
is newer, or else the one with the later time, or else the one with the higher hash. A new key is the newest one for the
device that makes it. If it is too old after the next exchange, and no other key is clean, the device makes one more.

The announcement of a key can stop counting, because the one who made it is shut out from an earlier time on. A device
that is added later never gets that key. So everybody who still has what is in such packs and chats writes it again with
a clean key: all changes, but only the contents that count. The old file is deleted if nothing else is in it. Otherwise
whoever comes later would always be told that something is missing.

**10. Limits.** This is too much: more than 2,000 changes about members and vault keys, more than 16 MB of them, more
than 10 of them that bring in the same signer, more than 1,000 changes that no other change names, or more than 512 MB
of changes altogether. A MB is 1,048,576 bytes here, and only the payloads and signatures are counted. A device takes in
nothing of what would go beyond that. It stops, says so, sends nothing and gives nobody a key.

If there could be no room for one more removal, then nobody could shut out a stolen device any more, and it would read
everything that comes. So from then on a device still takes in everything, and still tells the others about removals and
new kits. But it says that the brain is full, makes no new vault key and sends nothing else.

### Examples

A, H and X are devices, and K0 is the first kit. A and K0 are from the genesis record, and A has added H and X. Whoever
removes somebody here gives the changes from before the quarrel as the last ones that count.

| What happens | Who belongs | Out, but contested |
|---|---|---|
| A removes X. H has not seen that, and removes A | H, K0 | X |
| ... then H sees it, and removes A once more | H, X, K0 | |
| A removes X. K0 removes A, without having seen that | H, X, K0 | |
| A removes X and makes the kit K1. X has not seen that, and removes A | H | A, X, K0, K1 |
| ... then H makes the kit K2 in place of K0 and K1 | H, K2 | A, X |
| ... and H removes X | A, H, K2 | |
| A and H remove each other | X, K0 | A, H |
| ... then K0 removes H | A, X, K0 | |
| H adds F, F removes A, and A removes H without having seen that | X, K0 | A, H, F |
| K0 adds M and, at the same time on another computer, N | A, H, X, M, N, K0 | |
| A makes the kit K1 in place of K0, and H makes K2 in the same way at the same time | A, H, X, K1, K2 | |

If A and H both remove X at the same time, and each of them makes a new vault key, then both keys are clean. The first
one is not.

### What the program does

- A new change names in `prev` all ends of its author's log, so it ties branches together. In `seen` it names all other
  changes that nothing else it knows has seen. So it has seen everything that is on this computer.
- It signs changes about devices and kits only while it can reach the storage, right after it has fetched everything,
  and sends them at once. It refuses to sign if the one who signs, or this computer, would be out afterwards.
- A new kit names in `old` all kits that are known, also those that are out already or contested. Only a device signs
  that, never a kit.
- Without another choice of the person, `last` is everything that has arrived from the removed device. But it ends
  before the first cut of that device that is against the one who signs now, against this computer, or against somebody
  whom the person keeps. A cut is *against* somebody if it names them, or if it leaves nothing on which they or one of
  their own changes rest, even if no other cut is applied. It is not enough that it hits one of several changes that
  bring them in: whoever is out can still sign that they add a device that is in anyway, and must not come in again by
  that.
- A removal can undo others. Whoever would come in again by that without a word of the person is shut out once more in
  the same step. The same goes for somebody who stays out, if more would count of what they did. In both cases, `last`
  only has what counted before. For the device that is removed, the person has said since when nothing counts. So more
  can count of what it did before that, for example if a thief has signed on it that it is out from its first change on.
- In each of `prev`, `seen`, `last` and `old`, a new change names at most 1,000 others. There are only more if somebody
  floods the brain.
- Normal use stays far away from the limits in rule 10. Fifty saves a day need about 100 MB in ten years, and replacing
  a device takes three changes about members and vault keys. From 80 percent of one of the limits on, the program warns
  the person. If a device floods the brain slowly, there is still room then to remove it. The person also has to change
  the password of the storage, because a device that is out can go on writing there. But a thief can also use up
  everything at once. Then only a new brain helps, and because nobody sends anything any more, the thief gets nothing.
- A device that is out signs nothing with its own key. It gets no keys and sends no contents. But it still sends the
  changes about members that are not in the storage yet, for example a removal from before it knew that it is out, and
  what they have seen. For that it uses the newest key of the brain that it has.
- With a kit that belongs, every computer can sign a removal, also one that is out. If it is in again after that, it
  also keeps all vault keys that the kit opens. It did not get those that were made while it was out, and perhaps nobody
  who has them ever comes back.
- A removal is sent with the newest key from before it. So whoever is removed normally hears of it, and can read nothing
  that comes later. There are two exceptions. Whoever loses a quarrel may not hear of the decision. And a computer that
  was away for very long may not have the key for that file.
- Only a device that has a vault key can give it to others. So a device that the maker of the newest key had not heard
  of gets that key when another one that has it syncs the next time. If it has no clean key at all, it makes a new one
  for its own changes.
- In all these cases, there are files that a device can't open, and wrapped keys for others that it does not have. After
  half an hour, it tells the person that it can't read the newest changes and may have been removed. It goes on, and it
  can be set up again as if it knew that it is out. It says of no recovery kit that it opens the copy, or that it is an
  old one. If the person makes a new kit there, it advises to keep the one from before. Keys for somebody who is out as
  far as it knows are no reason. Otherwise the others would say the same as soon as a removed computer goes on that has
  not heard of it.
- The wrapped keys of somebody who is out are deleted from the storage, but not if it is contested.
- Names of devices are cleaned when the members are worked out, because whoever signs them can write anything.

### What follows from the rules

**A removal that not everybody had heard of.** One computer removes the stolen X. Another one does not know about it yet
and removes the first computer, because it is old. That hits the removal of X, so it does not count any more. But it was
not seen, so it is not taken back, and it holds: X stays out and is contested. What a removed computer removed is valid
until somebody who belongs, and who has seen it, decides otherwise. That is, until they remove the first computer once
more and give changes from before the removal of X as the last ones. The program never does that by itself. It asks.

**Whoever is out can only shut out.** It can't let anybody in and can't take anything back, because only cuts that count
do that. The same goes for everybody who was only brought in by it. Otherwise the last one to sign would win.

**A removal with a kit is final, as long as no cut that holds names this kit.** It takes back everything that it hits,
seen or not. So one such removal ends a quarrel, and the honest computers are in again under their old ids, whatever the
thief has prepared or sends later. This has a price: if the person says with the kit that an old computer is gone, a
removal by that computer that nobody had heard of is void, too. When a new kit replaces this one, it says in `old` which
of these removals still count, like any other cut.

**Kits in a quarrel.** X and the paper with the kit K0 are stolen together. A removes X and makes the kit K1, and X
removes A. Or the other way round: X is stolen and makes K1, and A has K0. To the rules, both look the same. So neither
kit lets anybody in or gets a new vault key. New keys only go to devices that nobody has shut out. If there is one, it
can make a new kit after it has seen all of this, and that kit belongs. If there is none, nobody gets a key any more,
and only a new brain helps.

**Two changes with the same number** by the same signer are nothing special. Both are taken in, and rules 4 to 8 apply
to each of them. For a device this means that nothing gets lost when a copy or a backup of it goes on. A thief gains
nothing by showing different things to different devices, because everybody gets all of it in the end. A branch that a
cut does not mention is hit. For a kit it means that two recoveries at the same time are both valid and find each other,
unless somebody replaces the kit before having heard of one of them. Then that computer has to be added again.

**Two new kits at the same time** both belong, because neither has seen the other. The next new kit replaces both.

**An old kit can come back.** If a removal hits the change that made a new kit in place of an old one, then the old kit
belongs again and gets all new vault keys. That is right if a thief has made the new one. But if the person had replaced
the old kit because somebody else could have it, they have to do that once more. The program can't know which of the two
it is, so it tells the person that the old kit is valid again, and advises them to make a new one.

**Not every unseen cut makes a new vault key necessary**, only one that shuts out somebody who could have the key. If
two devices remove the same computer at the same time, both of their new keys stay clean. But a thief whom nobody has
removed yet can add friends and shut them out, and so make the others renew their keys again and again, up to the limits
of rule 10. That is a nuisance and gives nobody a key.

**What ends a quarrel for sure** is a kit that no cut names, or a device that no cut names and that has seen everything,
as long as no cut hits a change through which it was brought in. It is different if somebody was shut out, and is only
back because of a change that their own removal now hits. Then they take away the ground on which they stand: their
removal shuts out, but takes nothing back. `Store::preview` shows that before anything is signed.

**What a thief can still do.** Somebody with the key of a stolen computer or of an old kit who can still write to the
storage can sign cuts that look older than the removal, and shut out everybody, also all kits. They never get in again
that way, and they get no new key. So the person has to change the password of the storage after a theft. If it is too
late for that, they start a new brain from one of their computers, which can still read everything that it had. The
others move to it: each of them joins like a new computer, and its old brain is put aside. In both cases, the notes
about the brain folder name the new brain before it takes the place of the old one. So the files that Mytopus had
written there are brought to what the new brain says, or go. Otherwise what was left behind on purpose would come in
again as new files. What a person wrote into the folder comes along. If the old brain can't be read, all files come
along. What Mytopus wrote for agents is taken back when a computer moves to another brain, so that they don't go on with
the old one.

Chats are not in the log and have no time of their own that is signed. So `take_over` leaves out all chats that a member
whom the person has named has saved or signed, whatever the day. When another member signs a chat again, for example
after a removal, the file keeps who had signed it before (`hands`).

**One brain takes the place of another** in several renames, and the power can fail in between. So `moving.json` is
written first. It says how everything was before, and the `local-id` of the new brain. Whoever finds it at the next start
finishes the move if the brain in `vault/` has this name, and otherwise takes everything back
(`crates/app/src/moving.rs`). The locks for changes and chats are held during the move. A program that still has the old
brain open notices by the `local-id` that another one is there, and writes nothing into it.

**Dates come from the clock of whoever signs.** A thief can choose them. So "everything since Monday" is a help for the
person and no proof, and the app also shows which members X has added at any time.

**A removal is not undone** by the one who signed it. A device that was removed by mistake is added again, and gets a
new id. What was erased for good before the removal stays erased, because the contents are gone.

### Functions

```rust
// op. `Heads` are the last changes of one signer that are meant, one for each branch.
type Heads = BTreeSet<OpId>;
struct Op { v: u32, dev: DeviceId, seq: u64, prev: Heads, seen: BTreeMap<DeviceId, Heads>, at: i64, action: Action }
Action::DeviceRemove { device: DeviceId, last: Heads }
Action::RecoverySet { key: PublicKey, proof: String, old: BTreeMap<DeviceId, Heads> }

// keys
PublicKey::id(&self) -> DeviceId       // of a device, and of any holder in the names of wrapped keys
PublicKey::kit_id(&self) -> DeviceId   // of a recovery kit: in `dev`, `seen`, `old` and `Membership::kits`

// membership. Everybody whom a taken in change brings in is listed, also if that change does not count.
struct Membership { members: BTreeMap<DeviceId, Member>, kits: BTreeMap<DeviceId, Kit>, epochs: Vec<Epoch>, .. }
struct Member { key: PublicKey, name: String, added: Event, out: Vec<Out> }   // belongs if `out` is empty
struct Kit { key: PublicKey, made: Event, out: Vec<Out> }
struct Event {            // if several changes bring somebody in: the oldest that counts, or else the oldest
    change: Option<OpId>, // none: the genesis record, by the first device
    by: DeviceId,         // a device or a kit
    at: i64,
    counts: bool,
}
struct Out {              // one reason for being out, see rule 8. At most 100: first those that count, then the oldest
    who: DeviceId,        // who was shut out: itself, or somebody through whom it was brought in
    by: Event,            // the cut: who signed it, and when
    by_is_out: bool,      // whether that one is out as well
}
struct Epoch { key: KeyId, by: DeviceId, proof: Option<String>, at: i64, is_clean: bool }   // only those that count

Membership::compute(genesis: &Genesis, logs: &Logs) -> Membership   // of changes that were taken in
Membership::counts(&self, change: &OpId) -> bool
Membership::belongs(&self, signer: &DeviceId) -> bool
Membership::is_out(&self, signer: &DeviceId) -> bool         // known, and does not belong
Membership::is_contested(&self, signer: &DeviceId) -> bool
Membership::active(&self) -> impl Iterator<Item = (&DeviceId, &Member)>      // the devices that belong
Membership::valid_kits(&self) -> impl Iterator<Item = (&DeviceId, &Kit)>
Membership::holders(&self) -> BTreeMap<DeviceId, &PublicKey>                 // all who get keys, by `PublicKey::id`

// store
Store::heads(&self) -> BTreeMap<DeviceId, Heads>            // the ends of all logs, as they are here now
Store::has(&self, heads: &BTreeMap<DeviceId, Heads>) -> bool
Store::heads_until(&self, signer: &DeviceId, time: i64) -> Heads   // changes up to this time, if all before are, too
Store::heads_for_removal(&self, signer: &DeviceId, by: &DeviceId) -> Heads   // the `last` without a choice, see above
Store::last_to_count(&self, signer: &DeviceId, until: Option<i64>, keep: &[&DeviceId]) -> Heads   // with a choice
Store::deeds(&self, signer: &DeviceId, after: &Heads) -> Deeds     // what these heads don't cover. No heads: everything
struct Deeds { members: Vec<Deed>, others: usize }          // `others`: contents saved, deleted, erased, approved
struct Deed { event: Event, what: What }
enum What { Added(DeviceId), NewKit(DeviceId), Removed(DeviceId) }
Store::preview(&self, by: &DeviceId, action: &Action) -> Membership   // as if this were signed now
Store::preview_all(&self, by: &DeviceId, actions: &[Action]) -> Membership
Store::removals(&self, signer: &DeviceId, first: Action, back: &BTreeSet<DeviceId>) -> Vec<Action>   // sign all at once
Store::read_as(&mut self, signer: &DeviceId, ends: BTreeMap<DeviceId, Heads>)
Store::heights(&self) -> BTreeMap<DeviceId, u64>            // how many changes of each signer are here
Store::signed_after(&self, signer: &DeviceId, after: u64) -> &[Signed]   // in the order in which they came in here
Store::counted(&self) -> impl Iterator<Item = &Entry>       // the changes that count
Store::used(&self) -> usize                                 // percent of the limit in rule 10 that is nearest
Store::is_full(&self) -> bool                               // there could be no room for one more removal
Writer::add(&mut self, action: Action) -> Result<OpId, StoreError>   // `Removed` if this device is out
Writer::add_as(&mut self, kit: &SecretKey, action: Action) -> Result<OpId, StoreError>   // `WrongKey` if it is out
Store::ingest(&mut self, incoming: Incoming) -> Result<Ingested, StoreError>   // `TooMuch` beyond rule 10
struct Ingested { added: usize, left: Incoming, missing: BTreeSet<DeviceId>, refused: usize, newer: bool, copied: bool }

// state
State::disputed: BTreeMap<ItemId, BTreeSet<Digest>>   // somebody contested has changed these, agents don't get them

// setup
kit_fits(store: &Store, kit: &SecretKey) -> bool     // whether this kit belongs
replace_kit(store: &mut Store, ring: &Ring, kit: &SecretKey) -> Result<(), SetupError>   // in place of all others
remove_computer(store: &mut Store, id: &DeviceId) -> Result<(), StoreError>   // with `heads_for_removal`
keep_keys_of(kit: &SecretKey, store: &Store, ring: &mut Ring, remote: &dyn Remote) -> Result<(), SetupError>
struct Answers { computer: String, gone: BTreeSet<DeviceId>, back: BTreeSet<DeviceId> }   // no word: nothing changes
Recovery::computers(&self) -> &BTreeSet<DeviceId>    // belong or are contested. Ask for each one whether it is lost
Recovery::removed(&self) -> &BTreeSet<DeviceId>      // the others that are out and could be in again with `back`
Recovery::preview(&self, answers: &Answers) -> Option<Membership>
Recovery::loss(&self, answers: &Answers) -> Option<usize>   // how many changes would not count any more
Recovery::finish(&mut self, keychain: &dyn Keychain, remote: &dyn Remote, answers: &Answers)
    -> Result<&Store, SetupError>

// sync. `forked` in the `Report` has the devices that belong and whose log has more than one end. This device is in it
// once, after something has arrived that was signed with its key and that it did not know (`Ingested::copied`).
```

To remove a computer with a kit, or from an earlier time on, sign an `Action::DeviceRemove` with `Writer::add_as` or
`Writer::add`.

`Store::read_as` is for a brain that is shut out. From then on, this `Store` can only be read. It shows the brain
without the cuts that are against this signer, in the sense that is explained above. The logs of the signers in `ends`
stop at the given changes. So the person can say since when a computer was stolen, without signing anything.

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

A device replaces packs only to take out what was erased, to turn many small packs into one, or if a pack is damaged or
its key does not count any more. It writes everything else from the old packs into a new one, also what it can't make
sense of yet, looks whether that one is really there, and only then deletes the old ones. So nothing gets lost if it
stops in between, or if another device does the same at that moment.

If the files of a device were copied, or came back from a backup, and both go on, all of their changes count. Mytopus
says that this device exists twice, because both can do everything in its name. Nobody can notice a copy that only
reads.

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

Through these tools, an agent only sees the spaces it is allowed to see. `personal` is open to all connected agents. A
newly connected agent sees no other space, apart from those that the person has opened to all agents, also to later
ones. Without a named space, the one that belongs to the folder of the chat is used. Each start of the program can save
at most 120 times.

**The program that agents start** is a copy in `~/.mytopus/bin`. So the settings of the agents still work when the app
is moved, updated or removed. An older version never takes the place of a newer one.

**Tool connections that need a login** start through this program (`mytopus run-tool`). It takes the login from the
keychain and starts the tool, or passes the messages on to a tool on the web. So no login that Mytopus recognizes gets
into a file of an agent. Each computer asks for its logins once.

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
  in the personal folder instead of the address. Only the person can read it, and it is gone as soon as the page is
  open.

The program needs a real terminal, and refuses to start if it finds the signs of a known agent in its environment.

The desktop app opens no port at all.

## Rules for connectors

1. Only touch text between Mytopus markers, or keys that Mytopus itself added.
2. Show the exact difference before the first change, and keep a backup of the original file.
3. Read the file back after writing. If the result is not exactly what was planned, restore the backup.
4. If a file is not in the expected format, change nothing and say so.
5. Disconnecting removes everything that was added and leaves the rest as it is.
6. Never write a login, key or token that is recognized as one into an agent's file, and never copy one out of it.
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
