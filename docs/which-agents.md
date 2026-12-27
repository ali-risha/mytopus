# What each agent can do with Mytopus

What works depends on what each agent supports. Mytopus was used hands-on with
[Claude Code and Antigravity](#what-we-tried-with-real-agents). The other agents are supported based on their official
documentation and tested with sample files. [Tell us how it goes with
yours](../../../issues/new?template=0-tried-it.yml).

## What the columns mean

- **From the start:** Mytopus writes your rules and some facts into the file that the agent reads before every chat.
- **The note** tells the agent which tasks are open, and where the last agent stopped.
- **What it learned about you** is what the agent wrote down by itself. Rules, skills, ready-made commands and
  connections to tools can come in from all agents that keep them in files. After you have looked at them once, Mytopus
  [keeps looking for new ones](guide.md#what-comes-in-later).
- **Chats** are only kept if you want that. You choose it for each area.

## The table

| Agent | Has your rules and facts from the start | Looks things up, saves them, uses your tools | Your skills | A note when a chat starts | What it learned about you can come in | Its chats can be kept |
|---|---|---|---|---|---|---|
| Claude Code | yes | yes | yes | yes | yes | yes |
| Claude app for the desktop | no ¹ | yes | no ¹ | no | no | no |
| Codex | yes | yes | yes | yes ² | yes | yes |
| Grok Build (previously Cursor), the app | with the note ¹ | yes | yes | yes | no | yes |
| Grok Build in the terminal | yes | yes | yes | no | yes ⁵ | no |
| GitHub Copilot in the terminal | yes | yes | yes | yes | no | yes |
| Antigravity | yes | yes | yes | yes | no | yes |
| OpenCode | yes | yes | yes | no | no | yes |
| Hermes | yes ³ | yes | yes | no | yes | yes |
| DeepSeek Harness | yes | yes | yes | no | no | yes |
| Other agents | maybe ⁴ | yes ⁴ | maybe ⁴ | no | no | no |

¹ These two apps keep your personal rules to themselves, so no other program can add any. The Grok Build app gets your
rules with the note at the start of a chat. The Claude app can look them up.<br>
² Codex asks you once whether you trust the note. Type `/hooks` in Codex and allow it.<br>
³ Only if you have already written a character for Hermes yourself. Otherwise Hermes would lose the one that it comes
with.<br>
⁴ If your agent can use tools (the standard for that is called MCP), Mytopus gives you a short text that you copy into
its settings. If it also reads the folder `.agents` in your personal folder, it can get your rules, facts and skills
too. If it has a folder of its own, Mytopus can [also bring in what is there](guide.md#an-agent-that-is-not-in-the-list).<br>
⁵ If you have switched on its memory.

## What we tried with real agents

In December 2026, Mytopus was used hands-on with Claude Code 2.1.358 and Antigravity 1.6.4, both in the terminal on one computer
with Linux (Debian 12), and with made-up notes about a bakery. This worked:

- What Claude Code learned was there for Antigravity a few seconds later.
- Both looked things up in the shared memory and answered with them.
- Claude Code proposed to change a rule. After our OK, both had the new text, and so did the file of Antigravity that the
  rule first came from.
- Skills from Claude Code arrived at Antigravity after our OK.
- With **Use Mytopus without asking**, Antigravity used Mytopus without a question.

Not tried by hand yet: Windows and Mac, the desktop apps of these agents, the other agents, and several computers at
once. [Reports are welcome](../../../issues/new?template=0-tried-it.yml).

## Using Mytopus without asking

Many agents ask you before they use a tool. For Mytopus, you can switch that off. It is only about Mytopus, and the
[guide](guide.md#use-mytopus-without-asking) says what it means.

| Agent | How it works |
|---|---|
| Claude Code, Codex, Grok Build in the terminal | Tick **Use Mytopus without asking** in Mytopus. What you tick for Claude Code also counts for Grok Build in the terminal. |
| Antigravity | In the terminal: with the same tick. In the app: open Settings > Permissions > Tool permissions > MCP tools > Allow, and add `mytopus/*`. |
| Grok Build, the app | Add `mytopus:*` to the list of allowed tools in the settings of the app. |
| Claude app for the desktop | Choose **Always allow** when it asks for the first time. |
| GitHub Copilot in the terminal | At the first question, allow it for the folder that you work in. |
| OpenCode, Hermes, DeepSeek Harness | They don't ask, unless you have changed that. |
| Other agents | Look into the settings of the agent. |

## Your agent is missing?

- You can probably connect it today: [An agent that is not in the list](guide.md#an-agent-that-is-not-in-the-list).
- [Tell us its name](../../../issues/new/choose), and we can add it for everybody.
- If you can program a little, [add it yourself](add-an-agent.md). It is a good first change.
