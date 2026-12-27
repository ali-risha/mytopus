# Mytopus

**One shared memory for all your AI agents. It belongs to you.**

> [!WARNING]
> **This is a first version** (0.1.0). Nobody from outside has checked its security yet. Connecting agents and reading
> their files was only tested with made-up samples, and not with the agents themselves. Please don't rely on Mytopus for
> anything that you could not replace.

AI agents such as Claude Code, Codex or Cursor each keep a memory of their own, and none of them knows what you told the
others. Mytopus gives them one memory that they share. It lives on your computer, you decide what stays in it, and it is
encrypted before a copy goes anywhere else.

<img src="ui/screenshots/home.png" width="800" alt="The first page of Mytopus. At the top it says that 4 things wait for your OK. Below are the things that agents saved lately, each with a button to undo it. On the left are the other pages: Memory, Tasks, Chats, Agents, Areas, Computers and Settings.">

## Who is it for?

For everybody who uses more than one AI agent, or one agent on several computers. An *agent* is a program that works for
you with the help of an AI: it answers, and it can also change files and use other programs.

You don't need to know anything about programming, and you never have to type a command.

## What does it do?

- **Your agents remember together.** Facts, rules, and *skills* (step-by-step instructions for a certain job) are
  written down once. All agents that you connect can use them.
- **You can change the agent without explaining everything again.** An agent can leave a note for the next one: what the
  goal was, what is done, and what comes next.
- **Several agents can work at the same time.** They share a list of tasks and see who is working on what.
- **You decide.** What an agent saved is on the first page, and you can undo it. New rules, skills and connections to
  tools wait until you say OK.
- **You can keep things apart.** Make an *area* for your work or for one project, and choose which agents can see it.
- **It is on all your computers.** If you want, Mytopus keeps an encrypted copy in your cloud drive or on your own
  server. The copy brings your memory to your other computers, and brings it back if a computer breaks.

One thing to know: an agent decides by itself when it looks something up and when it saves something. Mytopus explains
to it how that works, but can't make it do it.

## How do I get it?

**There is no release yet.** As soon as there is one, take the file for your computer from the page
[Releases](../../releases):

| Your computer | File |
|---|---|
| Windows 10 or 11 | `Mytopus-Windows.exe` |
| Mac with macOS 12 or newer | `Mytopus-Mac.dmg` |
| Linux: Ubuntu 22.04, Debian 12, Mint 21 or newer ¹ | `Mytopus-Linux.deb` |
| Any other Linux from 2022 or newer ¹ | `Mytopus-Linux.AppImage` |

¹ With an Intel or AMD processor. Most computers have one, but for example a Raspberry Pi doesn't.

**Your computer will warn you.** Mytopus is not signed yet, so your computer can't tell who made it. Only go on if you
got the file from the page above.

- **Windows** says that it protected your PC. Click **More info**, then **Run anyway**. If Windows blocks Mytopus
  without such a button, a protection called *Smart App Control* is on, which allows nothing that is not signed. Please
  leave it on. Mytopus can't be used on this computer until it is signed.
- **A Mac** says that it can't check Mytopus. Click **Done**. Then open **System Settings**, go to
  **Privacy & Security**, scroll down, and click **Open Anyway** next to Mytopus.
- **Linux** starts an AppImage only after you allow it. Right-click the file, open **Properties**, and allow it to be
  run as a program.

## The first five minutes

1. Open Mytopus and choose **Start new**.
2. Give your computer a name, for example "Laptop".
3. Choose where the encrypted copy should be. Mytopus finds the cloud drives on your computer by itself. You can also
   choose **Only on this computer** and change it later.
4. Save your *recovery kit*, as a file or on paper. It is a long key. If you lose all your computers, only this key can
   open your copy again. Mytopus asks for its last letters, to be sure that you really have it.
5. Choose which agents share the memory. Before you click **Connect**, you can look at every change in their files.
6. Your agents may know a lot about you already. Choose what comes into the shared memory.

Now try it. Close your agents and open them again, so that they notice Mytopus. Tell one of them: "Remember that I like
short answers." You see on the first page of Mytopus what it saved. Then start a new chat in another agent, and ask it
how you like your answers.

The [guide](docs/guide.md) explains everything else.

## Which agents work?

| Agent | Has your rules and facts from the start | Looks things up, saves them, uses your tools | Your skills | A note when a chat starts | Its own notes can come in | Its chats can be kept |
|---|---|---|---|---|---|---|
| Claude Code | yes | yes | yes | yes | yes | yes |
| Claude app for the desktop | no ¹ | yes | no ¹ | no | no | no |
| Codex | yes | yes | yes | yes ² | yes | yes |
| Cursor | with the note ¹ | yes | yes | yes | no | yes |
| GitHub Copilot in the terminal | yes | yes | yes | yes | no | yes |
| Antigravity | yes | yes | yes | yes | no | yes |
| OpenCode | yes | yes | yes | no | no | yes |
| Hermes | yes ³ | yes | yes | no | yes | yes |
| DeepSeek Harness | yes | yes | yes | no | no | yes |
| Other agents | maybe ⁴ | yes ⁴ | maybe ⁴ | no | no | no |

- **From the start** means: Mytopus writes your rules and some facts into the file that the agent reads before every
  chat.
- **The note** tells the agent which tasks are open, and where the last agent stopped.
- **Its own notes** are what the agent wrote down about you by itself. Rules, skills and connections to tools can come
  in from all agents that keep them in files.
- **Chats** are only kept if you want that. You choose it for each area.

¹ These two apps keep your personal rules to themselves, so no other program can add any. Cursor gets your rules with
the note at the start of a chat. The Claude app can look them up.<br>
² Codex asks you once whether you trust the note. Type `/hooks` in Codex and allow it.<br>
³ Only if you have already written a character for Hermes yourself. Otherwise Hermes would lose the one that it comes
with.<br>
⁴ If your agent can use tools (the standard for that is called MCP), Mytopus gives you a short text that you copy into
its settings. If it also reads the folder `.agents` in your personal folder, it can get your rules, facts and skills
too.

**So far, all this was only tested with made-up files that follow the documentation of each agent, and not with the
agents themselves.** If something does not work with yours, please [tell us](../../issues).

## Where is my data, and who can read it?

| What | Where it is | Who can read it |
|---|---|---|
| Your memory | In the folder `Mytopus` in your personal folder (on Windows, that is `C:\Users\` and your name), as normal text files | You, and every program that runs on your computer under your name |
| What Mytopus needs itself, and saved chats | In the folder `.mytopus`, also in your personal folder | The same. Only the chats are encrypted there. |
| Your keys | In the password store of your computer | You, and programs under your name, while you are signed in to the computer |
| The copy, if you want one | In the place that you chose | Only your own computers and your recovery kit can open it. Whoever runs the place can see how many files there are, about how big they are and when they change, and can work out how many computers you have. |
| What an agent looks up | Goes to the AI that this agent uses, like everything else in your chats | Whoever runs this AI, by their own rules |

There is no account, and Mytopus has no server of its own. What it protects against and what it does **not** protect
against is in [Security](docs/security.md).

## What does it cost?

Nothing. Mytopus is free, and everyone can read how it is made. You only pay for what you use anyway: your agents, and
maybe your cloud drive. What your agents read in your memory is text for them like any other, so it can count towards
their limits.

## Questions

**What if I lose my computer?** With a copy in another place, only what was not copied yet is lost. If you still have another computer with
Mytopus, remove the lost one there, on the page **Computers**. If you have none, install Mytopus on a new computer and
choose **Use my recovery kit**. If somebody else could have the lost one, first change the password of the place where
your copy is. Mytopus can then also leave out what was saved on the lost computer after a certain day. Without a copy,
your memory was only on the lost computer.

What is on the lost computer stays there. Your memory is not encrypted there, so turn on the encryption of the whole
disk on every computer (it is called BitLocker or device encryption on Windows, FileVault on a Mac, and LUKS on Linux).

**What if I lose my recovery kit?** As long as you have a computer with Mytopus, you can make a new one on the page
**Computers**. The old one stops working then. If you lose your kit and all your computers, nobody can open your copy
any more, not even we.

**Can the makers of Mytopus read my memory?** No. It never comes to us.

**Does Mytopus use an AI, or the internet?** It never uses an AI by itself. It goes to the internet only for two things:
to the place that you chose for the copy, and to a tool on the web, if you connected one that needs Mytopus for that and
an agent uses it. It sends no data about you to anyone, and does not look for updates. Without the internet, everything
but these two things works as usual. On Windows, the installer also gets a part from Microsoft (WebView2) if your computer
does not have it yet.

**Can I keep passwords in it?** Please use a password manager for that. Mytopus tries to keep passwords out of the
memory, but it can't recognize every one.

**How do I get rid of it completely?**

1. On Windows, remove Mytopus in the settings of Windows like any other app. This also takes it out of the files of your
   agents. On a Mac or on Linux, first open each agent on the page **Agents** and disconnect it, then delete the app. If
   you copied a text into the settings of an agent yourself, delete it there, too.
2. Your memory is still there after that. If you don't want it any more, delete the folders `Mytopus` and `.mytopus` in
   your personal folder, and the encrypted copy (in a cloud drive, that is the folder `Mytopus encrypted copy`). This
   can't be undone.
3. In the password store of your computer, there can still be entries with the word `mytopus`. You can delete them, too.

**What if this project ends one day?** Your memory is a folder with normal text files, and you can read it with any
program. The encrypted copy can be opened without Mytopus as well: with your recovery kit and the free program `age`.
[This page](docs/recovery-by-hand.md) shows how.

## For developers

Mytopus is written in [Rust](https://rustup.rs). The screens are plain HTML, CSS and JavaScript.

```
cargo build --release -p mytopus
cargo test --workspace
```

The first line makes the program `target/release/mytopus`, which agents start by themselves. On a computer without the
app, `mytopus ui` shows the same screens in a web browser.

| Read this | If you want to know |
|---|---|
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to build it, test it and change something |
| [docs/design.md](docs/design.md) | How it works inside |
| [docs/security.md](docs/security.md) | What it protects against, and all cryptography in it |
| [docs/add-an-agent.md](docs/add-an-agent.md) | How to add another agent |
| [docs/app-api.md](docs/app-api.md) | How the screens talk to the program |
| [docs/recovery-by-hand.md](docs/recovery-by-hand.md) | How the encrypted copy is built |
| [CHANGELOG.md](CHANGELOG.md) | What is new |

Did you find a security problem? Please don't write about it in public. [SECURITY.md](SECURITY.md) says how to tell us.

## Licence

Mytopus is free software under the [Apache License 2.0](LICENSE).

The names of the agents belong to the companies and people that make them. Mytopus is an independent project and is not
connected with any of them.
