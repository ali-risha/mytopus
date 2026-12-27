<p align="center">
  <img src="docs/pictures/banner.png" width="860" alt="Mytopus: one memory for all your AI agents. A friendly octopus waves, and around it are the names of agents such as Claude Code, Codex, Grok Build and Hermes. Below: On your computer. Encrypted copies. You decide.">
</p>

<p align="center">
  <strong>Free and open source · Windows, Mac and Linux · No account</strong>
</p>

<p align="center">
  <a href="#get-mytopus">Get Mytopus</a> ·
  <a href="docs/guide.md">Guide</a> ·
  <a href="docs/questions.md">Questions</a> ·
  <a href="docs/security.md">Security</a> ·
  <a href="CONTRIBUTING.md">Help out</a>
</p>

You spent a week teaching Claude Code how you like things done. Then you open Codex, and it knows nothing. So you
explain it all again.

**Mytopus ends that.** It gives your AI agents (programs like Claude Code or Codex that [work for you with the help of
an AI](docs/questions.md#what-is-an-ai-agent)) one memory that they share. Tell one of them something once, and the next
one can pick it up from there. The memory is on your computer, in plain text files that you can read, and nothing stays
in it that you don't want.

You don't need to know programming. It's a normal app with buttons, and a very helpful octopus.

<p align="center">
  <img src="ui/screenshots/home.png" width="860" alt="The first page of Mytopus. At the top it says that 4 things wait for your OK. Below are the things that agents saved lately, each with a button to undo it. On the left are the other pages: Memory, Tasks, Chats, Agents, Areas, Computers and Settings.">
</p>

> [!IMPORTANT]
> **Mytopus is brand new, so please be a little careful with it.** Nobody from outside has checked its security yet. We
> tested connecting agents only with made-up files, not with the real agents. Try it, tell us what breaks, and don't put
> anything in it yet that you couldn't replace.

## What you get

- 🧠 **Say it once.** Facts, rules and skills (step-by-step instructions for a job) are written down in one place, for
  all the agents that you connect.
- 🔄 **Switch whenever you like.** Start in Claude Code, go on in Antigravity, come back three days later. An agent can
  leave a note for the next one: the goal, what is done, and what comes next.
- 🧲 **Always up to date.** When one agent learns something or gets a new skill, your others can have it, too. For each
  kind of thing, you choose whether it comes in by itself, waits for your OK, or is left alone.
- 🤝 **Let them work side by side.** Your agents share one list of tasks and see who is working on what.
- ✅ **You have the last word.** When an agent wants to add a rule, a skill or a connection to a tool, it waits for your
  OK, unless you want it otherwise. The facts that your agents saved are on the first page, next to a button that says **Undo**.
- 🗂️ **Keep things apart.** Make an area for work and one for private things, and choose what each agent gets from
  Mytopus. That keeps things tidy, but [it is not a lock](docs/guide.md#keep-things-apart-with-areas).
- 💻 **Take it with you.** Mytopus can keep an encrypted copy in your cloud drive or on your own server. It brings your
  memory to your other computers, and brings it back if one breaks.

| You decide what your agents learn | Everybody knows who does what |
|---|---|
| <img src="ui/screenshots/waiting.png" alt="The page Waiting for your OK. An agent wants to change a skill. The old and the new lines are shown in red and green, above the buttons OK use it, Edit first, and No don't use it."> | <img src="ui/screenshots/tasks.png" alt="The page Tasks with three columns: Open, In progress and Done. One task says that Codex is working on it."> |

## Which agents is it made for?

**Claude Code · Codex · Grok Build (its app was called Cursor until November 2026) · GitHub Copilot in the terminal ·
Antigravity · OpenCode · Hermes · DeepSeek Harness · the Claude app for the desktop**

We built this from the documentation of each agent and have not tried it with the real ones yet. Not every agent can use
everything, so here is [what each one can do](docs/which-agents.md).

Yours is not in the list? If it can use tools (look for the word *MCP* in its settings), you can probably connect it
yourself.

## Get Mytopus

Go to **[Releases](../../releases/latest)** and take the file for your computer:

| Your computer | File |
|---|---|
| **Windows** 10 or 11 | `Mytopus-Windows.exe` |
| **Mac** with macOS 12 or newer | `Mytopus-Mac.dmg` |
| **Linux:** Ubuntu 22.04, Debian 12, Mint 21 or newer ¹ | `Mytopus-Linux.deb` |
| **Another Linux** that is as new as Ubuntu 22.04 ¹ | `Mytopus-Linux.AppImage` |

¹ With an Intel or AMD processor. Most computers have one, but for example a Raspberry Pi doesn't.

**Then install it.** On Windows, open the file and follow the steps. On a Mac, open the file and pull Mytopus into the
folder *Applications*. On Linux, open the `.deb` file with your app store. The AppImage needs no installation.

*The page is still empty? Then the first version is on its way. With a free GitHub account, you can click **Watch** at
the top, then **Custom** and **Releases**, and GitHub tells you when it's here.*

<details>
<summary><strong>Your computer will warn you. Here is what to do.</strong></summary>

<br>

Mytopus is not signed yet, so your computer can't tell who made it. Only go on if you got the file from the page above.

- **Windows** says that it protected your PC. Click **More info**, then **Run anyway**. If there is no such button, a
  protection called *Smart App Control* is on, which allows nothing that is not signed. Please leave it on. Mytopus
  can't be used on this computer until it is signed.
- **A Mac** says that it can't check Mytopus. Close this message with **Done** (on older Macs **OK** or **Cancel**).
  Then open **System Settings**, go to **Privacy & Security**, scroll down, and click **Open Anyway** next to Mytopus.
  On macOS 12, these are called **System Preferences** and **Security & Privacy**.
- **Linux** starts an AppImage only after you allow it. Right-click the file, open **Properties**, and allow it to be
  run as a program.

</details>

## Your first five minutes

1. **Open Mytopus** and choose **Start new**. Give your computer a name.
2. **Choose a place for the encrypted copy.** Mytopus finds the cloud drives on your computer by itself. You can also
   choose **Only on this computer** and add a place later. But until then, your memory is gone if this computer breaks.
3. **Save your recovery kit.** It's one long key. If you lose all your computers, only this key can open your copy.
4. **Connect your agents.** You can look at every change in their files before it is made.
5. **Bring in what they already know,** if you like. This counts at once, so take the tick away from everything that you
   don't know.

Then close your agents and open them again. In Codex, also type `/hooks` once and allow the note from Mytopus. Now try
this:

> **You, to the first agent:** Remember that I like short answers.
>
> **You, in a new chat with another agent:** How do I like my answers?

What the first one saved is on the first page of Mytopus. The [guide](docs/guide.md) has everything else.

## Your memory belongs to you

- **No account, and no server of ours.** Mytopus sends nothing about you to anyone.
- **Copies are encrypted before they leave your computer.** Whoever runs your cloud drive can't read them.
- **You can always leave.** Your memory is a folder of normal text files, and even the encrypted copy can be [opened
  without Mytopus](docs/recovery-by-hand.md).

Two things to know: on your own computer, the memory is not encrypted, so turn on the encryption of your disk. And what
an agent looks up goes to the AI behind it, like everything else in your chats.

[Security](docs/security.md) says plainly what Mytopus protects against, and what it doesn't.

## Come and help

Mytopus is young, and every report makes it better. You don't have to be a programmer:

- 🐙 **Try it with your agents** and [tell us what happened](../../issues/new/choose), good or bad. You need a free
  GitHub account for that, and everybody can read what you write.
- 💬 **Something is hard to understand?** Then that's our mistake. Please tell us.
- 🌍 **Speak another language?** Nearly all texts of the app are in one file. [Here is how to translate
  it](ui/README.md#add-a-language).
- 🛠️ **You write code?** Mytopus is made with Rust and plain HTML, CSS and JavaScript. [Start here](CONTRIBUTING.md), or
  see [how it works](docs/design.md).

Found a security problem? Please don't write about it in public. [Tell us in private](SECURITY.md).

## Licence

Free software under the [Apache License 2.0](LICENSE). The names of the agents belong to the companies and people that
make them. Mytopus is an independent project and is not connected with any of them.
