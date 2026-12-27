# Help with Mytopus

Good to have you here! Mytopus is young, so even small things make a big difference. You can help with or without
programming, and there is no such thing as a silly question.

Please [be kind](CODE_OF_CONDUCT.md) to each other.

## Without programming

- **Try it with your agents, and tell us what happens.** So far, Mytopus was only tested with made-up files that follow
  the documentation of each agent. If something does not work with the real one,
  [that is what we want to know most](../../issues/new/choose).
- **Tell us about your agent** if it is not in [the list](docs/which-agents.md). We only need its name and the
  address of its documentation.
- **Say what you don't understand.** If a text in the app or on these pages is hard to read, that is a mistake, too.
- **Translate the app.** Nearly all texts of the screens are in one file. [This page](ui/README.md#add-a-language) says how to
  add a language.

Please never send us anything private: no memory of yours, no recovery kit, and no settings files of your agents,
because there can be passwords in them.

**Is it about security?** Then please don't write it in public. [SECURITY.md](SECURITY.md) says how to tell us.

## Build it

You need two things:

- [Rust](https://rustup.rs). The right version comes by itself the first time you build.
- A C compiler. On Windows, that is the
  [Build Tools for Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development
  with C++", on a Mac `xcode-select --install`, and on Debian or Ubuntu `sudo apt install build-essential`.

Then this makes the program `target/release/mytopus`, which agents start:

```
cargo build --release -p mytopus
```

The desktop app is in the folder `desktop`, and has a README of its own.

## Try it, but not with your own memory

**Never try changes with your real memory or your real agents.** This starts the real program and the real screens with
an empty brain in a temporary folder. It uses a made-up personal folder and keeps its keys in files. Open the address
that it prints in your browser:

```
cargo run -p mytopus --example try_the_screens
```

If you run the program itself, set these four variables first. Then it touches nothing of yours:

| Variable | What it moves |
|---|---|
| `MYTOPUS_USER_HOME` | Your personal folder, where the agents keep their files |
| `MYTOPUS_HOME` | The data folder, normally `~/.mytopus` |
| `MYTOPUS_BRAIN` | The folder with your memory, normally `~/Mytopus` |
| `MYTOPUS_KEYSTORE` | With the value `file`, keys are kept in files, and not in the password store of your computer |

For example on a Mac or on Linux:

```sh
export MYTOPUS_USER_HOME=/tmp/try MYTOPUS_HOME=/tmp/try/.mytopus MYTOPUS_BRAIN=/tmp/try/Mytopus MYTOPUS_KEYSTORE=file
cargo run -p mytopus -- status
```

And in the PowerShell of Windows:

```powershell
$env:MYTOPUS_USER_HOME = "$env:TEMP\try"
$env:MYTOPUS_HOME = "$env:TEMP\try\.mytopus"
$env:MYTOPUS_BRAIN = "$env:TEMP\try\Mytopus"
$env:MYTOPUS_KEYSTORE = "file"
cargo run -p mytopus -- status
```

To work on the screens alone, you don't need Rust: see [ui/README.md](ui/README.md).

## Test it

GitHub runs these checks for every pull request, so run them before you send one:

| What | Command |
|---|---|
| Format | `cargo fmt --all --check`, and the same with `--manifest-path desktop/Cargo.toml` |
| Common mistakes | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Tests | `cargo test --workspace --locked` |
| Screens | see [ui/README.md](ui/README.md#run-the-tests) |
| Known problems and licences of the libraries | `cargo deny --locked check`, with [cargo-deny](https://github.com/EmbarkStudios/cargo-deny), and the same with `--manifest-path desktop/Cargo.toml` before `check` |
| Opening a copy without Mytopus | see [below](#the-copy-must-stay-readable) |

All of them at once, except for the last one, with a note about what is missing on your computer:

```
scripts/check.sh
powershell -ExecutionPolicy Bypass -File scripts\check.ps1
```

The first line is for a Mac and for Linux, the second one for Windows.

The tests make up everything that they need, and never touch your memory, your agents or your password store. Some tests
of the storage need a real server program. Without it, they are left out, see
[crates/storage/README.md](crates/storage/README.md#against-real-servers).

## Where things are

| Folder | What is in it |
|---|---|
| `crates/core` | Keys, changes, the local store, the brain folder, history, chats, and keeping computers up to date. Nothing in it uses the network. |
| `crates/storage` | The places for the copy: folders, web folders, S3 and SSH |
| `crates/agents` | What Mytopus knows about each agent, and the careful changes in their files |
| `crates/app` | Everything that a person or an agent can do. The screens, the commands and the tools for agents all use it. |
| `crates/cli` | The program `mytopus` |
| `ui` | The screens, in plain HTML, CSS and JavaScript |
| `desktop` | The app: a window around the screens, and the installers |
| `docs/recovery` | The script that opens a copy without Mytopus, and its test |
| `scripts` | The checks for your computer, and small helpers for GitHub |

[docs/design.md](docs/design.md) explains how it all works. Please read it before you change something in `crates/core`.

**To add an agent**, follow [docs/add-an-agent.md](docs/add-an-agent.md). That is a good first change.

## Rules for the code

**Safety comes first.**

- Every file, database and answer from a server can come from somebody who wants to do harm. Set a limit for its size.
  No bad data may make the program panic, so don't use `unwrap`, `expect` or an index on it.
- Never follow a link out of a folder, and never build a path from a foreign name without a check.
- Never write a password, a key or the content of a file into an error message.
- Don't invent cryptography. Everything that Mytopus uses is in
  [docs/security.md](docs/security.md#all-cryptography-in-mytopus).
- `unsafe` is forbidden.

**It has to work for everybody.**

- On Windows, Mac and Linux, with names in any language, spaces, long paths, and writing from right to left.
- Texts that a person can see use plain words. [docs/design.md](docs/design.md#made-for-everyone) has a table with the
  words of the app. Say what happened, if anything was lost, and what to do next.
- Everything that a person needs has a button. A command is only an extra.

**It should be easy to read.**

- Short modules with one purpose, and comments that say *why*.
- No `TODO`, no half-finished functions, no dead code.
- A test for everything that can go wrong: the normal case, the limits, and hostile data. It should fail without your
  change.
- All data in tests is made up. Put fake keys and tokens together while the test runs, for example
  `format!("ghp_{}", "a".repeat(36))`. Otherwise somebody will think that we published a real one.

**Libraries only if they are really needed.** They have to be well known and looked after, come from crates.io, and have
one of the licences in [deny.toml](deny.toml). Say in your pull request which one you added and why.

## The copy must stay readable

People keep their recovery kit for years. So the format of the encrypted copy may only grow: a new version of Mytopus
has to read everything that an older one wrote, and [docs/recovery-by-hand.md](docs/recovery-by-hand.md) has to stay
right.

This makes an invented brain and checks that the script for emergencies gets everything out of it again. You need Python
and the program [age](https://github.com/FiloSottile/age) in version 1.3.0 or newer:

```
cargo run -p mytopus-core --example sample_storage -- sample
python docs/recovery/test_open_brain.py sample --age age
```

`sample` is a new folder. Delete it afterwards.

## Send your change

1. For anything bigger than a small fix, please [open an issue](../../issues) first and say what you want to do. That
   saves you work if it does not fit.
2. One topic for each pull request. Describe in plain words what is better now.
3. Write into [CHANGELOG.md](CHANGELOG.md) what people will notice, if there is anything.

You don't have to sign anything. As the [licence](LICENSE) says, what you send us on purpose comes under the same
licence, unless you say otherwise.
