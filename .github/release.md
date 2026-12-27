One memory for all your AI agents: tell one of them something once, and the next one can pick it up from there.

> [!IMPORTANT]
> Mytopus is brand new. Nobody from outside has checked its security yet, and connecting agents was only tested with made-up files. Please don't put anything in it yet that you couldn't replace.

## Which file do I need?

| Your computer | Take this |
| --- | --- |
| **Windows** 10 or 11 | [Mytopus-Windows.exe](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-Windows.exe) |
| **Mac** with macOS 12 or newer | [Mytopus-Mac.dmg](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-Mac.dmg) |
| **Linux** with an Intel or AMD processor: Ubuntu 22.04, Debian 12, Mint 21 or newer | [Mytopus-Linux.deb](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-Linux.deb) |
| **Another Linux** that is as new as Ubuntu 22.04, also with an Intel or AMD processor | [Mytopus-Linux.AppImage](https://github.com/ali-risha/mytopus/releases/download/vVERSION/Mytopus-Linux.AppImage) |

**Then install it.** On Windows, open the file and follow the steps. On a Mac, open the file and pull Mytopus into the folder *Applications*. On Linux, open the `.deb` file with your app store. The AppImage needs no installation.

Do you have Mytopus already? Install the new version over it. Your memory stays as it is.

## Your computer will warn you

Mytopus is not signed yet, so your computer does not know who made it.

- **Windows** says that it protected your PC. Click **More info**, then **Run anyway**. If there is no such button, a protection called *Smart App Control* is on, which allows nothing that is not signed. Please leave it on, and wait for a signed version of Mytopus.
- **A Mac** says that it can't check Mytopus. Close this message with **Done** (on older Macs **OK** or **Cancel**). Then open **System Settings**, go to **Privacy & Security**, scroll down, and click **Open Anyway** next to Mytopus. On macOS 12, these are called **System Preferences** and **Security & Privacy**.
- **Linux** starts an AppImage only after you allow it: right-click the file, open **Properties**, and allow it to be run as a program.

Only do this with a file from this page.

## What is new?

It is all in the [list of changes](https://github.com/ali-risha/mytopus/blob/vVERSION/CHANGELOG.md).

<details>
<summary><strong>For servers, or if you like to type: only the program, without the app</strong></summary>

Unpack the file and start `mytopus` in a terminal.

| System | Take this |
| --- | --- |
| Windows | [mytopus-windows-x64.zip](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-windows-x64.zip) |
| Mac with macOS 12 or newer | [mytopus-mac.tar.gz](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-mac.tar.gz) |
| Linux that is as new as Ubuntu 22.04 | [mytopus-linux-x64.tar.gz](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-linux-x64.tar.gz) |
| Linux with an ARM processor, for example a Raspberry Pi with a 64-bit system | [mytopus-linux-arm64.tar.gz](https://github.com/ali-risha/mytopus/releases/download/vVERSION/mytopus-linux-arm64.tar.gz) |

</details>

<details>
<summary><strong>How can I check that a file really comes from here?</strong></summary>

`SHA256SUMS` has the checksums of all files.

<!-- proof -->
GitHub builds all files from the code that everybody can read here, and signs a proof of it. With the [command line tool of GitHub](https://cli.github.com), you can check that proof:

```
gh attestation verify Mytopus-Windows.exe --repo ali-risha/mytopus
```
<!-- end of proof -->

</details>
