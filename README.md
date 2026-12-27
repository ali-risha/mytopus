<p align="center">
  <img src="docs/pictures/banner.png" width="860" alt="Mytopus: one memory for all your AI agents. A friendly octopus waves, and around it are the names of agents such as Claude Code, Codex, Cursor / Grok Build and Hermes. Below: On your computer. Encrypted copies. You decide.">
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

You teach Claude Code how you work. Then you open Codex, and you start from zero.

**Mytopus gives all your AI agents one shared memory.** Your facts, rules, skills and tasks live in one place, and every
agent you connect can use them. Switch agents, or run several at once, without repeating yourself.

It runs on your computer and stores your memory as plain text files. Copies for backup and your other computers are
protected with **post-quantum encryption**. No account, no telemetry, no programming needed.

<p align="center">
  <img src="ui/screenshots/home.png" width="860" alt="The first page of Mytopus. At the top it says that 4 things wait for your OK. Below are the things that agents saved lately, each with a button to undo it. On the left are the other pages: Memory, Tasks, Chats, Agents, Areas, Computers and Settings.">
</p>

## What you get

- 🧠 **One memory for every agent.** Facts, rules and skills are saved once and shared with all the agents you connect.
- 🔄 **Switch without losing context.** Start in Claude Code, continue in Antigravity. Handoff notes carry over the goal,
  what's done and what's next.
- 🧲 **Learned by one, shared with all.** New skills and notes from one agent can reach the others. For each type, choose
  automatic, ask first, or off.
- 🤝 **Agents that work in parallel.** A shared task list shows who is working on what.
- ✅ **You stay in control.** By default, new rules, skills and tool connections wait for your OK. Everything your agents
  save can be undone.
- 🗂️ **Separate areas.** Keep work and private apart, and choose what each agent gets from Mytopus. Areas are for order,
  [not a security barrier](docs/guide.md#keep-things-apart-with-areas).
- 🔐 **Post-quantum encryption.** Copies are encrypted before they leave your computer, with keys designed to withstand
  future quantum computers as well.
- 💻 **All your computers.** An encrypted copy in your cloud drive or on your own server keeps them in sync and doubles as
  a backup.

| Review what your agents want to add | See who is working on what |
|---|---|
| <img src="ui/screenshots/waiting.png" alt="The page Waiting for your OK. An agent wants to change a skill. The old and the new lines are shown in red and green, above the buttons OK use it, Edit first, and No don't use it."> | <img src="ui/screenshots/tasks.png" alt="The page Tasks with three columns: Open, In progress and Done. One task says that Codex is working on it."> |

## Supported agents

**Claude Code · Claude Desktop · Codex · Grok Build (previously Cursor) · GitHub Copilot CLI · Antigravity · OpenCode ·
Hermes · DeepSeek Harness**

Features differ from agent to agent: [see the full table](docs/which-agents.md). Any other agent that supports MCP can
[be connected too](docs/guide.md#an-agent-that-is-not-in-the-list).

## Get Mytopus

Download the file for your system from **[Releases](../../releases/latest)**:

| Your computer | File |
|---|---|
| **Windows** 10 or 11 | `Mytopus-Windows.exe` |
| **Mac** with macOS 12 or newer | `Mytopus-Mac.dmg` |
| **Linux:** Ubuntu 22.04, Debian 12, Mint 21 or newer ¹ | `Mytopus-Linux.deb` |
| **Another Linux** that is as new as Ubuntu 22.04 ¹ | `Mytopus-Linux.AppImage` |

¹ With an Intel or AMD processor. Most computers have one, but for example a Raspberry Pi doesn't.

**Install it.** On Windows, run the file. On a Mac, open it and drag Mytopus into *Applications*. On Linux, open the
`.deb` with your app store. The AppImage runs without installation.

**Early release (0.1).** Tested with more than 1,200 automated tests, and hands-on with Claude Code and Antigravity in the
terminal on Linux. The other agents are supported based on their official documentation. There has been no independent
security audit yet, so keep your own copy of anything important.

<details>
<summary><strong>Windows or macOS shows a warning on the first start?</strong></summary>

<br>

That's expected: Mytopus doesn't have a paid signing certificate yet. Only continue if you downloaded it from the page
above.

- **Windows:** click **More info**, then **Run anyway**. If that button is missing, *Smart App Control* is on. Leave it on:
  Mytopus will work there once it is signed.
- **macOS:** close the message, open **System Settings > Privacy & Security**, scroll down and click **Open Anyway**. On
  macOS 12, it's **System Preferences > Security & Privacy**.
- **Linux (AppImage):** right-click the file, open **Properties** and allow it to run as a program.

</details>

## Quick start

1. **Open Mytopus** and choose **Start new**.
2. **Pick a place for the encrypted copy.** Mytopus finds your cloud drives automatically. **Only on this computer** works
   too, but then there is no backup.
3. **Save your recovery kit.** It's the only key to your copy if you lose all your computers.
4. **Connect your agents.** You can review every change to their files first.
5. **Bring in what they already know.** Untick anything you don't want to share.

Restart your agents afterwards. In Codex, also type `/hooks` once and allow the note from Mytopus. Then try it:

> **In one agent:** Remember that I like short answers.
>
> **In a new chat with another agent:** How do I like my answers?

The [guide](docs/guide.md) covers everything else.

## Privacy and security

- **Local first.** No account, no server of ours, no telemetry.
- **Post-quantum encrypted copies.** They are encrypted on your computer, so your cloud provider can't read them. Mytopus
  uses the open [age](https://age-encryption.org) format with hybrid keys: ML-KEM-768, the post-quantum standard from
  NIST, combined with the proven X25519. Data collected today should stay safe from the quantum computers of tomorrow.
- **No lock-in.** Your memory is a folder of text files, and the encrypted copy can be [opened without
  Mytopus](docs/recovery-by-hand.md).

On your own computer, the memory is stored unencrypted, so use disk encryption. What an agent looks up is sent to its AI
provider, like the rest of your chat. [Security](docs/security.md) has the details, including the limits.

## Feedback and contributing

- 🐙 **Tried it?** [Tell us how it went](../../issues/new?template=0-tried-it.yml). It takes two minutes, and "it works" is
  as useful as "it broke".
- 💡 **Ideas, problems, unclear texts:** [open an issue](../../issues/new/choose). Issues are public.
- 🌍 **Translations:** nearly all texts are [in one file](ui/README.md#add-a-language).
- 🛠️ **Code:** Rust, with plain HTML, CSS and JavaScript. Start with [CONTRIBUTING](CONTRIBUTING.md) or the
  [design](docs/design.md).
- 🔒 **Security problems:** please [report them privately](SECURITY.md).

## Licence

[Apache License 2.0](LICENSE). Mytopus is an independent project and is not affiliated with the makers of the agents. All
product names belong to their owners.
