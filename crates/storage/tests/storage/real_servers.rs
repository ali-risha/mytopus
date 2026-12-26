//! The same tests against real servers that know nothing about Mytopus. They need the program
//! rclone and only run if the variable `MYTOPUS_TEST_RCLONE` holds its path. See the README.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use mytopus_core::remote::{Remote, RemoteError};
use mytopus_storage::{HostKey, Place, check, open};
use tempfile::TempDir;
use zeroize::Zeroizing;

use crate::contract::{self, Race, files_below, noise};

/// A server of rclone on this computer, with a folder of its own. Stopped at the end.
struct Rclone {
    program: Child,
    port: u16,
    dir: TempDir,
}

impl Rclone {
    /// Nothing if these tests are not wanted.
    fn serve(kind: &str, prepare: impl FnOnce(&Path, &mut Command)) -> Option<Rclone> {
        let Some(rclone) = std::env::var_os("MYTOPUS_TEST_RCLONE") else {
            println!("skipped, because MYTOPUS_TEST_RCLONE is not set");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("served")).unwrap();
        // Never use the settings of the person who runs the tests.
        let settings = dir.path().join("rclone.conf");
        fs::write(&settings, "").unwrap();
        let port = free_port();
        let mut command = Command::new(rclone);
        command
            .args(["serve", kind])
            .arg(dir.path().join("served"))
            .arg(format!("--addr=127.0.0.1:{port}"))
            .args([OsStr::new("--config"), settings.as_os_str()])
            .args([
                OsStr::new("--cache-dir"),
                dir.path().join("cache").as_os_str(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        prepare(dir.path(), &mut command);
        let program = command.spawn().expect("rclone could not be started");
        let server = Rclone { program, port, dir };
        let start = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(start.elapsed() < Duration::from_secs(30), "no answer");
            thread::sleep(Duration::from_millis(50));
        }
        Some(server)
    }

    /// All files that the server really has, hidden ones too.
    fn files(&self) -> Vec<String> {
        files_below(&self.dir.path().join("served"))
    }

    /// Does a file really end up in this folder? If its name were garbled on the way, always in
    /// the same way, nobody else would notice. But another computer would look elsewhere.
    fn saves_in(&self, folder: &str, remote: &dyn Remote) -> bool {
        remote.put_new("1.age", b"x").unwrap();
        let path = self.dir.path().join("served").join(folder).join("1.age");
        let is_there = path.is_file();
        remote.delete("1.age").unwrap();
        is_there && !path.exists()
    }
}

impl Drop for Rclone {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// Made up, and put together here so that no scanner takes it for a leak.
fn password() -> String {
    ["not", "a", "real", "password"].join("-")
}

#[test]
fn webdav_of_rclone() {
    let Some(server) = Rclone::serve("webdav", |_, command| {
        command.args(["--user=anna", "--baseurl=/dav"]);
        command.arg(format!("--pass={}", password()));
    }) else {
        return;
    };
    let open_with = |password: String| {
        let place = Place::WebDav {
            url: format!(
                "http://127.0.0.1:{}/dav/Mein Gehirn 🐙/Mytopus",
                server.port
            ),
            user: "anna".into(),
            allow_http: true,
        };
        open(&place, Some(Zeroizing::new(password)), Path::new("-")).unwrap()
    };
    contract::run(&|| open_with(password()), Race::TwoComputers);
    assert!(server.saves_in("Mein Gehirn 🐙/Mytopus", &*open_with(password())));
    assert_eq!(server.files(), [""; 0]);

    let error = check(&*open_with("wrong".into())).unwrap_err();
    assert!(matches!(error, RemoteError::Denied(_)), "{error}");
}

#[test]
fn s3_of_rclone() {
    let Some(server) = Rclone::serve("s3", |dir, command| {
        fs::create_dir(dir.join("served").join("my-bucket")).unwrap();
        command.arg(format!("--auth-key=invented-id,{}", password()));
    }) else {
        return;
    };
    let open_with = |bucket: &str, secret: String| {
        let place = Place::S3 {
            endpoint: format!("http://127.0.0.1:{}", server.port),
            region: String::new(),
            bucket: bucket.into(),
            prefix: "Mein Gehirn 🐙/Mytopus+".into(),
            access_key_id: "invented-id".into(),
            path_style: true,
        };
        open(&place, Some(Zeroizing::new(secret)), Path::new("-")).unwrap()
    };
    contract::run(&|| open_with("my-bucket", password()), Race::TwoComputers);
    let folder = "my-bucket/Mein Gehirn 🐙/Mytopus+";
    assert!(server.saves_in(folder, &*open_with("my-bucket", password())));
    assert_eq!(server.files(), [""; 0]);

    let error = check(&*open_with("my-bucket", "wrong".into())).unwrap_err();
    assert!(matches!(error, RemoteError::Denied(_)), "{error}");
    let error = check(&*open_with("other-bucket", password())).unwrap_err();
    assert!(error.to_string().contains("no bucket called"), "{error}");
}

/// A server of rclone that lets in whoever has the key file `my key`, or can open `locked key`.
struct Ssh {
    rclone: Rclone,
}

impl Ssh {
    const FOLDER: &str = "Mein Gehirn 🐙/- ~ $HOME & 100% (c); d'!";

    fn serve() -> Option<Ssh> {
        let rclone = Rclone::serve("sftp", |dir, command| {
            for name in ["server's key", "my key", "other key"] {
                make_key(&dir.join(name), "");
            }
            make_key(&dir.join("locked key"), &password());
            let public = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
            let let_in = public("my key.pub") + &public("locked key.pub");
            fs::write(dir.join("let in"), let_in).unwrap();
            command.arg("--key").arg(dir.join("server's key"));
            command.arg("--authorized-keys").arg(dir.join("let in"));
        })?;
        Some(Ssh { rclone })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.rclone.dir.path().join(name)
    }

    fn open(&self, port: u16, key: &str) -> Box<dyn Remote> {
        let place = Place::Sftp {
            host: "127.0.0.1".into(),
            port,
            user: "anna".into(),
            path: Ssh::FOLDER.into(),
            identity_file: Some(self.path(key)),
        };
        open(&place, None, &self.path("state é")).unwrap()
    }

    /// Like a person who compares the fingerprint and agrees.
    fn confirm(&self, port: u16) {
        let keys = HostKey::fetch("127.0.0.1", port).unwrap();
        let [key] = &keys[..] else {
            panic!("rclone has one key: {keys:?}");
        };
        assert_eq!(key.kind(), "ED25519");
        assert_eq!(key.fingerprint(), fingerprint(&self.path("server's key")));
        key.trust(&self.path("state é")).unwrap();
    }
}

/// A new key. Its public half gets the ending `.pub`. An empty password means none.
fn make_key(path: &Path, password: &str) {
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-C", "invented", "-N", password])
        .arg("-f")
        .arg(path)
        .stdin(Stdio::null())
        .status()
        .expect("ssh-keygen could not be started");
    assert!(status.success());
}

/// What the program of OpenSSH says about a key.
fn fingerprint(path: &Path) -> String {
    let output = Command::new("ssh-keygen").arg("-lf").arg(path).output();
    let text = String::from_utf8(output.unwrap().stdout).unwrap();
    text.split(' ').nth(1).unwrap().to_string()
}

#[test]
fn sftp_of_rclone() {
    let Some(server) = Ssh::serve() else { return };
    let port = server.rclone.port;
    let error = check(&*server.open(port, "my key")).unwrap_err();
    assert!(error.to_string().contains("confirm its fingerprint first"));
    server.confirm(port);
    contract::run(&|| server.open(port, "my key"), Race::OneProgram);
    let remote = server.open(port, "my key");
    assert!(server.rclone.saves_in(Ssh::FOLDER, &*remote));
    assert_eq!(server.rclone.files(), [""; 0]);
    let own = files_below(&server.path("state é"));
    assert_eq!(own.len(), 1, "only the confirmed key: {own:?}");

    for (key, words) in [
        ("other key", "did not accept the key"),
        ("my key.pub", "without .pub"),
        // Nobody would see the question for its password.
        ("locked key", "ssh-add"),
    ] {
        let error = check(&*server.open(port, key)).unwrap_err();
        assert!(matches!(error, RemoteError::Denied(_)), "{error}");
        assert!(error.to_string().contains(words), "{error}");
    }

    // As if the server had another key than on the day when the person confirmed it.
    let other = fs::read_to_string(server.path("other key.pub")).unwrap();
    let known = fs::read_to_string(&own[0]).unwrap();
    let mut words = other.split(' ');
    let line = known.split(' ').next().unwrap();
    let line = [line, words.next().unwrap(), words.next().unwrap()].join(" ");
    fs::write(&own[0], line).unwrap();
    let error = check(&*server.open(port, "my key")).unwrap_err();
    assert!(error.to_string().contains("another key than"), "{error}");
}

/// Stands before a server and passes everything on. But it hangs up when so many bytes went to
/// the server, once for every number in `cuts`.
fn relay(server: u16, cuts: Arc<Mutex<Vec<u64>>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for client in listener.incoming() {
            let client = client.unwrap();
            let server = TcpStream::connect(("127.0.0.1", server)).unwrap();
            let (mut answers, mut back) =
                (server.try_clone().unwrap(), client.try_clone().unwrap());
            thread::spawn(move || {
                let _ = io::copy(&mut answers, &mut back);
                let _ = back.shutdown(Shutdown::Both);
            });
            let cuts = cuts.clone();
            thread::spawn(move || {
                // Somebody who only looks whether the server is there sends nothing, and does not
                // count.
                if client.peek(&mut [0]).is_ok_and(|count| count > 0) {
                    let max = cuts.lock().unwrap().pop().unwrap_or(u64::MAX);
                    let _ = io::copy(&mut (&client).take(max), &mut &server);
                }
                let _ = client.shutdown(Shutdown::Both);
                let _ = server.shutdown(Shutdown::Both);
            });
        }
    });
    port
}

#[test]
fn sftp_with_broken_connections() {
    let Some(server) = Ssh::serve() else { return };
    let cuts = Arc::new(Mutex::new(Vec::new()));
    let port = relay(server.rclone.port, cuts.clone());
    server.confirm(port);
    let remote = server.open(port, "my key");
    let data = noise(1_000_000, 5);
    let cut = |bytes: &[u64]| cuts.lock().unwrap().extend(bytes);

    // In the middle of an upload, twice, and in the middle of a download.
    cut(&[700_000, 300_000]);
    remote.put_new("packs/1.age", &data).unwrap();
    cut(&[6_000]);
    assert!(remote.get("packs/1.age", 1_000_000).unwrap() == data);
    remote.delete("packs/1.age").unwrap();

    // Small files need two connections: for the upload and for the final name. Break both of them
    // at many different moments.
    for bytes in (1_500..6_000).step_by(250) {
        for bytes in [&[bytes][..], &[bytes, u64::MAX]] {
            cut(bytes);
            remote.put_new("packs/2.age", b"small").unwrap();
            let answer = remote.put_new("packs/2.age", b"other");
            assert!(matches!(answer, Err(RemoteError::AlreadyExists(_))));
            assert_eq!(remote.get("packs/2.age", 5).unwrap(), b"small");
            remote.delete("packs/2.age").unwrap();
        }
    }
    assert!(cuts.lock().unwrap().is_empty());
    assert_eq!(remote.list("").unwrap(), []);
    assert_eq!(server.rclone.files(), [""; 0], "every broken half is gone");
}
