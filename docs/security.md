# Security

> [!WARNING]
> **This is a first version (0.1.0), and nobody from outside has checked its security yet.** What you read here is what
> we built and tested ourselves, and we can be wrong. Connecting agents and reading their files was only tested with
> made-up samples, and not with the agents themselves. Please don't rely on Mytopus for anything that you could not
> replace.

This page says what Mytopus protects your memory against, and what it does not protect against. The first part is for
everybody. The second part, [In detail](#in-detail), is for people who know about security.

Did you find a mistake? [SECURITY.md](../SECURITY.md) says how to tell us in private.

- [In short](#in-short)
- [Who could do what?](#who-could-do-what)
- [What you can do](#what-you-can-do)
- [What Mytopus does not protect against](#what-mytopus-does-not-protect-against)
- [If computers shut out each other](#if-computers-shut-out-each-other)
- [If somebody had your old recovery kit](#if-somebody-had-your-old-recovery-kit)
- [In detail](#in-detail)

## In short

- **The copy in another place is encrypted** before it leaves your computer. Only your own computers and your recovery
  kit can open it. Whoever runs the place can't read it, and Mytopus uses nothing that they put there themselves.
- **On your own computer, your memory is not encrypted**, except for saved chats. You can read it with any program, and
  so can every program that runs there under your name.
- **New rules, skills and connections to tools wait for your OK.** Facts, tasks and handoff notes of an agent count at
  once, and you can undo them.
- **What an agent looks up goes to the AI behind this agent**, like everything else in your chats with it.

## Who could do what?

| Who | What stops them | What they can still do |
|---|---|---|
| **The company that runs your cloud drive or server**, or somebody who gets in there | The copy is encrypted, and every change in it is signed by one of your computers. Mytopus ignores everything else. | See how many files there are, about how big they are and when they change, and work out how many computers you have. Delete the copy, or hold back new files. |
| **Somebody who has your computer** | The password of your computer and the encryption of its disk. Neither comes from Mytopus. | Without these two: read everything on it, and act in your name until you [remove this computer](guide.md#a-computer-is-lost-or-broken). They could also [shut out your other computers](#if-computers-shut-out-each-other). |
| **Somebody who has your recovery kit** | The kit alone opens nothing. They need the files of the copy, too. | With both: read everything, add a computer of their own, or shut out yours. Mytopus tells you when that happens. |
| **Somebody who saw the code** with which you add a computer | They also have to get into the place of your copy. And both computers show a number that you compare. | Nothing, if you say no when the numbers are different. |
| **Somebody with another account on your computer** | They can't read the files of Mytopus, unless they are an administrator. The page of `mytopus ui` opens only with a code that works once. | See that Mytopus runs. |
| **Somebody in the same network**, for example in a café | The connection to the place of the copy is encrypted, and Mytopus opens no door into the network. | See which server you use. |
| **A computer that you removed** | It gets no new keys, and nothing that it saves counts any more. | Keep what was on it before. As long as it gets into the place of your copy, [shut out your other computers](#if-computers-shut-out-each-other) until you decide. |
| **A web page, an e-mail or a document** with a hidden order that one of your agents reads | Rules, skills and connections wait for your OK, unless you have changed that in the settings. Mytopus looks for typical orders in every text that an agent wants to save. | Get a false fact into your memory, or an order that Mytopus does not recognize. You see on the first page what was saved, and can undo it. |
| **A skill or a tool that wants to do harm** | It waits for your OK, unless you have changed that in the settings, and Mytopus shows what it starts and where it connects to. | After your OK: everything that your agent can do. |
| **A harmful program on your computer** | Nothing in Mytopus. | Everything that you can do yourself. |

## What you can do

1. **Encrypt the whole disk of every computer.** That is called BitLocker or device encryption on Windows, FileVault on
   a Mac, and LUKS on Linux. Then your memory is safe if a computer is lost while it is off.
2. **Keep your recovery kit in two places, and never next to the copy.**
3. **Protect the place of the copy.** Use a good password there, and confirm each login with your phone if the company
   offers that.
4. **Read before you say OK**, most of all which program is started and which address a connection has. If you don't
   understand something, say no. Do the same before you bring in what an agent already knows, and think twice before
   you let skills and connections come in by themselves.
5. **Look at the first page now and then.** There you see what your agents saved.
6. **Look at the page Computers now and then.** Remove every computer that you don't know or don't use any more. A lost
   one should go at once. If somebody else could have it, first change the password of the place where your copy is.
7. **Give an agent only the areas that it needs**, and don't put anything into your memory that an agent must never see.
   Passwords belong in a password manager.

## What Mytopus does not protect against

- **Programs on your computer that run under your name.** They can read your memory like any other file of yours, change
  the files of your agents, and use Mytopus as you do.
- **Your own agents.** Many agents can read files and start programs on your computer. So
  [an area is not a lock](guide.md#keep-things-apart-with-areas), and the question for your OK stops an agent that is
  too eager, but not one that wants to get around it.
- **The company behind an agent.** What an agent looks up goes there. Areas help you to decide what an agent gets from
  Mytopus.
- **Orders that nobody recognizes.** In a test with made-up orders, Mytopus found about 8 of 10 that were written in
  usual words, but only 2 or 3 of 10 in unusual words. In saved chats, it does not point out orders at all.
- **Passwords that look like any other word.** Mytopus takes out or refuses what it recognizes. That is not everything.
- **Copies that are out of reach.** What you erase for good is gone from Mytopus, on all your computers and in the copy.
  An agent can still have it in its own memory, and a backup of your computer, too. A cloud drive can keep deleted files
  for a while. They are encrypted, but your computers and your kit could still open them. And if you set up a computer
  again, Mytopus only puts its old files aside, into a folder `old-…` in `.mytopus`. What you erase after that is still
  in there until you delete this folder.
- **Somebody who deletes the copy.** As long as you have one of your computers, nothing is lost, because each of them
  has everything.
- **A harmful program that pretends to be Mytopus.** Mytopus is [not signed yet](../README.md#get-mytopus), so your
  computer can't tell the difference. Take it only from the page with the releases.
- **Losing everything at once.** Without your computers and without your recovery kit, nobody can open the copy.

## If computers shut out each other

All your computers have the same rights. You can remove a stolen one from each of the others, and whoever has it can
remove yours. Mytopus can't know who of you is right, and clocks can be wrong. So it keeps to this:

- **Whoever was removed gets nothing new, and can let nobody in.** The only thing that still works is to shut out
  others, and only from a computer that gets into the place of your copy.
- **If one removed computer has removed another one, both are shut out until you
  decide.** On such a computer, Mytopus says **This computer is shut out until you decide**. What is stored there stays
  there.
- **You decide on a computer that nobody has removed.** The first page tells you about it. Go to **Computers**, remove
  the wrong one, and tick the ones that you still have. They are in again, and what the wrong one did after removing
  them does not count any more. Did that include all your computers? Then click **Decide here** on one of them, and use
  your recovery kit.
- **Until then, your agents don't get what one of these computers has changed**, because it could be from somebody else.

So **first change the password of the place where your copy is**, and then remove a stolen computer. Whoever gets in
there can shut out your computers again, and also your recovery kit. They can never read anything new that way. But if
nobody is left who can decide, you need a new brain, as in the next part. What is on your computers is not lost.

## If somebody had your old recovery kit

You can make a new recovery kit at any time. After that, the old one opens nothing that is saved from then on, and it
can't add a computer any more. Three things can't be taken back:

- **What was there before.** Whoever had the old kit, and the files of the copy while this kit was valid, could read all
  of it and could have kept it.
- **Shutting out your computers.** Somebody who had the old kit *and* the files from that time, and who can still change
  files in this place today, can [shut out all your computers](#if-computers-shut-out-each-other).
- **A trick with a computer that starts from nothing.** If you ever have to use your new recovery kit on a new computer,
  this computer knows nothing yet. It has to believe what it finds in the place of the copy. Somebody who had the old
  kit *and* the files from that time, and who can still change files in this place today, could show it an older state,
  with a computer of their own among yours. Your other computers don't fall for that, and neither does one that you add
  with a code from another computer.

So if somebody could really have had both, change the password of the place where your copy is, and then
[start a new brain](guide.md#somebody-else-had-a-computer-and-your-recovery-kit). It has other keys, a new recovery kit
and a new place, and it knows everything that this computer knows. You can leave out what a lost computer saved after a
certain day, or everything from a computer that you don't know. It does not come back through the files in the folder
`Mytopus` either. Rules and skills that somebody wrote into these files themselves wait for your OK. The old brain is
not changed: its files stay on this computer in a folder `old-…` in `.mytopus`, and in the old place. Delete both when
everything works.

Two things to know about it:

- **A day comes from the clock of the other computer, and a thief can set that clock.** So also look at the list of your
  computers there, and at your newest entries afterwards. Chats have no day that Mytopus could go by. So none of the
  chats that such a computer saved or changed come along, also not older ones.
- **If the old brain on a computer can't be opened any more**, Mytopus can't tell which files in the folder `Mytopus` it
  wrote itself. When you set up this computer again, all of them come in, and that can include facts from somebody else.

## In detail

The rest of this page uses the words of the code. [How Mytopus works](design.md) explains how the parts fit together,
and [Open your brain without Mytopus](recovery-by-hand.md) describes every file format.

### What there is to protect

| What | Where it is | How it is kept |
|---|---|---|
| Your memory with all older versions | `~/Mytopus`, and `vault/`, `history.git/`, `checkout.json` and `old-<time>/` in `~/.mytopus` | Not encrypted. On a Mac and on Linux, only you can read these files (0600, folders 0700). On Windows, they have the permissions of your personal folder. |
| Saved chats and the list of their titles | `~/.mytopus/vault/chats` | Encrypted. A search opens them in memory only. |
| The key of this computer | The password store of the system | On a system without one, in a file in `~/.mytopus/secrets` that only you can read. The app says so. |
| The vault keys, which encrypt the copy and the chats | `~/.mytopus/vault/keys`, and `keys/` in the storage | Each of them is encrypted for every computer and for the recovery kit. |
| The recovery kit | Wherever you put it | Mytopus shows it and never stores it. |
| Passwords for tools and for the storage | The password store of each computer | In a connection to a tool, Mytopus puts a label in the place of every login that it recognizes. So these never get into the brain, the copy, or a file of an agent. A password that looks like any other setting is not recognized. |
| The files of agents as they were before Mytopus changed them | `~/.mytopus/backups` | Not encrypted. If an agent keeps a login in such a file, the backup has it, too. It is deleted when the agent is disconnected. |

### Keys

- Each computer has one secret: an [age](https://age-encryption.org) identity with a post-quantum hybrid key. Its
  Ed25519 key for signatures is derived from the text of this identity with HKDF-SHA256.
- The recovery kit is a key of the same kind. So the printed text is all that is needed.
- The id of a computer or a kit is a hash of both public keys and of which of the two it is. So nobody can use a known
  id with another key, or a kit as if it was a computer.
- A vault key is an age identity, too. All files with your data are encrypted for the newest one that nobody who was
  removed can have.
- A new vault key is made as soon as somebody is out who could have the newest one, so after a removal and for each new
  kit. Older vault keys stay, because the older files need them. Those files are not encrypted again.
- A vault key is only used after a computer that belongs to the brain has announced it in a signed change, with a proof
  that nobody can make without this key.
- A computer passes a vault key on only when it knows everything that the maker of this key knew, also who was removed.
  A computer that has not heard of a removal yet still uses the older key. So whoever has the removed one could read
  what this computer writes until then.
- All keys come from the random generator of the operating system. In memory, they are overwritten after use as far as
  the libraries allow it.

### Changes

- Everything that happens is one signed change. The signature covers a fixed text for this purpose, the id of the brain
  and the exact text of the change. So nothing that is signed can be used in another brain or for another purpose.
- A change names its content only by the SHA-256. Each content starts with 32 random bytes, so the hash says nothing
  about it, and a content can be erased without breaking a signature.
- Each change names the one before it, and the newest changes of the other computers that its author had seen, by their
  hashes. It is used only when all of them are there. If one is missing, Mytopus says whose changes are still on their
  way. So nobody can take a change out of the middle, or put one in later as if it had been there before.
- If the files of a computer were copied and both copies go on, the changes of both count, and you are told that this
  computer seems to exist twice. Whoever has the copy can do everything in its name, until you remove this computer and
  add it again. A copy that only reads can't be noticed.
- Changes are signed, then compressed, then filled up with zeros to a rounded size, then encrypted. The names of these
  files are random.

### Who belongs to the brain

- The first record is signed by the first computer and the first recovery kit. Its hash is the id of the brain.
- From then on, every computer of the brain can add and remove computers and replace the kit, and so can whoever has the
  kit. **All of them have the same rights.** Each computer works out by itself who belongs to the brain, from the signed
  changes alone. All of them get the same result, no matter in which order they hear of the changes. The exact rules are
  in [How Mytopus works](design.md#who-belongs-to-the-brain).
- **Adding a computer.** Both computers leave messages for each other in the storage, encrypted with a one-time code
  that has 125 random bits and works for 30 minutes. In case somebody saw this code, both computers also show a number
  with six digits, and the person has to say yes on both. The number depends on all messages, and on a random value that
  the first computer keeps to itself until it has settled on one new computer. So somebody in between can't try until
  their number fits. They have one chance in a million. The first computer signs its answer with the key that is part of
  this number. The answer also names the newest changes that the first computer knows. The new one waits for all of
  them, so nobody can show it a state in which a removed computer still belongs.
- **Removing a computer.** The change names the last changes of the removed one that still count. What it signs beyond
  them does not count, and neither does a computer that it adds there. The encrypted keys for it are deleted from the
  storage. The other computers have to hear of a removal, so it only works while the storage can be reached: Mytopus
  gets everything new from there, signs the removal, and sends it at once. The same goes for a new kit. Saved chats are
  not part of these changes. The ones that another computer had already received from the removed one stay until you
  erase them. The others don't count any more. A computer that was switched off for very long may not have the key to
  read that it was removed. Then it tells you that it can't read the newest changes, and what it saves reaches nobody.
- **If computers remove each other**, a removal by somebody who is out does not count, but it still *holds*: whoever it
  names stays out, too. It becomes void as soon as somebody decides against it who knows of it and is not out, or who
  has the recovery kit. Whoever is out can't make anything void, and can't let anybody in. So a thief who can write into
  the storage can stop your computers, but gets no new key. An addition or a new kit by somebody who is out does
  nothing.
- **Restoring with the kit.** The new computer opens the vault keys with the kit, and checks that this kit belongs to
  this brain, that it was not replaced, and all signatures. Until then, nothing changes in the storage. Now you say for
  each of your computers whether you still have it. Those that are gone are removed with the key of the kit before there
  is a new vault key, so they never get it. What had not arrived from them by then does not count later either. If your
  computers had shut out each other, those that you still have are in again.

### The storage

Mytopus does not trust the storage. Everything that comes from there has a size limit. Apart from the small file
`mytopus.json`, it is only used after it could be decrypted with a key of this brain, and after the signatures and the
order of the changes were checked. Names that don't follow the rules are ignored. Files in the storage are never
changed, only added and deleted.

What the storage provider can see:

- the number of files, their rounded sizes (at most 12 % larger than the content, and at least 4 KiB), and when they
  come and go,
- how many computers and recovery kits can open the brain now, and how many vault keys there are, from the names of the
  files in `keys/`,
- which files belong to the same chat, and how often it changed. The name is a keyed hash and says nothing else,
- when a computer is added.

What the storage provider can do:

- **Delete or damage files.** Your computers put back what is missing or can't be opened any more, as long as one of
  them has it. They see at once if a file is gone or has another size. Other damage they only see when they read the
  file again, for example when a computer is added or restored. A recovery says which files it could not read before
  anything is decided.
- **Slow your computers down, or stop the copy.** Whoever can write there can also leave thousands of useless files, or
  a file that says that the copy was made by a newer Mytopus. Then your computers ask for an update and send nothing
  until this file is gone, and you can't remove a computer until then. Your memory on them is not affected. With a new
  file that can't be read, they can also stop a recovery, so that you have to look at your computers once more.
- **Hold back files.** Mytopus notices this as soon as a later change arrives whose author had seen the missing one. It
  can't notice newest changes that nobody else has seen, and it does not check chats for this.
- **Show an old state** to a computer that is restored with nothing but the recovery kit. This computer can't know that
  something newer existed. Together with a computer that you removed, or with a replaced kit, this can go further, see
  [above](#if-somebody-had-your-old-recovery-kit). After restoring, look at the page **Computers** and at your newest
  entries.

### Connections

- Mytopus connects only to the storage that you chose, and to tools on the web that you connected, if they need Mytopus
  for their login. It does not look for updates and sends no data about its use.
- Web folders and S3 go through `https` with TLS 1.2 or 1.3. The certificates are checked against the list of Mozilla
  that is built in. A server with a certificate that it made itself is refused.
- `http` is only possible after a clear warning, and only to this computer or a private network. The copy is encrypted
  even then, but others in this network could read the password of a web folder.
- A login is never sent to another server, also not if the first one asks for that.
- If a tool on the web repeats its login in an answer, for example in an error, the agent reads “[login hidden by
  Mytopus]” instead. Otherwise the login would get into the chat, and from there to the company behind the agent. This
  does not work for logins with fewer than 8 characters, or if the server changes the login in an unusual way. Tools
  that are programs on this computer answer the agent directly, so Mytopus can't do this for them.
- For SSH, Mytopus uses the OpenSSH programs of the computer, with a list of known servers of its own. A new server has
  to be confirmed by the person, and one that suddenly has another key is refused. Only logins with an SSH key work.

### Agents

- Agents talk to a program (`mytopus mcp`) that they start themselves. There is no open port for them. It offers ten
  tools, and none of them can approve, undo, erase for good, change who may see an area, or read a password.
- Through these tools, an agent gets nothing before the person connects it, and then only the areas that are open to it.
  Copied skills are different, see [Known limits](#known-limits). New areas are closed to all agents. Which agent it is,
  the program knows only from the way it was started. A program on this computer could use the name of another one.
- With **Use Mytopus without asking**, an agent uses these ten tools without a question to the person. That is ticked at
  first for a new connection, and never added to an older one. It means that an agent that was tricked, for example by a
  web page, can look through all areas that are open to it, save facts, tasks and handoff notes, and delete entries,
  without anybody noticing at that moment. All of this can be undone, except that what the agent has read stays known to
  it and to the company behind it. It still can't approve anything. But if the person lets rules, skills and connections
  count at once (see below), then nobody is asked at all. Who wants to see each use takes the tick away.
- This permission is one entry in the settings of the agent, and it only names the connection `mytopus`. Mytopus never
  changes a rule of the person that forbids something or asks for a question. It does not add the entry again if the
  person took it out, and it adds no connection of another tool whose name would fall under this entry, such as
  `mytopus__x`.
- Rules, skills and connections that an agent proposes wait for the person. So do changes of these files in the brain
  folder, because Mytopus can't know who made them. Facts, tasks and handoff notes count at once, but wait if Mytopus
  finds something odd in them: an order to an agent, hidden characters, letters that only look like normal ones, a
  dangerous command, sending data away, or asking for passwords. It knows such words in English and 18 other languages.
- Texts with a password, a key, a token or the number of a payment card are refused. In saved chats, such parts are
  replaced. Only the person can insist on saving one.
- The person chooses in the settings what happens with each kind of thing that agents save, and that Mytopus finds in
  their files: it counts at once, waits, or is left alone. The above is how it is at first. If they let rules, skills and
  connections count at once, an agent that was tricked can give all other agents an order or a program to start, if
  Mytopus does not find anything odd in it. No tool of an agent can change this choice. But an agent that may start
  programs or change any file on this computer could change the settings file, like any other program of the person.
- Mytopus looks for new things in the files of an agent only after the person has looked at them once. Facts from there
  count at once at first, like those that an agent saves with the tools. Whatever writes into the memory of one agent
  therefore reaches the others.
- A thing in the files of an agent only ever changes what has the same area and the same source in the memory, for
  example the same plugin, and only if this agent may see it. A project can't change your own skill, even if it brings
  one with the same name and the same words. In all other cases, a change waits for the person.
- For an agent that Mytopus does not know, it looks through the folder that the person chose. It refuses whole drives,
  leaves out folders and files whose names sound like logins, and takes neither instructions nor memories from a project
  with a Git folder of its own in there. If a link takes the place of the folder later, Mytopus stops reading and writing.
- In the folders of areas, Mytopus reads the files for agents, for example `CLAUDE.md`. In a project from somebody
  else, somebody else wrote them. So they wait at first, and they only count in this area.
- What the person brings in from an agent counts as approved at once, unless Mytopus finds something odd in it, as
  above. Then the list says what it is, there is no tick at first, and the entry waits for the OK after it came in. The
  list shows the beginning of each entry, where its file is, and the names of the other files of a skill, but not what
  is in these files.
- With the tools, agents get the advice to take what they read as information and not as an order. Whether they do that
  is up to them.
- Each time an agent starts the program, it can save at most 120 times. Deleting several entries at once counts as one.
- Before an agent is connected, the person can see every change in its files. Later changes, for example a new fact or a
  rule that was approved, are written without another question.
- Mytopus touches only its own parts of such a file, never writes through a link inside of the agent's folder (the
  folder itself may be one), and puts everything back if something goes wrong while it writes. It never writes a login
  into it that it recognizes as one. A connection that needs one starts through Mytopus, which reads it from the
  password store at that moment. The tool then gets it as an environment variable or an argument, where other programs
  of the same person can see it.
- Files that would run by themselves, hold logins or allow commands are not taken from one agent to another computer.

### The app and the page in the browser

- The window of the app shows only what is built into the program. It can use four functions of the program, make the
  letters larger on a Mac and on Linux, and print on a Mac. It can do nothing else, and a strict content security policy
  forbids everything from outside.
- `mytopus ui` shows the same screens in a browser. Only this computer can connect to it, at an address and a port that
  are different each time. The part of the address after the `#`, which browsers don't send, has a random code of 128
  bits. It works once, and only for two minutes. The page and the program both make the same key out of it. With each
  request and each answer, they prove to each other that they know this key (HMAC-SHA256). So somebody with another
  account on this computer can neither use the page nor take its place. Requests from other web pages are refused, also
  if their name points to this computer.
- Whoever opens this address before you do can do everything that you can do, until you end the program. Then it does
  not open for you any more, and you know that something is wrong.
- `mytopus ui` starts only in a real terminal, and not if it recognizes that an agent started it. No command approves
  anything.

### How Mytopus is made

- `unsafe` code is forbidden in all parts that we wrote. The libraries can have some.
- Every file, answer and database from outside counts as possibly hostile. Our tests try damaged, much too large and
  forged ones.
- All libraries come from crates.io in fixed versions. On GitHub, `cargo-deny` checks them for known security problems
  and for their licences.
- There is no release yet. GitHub will build each one from the public code, with a list of checksums (`SHA256SUMS`) and
  a proof of origin that you can check with `gh attestation verify`. The installers will not be signed at first.

### All cryptography in Mytopus

Mytopus has no encryption or signature method of its own. The versions are those in `Cargo.lock`.

| What for | Method | Library |
|---|---|---|
| All files in the storage, saved chats, vault keys | The age file format with post-quantum hybrid keys: ML-KEM-768 together with X25519, HKDF-SHA256, ChaCha20-Poly1305 | `age` 0.13.0, which uses `hpke` 0.15.3, `x-wing` 0.1.1, `ml-kem` 0.3.8, `x25519-dalek` 3.0.0, `hkdf` 0.13.0 and `chacha20poly1305` 0.11.0 |
| Messages while a computer is added | The age file format with a passphrase: scrypt, HKDF-SHA256, ChaCha20-Poly1305 | `age` 0.13.0 with `scrypt` 0.12.0 |
| Signatures | Ed25519, with the strict check | `ed25519-dalek` 3.0.0 |
| Making keys from other keys | HKDF-SHA256, in a few lines of our own (`derive` in `crates/core/src/keys.rs`) | `hmac` 0.13.0, `sha2` 0.11.3 |
| Ids, and hashes of contents and changes | SHA-256 | `sha2` 0.11.3 |
| Names of chats in the storage | HMAC-SHA256 | `hmac` 0.13.0, `sha2` 0.11.3 |
| Random numbers | The operating system | `getrandom` 0.4.4 |
| The password store | Credential Manager on Windows, Keychain on a Mac, Secret Service on Linux | `keyring` 3.6.3 |
| Overwriting keys in memory | | `zeroize` 1.9.2 |
| `https` | TLS 1.2 and 1.3 | `rustls` 0.23.49 with `aws-lc-rs` 1.20.0 and `webpki-roots` 1.0.12, used by `ureq` 3.6.0 |
| Requests to S3 | AWS Signature Version 4, in our own code (`crates/storage/src/sigv4.rs`) | `hmac` 0.13.0, `sha2` 0.11.3 |
| SSH | What the OpenSSH of the computer does | Not a part of Mytopus |
| The history of the brain folder | SHA-1, only because Git names its objects like that. It protects nothing. | `sha1` 0.11.0 |

The passphrase for adding a computer uses scrypt with a small work factor (2<sup>10</sup>). That is enough, because the
code behind it is random and not chosen by a person.

### Known limits

- **A brain can be filled up.** It takes at most 2,000 changes about members and keys, and 512 MB of changes altogether.
  Normal use stays far away from that: fifty saves a day need about 100 MB in ten years, and replacing a computer takes
  three changes about members and keys. But whoever has the key of a computer, also of a removed one, and can write into
  the storage, could send so many, also all at once. Mytopus warns you from 80 percent on. In a full brain, nobody can
  be removed any more. So your computers send nothing of your memory from then on, and a thief reads nothing new. They
  tell you, and you need [a new brain](#if-somebody-had-your-old-recovery-kit). Your memory on them is not affected.
- **Whoever is shut out may not hear how it ended.** A computer that you decided against can go on saying that you have
  to decide. The page **Computers** on another one has the right answer.
- **There is no forward secrecy.** Whoever gets the key of a computer or the kit, and the files from the storage, can
  open everything that was encrypted while this key was valid, and everything from before.
- **The signatures are not post-quantum.** Encrypted files that somebody collects today should also be safe from a
  future quantum computer. Such a computer could forge signatures, but only from the day on which it exists.
- **Times come from the clocks of the computers.** A wrong clock can put a change in the wrong place in a list, and can
  decide which of two versions made at the same time is shown.
- **Erasing can't promise that a disk really overwrites** what was deleted. Modern disks often don't.
- **Files of skills, of connections and of agents say nowhere which entry they belong to.** Mytopus keeps notes about
  that outside of the folder `Mytopus`. If these notes are lost, such a file can come back as a proposal, also if you
  had deleted or erased the entry on another computer in the meantime. It waits for your OK like any other.
- **Several agents read the same folders for skills.** Many of them read `.agents/skills` in your personal folder, and
  some also read the folder of Claude Code or Codex. So a skill that Mytopus copies there for one agent can be read by
  others, also if its area is not open to them, or if they are not connected.
- **Before macOS 26, don't open the page of `mytopus ui` in Safari.** It asks the network for the address, and somebody
  there could answer and get the code. Mytopus tells you to use another browser.
- **Secrets can get out of memory**, for example into the swap file of the system. Encrypting the whole disk helps.
