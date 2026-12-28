# The Mytopus app

This is what people install: a window around the screens in `ui/app`, an icon next to the clock, and the work in the
background. It is made with [Tauri](https://v2.tauri.app). What Mytopus can do is in `crates/app`, and the program that
agents start is in `crates/cli`. The app brings that program along.

The folder is a Cargo workspace of its own. So the rest of Mytopus builds without the many libraries for windows.

## Build the installers

You need [Rust](https://rustup.rs) and the command of Tauri. Node is not needed.

    cargo install tauri-cli --version 2.13.1 --locked

Then, in this folder:

    cargo tauri build

| System | What it needs first | What comes out, in `target/release/bundle` |
| --- | --- | --- |
| Windows | [Build Tools for Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with C++" | `nsis/Mytopus_0.1.2_x64-setup.exe` |
| Mac | `xcode-select --install` | `dmg/Mytopus_0.1.2_aarch64.dmg` |
| Linux | the packages below | `deb/Mytopus_0.1.2_amd64.deb` and `appimage/Mytopus_0.1.2_amd64.AppImage` |

One app for both kinds of Mac:

    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    cargo tauri build --target universal-apple-darwin

Linux, here for Ubuntu 22.04. An app that is built on a newer system does not start on an older one:

    sudo apt install build-essential curl file wget libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
      librsvg2-dev libdbus-1-dev libssl-dev xdg-utils

The installers are not signed yet. So Windows warns people before it starts them, and a Mac refuses the app until the
person allows it in the system settings.

Compilers like to write into a program in which folder it was built, and with that your name. Here they are told not to.
If the app or the program names one of your folders anyway, there will be no installer, and `cargo tauri build` says
why.

## Work on it

    cargo xtask prepare
    cargo run

The first line makes what the app brings along. It is only needed once, and again after a change to `crates/cli`. What
`cargo run` builds is only for you: it still names your folders.

**Never try things with your own memory.** With these variables, the app uses a home that is made up. Then it also
leaves the list of programs that start with the computer alone:

    MYTOPUS_USER_HOME=/tmp/try  MYTOPUS_HOME=/tmp/try/.mytopus  MYTOPUS_BRAIN=/tmp/try/Mytopus  MYTOPUS_KEYSTORE=file

Before you commit:

    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

The tests in `tests` use the whole app through its real window. They never touch the mouse, the keyboard or the real
list of programs that start with the computer. Most of them need Windows, only `test_start.py` is for all systems:

    pip install pytest
    cargo build
    python -m pytest tests

They look into the page through `src/test_door.rs`, which is only in builds for developers.

After `cargo tauri build`, they also look into the installer for Windows. They install the app into a temporary folder,
use it, and remove it again. A file takes the place of the registry meanwhile, so nothing changes on your computer. Only
on the computers of GitHub, which nobody uses, the app is installed in the same way as by a person.

## What the window may do

- It shows only the pages that are inside the app. Nothing is loaded from the internet, and no page leads out of the
  window.
- The pages can ask for four things: `call`, `pick_folder`, `save_text` and `start_with_computer`. They are described in
  `docs/app-api.md`. Nothing else of Tauri is allowed, see `capabilities`. On a Mac and on Linux, printing and larger
  letters need one more each.
- The part of the system that shows the pages keeps nothing on the disk.
- The finished app has no tools for developers.
- It never looks for updates, and it tells nobody anything.

## Removing it

On Windows, the uninstaller first takes Mytopus out of the settings of all agents, and then removes the program that
they started. The memory always stays: `Mytopus` and `.mytopus` in the personal folder.

On a Mac and on Linux, the app is simply deleted. The agents still work then, because they start a copy of the program
in `~/.mytopus/bin`. To take Mytopus out of their settings, disconnect them in the app first, or use this line:

    ~/.mytopus/bin/mytopus disconnect --all

## Things to know

- **A new version** has to be written into `../Cargo.toml` and into `Cargo.toml` here. `cargo xtask prepare` checks it.
- **Another language** needs `src/texts.rs`, `windows/English.nsh` and `ui/app/strings`.
- **The icons** come from the drawings in `ui/app`. After a change there, run `python icons/make.py`.
- **`windows/hooks.nsh`** is what the installer for Windows does in addition to the template of Tauri. After an update
  of Tauri, compare it with the new template.
