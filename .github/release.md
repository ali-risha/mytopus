One memory for all your AI agents: tell one of them something once, and the next one can pick it up from there.

**Early release.** Tested with more than 1,200 automated tests, and hands-on with Claude Code and Antigravity in the terminal on Linux. The other agents are supported based on their official documentation. There has been no independent security audit yet, so keep your own copy of anything important.

**Tried it?** [Tell us how it went](https://github.com/ali-risha/mytopus/issues/new?template=0-tried-it.yml). It takes two minutes.

## Which file do I need?

| Your computer | Take this |
| --- | --- |
| **Windows** 10 or 11 | [Mytopus-VERSION-Windows.exe](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-VERSION-Windows.exe) |
| **Mac** with macOS 12 or newer | [Mytopus-VERSION-Mac.dmg](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-VERSION-Mac.dmg) |
| **Linux** with an Intel or AMD processor: Ubuntu 22.04, Debian 12, Mint 21 or newer | [Mytopus-VERSION-Linux.deb](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-VERSION-Linux.deb) |
| **Another Linux** that is as new as Ubuntu 22.04, also with an Intel or AMD processor | [Mytopus-VERSION-Linux.AppImage](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-VERSION-Linux.AppImage) |

**The Mac version is new and early.** It is one file for Intel and Apple chips. The automated tests ran on a Mac with Intel. This version hasn't been started on an Apple chip (M1 or newer) yet, so if you have one, [your report](https://github.com/ali-risha/mytopus/issues/new?template=0-tried-it.yml) helps a lot.

**Then install it.** On Windows, open the file and follow the steps. On a Mac, open the file and drag Mytopus into the folder *Applications*. On Linux, open the `.deb` file with your app store. The AppImage needs no installation.

Do you have Mytopus already? Install the new version over it. Your memory stays as it is.

## Warning on the first start

That's expected: Mytopus doesn't have a paid signing certificate yet. Only continue if you downloaded the file from this page.

- **Windows:** click **More info**, then **Run anyway**. If that button is missing, *Smart App Control* is on. Leave it on: Mytopus will work there once it is signed.
- **macOS:** close the message, open **System Settings > Privacy & Security**, scroll down and click **Open Anyway**. On macOS 12, it's **System Preferences > Security & Privacy**.
- **Linux (AppImage):** right-click the file, open **Properties** and allow it to run as a program.

## What is new?

It is all in the [list of changes](https://github.com/ali-risha/mytopus/blob/vVERSION/CHANGELOG.md).

<details>
<summary><strong>For servers, or if you like to type: only the program, without the app</strong></summary>

Unpack the file and start `mytopus` in a terminal.

| System | Take this |
| --- | --- |
| Windows | [mytopus-VERSION-windows-x64.zip](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-VERSION-windows-x64.zip) |
| Mac with macOS 12 or newer | [mytopus-VERSION-mac.tar.gz](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-VERSION-mac.tar.gz) |
| Linux that is as new as Ubuntu 22.04 | [mytopus-VERSION-linux-x64.tar.gz](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-VERSION-linux-x64.tar.gz) |
| Linux with an ARM processor, for example a Raspberry Pi with a 64-bit system | [mytopus-VERSION-linux-arm64.tar.gz](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-VERSION-linux-arm64.tar.gz) |

</details>

<details>
<summary><strong>How can I check that a file really comes from here?</strong></summary>

`SHA256SUMS` has the checksums of all files.

<!-- proof -->
GitHub builds all files from the code that everybody can read here, and signs a proof of it. With the [command line tool of GitHub](https://cli.github.com), you can check that proof:

```
gh attestation verify Mytopus-VERSION-Windows.exe --repo ali-risha/mytopus
```
<!-- end of proof -->

</details>
