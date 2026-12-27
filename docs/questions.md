# Questions and answers

- [What is an AI agent?](#what-is-an-ai-agent)
- [Do I need to know anything about programming?](#do-i-need-to-know-anything-about-programming)
- [What does it cost?](#what-does-it-cost)
- [Where is my data, and who can read it?](#where-is-my-data-and-who-can-read-it)
- [Can the makers of Mytopus read my memory?](#can-the-makers-of-mytopus-read-my-memory)
- [Does Mytopus use an AI, or the internet?](#does-mytopus-use-an-ai-or-the-internet)
- [Will my agents always remember everything?](#will-my-agents-always-remember-everything)
- [Can I keep passwords in it?](#can-i-keep-passwords-in-it)
- [What if I lose my computer?](#what-if-i-lose-my-computer)
- [What if I lose my recovery kit?](#what-if-i-lose-my-recovery-kit)
- [How do I get updates?](#how-do-i-get-updates)
- [How do I get rid of it completely?](#how-do-i-get-rid-of-it-completely)
- [What if this project ends one day?](#what-if-this-project-ends-one-day)

Your question is not here? Look into the [guide](guide.md), or [ask us](../../../issues/new/choose).

## What is an AI agent?

A program that works for you with the help of an AI. It answers, and it can also change files and use other programs.
Claude Code, Codex and Grok Build (the former Cursor) are agents.

## Do I need to know anything about programming?

No. Mytopus is a normal app with windows and buttons. The only thing that you may have to type is one short word in
Codex, if you use it: `/hooks`.

## What does it cost?

Nothing. Mytopus is free, and everyone can read how it is made. You only pay for what you use anyway: your agents, and
maybe your cloud drive. What your agents read in your memory is text for them like any other, so it can count towards
their limits.

## Where is my data, and who can read it?

| What | Where it is | Who can read it |
|---|---|---|
| Your memory | In the folder `Mytopus` in your personal folder (on Windows, that is `C:\Users\` and your name), as normal text files | You, and every program that runs on your computer under your name |
| What Mytopus needs itself, and saved chats | In the folder `.mytopus`, also in your personal folder | The same. Only the chats are encrypted there. |
| Your keys | In the password store of your computer. If it has none, in a file that only you can read. | You, and programs under your name, while you are signed in to the computer |
| The copy, if you want one | In the place that you chose | Only your own computers and your recovery kit can open it. Whoever runs the place can see how many files there are, about how big they are and when they change, and can work out how many computers you have. |
| What an agent looks up | Goes to the AI that this agent uses, like everything else in your chats | Whoever runs this AI, by their own rules |

There is no account, and Mytopus has no server of its own. What it protects against and what it does **not** protect
against is in [Security](security.md).

## Can the makers of Mytopus read my memory?

No. It never comes to us.

## Does Mytopus use an AI, or the internet?

It never uses an AI by itself.

It goes to the internet only for two things: to the place that you chose for the copy, and to a tool on the web, if you
connected one that needs Mytopus for that and an agent uses it. It sends no data about you to anyone. Without the
internet, everything but these two things works as usual.

On Windows, the installer also gets a part from Microsoft (WebView2) if your computer does not have it yet.

## Will my agents always remember everything?

Not by magic. An agent decides by itself when it looks something up and when it saves something. Mytopus explains to it
how that works, but can't make it do it. If you want to be sure, just say so: "Remember that …" or "Look into my
memory."

## Can I keep passwords in it?

Please use a password manager for that. Mytopus tries to keep passwords out of the memory, but it can't recognize every
one.

## What if I lose my computer?

With a copy in another place, only what was not copied yet is lost.

- **Could somebody else have it? Then do this first:** change the password of the place where your copy is.
- **You still have another computer with Mytopus:** remove the lost one there, on the page **Computers**. Mytopus can
  then also leave out what was saved on the lost computer after a certain day.
- **You have none:** install Mytopus on a new computer and choose **Use my recovery kit**.

Without a copy, your memory was only on the lost computer.

What is on the lost computer stays there. Your memory is not encrypted there, so turn on the encryption of the whole
disk on every computer. It is called BitLocker or device encryption on Windows, FileVault on a Mac, and LUKS on Linux.

The guide goes through it step by step: [A computer is lost or broken](guide.md#a-computer-is-lost-or-broken).

## What if I lose my recovery kit?

As long as you have a computer with Mytopus, you can make a new one on the page **Computers**. The old one stops working
then. If you lose your kit and all your computers, nobody can open your copy any more, not even we.

## How do I get updates?

Mytopus does not look for updates by itself. With a free GitHub account, you can hear about them: click **Watch** at the
top of the page of this project, then **Custom**, and choose **Releases** and **Security alerts**. Install the new
version over the old one. Your memory stays as it is. Then close your agents and open them again, because an agent that
is still open goes on with the old version.

## How do I get rid of it completely?

1. On Windows, remove Mytopus in the settings of Windows like any other app. This also takes it out of the files of your
   agents. On a Mac or on Linux, first open each agent on the page **Agents** and disconnect it, then delete the app. If
   you copied a text into the settings of an agent yourself, delete it there, too.
2. Your memory is still there after that. If you don't want it any more, delete the folders `Mytopus` and `.mytopus` in
   your personal folder. **Do you use Mytopus on other computers, too?** Then keep the encrypted copy, because they need
   it, and remove this computer on one of them, on the page **Computers**. If not, delete the copy as well (in a cloud
   drive, that is the folder `Mytopus encrypted copy`). None of this can be undone.
3. In the password store of your computer, there can still be entries with the word `mytopus`. You can delete them, too.

## What if this project ends one day?

You keep everything. Your memory is a folder with normal text files, and you can read it with any program. The encrypted
copy can be opened without Mytopus as well: with your recovery kit and the free program `age`. [This
page](recovery-by-hand.md) shows how.
