# What is new

The newest version is at the top. Mytopus uses [semantic versioning](https://semver.org): as long as the first number is
0, anything can still change. What an older version wrote can always be read.

## 0.1.0 (not released yet)

The first version. Nobody from outside has checked its security yet, and connecting agents and reading their files was
only tested with made-up samples.

- One memory for all agents: facts, rules, skills, connections to tools, tasks, handoff notes and chats.
- It connects Claude Code, the Claude app, Codex, Cursor, GitHub Copilot, Antigravity, OpenCode, Hermes and DeepSeek
  Harness, and other agents by hand. You see every change in their files before you connect them.
- New rules, skills and connections wait for your OK. Everything can be undone, except for erasing for good.
- Areas, to choose which agent can see what.
- An encrypted copy in a cloud drive, any other folder, a web folder (WebDAV), S3 or a server with SSH. It keeps several
  computers up to date.
- A recovery kit, and [a way to open the copy without Mytopus](docs/recovery-by-hand.md).
- Help when a computer is lost, stolen or unknown to you: remove it, and leave out what it saved since that day. If
  somebody else had your recovery kit as well, a new brain takes over everything, and your other computers can move to
  it.
