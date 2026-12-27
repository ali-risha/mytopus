# What is new

The newest version is at the top. Mytopus uses [semantic versioning](https://semver.org): as long as the first number is
0, anything can still change. What an older version wrote can always be read.

## 0.1.0

**Hello, world!** This is the very first version. Nobody from outside has checked its security yet, and connecting
agents and reading their files was only tested with made-up samples.

- **One memory for all agents:** facts, rules, skills, connections to tools, tasks, handoff notes and chats.
- **Your agents, together.** It connects Claude Code, the Claude app for the desktop, Codex, Grok Build (the former
  Cursor), GitHub Copilot in the terminal, Antigravity, OpenCode, Hermes and DeepSeek Harness, and other agents by hand,
  also with a folder of their own. You see every change in their files before you connect them.
- **Everything stays up to date.** Mytopus keeps looking for what is new in your agents: what they learned, rules,
  skills, ready-made commands, connections, and files in the folders of your projects. For each kind, you choose whether
  it comes in by itself, waits for your OK, or is left alone. The file that a rule or a skill came from is brought up
  to date, too.
- **You decide.** Rules, skills and connections that an agent proposes wait for your OK, unless you want it otherwise.
  What your agents save can be undone, until you erase it for good.
- **Few questions.** If you want, an agent does not ask you each time it uses Mytopus. That works for Claude Code, Codex,
  Grok Build and Antigravity in the terminal, and only for Mytopus itself.
- **Areas,** to choose which agent can see what.
- **An encrypted copy** in a cloud drive, any other folder, a web folder (WebDAV), S3 or a server with SSH. It keeps
  several computers up to date.
- **A recovery kit,** and [a way to open the copy without Mytopus](docs/recovery-by-hand.md).
- **Help when a computer is lost,** stolen or unknown to you: remove it, and leave out what it saved since that day. If
  somebody else had your recovery kit as well, a new brain takes over everything, and your other computers can move to
  it.
