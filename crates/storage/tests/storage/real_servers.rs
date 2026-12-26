//! The same tests against real servers that know nothing about Mytopus. They need the program
//! rclone and only run if the variable `MYTOPUS_TEST_RCLONE` holds its path. See the README.

use std::ffi::OsStr;
use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use mytopus_core::remote::RemoteError;
use mytopus_storage::{Place, check, open};
use tempfile::TempDir;
use zeroize::Zeroizing;

use crate::contract::{self, Race};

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
        fn walk(path: &Path, files: &mut Vec<String>) {
            for entry in fs::read_dir(path).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, files);
                } else {
                    files.push(path.display().to_string());
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.dir.path().join("served"), &mut files);
        files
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
    assert_eq!(server.files(), [""; 0]);

    let error = check(&*open_with("my-bucket", "wrong".into())).unwrap_err();
    assert!(matches!(error, RemoteError::Denied(_)), "{error}");
    let error = check(&*open_with("other-bucket", password())).unwrap_err();
    assert!(error.to_string().contains("no bucket called"), "{error}");
}
