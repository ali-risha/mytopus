# Guide

Step-by-step instructions for everything in Mytopus. This is version 0.1, an early release: see [what has been
tested](which-agents.md#what-we-tried-with-real-agents), and keep your own copy of anything important.

**Start**

- [The words in the app](#the-words-in-the-app)
- [Set up Mytopus](#set-up-mytopus)
- [Keep your recovery kit safe](#keep-your-recovery-kit-safe)
- [Keep a copy in another place](#keep-a-copy-in-another-place)
- [Add another computer](#add-another-computer)

**Your agents**

- [Connect an agent](#connect-an-agent)
- [Bring in what an agent already knows](#bring-in-what-an-agent-already-knows)
- [Talk to an agent about your memory](#talk-to-an-agent-about-your-memory)
- [Passwords for tools](#passwords-for-tools)

**Your memory**

- [Read and change your memory](#read-and-change-your-memory)
- [Say OK to new things](#say-ok-to-new-things)
- [Undo something](#undo-something)
- [Keep things apart with areas](#keep-things-apart-with-areas)
- [Share tasks](#share-tasks)
- [Keep chats and go on with them](#keep-chats-and-go-on-with-them)

**When something changes**

- [A computer is lost or broken](#a-computer-is-lost-or-broken)
- [Take everything with you](#take-everything-with-you)
- [Remove Mytopus](#remove-mytopus)
- [When something does not work](#when-something-does-not-work)
- [Use Mytopus without the app](#use-mytopus-without-the-app)

## The words in the app

| Word | What it means |
|---|---|
| Agent | A program that works for you with the help of an AI, for example Claude Code or Codex |
| Brain | Everything that Mytopus keeps for you |
| Fact | Something your agents should know, for example an address or a decision |
| Rule | Something your agents should always do, or never do |
| Skill | How to do something, step by step. An agent reads it when it needs it. |
| Connection to a tool | What an agent needs to use another program or a service, for example your calendar |
| Area | A part of your brain, for example for your work or for one project. You choose which agents can see it. |
| Task | Something that should be done. All agents see the same list. |
| Handoff note | What an agent writes down for the next one: the goal, what is done, and what comes next |
| Copy | Your brain once more in another place. It is encrypted, so nobody can read it without the right key. |
| Recovery kit | A long key that can open your copy if you lose all your computers |

## Set up Mytopus

When you open Mytopus for the first time, it asks what you want:

- **Start new**, if this is your first computer with Mytopus.
- **Add this computer**, if you already use Mytopus on another one. See [Add another computer](#add-another-computer).
- **Use my recovery kit**, if your other computers are lost or broken. See
  [All your computers are gone](#all-your-computers-are-gone).

If you start new, there are six short steps:

1. **This computer.** Give it a name, so that you can tell your computers apart later.
2. **Place of the copy.** Mytopus shows the cloud drives that it found. Choose one of them or another place. With
   **Only on this computer** there is no copy, and you can choose a place later. More about this is in
   [Keep a copy in another place](#keep-a-copy-in-another-place).
3. **Recovery kit.** Save it now. The [next part](#keep-your-recovery-kit-safe) explains why and where.
4. **Agents.** Mytopus has ticked the agents that it found on your computer. Take the tick away where you don't want it.
   Below each agent you can look at every change in its files before it is made. Then click **Connect**. With
   **Not now** you go on without them.
5. **What they know.** Your agents may have rules, skills, connections to tools and notes already. Everything is ticked,
   except for what looks odd. It all goes into the area "Personal", which every connected agent can see. So take the
   tick away from things that not every agent should know. Then click **Bring in**, or **Skip this**.
6. **Ready.** If you tick **Start Mytopus with the computer**, your memory is always up to date. Mytopus then also stays
   on when you close its window. You find its small icon next to the clock, or on a Mac in the bar at the top. This tick
   is only there in the app, not in a web browser.

**Now close your agents and open them again.** Most of them notice Mytopus only when they start.

## Keep your recovery kit safe

Your recovery kit is one long key. If all your computers are lost or broken, only this key can open your copy. Nobody
else has it, and nobody can make it again for you then, not even the makers of Mytopus.

**Save it.** Choose **Save as a file**, **Print** or **Copy**. Good places are a drawer with your documents or a
password manager, and two places are better than one. Two places are *not* good:

- Only on this computer. If the computer is gone, the kit is gone, too.
- Next to the copy, for example in the same cloud drive. Whoever has both can read everything.

Then click **I have saved it**. Mytopus asks for the last 6 letters. Look for them in the kit that you saved, so that
you really know that it is there.

If you stop before that, the first page reminds you with the button **Save my recovery kit**.

If you used **Copy**, paste the key at once. When you go on, Mytopus clears the clipboard. Does Windows show you a list
when you press the Windows key and V? Then delete the key there, too.

**Try it.** Go to **Computers** and choose **Test a recovery kit**. Mytopus opens your copy with it, so you know that it
would really bring everything back. This changes nothing.

**Make a new one** if you lost it, or if somebody else could have seen it. Go to **Computers** and choose
**Make a new recovery kit**. The old one works until the new one is saved and checked. If Mytopus then says that the
copy does not know the new kit yet, keep the old one until the copy is up to date. After that, the old one opens nothing
new any more. If somebody could really have used the old one, please read
[what the new kit can't do](security.md#if-somebody-had-your-old-recovery-kit).

## Keep a copy in another place

Without a copy, your brain is only on one computer. If it breaks, everything is lost. The copy also brings your memory
to your other computers.

It is encrypted before it leaves your computer. Whoever runs the place can't read it.

You choose the place in the set-up, or later in the **Settings** with **Choose a place**.

### A cloud drive

If the program of your cloud drive is on your computer, Mytopus finds it by itself. It knows OneDrive, Dropbox, Google
Drive, iCloud Drive, Box, Nextcloud and ownCloud, and on a Mac also others, for example Proton Drive. Choose yours, and
Mytopus makes a folder `Mytopus encrypted copy` in it. Please don't change, rename or move anything in there.

Mytopus only puts the files into this folder. The program of your cloud drive uploads them. So wait until that program
is done, too, before you turn your computer off.

### Another folder

Choose **Another folder**, for example on a USB drive or on a network drive. If there are other files in it, Mytopus
makes a folder `Mytopus encrypted copy` between them.

A USB drive has to be plugged in. If it is not there, Mytopus says that the copy needs you. Nothing is lost then.
Mytopus tries again by itself, and the copy catches up when the drive is back.

### My own server

This part is for people who run a server or rent storage. Open **My own server** and choose what fits.

**Nextcloud or another web folder** (also called WebDAV)

| Field | What to write |
|---|---|
| Address | The address of your web folder, and behind it the name of a new folder for the copy, for example `https://cloud.example.org/remote.php/dav/files/anna/Mytopus`. Nextcloud shows its address in the settings of the page "Files". |
| User name | The one that you use there |
| Password | The one that you use there. If you normally confirm the login with your phone, make an *app password* in the settings of your account and use that one. |

The address has to start with `https://`. Mytopus takes one with `http://` only in your own network, and only if you
tick **Use this address although it is not protected**. A server with a certificate that it made itself does not work.

**Online storage with access keys** (also called S3)

| Field | What to write |
|---|---|
| Address of the storage | Your provider calls it the *endpoint*. |
| Region | Your provider names it. If you find nothing about regions there, write `us-east-1`. |
| Name of the bucket | Make a bucket at your provider first. Mytopus does not make one. |
| Folder in it | It can stay empty if the bucket is only for Mytopus. |
| Access key, Secret key | Best is a key of its own that can only use this bucket. It has to be allowed to list, read, write and delete. |

**Server with SSH** (also called SFTP)

| Field | What to write |
|---|---|
| Server | Its name or its number, for example `nas.example.org` |
| Port | Nearly always 22 |
| User name | The one on the server |
| Folder on the server | For example `Mytopus`. Mytopus makes it if it is missing. Without a slash at the beginning, it is in the folder of this user. |

Here, Mytopus uses the SSH keys that your computer already has. A password for the server does not work. If your key
itself has a password, add it with `ssh-add` first.

The first time, Mytopus asks **Is this your server?** and shows its fingerprint. Compare it with the one that your
provider names. If you set up the server yourself, open **I set up the server myself** to see how to find the right one.
If they are the same, click **I compared it, it is my server**. If not, don't go on, because another computer could be
pretending to be your server.

### Look after the copy

- **What is its state?** It always stands below the menu, for example **Up to date** or **The copy needs you**.
- **How often is it brought up to date?** By itself, as long as Mytopus or one of your agents is open. **Copy now** in
  the **Settings** does it at once.
- **Can I move it?** Yes, with **Choose another place** in the **Settings**. Choose the new place on your other
  computers, too. The old copy stays where it is. Delete it yourself when all your computers use the new place.
- **Can I stop it?** Yes, with **Stop keeping a copy** in the **Settings**. This computer then gets nothing new from
  your other ones, and they get nothing new from it.

## Add another computer

Your computers meet in the place of the copy. So [choose a place](#keep-a-copy-in-another-place) first, if there is none
yet.

1. Install Mytopus on the other computer, open it, and choose **Add this computer**.
2. Give the computer a name, and choose the same place as on the first one. If it is a cloud drive, install its program
   first and wait until your files are there.
3. Now the other computer asks for a code. On your first computer, go to **Computers**, click **Add a computer**, and
   then **Show the code**.
4. Type the code in on the other computer, and let nobody else see it. It works only once, and for 30 minutes.
5. Now both computers show a number. If it is the same one, click **Yes, the same number** on the other computer and
   **Yes, let it in** on the first one. If the numbers are different, somebody else has used your code: click
   **No, stop** on both, and show a new code. In a cloud drive, it can take a minute until both show their number. If
   the other computer still waits after some minutes, the code was probably stopped. Click **Cancel** there and take a
   new one.

After that, both have the same memory. These things are different on each computer, so choose them there again: which
agents are connected, which folders belong to an area, and the [passwords for tools](#passwords-for-tools).

## Connect an agent

Go to **Agents**. Below **Found on this computer** are the agents that you can connect. Click **Connect** next to one of
them.

**1. Choose what it gets.**

| Tick | What it does |
|---|---|
| **Your rules and most useful facts** | Mytopus writes them into the file where the agent keeps its instructions. They are from the area "Personal". |
| **Your skills** | The agent gets copies of them, from all areas that it can see. |
| **Connections to tools** | One of them is Mytopus itself: with it, the agent can look things up and save them. The others are your own tools. |
| **Its own extras** | Things that only this agent understands, such as its commands and themes. They are most useful on a new computer. |
| **A note at the start of each chat** | It says which tasks are open, and where the last chat stopped. |
| **Use Mytopus without asking** | The agent does not ask you each time it looks something up in Mytopus or saves something there. You only see this for agents where it has an effect. |

Not every agent can take all of this. Here is [what each one can do](which-agents.md).

**2. Look at what changes.** Mytopus lists every file that it would change, and you can open each one. It changes only
what you see there, and it keeps the old files.

**3. Click Connect.** Then close the agent and open it again. In Codex, type `/hooks` once and allow the note from
Mytopus.

If one of the files was changed in the meantime, Mytopus writes nothing and shows you the changes once more.

You can come back at any time, change the ticks, and click **Make these changes**.

### Use Mytopus without asking

Many agents ask for your permission before they use a tool, and Mytopus is a tool for them. With the tick **Use Mytopus
without asking**, they don't ask about Mytopus any more. For everything else, they ask you as before.

- For a new connection, the tick is there at first. Take it away if you want to be asked. An agent that you connected
  before this choice existed stays as it was until you tick it yourself.
- The agent still can't say OK to its own proposals, erase something for good, open an area for itself, or read a
  password. [Here is what it means for your security](security.md#agents).
- If you have told your agent that it must never use Mytopus, or always has to ask, that stays as it is.
- If you take the permission back in the agent itself, Mytopus does not add it again.
- Grok Build in the terminal also follows the settings of Claude Code. If you tick it for Claude Code, it counts for
  both.

Some agents have no place where Mytopus could write this down, so you do it there yourself.
[Here is how](which-agents.md#using-mytopus-without-asking).

### An agent that is not in the list

This works if your agent can use tools. The standard for that is called *MCP*, so look for this word in its settings.

1. At the end of the page **Agents**, below **Use another agent**, type in its name and click **Add this agent**.
2. Copy the text into the settings of the agent, where its tools are listed.
3. Start the agent again.

If your agent also reads the folder `.agents` in your personal folder, connect **Other agents** on the same page.
Mytopus then puts your rules, facts and skills into this folder.

**Does your agent keep its things in a folder of its own?** Then also choose this folder below **Its folder**, before you
click **Add this agent**. The agent then gets a page like the others. Mytopus looks for skills, instructions and memory
in this folder and in all folders in it, never outside of it, and shows you what it found before anything comes in. It
leaves out files with logins. It can't know which files your agent reads, so it only writes into this folder if you
tick that yourself.

### Disconnect an agent

Click on the agent on the page **Agents**, open **Disconnect this agent**, and click **Disconnect**. Everything that
Mytopus added to its files is taken away again. Your memory stays, and so does what you changed in these files yourself.

For an agent that you connected yourself with the short text, click **Remove from the list**, and delete the text from
its settings.

## Bring in what an agent already knows

Most agents keep rules, skills and connections to tools in files. Claude Code, Codex and Hermes also write down what
they learn about you. Mytopus can copy all of this into your memory, so that your other agents know it, too.

1. On the page **Agents**, click on a connected agent. Below **What it already knows**, click **Look for it**.
2. What is new is ticked. If something looks odd, for example like an order to an agent, Mytopus says so and leaves out
   the tick. Take the tick away from everything else that should not come in.
3. If you have several areas, choose one below **Into which area?**.
4. Click **Bring in**.

**What you bring in counts at once**, also rules, skills and connections. Only what looks odd waits for your OK after
that. The list shows the beginning of each entry, where its file is, and the names of the other files of a skill. So
take the tick away from everything that you don't know, for example a skill that you once got from somewhere, or open
its files first.

Some skills are not from you: they came with your account, for example from your company, or with a plugin. Mytopus
says so and puts no tick there. Tick only what all your agents may know.

The files of the agent stay as they are. Some entries can't come in, for example because there is a password in them, or
because a skill needs other parts of its plugin. Mytopus lists them with the reason. What is already in your memory does
not come in twice.

### What comes in later

After you have looked once, Mytopus keeps looking about every minute, as long as the app is open or one of your agents
is running. It finds what is new in the files of your connected agents, and what has changed there.

In the **Settings**, below **What comes in from your agents**, you choose for each kind of thing what happens then:

- **By itself:** it counts at once, and your other agents get it. You can undo it on the first page.
- **After my OK:** it [waits for you](#say-ok-to-new-things).
- **Leave it alone:** Mytopus does not touch it. Your agents can't save such things themselves either.

| Kind | At first |
|---|---|
| What they learned about you | By itself |
| Your instructions, skills, ready-made commands, connections to tools, extras of one agent | After my OK |
| Skills from your account and from plugins | After my OK |
| Things in the folders of your areas | After my OK |

With **Everything by itself**, nothing of all this waits any more. That is comfortable, but skills and connections can
start programs, so think about it first. Two things always stay the same: what looks odd waits for your OK, and passwords
don't come in.

Good to know:

- What you left out, refused or deleted does not come back by itself.
- If you and an agent change the same thing, Mytopus puts both changes together. If that does not work, it asks you.
- When a rule or a skill changes, the file that it first came from gets the new text, too. So an agent never reads the
  old and the new one side by side. Mytopus only does that if the file still says exactly what it said before. If you
  have changed something else in it, it stays as it is.
- What an agent deletes in its own files stays in your memory.
- If you delete the area in which an agent saves what it learns, nothing more comes in from it. Open its page and look at
  what it knows once more.
- If you don't let what they learned count **by itself**, facts that you change in the folder `Mytopus` wait for your OK
  too. Mytopus can't know whether it was you or an agent.
- Two agents can write down the same thing in different words, and two of your computers can bring in the same thing at
  the same time. If the words are exactly the same, Mytopus shows you both under **Waiting for your OK**. Click **Keep
  this one** for one of them, or keep all of them. What you don't keep can be brought back. If the words are different,
  Mytopus can't know that they mean the same, so delete one yourself.
- Things in the folder of an [area](#keep-things-apart-with-areas) only count in this area. That is also true for the
  memory that Claude Code keeps for a folder.

### What Mytopus can't bring along

- **Logins,** for example to your mail or your calendar. Each agent needs its own, so sign in there once.
- **What the maker of an agent keeps on its own servers,** for example the memory of GitHub Copilot, or the memory of a
  chat app. No program on your computer can read it.
- **Parts of a plugin that only work in one agent.** Its skills can often be used by the others.

## Talk to an agent about your memory

You don't need special commands. Just say what you want, in any language that your agent understands:

| What you want | What you can say, for example |
|---|---|
| It should remember something | "Remember that the shop is closed on Mondays." |
| It should look something up | "What do you know about our opening hours?" |
| All agents should always do something | "Propose a rule: always answer in short sentences." |
| Several agents should share the work | "Make a task for each of these points." |
| Another agent should go on | "Write a handoff note." Then, in the other agent: "Go on where the last agent stopped." |

Three things are good to know:

- An agent decides by itself when it looks something up and when it saves something. Mytopus can only explain it to the
  agent.
- Mytopus gives your rules to the agents, but it can't make sure that they follow them. A rule that an agent proposes
  [waits for your OK](#say-ok-to-new-things) first.
- If an agent works in a folder that [belongs to an area](#keep-things-apart-with-areas), it uses this area. Otherwise
  it uses "Personal".

## Passwords for tools

Some connections to tools need a password or a key. Mytopus never writes it into the files of an agent, and it is never
in your brain or in the copy. Each computer keeps its own in its password store.

So when a connection comes in from an agent or from another computer, its password does not come along. Go to
**Agents**. Below **Passwords for your connections** you see what is missing. Click **Type it in**. Mytopus never shows
a saved password again, but you can click **Replace it** or delete it.

## Read and change your memory

Go to **Memory**. You can search for a word, or show only one area or one kind of entry.

- **Write something yourself.** Click **New entry**, and choose if it is a fact, a rule or a skill. It counts at once.
- **Change something.** Open the entry and click **Edit**.
- **Delete something.** Open the entry and click **Delete**. Your agents can't see it any more. At the end of the list,
  you find it again with **Show deleted entries**, and there you can **Bring back** everything.
- **Several at once.** Click **Select** above the list. Then you can move or delete them together.
- **Erase something for good.** Open the entry, then **More**, and click **Erase for good**. It is gone with its whole
  history, on all your computers and in the copy. **This can't be undone**, not even with your recovery kit. If an agent
  still has a copy in its own files, Mytopus tells you where, but it can't erase it there.

**Don't write passwords into your memory.** Mytopus refuses a text if it recognizes a password, a key or the number of a
payment card in it. But it does not recognize every one. If it is wrong about a text, click **Save it anyway**.

### Your memory as files

Your memory is also a normal folder with the name `Mytopus`. It is in your personal folder: on Windows that is
`C:\Users\` and your name, on a Mac `/Users/` and your name. In the **Settings**, **Open the folder** takes you there.
You can read and change the files with any program.

- If you change a fact, a task or a handoff note there, it counts at once. Rules, skills and connections to tools
  [wait for your OK](#say-ok-to-new-things) first, because other programs could change these files, too.
- If you delete the file of a fact, a task or a handoff note, the entry is deleted. You can bring it back in the app.
  All other files come back by themselves. Delete these entries in the app.
- If more than half of all files are suddenly gone, Mytopus puts them back and tells you.
- Leave the line that starts with `id:` as it is. Mytopus needs it to recognize the entry.
- **Don't put this folder into a cloud drive.** It is not encrypted. The copy is there for that.

For people who know Git: the folder `.mytopus/history.git` in your personal folder has the history of your memory as a
normal Git repository. You can read it with any Git program. It stays on this computer and is not encrypted.

## Say OK to new things

When an agent saves a fact, a task or a handoff note, it counts at once, and you can [undo it](#undo-something).

Rules, skills and connections to tools can do more: they tell all your agents what to do, and some of them start
programs on your computer. So they wait until you say OK. Go to **Waiting for your OK**. There you see who proposed
something, why it waits, and what would change.

- **OK, use it**: from now on, your agents use it.
- **Edit first**: change the text, then click **Use my wording**.
- **No, don't use it**: nothing changes.

Read everything before you say OK, most of all which program is started and which address a connection has. If you don't
understand something, say no. You lose nothing by that.

**Sometimes a fact waits, too.** Agents read web pages, e-mails and documents that strangers have written, and somebody
could hide an order to your agents in there. So Mytopus looks at every text. If something looks like an order to an AI,
is hidden, or would send data away, it asks you first.

This is a help and not a wall. In a test with made-up orders, Mytopus found about 8 of 10 that were written in usual
words, but only 2 or 3 of 10 in unusual words. So have a look at **Saved lately** on the first page now and then.

### Two different versions

If the same entry is changed on two computers at the same time, Mytopus puts both changes together. If that is not
possible, you find both on the page **Waiting for your OK**. Until you decide, your agents use the newest one. Click
**Use this one** next to the right version, or **Write my own version**.

### Ask on each computer

Normally, your OK counts on all your computers. If you tick **Ask on each computer** in the **Settings**, this computer
asks you itself, also if you have already said OK on another one. This is safer if other people can use one of your
computers.

## Undo something

- **One thing:** on the first page, below **Saved lately**, click **Undo** next to it.
- **Everything from one chat:** click **Undo all** below the things that an agent saved in this chat. What was changed
  again later stays as it is, and Mytopus tells you.
- **An older version:** open the entry in the **Memory**. Below **History**, open **What changed** and click
  **Go back to this version**. For skills with more than one file, you can only look at older versions here.
- **Something deleted:** see [Read and change your memory](#read-and-change-your-memory).

Only what you erase for good can't be brought back.

## Keep things apart with areas

At first there is only the area "Personal", and every connected agent can see it. To make another one, go to **Areas**
and click **New area**.

- **Who may see it:** **All connected agents** or **Only these agents**. If you tick no agent, only you can see it.
- **Chats:** see [Keep chats and go on with them](#keep-chats-and-go-on-with-them).
- **Folders on this computer:** when an agent works in one of these folders, it uses this area. Each folder can only
  belong to one area. Choose them again on every computer, because the folders there can be different.

To move entries into the area, click **Select** in the **Memory**, tick them, and click **Move**.

**An area is not a lock.** Mytopus does not give an agent anything from an area that it may not see. But many agents can
read files on your computer, and your memory is a folder with normal files. If an agent must never see something, don't
keep it on the same computer.

You can delete an area at the end of its page with **Delete this area**. Mytopus asks if the entries should move to
another area or be deleted, too.

## Share tasks

Go to **Tasks**. You and your agents write down there what should be done, for example with **New task**.

When an agent starts with a task, it stands below **In progress**, and no other agent can take it. If the agent stops
without a word, for example because you closed it, the task is free again after half an hour. With
**Open it for others**, it is free at once.

Click **Mark as done** when it is finished, or **Not needed**. With **Open again** it comes back.

## Keep chats and go on with them

Mytopus keeps no chats, unless you want it. You choose it for each [area](#keep-things-apart-with-areas):

- **Don't keep chats.** They are only in the agent itself.
- **Keep a summary.** That is the title, your first message and the last answer.
- **Keep the whole chat.** Passwords and keys that Mytopus recognizes are taken out first.

From then on, the chats of your connected agents come in by themselves. Older ones come in when you click
**Bring in older chats** on the page **Chats**.

A chat belongs to the area of the folder that it was in. If that folder belongs to no area, it is "Personal". Saved
chats are always encrypted, also on your computer. Pictures and files from chats are not kept.

On the page **Chats** you can search and read them.

- **Continue in another agent** gives you a text with what is important. Paste it into any agent, and it can go on from
  there.
- **Erase** takes the chat away for good, on all your computers and in the copy. The agent may still have it.

Every agent saves its chats in its own way, and that way can change with a new version of the agent. Then it can happen
that new chats don't come in until Mytopus is updated, too.

## A computer is lost or broken

### You still have another one with Mytopus

Open Mytopus on your other computer, go to **Computers**, and click **Remove** next to the lost one. Mytopus asks what
happened to it:

- **I don't use it any more**: it is sold, broken, or not needed. Everything that was saved on it stays.
- **It was lost or stolen**: Mytopus first reminds you to **change the password of your cloud drive or server**. The
  lost computer still knows it, and whoever gets in there could shut out your other computers as well. Then it asks
  since when the computer is gone. If you know the day, nothing that the computer saved on that day or later counts.
- **I don't know this computer**: somebody else may have added it. Here, too, first change the password. Nothing that
  this computer ever did counts.

**After you have changed the password**, your computers need the new one. If you had typed the old one into Mytopus, go
to the **Settings**, click **Choose another place**, and enter the same place with the new password. If your copy is in
a cloud drive, sign in again in the program of this drive. Do this on each of your computers.

If somebody else could have the computer, Mytopus also asks for your recovery kit. You can go on without it, but with
the kit it is safer: then the other computer can't undo your decision. Mytopus also shows if the lost computer had added
others, or had made your recovery kit. If you don't know one of these computers, remove it too. If it was not you who
made the kit, make a new one afterwards. If the lost computer had removed others, tick the ones that you still have.
Then click **Remove it**. From now on it gets nothing new, and nothing new is taken from it.

At the end, Mytopus shows what is left to do:

1. If your recovery kit was kept with the lost computer, [make a new one](#keep-your-recovery-kit-safe).
2. Change the passwords of your tools.
3. Open Mytopus on all your other computers soon, so that they hear of it.
4. Look at the first page and undo what isn't from you. Look at the page **Chats**, too. Chats that came from the lost
   computer stay until you erase them.

Did you hear only later that somebody else had a computer that you have already removed? On the page **Computers**, open
the list of removed computers and click **Somebody else could have had it**.

Your other computers have to hear of this. So if the place of your copy can't be reached, Mytopus removes nothing and
tells you.

What is already on the lost computer stays there, and Mytopus can't erase it from far away. Whoever can sign in to that
computer can read it. What helps is to encrypt the whole disk *before* it is lost: with BitLocker or device encryption
on Windows, FileVault on a Mac, or LUKS on Linux.

### All your computers are gone

You need two things: your copy and your recovery kit.

1. **Could somebody else have one of your old computers? Then first change the password of your cloud drive or server.**
   The old computer still knows it. Change those of your tools later, too.
2. If your copy is in a cloud drive, install its program on the new computer, sign in, and wait until your files are
   there.
3. Install Mytopus, open it, and choose **Use my recovery kit**.
4. Give the computer a name, and choose the place of your copy.
5. Type in the key from your kit, or open the saved file. If Mytopus says **Not everything is here yet**, your cloud
   drive may still be copying. Wait until it is done, then click **Look again**. You can also go on without the rest,
   and it comes later. But what is missing from a computer that you don't have any more then stays out for good.
6. Mytopus asks about each of your old computers. Those that you don't have any more are shut out: they get nothing new,
   and nothing new is taken from them. If you have only set up the same computer again, choose
   **It is this computer, set up again**. If a lost computer had removed others, tick the ones that you still have.
7. What the lost computers had saved until now stays. If somebody else could have used one of them, go to **Computers**
   afterwards, open the list of removed computers, and click **Somebody else could have had it**.
8. If somebody else could have your recovery kit, [make a new one](#keep-your-recovery-kit-safe).

### This computer is shut out until you decide

Two of your computers have removed each other, or somebody else has one of them. Mytopus can't tell which one is still
yours, so both wait for you. [Security](security.md#if-computers-shut-out-each-other) explains why.

1. If somebody else could have one of them, first change the password of your cloud drive or server.
2. Open Mytopus on another computer that is not shut out. The first page shows what has happened. Go to **Computers**,
   and remove the one that you don't have any more, or the one that was wrong. Tick the ones that you still have.
3. On the computers that are in again, click **Try again**. It can take a minute until they hear of it. If one of them
   still says the same after that, click **Set up this computer again** there.

If you have no other computer, click **Decide here**. You need your recovery kit for this. Mytopus shows who has removed
this computer, and you remove the ones that are not yours any more. This computer is in again then.

### You removed a computer, but still have it

Mytopus says on it: **This computer was removed**, and which computer did it. If that was a mistake, click
**Add this computer again**. If not, click **Take Mytopus out of my agents**. Otherwise your agents there still have
your rules and facts in their files.

To add it again, you need a code from one of your other computers, as in [Add another computer](#add-another-computer).
If you have no other computer, click **Use my recovery kit** instead.

When you add it again, everything that you deleted on your other computers in the meantime is deleted there, too. What
this computer had saved and could not send any more comes in again from your folder `Mytopus`. If Mytopus is not sure
about a file there, it leaves the file alone and tells you what you can do.

The old files of Mytopus stay in a folder `old-…` in `.mytopus`. They can still have something that you erased for good.
So delete this folder when you don't need it any more.

**Was it not you who removed it?** Then somebody else may be using the computer that is named there, or has your
recovery kit. Click **That was not me** and get your kit. Mytopus reminds you to change the password of your cloud drive
or server first. Then remove the wrong computer, and this one is in again. If you don't have your kit any more, start a
[new brain](#somebody-else-had-a-computer-and-your-recovery-kit).

If this computer was removed with a recovery kit, nobody can take that back. If you have another computer that is not
removed, make a new kit there and add this one again. If not, start a new brain, as in the next part.

### Somebody else had a computer and your recovery kit

Whoever had both can always get back into your brain. So start a new one, which nobody else has a key to:

1. Change the password of your cloud drive or server.
2. On the computer that knows the most, go to **Computers**, open **Somebody else had a computer and my recovery kit**,
   and click **Start a new brain with everything in it**. If this computer is shut out, you find the same button behind
   **That was not me** and **Decide here**.
3. If somebody else had one of the computers in the list, tick it. The same goes for a computer that you don't know.
   Then choose what fits:
   - **I know the day:** what the computer saved from that day on stays behind, and also all chats that it saved,
     because nobody can tell from when they are.
   - **I don't know, or nobody could have used it:** everything comes along. Look through what it saved lately.
   - **I don't know this computer:** nothing that it saved comes along.

   Then click **Start the new brain**.
4. Save the new recovery kit. The old one does not open the new brain.
5. Go to the **Settings**, click **Choose a place**, and choose a new one for the encrypted copy. The old copy stays
   where it is, so its folder can't be used. In a cloud drive, make a new empty folder first. Then choose it with
   **Another folder**.
6. On each of your other computers, go to **Computers**, open **Somebody else had a computer and my recovery kit**, and
   click **Move to the new brain**. If the computer says that it was removed, click **Add this computer again** there.
   When Mytopus asks for the place of the copy, choose the new one. The code for it comes from the computer with the new
   brain, as in [Add another computer](#add-another-computer).
7. When everything works, delete the old copy. Also delete the folders `old-…` in `.mytopus` on your computers.

Your memory with its older versions, your areas, chats, settings and connected agents come along. What only another
computer knew, and had not sent yet, does not. It stays in the old files on that computer. So if you can, open Mytopus
on your other computers for a few minutes before you begin with step 2.

On each computer that moves to the new brain, Mytopus takes itself out of the agents, so that they don't go on with the
old brain. Connect them again there.

## Take everything with you

Your memory belongs to you, and you can leave at any time. In the **Settings**, go to **Save everything as files**,
choose a folder, and click **Save the files**. You get a new folder with normal text files, also of your saved chats.

These files are not encrypted, so be careful where you put them.

The encrypted copy can be opened without Mytopus as well, even if Mytopus no longer exists. See
[Open your brain without Mytopus](recovery-by-hand.md).

## Remove Mytopus

1. **Take it out of your agents.** On Windows, this happens by itself in the next step. On a Mac and on Linux,
   [disconnect every agent](#disconnect-an-agent), and take the tick away from **Start Mytopus with the computer** in
   the **Settings**. If you copied a text into the settings of an agent yourself, delete it there, on every system.
2. **Remove the app** like any other app of your computer. Your memory is still there after that.
3. If you don't want your memory any more, **delete these folders**. This can't be undone.
   - `Mytopus` in your personal folder: your memory.
   - `.mytopus` in your personal folder: what Mytopus itself needs. A Mac and Linux hide folders with a dot. In the
     Finder, you see them after you press Cmd, Shift and the dot key.
   - `Mytopus encrypted copy` in your cloud drive, or the folder that you chose on your server. Look into the trash of
     your cloud drive, too.
4. **Your keys** are in the password store of your computer, with the word `mytopus` in their names. On Windows it is
   called *Credential Manager*, on a Mac *Keychain Access*. You can delete them there.

If you use Mytopus on other computers, too, first remove this one there, on the page **Computers**, and keep the copy.

## When something does not work

The first page says when something needs you, and what you can do. These are the most common things:

| What you see | What helps |
|---|---|
| An agent does not know Mytopus. | Close it completely and open it again. On the page **Agents** you see if it is connected, and when it was last used. In Codex, type `/hooks` and allow the note from Mytopus. |
| An agent asks each time before it uses Mytopus. | Click on the agent on the page **Agents**, tick **Use Mytopus without asking**, and click **Make these changes**. If you don't see this tick, [look here](which-agents.md#using-mytopus-without-asking). |
| **Its files are not up to date** | Click on the agent, look at the changes, and click **Make these changes**. |
| An agent says that it is not allowed to use an area. | Go to **Areas**, open the area, and tick the agent. |
| **The copy needs you** | The first page says why. Often the place can't be reached for a while. Your memory on this computer is fine, and Mytopus tries again by itself. |
| **There is no brain in this place** | In a cloud drive, it can take a while until all files are there. Or your other computer uses another place. |
| **There is already a different brain in this place** | Two brains can't share one place. Choose another one. If it is the brain of your other computer, choose **Use the brain that is there** in the set-up. |
| *Some changes from … are still on their way.* | The copy is not complete yet. Turn on the computer with this name, and wait until its cloud drive has uploaded everything. |
| *This computer can't read the newest changes.* | Open Mytopus on your other computers for a few minutes. If this computer is still in their list, it gets the missing key by itself. If it isn't, it was removed while it was switched off for a long time. Then what it saves does not reach the others: click **Set up this computer again** on the first page. Don't make a recovery kit on it, and keep the one that you have. |
| *Somebody put changes into the storage that are not from your computers.* | Somebody else can write into the place of your copy. Mytopus did not use these changes. Change the password of this place. |
| *… was added to your brain*, *… was removed from your brain*, or *The recovery kit that was made on …* | This happened on another computer. If it was you, click **That was me**. If not, do what stands there: somebody else may be using that computer. |
| *The computer … seems to exist twice.* | Its files were copied to another computer, or came back from a backup. After a backup, everything is fine. If you don't know the reason, somebody else may have its key: remove this computer on another one, and add it again. Or click **Set up this computer again** on its first page. |
| *At the moment, no recovery kit can open your brain.* | Go to **Computers** and choose **Make a new recovery kit**. Without one, nobody can bring your memory back if all your computers are lost. |
| *… was let in, but adding it was stopped …* | Start again with a new code. If the numbers on the two computers were different, also change the password of the place of your copy. |
| *The settings of Mytopus on this computer were damaged …* | Your memory is fine. Choose the place of the copy again, and connect your agents again. |
| **Please open Mytopus again** | Mytopus has ended, or can't find its files. Close the window and open Mytopus again. |
| **This computer is shut out until you decide** | See [here](#this-computer-is-shut-out-until-you-decide). |
| **Mytopus can't open your brain right now** | Your keys are in the password store of your computer, and it can't be opened. Restart the computer, then click **Try again**. Only if that does not help, click **Set up this computer again**, and take your recovery kit or another computer. |
| **Mytopus can't read your brain on this computer any more** | Some of its files are damaged. Click **Set up this computer again**, and take your recovery kit or another computer. The copy and your other computers are not affected. |
| **This computer needs a newer Mytopus** | Install the newest version. |

Did nothing help? [Tell us](../../../issues). Please don't write anything private there, because everybody can read it.

## Use Mytopus without the app

On a server, or if you like to type, you can use the program `mytopus` alone. It is in the files with small letters on
the [page with the releases](../../../releases), as soon as there is one.

| Command | What it does |
|---|---|
| `mytopus ui` | Opens the same screens in your web browser. Only your own computer can open this page. The address works once, and only for two minutes. Press Enter to get a new one, and Ctrl+C to end the page. On a Mac with a macOS older than 26, use another browser than Safari. |
| `mytopus ui --no-browser` | Only shows the address. That is for a computer that you are connected to through SSH. The program says how you open the page on your own computer. |
| `mytopus status` | Says if everything works. |
| `mytopus disconnect --all` | Takes Mytopus out of the files of all agents. |

There is no command to say OK to something. Only you can do that, on the screens. That way, an agent that types commands
for you does not say OK to its own proposals by accident.
