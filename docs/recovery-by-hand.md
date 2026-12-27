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

1. **The encrypted copy.** That is normally the folder `Mytopus encrypted copy` in your cloud drive
   or on your server, or a folder that you chose yourself. There is a file `mytopus.json` in it.
   Copy the whole folder to your computer first. Some cloud drives show files that are not really
   there yet, so tell yours to download all of them.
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
| `not-trusted` | What does not count, with a folder for each computer that it comes from. Most people don't have this one. |
| `list.txt` | Every version with its day, its author and its computer |
| `READ-ME.txt` | An explanation, which computers belong to your brain, and all problems, if there were any |

**The new files are not encrypted.** Keep them safe, and delete them when you don't need them any
more.

Good to know:

- What you erased for good in Mytopus does not come back.
- When two computers had changed the same entry at the same time, you get both versions. Mytopus
  itself would show them as one text if they fit together.
- After you remove a computer, nothing that it writes counts any more. If it wrote something all the
  same, you find that in `not-trusted`. Read it with care: somebody else could have written it, for
  example a thief. Don't give it to an agent. Skills and connections to tools can start programs.
- Every change is signed. Mytopus checks the signatures, but the script can't. So somebody with an
  old key, for example from a stolen computer, could write something in the name of another one of
  your computers, and the script would not notice. If that could matter to you, look through
  `list.txt` for things that you don't know.

### If it does not work

| It says | What it means |
|---|---|
| `This recovery key does not open this copy` | There is a typing mistake, or you made a newer kit later, or this is the copy of another brain. |
| `Changes from … are missing` | The copy is not complete. Maybe your cloud drive has not downloaded everything yet. |
| `… can't be opened` or `… is damaged` | This one file is broken, or one is missing in the folder `keys`. Everything else still comes out. Many cloud drives keep older versions of a file or a trash, and you may find a good one there. |
| `Nobody can say whether … belongs to the brain` | Computers have removed each other. See [the next part](#if-computers-have-removed-each-other). |
| `This recovery kit never got the key for some files` | That is normal after a theft. Whoever has the stolen computer makes a key of their own, and a new recovery kit does not get it. Mytopus saves what counts once more, in other files. |
| `Changes from … can't be right` | Somebody else has put them into your copy. You can ignore them. |

### If computers have removed each other

Say that somebody steals your tablet. You remove it on your laptop. At the same time, the thief
removes your laptop on the tablet. Now each of them says that the other one does not belong to your
brain, and nobody can tell from the files who is right. So Mytopus trusts neither of them until you
decide. The script does the same, and tells you their names.

- **If Mytopus still runs, decide there.** Open it on a computer that still belongs to your brain,
  or choose **Use my recovery kit** on a new one. Remove the computer that you don't have any more,
  and say which ones are still yours. Then what they wrote counts again.
- **If you can't start Mytopus any more,** look into `not-trusted`. It has one folder for each of
  these computers. You know which one was in your hands, so take what you need from its folder. Be
  careful with the others.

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
fine. If a computer of yours was stolen once, `age` may say `no identity matched` for a few files.
That is normal, too: the thief made a key of their own.

**4. Read them.** Each text file has one record per line. Search all of them for a word that you
remember. Lines with `"text"` have what you are looking for. The next part explains the rest.

**5. Delete `key.txt` and `vault-keys.txt`** when you are done. Whoever has one of them and your
copy can read everything.

## For developers: how the copy is built

This is enough to write a reader of your own. [open-brain.py](recovery/open-brain.py) is one in
about 950 lines.

### Files

| File | Content |
|---|---|
| `mytopus.json` | `{"mytopus":1,"id":"…"}`: the number of the format, and a random id of this copy. The only file that is not encrypted. |
| `brain.age` | The first record of the brain |
| `keys/<key>-<holder>.age` | One vault key, for one holder: a computer or the recovery kit |
| `packs/<random>.age` | Changes and contents |
| `chats/<chat>-<n>.age` | A saved chat. Of several files, the one with the highest `n` counts that can be opened and is signed by a computer of the brain. |
| `pair/…` | Left over from adding a computer. Not needed. |

Names have 32 hexadecimal digits, `n` is a decimal number. All `.age` files outside of `pair` have
one recipient of the type `mlkem768x25519`, as in the
[specification of age](https://c2sp.org/age). `brain.age`, `packs` and `chats` open with one of the
vault keys. An open file in `keys` is a normal key file of `age` with a line break at its end, so
several of them can simply be joined. But try each of them first: with one line that is nonsense,
`age` does not use the others either. There is a new vault key whenever a computer is removed or the
kit is replaced.

A computer that does not belong to the brain can also make a vault key. The kits that come later
don't get that one, so they can't open the files with it. Mytopus writes what counts in them again
with a good key. A reader should say that such files are there.

`brain.age` is JSON. An open pack or chat is gzip with any number of zero bytes behind it. In it is
UTF-8 text with one JSON object per line. An open file never has more than 64 MiB.

Below, `hash(a, b)` is the SHA-256 of `a`, a zero byte and `b`, in hexadecimal digits.

### The first record

`brain.age` is `{"genesis":"<text>","device_sig":"…","recovery_sig":"…"}`. The text is JSON again:

| Field | Meaning |
|---|---|
| `v` | The number of the format, 1 |
| `nonce` | A random number, so that no two brains have the same id |
| `at` | The time in milliseconds since 1970 |
| `device`, `recovery` | The public keys of the first computer and of the first kit, each with the parts `age` and `sign` |
| `name` | The name of the first computer |
| `key` | The id of the first vault key |

These are the ids. All but the first one are the first 32 digits of the hash:

| Id of | Hash |
|---|---|
| the brain | `hash("mytopus/genesis/v1", text)` |
| a computer | `hash("mytopus/device-id/v1", sign + "\n" + age)` |
| a recovery kit | `hash("mytopus/kit-id/v1", sign + "\n" + age)` |
| a vault key | `hash("mytopus/key-id/v1", its public key for age)` |

In the names of the files in `keys`, a kit has the id that a computer with the same key would have.
Everywhere else it has the id of a kit.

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
  "dev": "bea5a27f06063d7e11dd037ade24a3bc",
  "seq": 2,
  "prev": ["399c42aa0c7651e069858da8df9d2bbb56fa55d9844e273e56c031e91a3067a9"],
  "seen": { "137d41b582784a48b7d389ca335654e8": ["861bd1d8…"], "367e7a334dea6f0db40bb24746dcd33b": ["2d187819…"] },
  "at": 1798316322544,
  "do": { "t": "put", "item": "ab917e8312bdd56e728f95d2", "kind": "fact", "body": "944cf86c…", "ok": true }
}
```

| Field | Meaning |
|---|---|
| `v` | The number of the format, 1. Only a newer Mytopus can read a change with a higher one. |
| `dev` | Who signed the change: the id of a computer or of a recovery kit |
| `prev` | The ids of the last changes of the same signer. Normally that is one. There are more if the files of a computer were copied and both went on. The first change has none. |
| `seq` | One more than the highest `seq` in `prev`, or 1 |
| `seen` | The ids of the last changes of all others that this computer knew, by their signers. Left out are those that one of them had seen in its turn. |
| `at` | The time in milliseconds since 1970, by the clock of the signer |
| `do` | What the change does |

So each change names others by their ids. If one of these is not in the copy, then something is
missing. The *past* of a change is everything that it names, and the past of all that.

`do` is one of these:

| `t` | Other fields | Meaning |
|---|---|---|
| `put` | `item`, `kind`, `parents`, `body`, `ok`, `hold` | A new version of an entry. `parents` are the ids of the versions that it takes the place of, `body` is the name of its content. |
| `delete` | `item`, `kind`, `parents`, `by` | The entry is deleted. |
| `forget` | `item`, `blobs` | The entry is erased for good, with these contents. |
| `forget-chat` | `chat` | A chat is erased. |
| `approve`, `reject` | `item`, `op` | The person said yes or no to the version with this id. |
| `device-add` | `key`, `name` | A computer was added. `key` is its public key, with `age` and `sign`. |
| `device-remove` | `device`, `last` | The computer with the id `device` was removed. `last` has the ids of its last changes that still count. If it is empty, none of them counts. |
| `recovery-set` | `key`, `proof`, `old` | There is a new recovery kit with this public key. `old` has the ids of the kits that it takes the place of, and for each of them the ids of the last changes that still count, as in `last`. |
| `epoch` | `key`, `proof` | There is a new vault key with this id. The proof shows that the signer really had it. |

The kinds are `fact`, `instruction` (a rule), `skill`, `tool` (a connection to a tool),
`agent-file` (an own file of an agent), `task`, `handoff` and `space` (the settings of an area).

`prev`, `seen` and the `parents` of a `put` are left out if they are empty, and `ok` and `hold` if
they say no. Whoever signs a `device-add` can write any name. So clean it before you show it.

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
`agent`, `import` (from the files of an agent) or `folder` (a change in the brain folder). There can
also be `"hidden": true`, which means that there were hidden characters in the text. Empty parts are
left out.

### Which changes count

Somebody with a stolen computer can sign changes, too, and can remove your other computers. The
rules that decide in every case are in the design document:
[Who belongs to the brain](design.md#who-belongs-to-the-brain).

Normally nobody quarrels, and these three rules are enough:

1. The first computer and the first kit are in `brain.age`. A change of anybody else only counts if
   its past has a `device-add` or a `recovery-set` that counts and that brings in its signer.
2. A `device-remove` shuts out a computer, and a `recovery-set` shuts out the kits in `old`. Of
   their changes, only the ones in `last` or `old` count, and those before them, along `prev`. A kit
   in the place of a computer means nobody, and so does a computer in the place of a kit.
3. Of what a kit has signed, only `device-add`, `device-remove` and `recovery-set` count.

Then look whether every `device-remove` and every `recovery-set` counts. If so, the result is right.
If not, somebody who was shut out has shut out others. Then you need the full rules. Or tell the
person that there is a quarrel in this brain that you can't decide.

Whoever is in `brain.age` or was brought in by a change that counts belongs to the brain, unless
somebody has shut them out.

Mytopus also throws away changes that can't be right, for example because of a wrong signature or a
wrong `seq`, and everything that names them. That is rule 3 in the design document. The limits are:
a text has at most 1,048,576 bytes, `seq` is at most 2^40, and `at` is between 0 and
253402300799999, which is the end of the year 9999.

### Which version counts

1. Leave out all changes that don't count, whatever they do. But show the person what is in them.
2. Leave out entries with a `forget`.
3. A version needs an OK if its kind is not `fact`, `task` or `handoff`, or if it has `hold`. It has
   one if it says `ok` itself, or if the newest decision about it is `approve`. Without a decision
   it waits, and after a `reject` it does not count.
4. Of the versions that count, take those that no other one has as a parent, also not over several
   steps. Normally there is one. If there are several, two computers made changes at the same time.
   A deletion loses against a version with a content.

### Chats

The first line is `{"mytopus":1,"by":"<computer>","sig":"…"}`. Only trust a chat if the computer in
`by` belongs to the brain. When a computer is removed, another one signs its chats again.

The second line describes the chat: `agent`, `title`, `area`, `folder`, `started`, `ended`,
`computer`, and `only_summary` if just the first request and the last answer were kept. `hands` are
the computers that had signed the chat before. All further lines are messages with `role` (`user`,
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

There is a small program that makes two made-up brains. The first one has several computers, a
theft, a replaced recovery kit and saved chats. In the second one, two computers have removed each
other. The test opens both with the script and compares the result with what went in. It also
compares who belongs to the brain and which changes count with what Mytopus says, for these two and
for some hundred random histories:

```
cargo run -p mytopus-core --example sample_storage -- sample
python docs/recovery/test_open_brain.py sample
```
