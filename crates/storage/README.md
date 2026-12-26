# Where the copy is kept

This part of Mytopus keeps the encrypted copy of a brain at a place that the person chose:

| Place | For example | Login |
|---|---|---|
| Folder | a USB drive, a network drive, the folder of OneDrive, Google Drive, Dropbox, iCloud... | none |
| WebDAV | Nextcloud, ownCloud, a network drive with a web folder | user and password |
| S3 | a bucket at any provider that speaks the S3 protocol | key id and secret key |
| SFTP | a Linux server, a hosting provider, a network drive with SSH | an SSH key |

All of them follow the same contract (`Remote` in `crates/core`): list, read, create a new file, delete. A file is
never changed in place.

`open` gets a place ready, `check` tries it for real, and `cloud_folders` finds the folders of cloud drives.
SFTP uses the programs `sftp` and `ssh-keyscan` of OpenSSH, which are part of Windows, macOS and nearly every Linux.
Before the first use, show the person the fingerprint from `HostKey::fetch`, and call `HostKey::trust` only after a
yes. A server that shows another key later is refused.

## Tests

```
cargo test -p mytopus-storage
```

This needs no network and no other program. Small servers inside the tests play the other side.

### Against real servers

These tests are skipped unless a variable says where to find the server program. The servers only listen on
127.0.0.1, work in temporary folders, and use made-up logins.

| Variable | Path of | Tests |
|---|---|---|
| `MYTOPUS_TEST_RCLONE` | [rclone](https://rclone.org/downloads/) | WebDAV, S3 and SFTP (this one also needs OpenSSH) |
| `MYTOPUS_TEST_SFTP_SERVER` | `sftp-server`, a part of OpenSSH | SFTP. The path must not contain spaces |

Linux and Mac:

```sh
export MYTOPUS_TEST_RCLONE="$(command -v rclone)"
export MYTOPUS_TEST_SFTP_SERVER=/usr/lib/openssh/sftp-server
cargo test -p mytopus-storage
```

This is the path on Debian and Ubuntu (package `openssh-sftp-server`). On other systems, the line `Subsystem sftp` in
the file `/etc/ssh/sshd_config` usually names it. On a Mac it should be `/usr/libexec/sftp-server`.

Windows (PowerShell):

```powershell
$env:MYTOPUS_TEST_RCLONE = "C:\Tools\rclone.exe"
cargo test -p mytopus-storage
```

They take one to two minutes. With `-- --nocapture`, each skipped test says so.
