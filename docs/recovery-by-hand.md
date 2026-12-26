# Open your brain without Mytopus

Your brain does not depend on Mytopus. The encrypted copy is made of normal files of
[age](https://github.com/FiloSottile/age), a free and well-known program for encryption that has
nothing to do with us. With the copy, your recovery key and `age` you can get everything out, even
if Mytopus no longer exists.

**First look whether you need this page at all:**

- Does Mytopus still run? Then install it, choose **Use my recovery kit**, and you are done.
- Do you still have a computer that used Mytopus? The folder `Mytopus` in your personal folder has
  your brain as normal files. You can copy them.

## What you need

1. **The encrypted copy.** That is the folder `Mytopus encrypted copy` in your cloud drive or on
   your server. Copy the whole folder to your computer first. Some cloud drives show files that are
   not really there yet, so tell yours to download all of them.
2. **Your recovery key** from your recovery kit. It is one long line that starts with
   `AGE-SECRET-KEY-PQ-1`. If you ever made a new kit, only the newest one works.
3. **The program `age`, version 1.3.0 or newer.** Older versions don't know the kind of key that
   Mytopus uses. It is made so that future quantum computers can't break it either.

| Your computer | How to get `age` |
|---|---|
| Windows | `winget install --id FiloSottile.age` |
| Mac with [Homebrew](https://brew.sh) | `brew install age` |
| Linux | Your package manager, for example `sudo apt install age`. Some systems only have an older version, for example Debian 13 and Ubuntu 24.04. |
| All | The files on the [release page of age](https://github.com/FiloSottile/age/releases) |

Open a new terminal afterwards (on Windows: PowerShell) and type `age --version`. It has to say
1.3.0 or newer.

## The short way: a script

You also need [Python](https://www.python.org/downloads/), version 3.9 or newer. Most Linux
computers have it already. A Mac offers to install it when you type `python3`.

1. Download [open-brain.py](recovery/open-brain.py) into your folder for downloads.
2. Open a terminal and start the script. It needs three things: the folder with the copy, the text
   file with your recovery kit, and a new folder for the result.

   Windows (PowerShell):

   ```powershell
   cd ~\Downloads
   py open-brain.py "Mytopus encrypted copy" "Mytopus recovery kit.txt" "My brain"
   ```

   Mac and Linux:

   ```sh
   cd ~/Downloads
   python3 open-brain.py "Mytopus encrypted copy" "Mytopus recovery kit.txt" "My brain"
   ```

   Here, everything is in the folder for downloads. Write a longer path if yours is somewhere else.
   If Windows does not know `py`, write `python`. If you only have the kit on paper, write `-`
   instead of the text file. Then you can type the key. Spaces and small letters don't matter.

The script only reads the copy and never changes it. It sends nothing anywhere. This is what you
get:

| In the new folder | What it is |
|---|---|
| `now` | Everything as it was in the end, laid out like the brain folder |
| `waiting` | What was new or changed, and still waited for your OK |
| `deleted` | Deleted entries with their last content |
| `older` | Earlier versions, and what you had refused |
| `chats` | Your saved chats |
| `list.txt` | Every version with its day, its author and its computer |
| `READ-ME.txt` | An explanation, and all problems, if there were any |

**The new files are not encrypted.** Keep them safe, and delete them when you don't need them any
more.

Good to know:

- What you erased for good in Mytopus does not come back.
- When two computers had changed the same entry at the same time, you get both versions. Mytopus
  itself would show them as one text if they fit together.
- The script does not check who made a change. Mytopus does, and ignores changes from somebody who
  has only an old key, for example from a stolen computer. If that could matter to you, look at the
  names of the computers in `list.txt`, and be careful with skills and connections to tools: these
  can start programs.

### If it does not work

| It says | What it means |
|---|---|
| `This recovery key does not open this copy` | There is a typing mistake, or you made a newer kit later, or this is the copy of another brain. |
| `Changes from … are missing` | The copy is not complete. Maybe your cloud drive has not downloaded everything yet. |
| `… can't be opened` or `… is damaged` | This one file is broken. Everything else still comes out. Many cloud drives keep older versions of a file or a trash, and you may find a good one there. |

## The long way: by hand

You don't even need the script. These steps open all files with `age` and what your computer
already has.

**1. Make a new folder** with the name `brain` in your folder for downloads, next to
`Mytopus encrypted copy`. In there, make a text file `key.txt` that has nothing in it but your
recovery key: the one long line, without spaces.

**2. Open your vault keys.** The files of the copy are not encrypted with your recovery key itself,
but with other keys, the vault keys. Your recovery key opens these.

Mac and Linux:

```sh
cd ~/Downloads
for file in "Mytopus encrypted copy"/keys/*.age; do
  age --decrypt -i brain/key.txt "$file" 2>/dev/null
done > brain/vault-keys.txt
```

Windows (PowerShell):

```powershell
cd ~\Downloads
Get-ChildItem "Mytopus encrypted copy\keys\*.age" | ForEach-Object {
  age --decrypt -i brain\key.txt $_.FullName 2>$null
} | Set-Content brain\vault-keys.txt
```

Most of these files belong to your computers, and your recovery key opens only some of them. That
is normal. Afterwards, `vault-keys.txt` has one or more lines that start with
`AGE-SECRET-KEY-PQ-1`. If it is empty, this recovery key does not fit.

**3. Open everything else.** After the encryption, the files are packed with gzip.

Mac and Linux:

```sh
find "Mytopus encrypted copy/packs" "Mytopus encrypted copy/chats" -name '*.age' |
while read -r file; do
  age --decrypt -i brain/vault-keys.txt "$file" | gunzip > "brain/$(basename "$file" .age).txt"
done
```

If `gunzip` says something about "trailing garbage", that is fine. Behind the content are zeros
that hide its exact size.

Windows (PowerShell):

```powershell
$here = (Get-Location).Path
Get-ChildItem "Mytopus encrypted copy\packs\*.age", "Mytopus encrypted copy\chats\*.age" |
ForEach-Object {
  age --decrypt -i brain\vault-keys.txt -o brain\packed.gz $_.FullName
  $from = [IO.File]::OpenRead("$here\brain\packed.gz")
  $to = [IO.File]::Create("$here\brain\$($_.BaseName).txt")
  $unpack = New-Object IO.Compression.GZipStream($from, [IO.Compression.CompressionMode]::Decompress)
  $unpack.CopyTo($to)
  $unpack.Close()
  $to.Close()
}
```

If you never saved chats, the folder `chats` is missing, and you see a message about it. That is
fine.

**4. Read them.** Each text file has one record per line. Search all of them for a word that you
remember. Lines with `"text"` have what you are looking for. The next part explains the rest.

**5. Delete `key.txt` and `vault-keys.txt`** when you are done. Whoever has one of them and your
copy can read everything.

## For developers: how the copy is built

This is enough to write a reader of your own. [open-brain.py](recovery/open-brain.py) is one in
about 600 lines.

### Files

| File | Content |
|---|---|
| `mytopus.json` | `{"mytopus":1,"id":"…"}`: the number of the format, and a random id of this copy. The only file that is not encrypted. |
| `brain.age` | The first record of the brain |
| `keys/<key>-<holder>.age` | One vault key, for one holder: a computer or the recovery kit |
| `packs/<random>.age` | Changes and contents |
| `chats/<chat>-<n>.age` | A saved chat. Only the file with the highest `n` counts. |
| `pair/…` | Left over from adding a computer. Not needed. |

Names have 32 hexadecimal digits, `n` is a decimal number. All `.age` files outside of `pair` have
one recipient of the type `mlkem768x25519`, as in the
[specification of age](https://c2sp.org/age). `brain.age`, `packs` and `chats` open with one of the
vault keys. An open file in `keys` is a normal key file of `age` with a line break at its end, so
several of them can simply be joined. There is a new vault key whenever a computer is removed or
the kit is replaced.

`brain.age` is JSON. An open pack or chat is gzip with any number of zero bytes behind it. In it is
UTF-8 text with one JSON object per line. An open file never has more than 64 MiB.

Below, `hash(a, b)` is the SHA-256 of `a`, a zero byte and `b`, in hexadecimal digits.

### The first record

`brain.age` is `{"genesis":"<text>","device_sig":"…","recovery_sig":"…"}`. The text is JSON again:
`device` and `recovery` are the public keys of the first computer and of the first kit, each with
the parts `age` and `sign`, and `name` is the name of the computer. The id of the brain is
`hash("mytopus/genesis/v1", text)`.

A computer or a kit has the first 32 digits of
`hash("mytopus/device-id/v1", sign + "\n" + age)` as its id.

### Packs

| Line | Meaning |
|---|---|
| `{"mytopus":1,"vault":"…"}` | Always the first one: the id of the brain |
| `{"op":"<text>","sig":"…"}` | A change. Its text is JSON again. Its id is `hash("mytopus/op-id/v1", text)`. |
| `{"blob":"<name>","salt":"…","text":"…"}` | A content. If it is not text, it has `base64` instead of `text`. The name is the SHA-256 of the salt (32 bytes) and the content. |

The same change and the same content can be in several packs.

### Changes

```json
{
  "v": 1,
  "dev": "7732b22d0ae9cb003cc5741f0f95d50f",
  "seq": 5,
  "prev": "72dc4d089eaad6b65e85547702607d811ca3fb3fde562bc6200b1bb92691c635",
  "seen": { "8f08c089bbc17e323263ddbec2466ac1": 2 },
  "at": 1798258320745,
  "do": { "t": "put", "item": "f23dbf1d0ec04848d712f895", "kind": "fact", "parents": ["72dc…"], "body": "3719…" }
}
```

`dev` is the computer. Only when a computer was added with the recovery kit, it is the kit. `seq`
counts the changes of a computer from 1, and `prev` is the id of the one before. `seen` has the
numbers that it knew of other computers, so you can notice when something is missing. `at` is the
time in milliseconds since 1970. `do` is one of these:

| `t` | Other fields | Meaning |
|---|---|---|
| `put` | `item`, `kind`, `parents`, `body`, `ok`, `hold` | A new version of an entry. `parents` are the ids of the versions that it takes the place of, `body` is the name of its content. |
| `delete` | `item`, `kind`, `parents`, `by` | The entry is deleted. |
| `forget` | `item`, `blobs` | The entry is erased for good, with these contents. |
| `forget-chat` | `chat` | A chat is erased. |
| `approve`, `reject` | `item`, `op` | The person said yes or no to the version with this id. |
| `device-add` | `key`, `name` | A computer was added. |
| `device-remove` | `device`, `last` | A computer was removed. Its changes after the number `last` don't count. |
| `recovery-set` | `key`, `proof` | There is a new recovery kit. |
| `epoch` | `key`, `proof` | There is a new vault key. The proof shows that the computer really had it. |

The kinds are `fact`, `instruction` (a rule), `skill`, `tool` (a connection to a tool),
`agent-file` (an own file of an agent), `task`, `handoff` and `space` (the settings of an area).

### Contents

The `body` of a version is JSON:

```json
{
  "space": "work",
  "name": "weekly-report",
  "text": "…",
  "tags": ["…"],
  "files": { "scripts/make.py": { "blob": "aef7…", "size": 16 } },
  "fields": { "…": "…" },
  "by": { "how": "agent", "agent": "codex", "session": "…" },
  "created": 1798259220745
}
```

`space` is the area, `name` the title, and `files` leads to further contents. `how` is `person`,
`agent`, `import` (from the files of an agent) or `folder` (a change in the brain folder). Empty
parts are left out.

### Which version counts

1. Leave out changes of computers that were never added, and those of a removed computer after its
   `last` number. The first computer is in `brain.age`. A kit can add computers until there is a
   newer kit.
2. Leave out entries with a `forget`.
3. A version needs an OK if its kind is not `fact`, `task` or `handoff`, or if it has `hold`. It has
   one if it says `ok` itself, or if the newest decision about it is `approve`. Without a decision
   it waits, and after a `reject` it does not count.
4. Of the versions that count, take those that no other one has as a parent, also not over several
   steps. Normally there is one. If there are several, two computers made changes at the same time.
   A deletion loses against a version with a content.

### Chats

The first line is `{"mytopus":1,"by":"<computer>","sig":"…"}`. The second one describes the chat:
`agent`, `title`, `area`, `folder`, `started`, `ended`, `computer`, and `only_summary` if just the
first request and the last answer were kept. All further lines are messages with `role` (`user`,
`assistant` or `tool`), `text`, and sometimes `at` and `tool`.

### Signatures

The signatures are Ed25519, in hexadecimal digits. The public keys are the `sign` parts of the
keys. Every signed text has three parts with a zero byte between them. Some of them are empty.

| Signature | Signed by | The three parts |
|---|---|---|
| `device_sig` and `recovery_sig` in `brain.age` | The first computer, the first kit | `mytopus/genesis/v1`, empty, the text of the first record |
| `sig` of a change | The computer or the kit in `dev` | `mytopus/op/v1`, the id of the brain, the text of the change |
| `proof` of a new kit | The new kit | `mytopus/recovery/v1`, the id of the brain, empty |
| `sig` of a chat | The computer in `by` | `mytopus/chat/v1`, the id of the brain, everything after the first line |

### Test it

There is a small program that makes a made-up brain with several computers, a replaced recovery kit
and saved chats. The test opens it with the script and compares the result with what went in:

```
cargo run -p mytopus-core --example sample_storage -- sample
python docs/recovery/test_open_brain.py sample
```
