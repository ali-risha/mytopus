# What the screens can ask for

The screens in `ui/app` know nothing about files, keys or agents. They ask the program, and the program answers with
JSON. There is one function, `call(method, params)`. In the desktop app it is a Tauri command. In the web page that
`mytopus ui` opens, it is `POST /api/<method>`. Both end in the same function in `crates/app`.

## Rules

- All times are milliseconds since 1970. All ids are text. Lists are never `null`.
- `?` marks a field that may be left out of a request. Fields of an answer are always there, sometimes as `null`.
- An error is `{"code": "...", "message": "...", "hint": "..." | null}`. `message` says what happened in plain words,
  `hint` says what to do next. The screens show both as they are. `code` is for the program, see the last section.
- **Everything that comes from an agent, a file or another computer is hostile.** Titles, texts, file names, paths and
  agent names must only be shown as text, never as HTML.
- The screens ask for `state` every few seconds. When `revision` has changed, they load again what is visible.

## Shapes used in several places

```
By      {"who": "person" | "agent" | "import" | "folder", "agent": "claude-code" | null,
         "agent_name": "Claude Code" | null, "session": "..." | null, "computer": "Laptop"}
Diff    [{"file": "SKILL.md" | null, "lines": [{"t": " " | "+" | "-", "s": "text of the line"}]}]
        `file` can also be "Title", "Area", "Tags" or "State". Null is the text of the entry.
        A line with t = "…" stands for lines that were left out because they are the same.
Kind    "fact" | "instruction" | "skill" | "tool" | "agent-file" | "task" | "handoff" | "area"
        "area" only appears in `waiting.list` and `activity.list`: the settings of an area were changed on another
        computer, and the person wants to approve on each computer. Its text says the settings in plain words.
Item    {"id", "kind", "area": "personal", "title", "preview": "first 200 letters", "tags": ["..."], "at", "by": By,
         "waiting": bool, "conflict": bool, "deleted": bool}
Place   {"type": "folder", "path"} |
        {"type": "webdav", "url", "user", "http_ok": bool} |
        {"type": "s3", "endpoint", "region", "bucket", "prefix", "key_id"} |
        {"type": "sftp", "host", "port", "user", "path"}
Kit     {"key": "AGE-SECRET-KEY-PQ-1...", "groups": ["AGE-SECRET-KEY-PQ-1", "ABCDEF", ...], "qr": "<svg ...>",
         "ask": "Type the last 6 letters", "file_name": "Mytopus recovery kit.txt", "file_text": "..."}
Options {"text": bool, "skills": bool, "tools": bool, "extras": bool, "start_note": bool, "unasked"?: bool}
Source  {"kind": "account" | "plugin" | "command" | "project", "name": "..." | null}
Way     "auto" | "ask" | "off"
Sync    {"facts": Way, "rules": Way, "skills": Way, "added_skills": Way, "commands": Way, "tools": Way, "extras": Way,
         "projects": Way}
```

`Source` says where an agent has something from, and is null if the person or the agent just made it. `account`: it came
with the person's account at the maker of the agent. `plugin`: it belongs to the plugin `name`. `command`: it is a
ready-made command, written as a skill so that other agents understand it. `project`: it is in the project folder `name`
and only counts for work there.

`Place` never has a password. Where one is needed (`webdav`, `s3`), it is sent once as `secret` and goes to the keychain
of the computer. `sftp` uses the SSH keys that the computer already has.

An SSH server has to prove who it is. The first time, `copy.check` answers with `ok` false, `problem` null and the keys
of the server in `server_keys`. The person compares one of them with what the owner or the provider of the server names,
and the screens ask `copy.check` again with this `fingerprint` as `trust`. If a server that is already known shows other
keys, `problem` says so and `server_keys` has the new ones. All other requests with this place come after that.

`http_ok` is the person's OK to an address that starts with `http://`. Such an address only works inside the own
network. The brain is encrypted anyway, but others in that network can read the password of the storage. Without this
OK, `copy.check` and `copy.set` refuse the address.

## Start

| Method | Request | Answer |
|---|---|---|
| `state` | `{}` | see below |
| `notices.close` | `{"id"}` | `{}`, the person has seen this notice |
| `setup.look` | `{}` | `{"computer_name", "brain_folder", "keychain": "system" or "file", "agents": [{"id", "name", "installed": bool, "can_be_unasked": bool, "options": Options or null}], "places": [{"label": "OneDrive", "place": Place, "has_brain": bool}]}` |
| `setup.create` | `{"computer_name", "put_aside"?: bool, "take_over"?: bool, "without"?: {"id": time}}` | `{"kit": Kit}` |
| `setup.recover_open` | `{"key", "place": Place, "secret"?, "put_aside"?: bool}` | `{"computers": [Computer], "removed": [Computer], "missing": ["Laptop"], "incomplete": bool}` |
| `setup.recover_look` | `{"remove": ["id"], "back"?: ["id"]}` | `{"changes": number or null}` |
| `setup.recover` | `{"computer_name", "remove": ["id"], "back"?: ["id"]}` | `{}` |
| `setup.join_start` | `{"code", "place": Place, "secret"?, "computer_name", "put_aside"?: bool}` | `{}` |
| `setup.join_status` | `{}` | `{"state": "waiting" or "asking" or "ready" or "refused" or "expired", "check": "123 456" or null}` |
| `setup.join_answer` | `{"yes": bool, "check"?: "123 456"}` | `{}`, or one of the errors `changed` and `exists` |

`state` answers:

```
{"version": "0.1.0", "os": "windows" | "mac" | "linux",
 "phase": "new" | "ready" | "removed" | "contested" | "locked" | "damaged" | "newer",
 "revision": 12,
 "computer": {"id", "name"} | null,
 "again": bool,
 "removed_by": [Doer],
 "waiting": 3,
 "kit_saved": bool,
 "copy": {"on": bool, "label": "OneDrive" | null, "last": time | null, "busy": bool,
          "problem": {"code", "message", "hint"} | null},
 "notices": [{"id", "level": "info" | "warn" | "problem", "message", "hint": "..." | null, "can_close": bool}]}
```

**With the recovery kit**, the set-up has two steps. `setup.recover_open` opens the copy with the key. It fetches
everything, so it can take a while, but it changes nothing. `computers` are the ones that belong to the brain now or are
contested (see below), in the same form as in `computers.list`. `missing` names computers whose changes have not arrived
completely, for example because a cloud drive is still copying. `incomplete` says that there are files which can't be
read yet, because only a part of them is there or because their key has not arrived. Nobody knows what is in them. In
both cases, the person can look again, which is the same request once more, or go on.

Then the person says for each of the `computers` whether they still have it. `setup.recover` finishes the set-up and
shuts out the ones in `remove`. This list always has to be there, `[]` if they still have all of them. A contested
computer that is not in `remove` is in again. What is missing of a computer that is shut out does not count later
either.

`removed` are other computers that another one has removed. Those that were removed with a recovery kit, or that left by
themselves, are not in this list, because nobody can take that back. Most of them are probably just old, but a thief can
have removed one of them. It is only in again if it is in `back`. Then nothing counts that the computer did which had
removed it, from that moment on, so that can be much. `setup.recover_look` says with the same answers how many changes
that would be, or null if nobody can know it. It changes nothing, and it does not notice if the answers don't fit
together. `setup.recover` does: if a computer that stays had removed one that has to come back, the answer is the error
`invalid`, and nothing has changed.

After an error such as `offline` or `busy`, the request can be sent again, also with other answers. After two errors the
person has to open the copy with the key once more: `not_ready` nothing is open any more, because the program was
started again or another set-up began, and `changed` something is not as it was shown. For example, another computer has
joined, or an earlier try with other answers did arrive in the copy. `not_found` is an id that was not in the list.

`phase`: `new` nothing is set up yet, `removed` this computer was removed from the brain, `contested` it was removed by
a computer that was removed itself, so the person has to decide, `locked` its key can't be read from the keychain right
now, `damaged` the files of the brain on this computer can't be read any more, `newer` a newer Mytopus is needed. In the
phases `removed` and `contested`, `removed_by` says who has done it: `Doer` is
`{"id", "name": "Laptop" or null, "at": time}`, and without a name it was a recovery kit. In all other phases it is
empty. On the computer that began the brain, `kit_saved` is false until `recovery.confirm` was successful once. After
joining or restoring it is true at once. `again` says that this computer may be set up again with `put_aside`, although
its brain can be used: it probably exists twice, or was probably removed and can't read that. A notice with `can_close`
can be closed with `notices.close`. Some of them go away earlier, when their reason is gone. All others go away by
themselves.

The start of the `id` of some notices says where the person can do something about it. The screens show a way to the
list of computers for these:

| `id` | What has happened |
|---|---|
| `computer:<id>` | a computer was added somewhere else, or is in again. Asks the person whether that was them. |
| `removed:<id>` | a computer was removed somewhere else. Asks the person whether that was them. |
| `kit:<id>` | a recovery kit was made somewhere else, or is valid again. Asks the person whether that was them. |
| `computers`, `removed`, `kits` | there are more of these than the first five |
| `contested` | computers have removed each other, or somebody who was removed. They are out until the person decides. |
| `no-kit` | no recovery kit can open the brain |
| `twice:<name>` | a computer seems to exist twice |
| `withdrawn:<name>` | a computer was let in here and is shut out again, because of a no on the other side |

`full` says that the brain has nearly as many changes as it can have, or that there is no room left and the computers
can't exchange anything any more. Normal use takes many years to get there.

`lost` says that texts or files are damaged or missing on this computer and in the copy. It comes only when they were
nowhere for half an hour, because a cloud drive can bring them later than the change that they belong to.

`no-key` says that this computer can't read the newest changes, because the others have a key that it did not get.
Either it gets that key as soon as one of them is on, or it was removed while it was away for very long, and can't read
that either. This also comes only after half an hour. The computer can then be set up again, like one that exists twice.

In the phases `locked` and `damaged` the person can set up this computer again: with the recovery kit, from another
computer, or with a new brain. The set-up then needs `put_aside`, which says that the person knows about it. The old
files stay in the data folder, but what had not reached the copy can't be read any more. While the set-up is not
complete, and if it fails, everything stays as it was. `put_aside` never replaces a brain that works, unless `again` is
true. Only `setup.join_start` may do that, because the person then has to say yes on another computer, too. That is how
a computer moves to a new brain.

`setup.create` with `take_over` makes a **new brain that knows everything** this computer knows: all entries with their
older versions, what waits for the person, the areas and the chats. The settings and the connected agents stay as well.
But there is a new recovery kit, no other computer belongs to it, and the copy is off until the person chooses another
place for it. That helps if the old brain can't be made safe again, for example because somebody with a stolen computer
has shut out all the others. It works in the phases `ready`, `removed` and `contested`. On a computer that is shut out,
nothing comes along that those who had shut it out did from then on, except for their chats. `without` names other
computers and since when nothing counts that they did. Of these, no chats come along at all. With 0, nothing comes
along. The old files stay in the data folder. This can take a minute, and if it fails, everything stays as it was.

## Memory

| Method | Request | Answer |
|---|---|---|
| `items.list` | `{"area"?, "kind"?, "query"?, "deleted"?: bool, "offset"?, "limit"?}` | `{"items": [Item], "total"}` |
| `items.get` | `{"id"}` | `{"item": Item, "text", "files": [{"path", "size", "text": "..." or null}], "fields": {}, "heads": ["version"], "versions": [{"version", "at", "by": By, "what": "created" or "changed" or "deleted", "current": bool, "waiting": bool, "rejected": bool}]}` |
| `items.version` | `{"id", "version"}` | `{"title", "text", "diff": Diff}`, the difference to the version before |
| `items.save` | `{"id"?, "kind", "area", "title", "text", "tags"?, "files"?: [{"path", "text"}], "heads"?, "even_if_secret"?: bool}` | `{"id"}` |
| `items.delete` | `{"ids"}` | `{}`, can be undone |
| `items.restore` | `{"ids"}` | `{}` |
| `items.move` | `{"ids", "area"}` | `{}` |
| `items.erase` | `{"id"}` | `{"still_seen": [{"agent_name", "path"}]}`, can't be undone |

`items.save` with `heads` from `items.get` fails with `changed` if somebody else changed the item in the meantime. It
fails with `secret` if the text looks like it has a password or key in it. The person can then decide to save it anyway
with `even_if_secret`. For skills, `text` is the content of `SKILL.md` and `files` are the other text files. Files that
are not named stay as they are.

## Waiting for your OK

| Method | Request | Answer |
|---|---|---|
| `waiting.list` | `{}` | `{"items": [Waiting], "choices": [Choice], "doubles": [Double]}` |
| `waiting.approve` | `{"id", "version", "text"?}` | `{}`. With `text`, the person's own wording is saved instead. |
| `waiting.reject` | `{"id", "version"}` | `{}` |
| `waiting.choose` | `{"id", "version"?, "text"?}` | `{}`, one of the two |
| `waiting.keep` | `{"ids": [], "keep"?}` | `{}`. Deletes all of these except `keep`. Without `keep`, all of them stay, and the person is not asked again. |

```
Waiting {"id", "version", "kind", "area", "title", "by": By, "at", "is_new": bool, "reasons": ["plain sentence"],
         "source": Source or null, "text", "diff": Diff}
Choice  {"id", "kind", "area", "title", "versions": [{"version", "by": By, "at", "text", "diff": Diff}]}
Double  {"id", "kind", "area", "title", "text", "items": [{"id", "title", "by": By, "at"}]}
```

A `Double` is something that is in one area more than once with the same words, the oldest one first. `waiting.keep` needs
the `ids` of all of them, and fails with `changed` if they don't say the same any more. The number `waiting` in `state`
counts all three lists.

A `Choice` is an item that was changed in two places at the same time in ways that don't fit together. The newest
version comes last, and it is the one that is used until the person decides.

## What happened

| Method | Request | Answer |
|---|---|---|
| `activity.list` | `{"before"?: time, "limit"?}` | `{"groups": [Group], "more": bool}`, newest first |
| `activity.undo` | `{"id", "version"}` | `{}` |
| `activity.undo_chat` | `{"agent", "session"}` | `{"undone": 4, "left": [{"id", "title", "why"}]}` |

```
Group   {"key", "by": By, "from", "to",
         "changes": [{"id", "version", "kind", "area", "title", "what": "created" | "changed" | "deleted", "at",
                      "can_undo": bool}]}
```

## Areas

| Method | Request | Answer |
|---|---|---|
| `areas.list` | `{}` | `{"areas": [{"id", "title", "all_agents": bool, "agents": ["claude-code"], "chats": "nothing" or "summaries" or "full", "folders": ["C:\\code\\site"], "counts": {"fact": 12}, "built_in": bool}]}` |
| `areas.save` | `{"id"?, "title", "project"?: bool, "all_agents"?, "agents"?, "chats"?, "folders"?}` | `{"id"}` |
| `areas.delete` | `{"id", "move_to"?}` | `{}`. Without `move_to`, its items are deleted, which can be undone. |

`folders` are folders on this computer. An agent that works in one of them uses this area.

## Agents

| Method | Request | Answer |
|---|---|---|
| `agents.list` | `{}` | `{"agents": [{"id", "name", "installed": bool, "connected": bool, "reviewed": bool, "folder": "path" or null, "options": Options or null, "can_be_unasked": bool, "last_used": time or null, "outdated": bool, "notes": ["plain sentence"], "problem": {"code", "message", "hint"} or null}]}` |
| `agents.preview` | `{"id", "options"?: Options, "remove"?: bool}` | `{"changes": [{"path", "why", "what": "new" or "changed" or "removed", "diff": Diff}], "notes": [], "stamp"}` |
| `agents.connect` | `{"id", "options": Options, "stamp"}` | `{"notes": []}` |
| `agents.disconnect` | `{"id", "stamp"}` | `{"notes": []}` |
| `agents.disconnect_all` | `{}` | `{"problems": [{"agent": "Grok Build (Cursor)", "problem": {"code", "message", "hint"}}]}`, also works on a computer that was removed |
| `agents.look` | `{"id"}` | `{"found": [{"key", "kind", "title", "preview", "path", "known": bool, "problem": "plain sentence" or null, "reasons": ["plain sentence"], "files": ["path"], "source": Source or null, "area": "area id" or null, "left": bool}]}`, what the agent already knows. `reasons` say what looks odd in it, `files` are the other files that belong to it. The screen shows both. |
| `agents.bring_in` | `{"id", "area", "keys": [], "left": []}` | `{"saved": 12, "waiting": 1, "skipped": [{"title", "why"}]}`. So many of the saved things wait for an OK, because something in them looks odd. |

`stamp` comes from `agents.preview`. If the files changed since then, `agents.connect` changes nothing and fails with
`changed`, so nothing is ever written that the person did not see.

`text`: the person's rules and most useful facts in the agent's own instruction file. `skills`: copies of approved
skills. `tools`: connections to tools. `extras`: things that only this agent understands, such as its commands and
themes, for example on a new computer. `start_note`: open tasks and the last handoff at the start of each chat.
`unasked`: the agent uses the tools of Mytopus itself without asking the person each time. It only has an effect if
`can_be_unasked` is true, and only then the screen shows it. Otherwise it is saved as false. A request may leave it out,
and that means false, like in settings from before this option existed. Answers always have it.

**What an agent already knows.** `keys` are the things that the person wants to have in the memory, and `left` the ones
that were shown to them without a tick. Those never come in by themselves later. `keys` may be empty. Every successful
`agents.bring_in` makes the agent `reviewed`: the person has decided about what it already knows, and from then on Mytopus
keeps looking for what is new there, as `sync` in the settings says. In `agents.look`, `area` is only set for something from
a project. It always goes into this area, whatever `area` is for the rest. `left`: the person did not want this, refused it,
or deleted what became of it. The screen shows it without a tick. They can still bring it in.

### Agents that Mytopus does not know

| Method | Request | Answer |
|---|---|---|
| `agents.other` | `{"name", "folder": "path" or null}` | `{"id", "text"}`. The text goes into the settings of the other agent, where its tools (MCP servers) are listed. |
| `agents.text` | `{"id"}` | `{"id", "text"}`, the same text once more. Only for agents that the person added, with or without a folder, otherwise the error is `not_found`. |
| `agents.forget` | `{"id"}` | `{}`, removes such an agent from the list. With a folder, it must not be connected any more, otherwise the error is `not_allowed`. |

Without a `folder`, the agent is in `agents.list` from then on with `connected` true and `options` null.

With a `folder`, it is a custom agent: Mytopus reads what is in this folder and in all folders in it. It is in `agents.list`
with `connected` false, `installed` true and `folder` set, which is null for all other agents. It is connected with
`agents.preview` and `agents.connect` like any other one. Only `text` and `skills` of its `options` count, and all of them
are off at first, because Mytopus can't know whether the agent reads files that it writes.

The error `exists` is about the name. `invalid` is about the folder: its path is not complete, it is not there, or it is a
whole drive, the home folder, a folder of Mytopus, or in the folder of an agent that Mytopus knows.

### Passwords and keys of tool connections

A connection never holds a password itself. It only names one, and each computer keeps its own in its keychain.

| Method | Request | Answer |
|---|---|---|
| `secrets.list` | `{}` | `{"secrets": [{"name", "tools": ["GitHub"], "saved": bool}]}` |
| `secrets.set` | `{"name", "value"}` | `{}` |
| `secrets.delete` | `{"name"}` | `{}` |

A password only goes to the address or the program for which it was typed in. When a connection leads somewhere else,
`saved` is false again. `secrets.set` fails with `not_allowed` while different connections have the same name, for
example in two areas, because nobody can say which of them the password is for.

## Tasks

| Method | Request | Answer |
|---|---|---|
| `tasks.list` | `{"area"?}` | `{"tasks": [{"id", "area", "title", "text", "state": "open" or "claimed" or "done" or "cancelled", "agent_name": "..." or null, "until": time or null, "branch": "..." or null, "files": [], "at"}], "warnings": ["plain sentence"]}` |
| `tasks.save` | `{"id"?, "area", "title", "text"}` | `{"id"}` |
| `tasks.set` | `{"id", "state": "open" or "done" or "cancelled"}` | `{}` |

## Chats

| Method | Request | Answer |
|---|---|---|
| `chats.list` | `{"area"?, "agent"?, "query"?, "offset"?, "limit"?}` | `{"chats": [{"id", "agent", "agent_name", "title", "area", "folder": "..." or null, "started": time or null, "ended": time or null, "messages": 42, "only_summary": bool, "computer", "hit": "text around the word" or null}], "total"}` |
| `chats.get` | `{"id", "offset"?, "limit"?}` | `{"chat": as above, "messages": [{"role": "person" or "agent" or "tool", "text", "at": time or null, "tool": "..." or null}], "total"}` |
| `chats.move` | `{"ids", "area"}` | `{}`, they stay there, also when they go on |
| `chats.erase` | `{"id"}` | `{}`, can't be undone |
| `chats.continue` | `{"id"}` | `{"text"}`, a text to paste into any agent to go on from there |
| `chats.bring_in` | `{}` | `{"added": 12}`, reads older chats of the connected agents, for areas that keep chats |

## Computers and recovery

| Method | Request | Answer |
|---|---|---|
| `computers.list` | `{}` | `{"computers": [Computer]}`, first those that belong to the brain, then the contested ones, then those that were removed |
| `computers.add_start` | `{}` | `{"code": "ABCDE-FGHJK-...", "qr": "<svg ...>", "until"}` |
| `computers.add_status` | `{}` | `{"state": "waiting" or "asking" or "done" or "refused" or "withdrawn" or "expired", "name": "New laptop" or null, "check": "123 456" or null}` |
| `computers.add_answer` | `{"yes": bool, "check"?: "123 456"}` | how it is then, as in `computers.add_status`, or the error `changed` |
| `computers.look` | `{"id", "since"?: time, "back"?: ["id"]}` | `{"added": [{"id", "name", "at"}], "removed": [{"id", "name", "at"}], "kits": [time], "changes": 12, "out": [{"id", "name"}], "back": [{"id", "name"}], "by": "this" or "kit" or null}` |
| `computers.remove` | `{"id", "since"?: time, "back"?: ["id"], "key"?}` | `{"told": bool}`, or the error `wrong` for the key |
| `recovery.new` | `{}` | `{"kit": Kit}`. The old kit works until the new one is confirmed. |
| `recovery.confirm` | `{"typed"}` | `{"told": bool}`, or the error `wrong` |
| `recovery.test` | `{"key"}` | `{"works": bool, "copy": "off" or "works" or "failed", "problem": {"code", "message", "hint"} or null}` |

The test of a kit has four results. `works` is false if it is not the kit of this brain. Otherwise `copy` says whether
it could bring the memory back: `works` it has just opened the first record and the keys of the copy, up to the newest
one, `off` there is no copy, so the kit alone brings nothing back if this computer is lost, and `failed` the copy could
not be opened with it. Only then `problem` says why. If the kit is not the one that this computer knows, and the copy
can't be reached or its newest changes can't be read, the answer is that error and not `works: false`. The kit could be
a newer one. If this computer misses keys that the kit can open, it takes them on the way.

`Computer` is
`{"id", "name", "this": bool, "added": time, "added_by": Doer or null, "last_seen": time or null, "removed": bool, "removed_by": Doer or null, "contested": bool}`.
`added_by` is null for the computer that began the brain. `removed` is also true for a contested computer.

**Removing a computer.** What it did so far still counts, unless the person says `since` when it was not theirs any
more. `computers.look` changes nothing. It says what the person should know before they decide: which computers it has
let in (`added`) and which ones it has removed (`removed`), when it made recovery kits that are still valid (`kits`),
how many of its other changes would not count any more (`changes`), and which other computers would be out (`out`) or in
again (`back`) after that. Computers that it had removed only come in again if the person names them in `back`. `by` is
who can remove it from here: `this` computer, or only the recovery `kit` because this computer is shut out itself. Then
`computers.remove` needs its `key`. With null, only a new brain helps.

`computers.remove` and `recovery.confirm` first ask the encrypted copy for what has happened elsewhere, and then tell it
at once. If it can't be reached, they fail with `offline`, `busy` or another error, and nothing has changed. `told` is
false if the copy was gone right after the change. Then the change is only known here for now, and Mytopus goes on
trying. It is also false if this computer can't read the newest changes. Then nobody knows whether the change counts for
the others. The person must not shut out themself: a `since` before this computer was let in, or before the kit was made
with which they do it, is the error `not_allowed`.

A new computer gets in with a code and a number. The old computer shows the code (`computers.add_start`), and the person
types it on the new one (`setup.join_start`). As soon as both know of each other, their state is `asking` and both show
the same six digits, `check`. Somebody else who has seen the code can pretend to be one of the two, but then the numbers
are different. So the person compares them and says yes on both computers. A yes only counts with the number that was on
the screen, otherwise the answer is the error `changed`.

The `name` is null until the computer is let in. It comes from the other side, so a stranger could write into it
whatever helps them, such as the number that the person sees on their own new computer.

On the new computer, `waiting` with a `check` means that the person has said yes here, and the yes on the other computer
is still missing. A no on one of them ends it for both: the state is `refused`. The new computer also gets `refused` if
somebody else was faster with the code. The old one then asks for that other computer, so the person has to say no
there. Each question for the status also does the next step, so the screens ask every few seconds.

A no always counts, also while a yes is still on its way or right after it. So the screens say how it ended only when
they have the answer to the no. On the old computer, `refused` means that nothing was shared. `withdrawn` means that the
other computer had been let in already: it is shut out again, but it could have copied something. On the new computer,
the error `exists` says that the no came too late, because this computer has just become a part of the brain. If the
person does not want that, they have to remove it on another one. `not_ready` says that it is not joining any more, so
there is nothing left to stop. After every other error, the question is still open.

Somebody who goes away says no as well. The screens send it when the page is left or the window is closed, also while
only the code is shown, so a no has to end the code in every state. Only on the old computer, a yes stays a yes then,
because the program goes on there without the screens. When the window is closed, nobody hears the answer any more. The
program itself does the same when it ends: without a yes that has arrived, that is a no.

## Where the copy is kept

| Method | Request | Answer |
|---|---|---|
| `copy.get` | `{}` | `{"place": Place or null, "suggestions": [{"label", "place": Place, "has_brain": bool}]}` |
| `copy.check` | `{"place": Place, "secret"?, "trust"?: "SHA256:..."}` | `{"ok": bool, "has_brain": bool, "same_brain": bool, "server_keys": [{"kind": "ED25519", "fingerprint": "SHA256:..."}], "problem": {"code", "message", "hint"} or null}` |
| `copy.set` | `{"place": Place or null, "secret"?}` | `{}`. `null` turns it off. |
| `copy.now` | `{}` | `{}`, starts at once, `state` shows how it goes. Also on a computer that is shut out, to see whether it is in again. |

## Settings

| Method | Request | Answer |
|---|---|---|
| `settings.get` | `{}` | `{"theme": "system" or "light" or "dark", "language": "en", "approve_on_each_computer": bool, "sync": Sync, "brain_folder", "data_folder"}` |
| `settings.set` | any of `theme`, `language`, `approve_on_each_computer`, `sync` | `{}`. `sync` has only the kinds that change, the others stay. |
| `export` | `{"path"}` | `{"files": 120}`, everything as readable files in a new folder |
| `open` | `{"what": "brain_folder" or "data_folder"}` | `{}`, shows the folder on the screen |

`sync` says for each kind of thing how it comes from the agents into the memory: `auto` by itself, `ask` after the person's
OK, and `off` not at all. It counts for what Mytopus finds in the files of `reviewed` agents, and for what agents save
themselves. It takes nothing away that is already in the memory. What looks odd always waits for an OK.

| Kind | What | At first |
|---|---|---|
| `facts` | what agents learned about the person | `auto` |
| `rules` | the person's instructions and rules | `ask` |
| `skills` | skills that the person or an agent made | `ask` |
| `added_skills` | skills from the person's account at the maker of an agent, and from plugins | `ask` |
| `commands` | ready-made commands, as skills for the other agents | `ask` |
| `tools` | connections to tools | `ask` |
| `extras` | things that only one agent understands, for the same agent on the person's other computers | `ask` |
| `projects` | rules, skills and commands in the folders of the areas, only for work in that area | `ask` |

## What only the desktop app can do

These are not part of `call`. The screens check whether they are there.

| Function | Answer |
|---|---|
| `pickFolder()` | the path the person picked, or `null` |
| `saveText(name, text)` | `true` if the person saved it |
| `startWithComputer(on?)` | whether Mytopus starts with the computer |

## Error codes

`invalid` the request makes no sense, `not_ready` nothing is set up yet, `not_found`, `changed` somebody changed it in
the meantime, `exists`, `secret`, `too_large`, `wrong` a typed key or code is not right, `busy`, `offline` the storage
can't be reached, `refused` the storage refused the password, `full`, `other_brain` the storage has a different brain,
`agent_file` an agent's file is not as expected, `not_allowed`, `newer`, `no_copy` this needs a place for the copy
first, `internal`.
