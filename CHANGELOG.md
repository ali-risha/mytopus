# What is new

The newest version is at the top. Mytopus uses [semantic versioning](https://semver.org): as long as the first number is
0, anything can still change. What an older version wrote can always be read.

## 0.1.2 (28 December 2026)

- **New: Mytopus for Mac,** one file for Intel and Apple chips. It is early: the automated tests ran on a Mac with Intel,
  and this version hasn't been started on an Apple chip yet.
- The names of the download files say which version it is, for example `Mytopus-0.1.2-Windows.exe`.

The program itself is the same as in 0.1.1.

## 0.1.1 (28 December 2026)

First public release, for Windows and Linux. Tested with more than 1,200 automated tests, and hands-on with Claude Code
and Antigravity in the terminal on Linux. There has been no independent security audit yet.

- **One memory for all agents:** facts, rules, skills, connections to tools, tasks, handoff notes and chats.
- **Supported agents:** Claude Code, Claude Desktop, Codex, Grok Build (previously Cursor), GitHub Copilot CLI,
  Antigravity, OpenCode, Hermes and DeepSeek Harness. Others can be connected by hand, also with a folder of their own.
  You can review every change to their files first.
- **Everything stays up to date.** Mytopus keeps looking for what is new in your agents: what they learned, rules,
  skills, ready-made commands, connections, and files in the folders of your projects. For each kind, you choose whether
  it comes in by itself, waits for your OK, or is left alone. The file that a rule or a skill came from is brought up
  to date, too.
- **You decide.** Rules, skills and connections that an agent proposes wait for your OK, unless you want it otherwise.
  What your agents save can be undone, until you erase it for good.
- **No doubles.** Mytopus shows you what is in your memory twice, and you keep one with a click.
- **Few questions.** If you want, an agent does not ask you each time it uses Mytopus. That works for Claude Code, Codex,
  Grok Build and Antigravity in the terminal, and only for Mytopus itself.
- **Areas,** to choose which agent can see what.
- **A copy with post-quantum encryption** in a cloud drive, any other folder, a web folder (WebDAV), S3 or a server with SSH. It keeps
  several computers up to date.
- **A recovery kit,** and [a way to open the copy without Mytopus](docs/recovery-by-hand.md).
- **Help when a computer is lost,** stolen or unknown to you: remove it, and leave out what it saved since that day. If
  somebody else had your recovery kit as well, a new brain takes over everything, and your other computers can move to
  it.
