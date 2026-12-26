//! The programs of OpenSSH. They are part of Windows, macOS and nearly every Linux, so Mytopus
//! needs no SSH code of its own.
//!
//! - They never ask anything, because nobody would see the question.
//! - They don't read the person's own SSH settings, so they do the same on every computer.
//! - A server has to prove who it is. The person confirms its key once. That key is kept in our
//!   own folder, and a server that shows another one is refused.
//! - Whatever a person types in as server, user or key file is checked so strictly that no
//!   program can take it for an option or a command.

use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read};
use std::net::{Ipv6Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_STANDARD_NO_PAD};
use mytopus_core::remote::RemoteError;
use sha2::{Digest, Sha256};

use crate::folder::Unfinished;
use crate::names;
use crate::program::{self, Finished, Run};
use crate::trouble::{self, Trouble};
use crate::web;

const CONNECT_TIME: Duration = Duration::from_secs(20);
/// How long to look for the reason when a program has given up. It has waited for longer already.
const LOOK_TIME: Duration = Duration::from_secs(5);
/// Fetching the keys of a server takes a second or two.
const KEY_TIME: Duration = Duration::from_secs(60);
/// Enough for a list of about 500,000 files.
const MAX_PRINTED: usize = 64 * 1024 * 1024;
/// The usual port of SSH servers.
const USUAL_PORT: u16 = 22;

/// The kinds of keys, as programs and people call them. The best one comes first.
const KINDS: [(&str, &str); 5] = [
    ("ssh-ed25519", "ED25519"),
    ("ecdsa-sha2-nistp256", "ECDSA"),
    ("ecdsa-sha2-nistp384", "ECDSA"),
    ("ecdsa-sha2-nistp521", "ECDSA"),
    ("ssh-rsa", "RSA"),
];

/// Name and port of a server, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Server {
    /// In lower case. An IPv6 address has no brackets here.
    host: String,
    port: u16,
}

impl Server {
    fn new(host: &str, port: u16) -> Result<Server, RemoteError> {
        let host = host.trim().to_ascii_lowercase();
        let inside = host
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'));
        let host = match inside.unwrap_or(&host).parse::<Ipv6Addr>() {
            Ok(ip) => ip.to_string(),
            Err(_) => {
                web::check_host(&host)?;
                host
            }
        };
        if port == 0 {
            return Err(web::bad_address("the port must not be 0"));
        }
        Ok(Server { host, port })
    }

    /// For people, and for programs that expect an IPv6 address in brackets.
    fn name(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    /// How this server is written in a list of known servers.
    fn known_as(&self) -> String {
        if self.port == USUAL_PORT {
            self.host.clone()
        } else {
            format!("[{}]:{}", self.host, self.port)
        }
    }

    /// The file with the confirmed key. Every server has its own, so that two programs that write
    /// at the same time can't lose anything. Its name is short and has no strange characters.
    fn known_file(&self) -> String {
        let id: String = names::hex(&Sha256::digest(self.known_as()));
        format!("known_hosts-{}", id.get(..16).unwrap_or(&id))
    }

    /// A program only said that there is no connection. Look for the reason ourselves, because
    /// its words depend on the system. Nothing if somebody answers.
    fn diagnose(&self) -> Option<Trouble> {
        let name = self.name();
        let addresses = (self.host.as_str(), self.port).to_socket_addrs();
        match trouble::knock(addresses.into_iter().flatten(), LOOK_TIME, &name) {
            Some(answer) => answer.err(),
            None => Some(trouble::not_found(&name).into()),
        }
    }
}

/// The key with which an SSH server proves who it is.
///
/// The first time, show its [`fingerprint`](HostKey::fingerprint) to the person. Only if it is
/// the one that the provider or the owner of the server names, call [`trust`](HostKey::trust).
/// From then on, Mytopus refuses to talk to a server with another key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    server: Server,
    /// The place of its kind in [`KINDS`].
    kind: usize,
    key: Vec<u8>,
}

impl HostKey {
    /// Ask a server for its keys. No login is sent.
    ///
    /// There is at least one. Most servers have several of different kinds. The first one is the
    /// best, but the person may only know the fingerprint of another one.
    pub fn fetch(host: &str, port: u16) -> Result<Vec<HostKey>, RemoteError> {
        let server = Server::new(host, port)?;
        let args = [
            "-T",
            "15",
            "-p",
            &port.to_string(),
            "-t",
            "ed25519,ecdsa,rsa",
            "--",
            &server.host,
        ];
        let args = args.map(OsString::from);
        trouble::patiently(|| {
            let nowhere = std::env::temp_dir();
            let finished = start("ssh-keyscan", &args, &nowhere, "", KEY_TIME, None)?;
            let mut keys: Vec<HostKey> = finished
                .printed
                .lines()
                .filter_map(|line| read_key(&server, line))
                .collect();
            keys.sort_by_key(|key| key.kind);
            if keys.is_empty() {
                let no_ssh = || {
                    Trouble::passing(RemoteError::Other(format!(
                        "{} answers, but not like an SSH server. Please check the address and \
                         the port. If they are right, the SSH programs of this computer may be \
                         too old, so please install its updates",
                        server.name()
                    )))
                };
                return Err(server.diagnose().unwrap_or_else(no_ssh));
            }
            Ok(keys)
        })
    }

    /// The short form in which people compare keys, such as `SHA256:jWxZetup6FV…`. Most providers
    /// show exactly this text.
    pub fn fingerprint(&self) -> String {
        let hash = Sha256::digest(&self.key);
        format!("SHA256:{}", BASE64_STANDARD_NO_PAD.encode(hash))
    }

    /// `ED25519`, `ECDSA` or `RSA`. Every kind has a fingerprint of its own.
    pub fn kind(&self) -> &'static str {
        KINDS.get(self.kind).map_or("", |(_, name)| name)
    }

    /// Accept this key for its server from now on, and no other one. Only for a key that the
    /// person has confirmed. `state_dir` is the same folder as for [`open`](crate::open).
    pub fn trust(&self, state_dir: &Path) -> Result<(), RemoteError> {
        let folder = state_folder(state_dir)?;
        let unfinished = Unfinished(folder.join(names::unfinished_name()?));
        let kind = KINDS.get(self.kind).map_or("", |(kind, _)| kind);
        let key = BASE64_STANDARD.encode(&self.key);
        let line = format!("{} {kind} {key}\n", self.server.known_as());
        fs::write(&unfinished.0, line)
            .and_then(|()| fs::rename(&unfinished.0, folder.join(self.server.known_file())))
            .map_err(|_| no_state(&folder))
    }

    /// The key that the person has confirmed for this server, if there is one.
    pub fn trusted(
        state_dir: &Path,
        host: &str,
        port: u16,
    ) -> Result<Option<HostKey>, RemoteError> {
        let server = Server::new(host, port)?;
        Ok(read_trusted(&server, &state_dir.join(STATE)))
    }
}

/// Read the confirmed key. A damaged file is as good as none: the person has to confirm again.
fn read_trusted(server: &Server, folder: &Path) -> Option<HostKey> {
    let mut text = String::new();
    let file = fs::File::open(folder.join(server.known_file())).ok()?;
    file.take(64 * 1024).read_to_string(&mut text).ok()?;
    let is_ours = |line: &&str| line.split(' ').next() == Some(&server.known_as());
    read_key(server, text.lines().find(is_ours)?)
}

/// Read a line like `nas.example ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA…`. The name in front is
/// not looked at, because we know whom we asked.
fn read_key(server: &Server, line: &str) -> Option<HostKey> {
    let mut parts = line.split_whitespace();
    let (_, name, key) = (parts.next()?, parts.next()?, parts.next()?);
    let kind = KINDS.iter().position(|(kind, _)| *kind == name)?;
    let key = BASE64_STANDARD.decode(key).ok()?;
    // The key itself begins with its kind too.
    let (length, rest) = key.split_first_chunk::<4>()?;
    let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
    let is_right = rest.get(..length)? == name.as_bytes() && parts.next().is_none();
    is_right.then(|| HostKey {
        server: server.clone(),
        kind,
        key,
    })
}

/// Carries out the commands of the program `sftp` on a server. In the tests, somebody else plays
/// the server, so that things can go wrong at every moment.
pub(crate) trait Connection: Send + Sync {
    /// Connect, carry out some lines of commands, and hang up. If a file limit is given, stop as
    /// soon as that file is larger.
    fn run(
        &self,
        commands: &str,
        time: Duration,
        file_limit: Option<(PathBuf, u64)>,
    ) -> Result<Finished, Trouble>;

    /// Say in plain words why there was no connection.
    fn explain(&self, complaints: &str) -> Trouble;
}

/// Who logs in where, and with which key.
pub(crate) struct Login {
    server: Server,
    user: String,
    /// Without one, the keys of the SSH agent and the usual key files are tried.
    key_file: Option<PathBuf>,
    /// Our own folder on this computer.
    folder: PathBuf,
}

impl Login {
    pub(crate) fn new(
        host: &str,
        port: u16,
        user: &str,
        key_file: Option<&Path>,
        folder: &Path,
    ) -> Result<Login, RemoteError> {
        Ok(Login {
            server: Server::new(host, port)?,
            user: checked_user(user)?,
            key_file: key_file.map(checked_key_file).transpose()?,
            folder: folder.to_path_buf(),
        })
    }

    pub(crate) fn server(&self) -> String {
        self.server.name()
    }

    pub(crate) fn user(&self) -> &str {
        &self.user
    }

    fn args(&self) -> Vec<OsString> {
        // Names without a path belong to the folder in which the program works, which is our own.
        let known = self.server.known_file();
        let mut args = ["-b", "-", "-F", "none"].map(OsString::from).to_vec();
        let mut option = |text: &str| args.extend(["-o", text].map(OsString::from));
        // Never ask anything, and report only errors, not the greetings of the server.
        option("BatchMode=yes");
        option("LogLevel=ERROR");
        // The confirmed key and no other one.
        option("StrictHostKeyChecking=yes");
        option(&format!("UserKnownHostsFile={known}"));
        option(&format!("GlobalKnownHostsFile={known}"));
        option("CheckHostIP=no");
        option("UpdateHostKeys=no");
        // Notice when nobody answers any more.
        option(&format!("ConnectTimeout={}", CONNECT_TIME.as_secs()));
        option("ServerAliveInterval=15");
        option("ServerAliveCountMax=3");
        if let Some(path) = &self.key_file {
            // Servers hang up after a few wrong keys, so don't try all that the agent knows.
            option("IdentitiesOnly=yes");
            args.extend(["-i".into(), path.into()]);
        }
        let whom = format!("{}@{}", self.user, self.server.name());
        args.extend(["-P", &self.server.port.to_string(), "--", &whom].map(OsString::from));
        args
    }
}

impl Connection for Login {
    fn run(
        &self,
        commands: &str,
        time: Duration,
        file_limit: Option<(PathBuf, u64)>,
    ) -> Result<Finished, Trouble> {
        if let Some(path) = &self.key_file
            && !path.is_file()
        {
            let error = format!("the key file {} is not there", path.display());
            return Err(RemoteError::Other(error).into());
        }
        if read_trusted(&self.server, &self.folder).is_none() {
            return Err(RemoteError::Other(format!(
                "Mytopus does not know the server {} yet. Please confirm its fingerprint first",
                self.server.name()
            ))
            .into());
        }
        let args = self.args();
        Ok(start(
            "sftp",
            &args,
            &self.folder,
            commands,
            time,
            file_limit,
        )?)
    }

    fn explain(&self, complaints: &str) -> Trouble {
        let (host, user) = (self.server.name(), &self.user);
        let says = |words: &str| complaints.contains(words);
        let ends_with = |end: &str| {
            let found = self.key_file.as_ref().and_then(|path| path.extension());
            found.is_some_and(|found| found.eq_ignore_ascii_case(end))
        };
        // SSH only says that others can read such a file, or that it does not help. (The public
        // half can be right, if the SSH agent has the other one. So there is no error before.)
        let wrong_file = if ends_with("pub") {
            Some(
                "You chose the public half of the key. Please choose the file with the same name \
                 but without .pub",
            )
        } else if ends_with("ppk") {
            Some(
                "This key file is only for the program PuTTY. Please open it with PuTTYgen, \
                 export it as an OpenSSH key, and choose the new file",
            )
        } else {
            None
        };
        let error = if says("Host key verification failed") {
            RemoteError::Unreachable(format!(
                "{host} shows another key than the one you confirmed. Either the server was set \
                 up anew, or somebody else pretends to be it. No login was sent. If you know \
                 about the change, please confirm the new fingerprint"
            ))
        } else if says("UNPROTECTED PRIVATE KEY FILE") && wrong_file.is_none() {
            RemoteError::Other(
                "other people on this computer can read your key file, so SSH refuses to use it. \
                 Please change its permissions so that only you can read it"
                    .into(),
            )
        } else if says("Permission denied") || says("Too many authentication failures") {
            let advice = wrong_file.unwrap_or(if self.key_file.is_some() {
                "Please check the user name, and that the server knows this key. A key file with a \
                 password has to be added to the SSH agent first, for example with the program \
                 ssh-add"
            } else {
                "Please check the user name, or choose the key file that belongs to this server"
            });
            RemoteError::Denied(format!(
                "{host} did not accept the key of the user {user}. {advice}"
            ))
        } else if says("Unable to negotiate") {
            RemoteError::Unreachable(format!(
                "{host} only knows outdated ways of encryption that this computer refuses. The \
                 server needs an update"
            ))
        } else if says("subsystem request failed") || says("Received message too long") {
            RemoteError::Other(format!(
                "the login at {host} worked, but the server does not offer access to files \
                 (SFTP). Please ask the person who runs it"
            ))
        } else {
            return self
                .server
                .diagnose()
                .unwrap_or_else(|| trouble::broke_off(&host));
        };
        error.into()
    }
}

/// Letters, digits and a few signs. That excludes everything with a meaning in a command.
fn checked_user(user: &str) -> Result<String, RemoteError> {
    let user = user.trim();
    let is_good = |b: u8| b.is_ascii_alphanumeric() || b"._-+@".contains(&b);
    if user.is_empty() {
        return Err(RemoteError::Denied("the user name is missing".into()));
    }
    if user.len() > 100 || user.starts_with('-') || !user.bytes().all(is_good) {
        return Err(RemoteError::Denied(
            "the user name contains a character that is not possible here".into(),
        ));
    }
    Ok(user.into())
}

fn checked_key_file(path: &Path) -> Result<PathBuf, RemoteError> {
    if !path.is_absolute() {
        return Err(RemoteError::Other(
            "please give the whole path of the key file".into(),
        ));
    }
    // SSH replaces such parts by something else.
    let is_good = |path: &str| {
        !path.contains('%') && !path.contains("${") && !path.contains(char::is_control)
    };
    if !path.to_str().is_some_and(is_good) {
        return Err(RemoteError::Other(
            "the path of the key file contains a character that SSH can't handle, for example %. \
             Please move the key file to another folder"
                .into(),
        ));
    }
    Ok(path.to_path_buf())
}

/// The name of our own folder inside the state folder.
const STATE: &str = "sftp";

/// Our own folder for the confirmed keys and for files on their way. Nobody else may look in.
pub(crate) fn state_folder(state_dir: &Path) -> Result<PathBuf, RemoteError> {
    let folder = state_dir.join(STATE);
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&folder).map_err(|_| no_state(&folder))?;
    Ok(folder)
}

pub(crate) fn no_state(folder: &Path) -> RemoteError {
    RemoteError::Other(format!(
        "Mytopus can't write into its own folder {} on this computer. Is there enough space left?",
        folder.display()
    ))
}

/// Run one of the programs in the folder `dir`, with `input` as if somebody typed it in.
pub(crate) fn start(
    name: &str,
    args: &[OsString],
    dir: &Path,
    input: &str,
    time: Duration,
    file_limit: Option<(PathBuf, u64)>,
) -> Result<Finished, RemoteError> {
    program::run(&Run {
        program: &find(name),
        args,
        dir,
        input,
        time,
        print_limit: MAX_PRINTED,
        file_limit,
    })
    .map_err(|error| {
        RemoteError::Other(if error.kind() == ErrorKind::NotFound {
            let advice = if cfg!(windows) {
                "Windows offers them in its settings under \"Optional features\" as \"OpenSSH \
                 Client\""
            } else {
                "They usually come in a package with the name openssh-client or openssh"
            };
            format!("the SSH programs are missing on this computer. {advice}")
        } else {
            format!("the program {name} on this computer could not be started")
        })
    })
}

/// Windows has its own copy of these programs. It comes first, because others in the search path,
/// such as those of Git, don't know the SSH agent of Windows.
fn find(name: &str) -> PathBuf {
    if cfg!(windows)
        && let Some(root) = std::env::var_os("SystemRoot")
    {
        let path = Path::new(&root)
            .join("System32")
            .join("OpenSSH")
            .join(format!("{name}.exe"));
        if path.is_file() {
            return path;
        }
    }
    name.into()
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use super::*;

    /// The key of an invented server. The real program `ssh` named its fingerprint.
    const LINE: &str = "nas.example ssh-ed25519 \
         AAAAC3NzaC1lZDI1NTE5AAAAIBR/ePAySb1Q2OErD5ykbaeFnfgoJ3uBLdv92yZeR0OT";
    const FINGERPRINT: &str = "SHA256:jWxZetup6FVSraxEMiadMhnnFdfQiXgNw0fhFnQFEV0";

    fn server(host: &str, port: u16) -> Server {
        Server::new(host, port).unwrap()
    }

    fn whole_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    fn login(user: &str, key_file: Option<&Path>) -> Result<Login, RemoteError> {
        Login::new("nas.example", 22, user, key_file, Path::new("x"))
    }

    #[test]
    fn servers() {
        for (host, port, name, known_as) in [
            ("nas.example", 22, "nas.example", "nas.example"),
            (" NAS.example ", 2222, "nas.example", "[nas.example]:2222"),
            ("192.168.1.5", 22, "192.168.1.5", "192.168.1.5"),
            ("::1", 22, "[::1]", "::1"),
            ("[FD00::0001]", 23, "[fd00::1]", "[fd00::1]:23"),
        ] {
            let server = server(host, port);
            assert_eq!(server.name(), name);
            assert_eq!(server.known_as(), known_as);
        }
        for host in [
            "",
            "-oProxyCommand=calc",
            "-nas.example",
            "nas example",
            "nas\n.example",
            "nas\"example",
            "nas'example",
            "nas.example;ls",
            "nas.example,other.example",
            "*",
            "anna@nas.example",
            "nas.example:22",
            "sftp://nas.example",
            "nas.example/x",
            "[nas.example]",
            "b\u{fc}cher.example",
            "%h",
            "$(ls)",
            "fe80::1%eth0",
        ] {
            assert!(Server::new(host, 22).is_err(), "{host:?}");
        }
        assert!(Server::new("nas.example", 0).is_err());
    }

    #[test]
    fn every_server_has_a_file_of_its_own() {
        let files = [
            server("nas.example", 22).known_file(),
            server("nas.example", 23).known_file(),
            server("nas2.example", 22).known_file(),
        ];
        for (n, file) in files.iter().enumerate() {
            assert_eq!(file.len(), 28, "{file}");
            assert!(!files[..n].contains(file));
        }
        assert_eq!(files[0], server("NAS.example", 22).known_file());
    }

    #[test]
    fn users_and_key_files() {
        for user in ["anna", "u12345-sub1", "anna@example.org", "a.b_c+d"] {
            assert_eq!(login(user, None).unwrap().user(), user);
        }
        let too_long = "x".repeat(101);
        for user in [
            "", " ", "-l", "a b", "a\nb", "a\"b", "a'b", "a;b", "a:b", "a/b", "a$b", "a`b", "a%b",
            "a\\b", "\u{e9}", &too_long,
        ] {
            let answer = login(user, None).map(|_| ());
            assert!(matches!(answer, Err(RemoteError::Denied(_))), "{user:?}");
        }
        assert!(login("anna", Some(&whole_path("My keys é/id_ed25519"))).is_ok());
        for path in [
            PathBuf::from("id_ed25519"),
            PathBuf::from("-oProxyCommand=calc"),
            whole_path("100%/id"),
            whole_path("${HOME}/id"),
            whole_path("a\nb"),
        ] {
            assert!(login("anna", Some(&path)).is_err(), "{path:?}");
        }
    }

    #[test]
    fn the_program_gets_exactly_these_options() {
        let key_file = whole_path("my key");
        let with_key = login("anna", Some(&key_file)).unwrap().args();
        let with_key: Vec<&str> = with_key.iter().filter_map(|arg| arg.to_str()).collect();
        let known = server("nas.example", 22).known_file();
        assert_eq!(
            with_key.join(" "),
            format!(
                "-b - -F none -o BatchMode=yes -o LogLevel=ERROR -o StrictHostKeyChecking=yes \
                 -o UserKnownHostsFile={known} -o GlobalKnownHostsFile={known} -o CheckHostIP=no \
                 -o UpdateHostKeys=no -o ConnectTimeout=20 -o ServerAliveInterval=15 \
                 -o ServerAliveCountMax=3 -o IdentitiesOnly=yes -i {} -P 22 -- anna@nas.example",
                key_file.display()
            )
        );
        // Without a key file, the agent and the usual key files are used.
        let without = login("anna", None).unwrap().args();
        assert_eq!(without.len(), with_key.len() - 4);
        assert!(!without.contains(&"-i".into()));
    }

    #[test]
    fn keys_and_fingerprints() {
        let nas = server("nas.example", 22);
        let key = read_key(&nas, LINE).unwrap();
        assert_eq!(key.fingerprint(), FINGERPRINT);
        assert_eq!(key.kind(), "ED25519");
        let short = LINE.replace("AAAAC3NzaC1lZDI1NTE5AAAA", "AAAA");
        for bad in [
            "",
            "# nas.example:22 SSH-2.0-OpenSSH_10.0",
            "nas.example",
            "nas.example ssh-ed25519",
            "nas.example ssh-ed25519 AAAA",
            "nas.example ssh-ed25519 ////////",
            "nas.example ssh-ed25519 not*base64",
            &short,
            &format!("{LINE} more"),
            &LINE.replace("ssh-ed25519", "ssh-dss"),
            // One kind outside, another one inside.
            &LINE.replace("ssh-ed25519", "ssh-rsa"),
        ] {
            assert!(read_key(&nas, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn confirmed_keys_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("made when needed");
        let trusted = |host: &str, port| HostKey::trusted(&state, host, port).unwrap();
        assert_eq!(trusted("nas.example", 22), None);

        let key = read_key(&server("nas.example", 22), LINE).unwrap();
        key.trust(&state).unwrap();
        assert_eq!(trusted("NAS.example", 22), Some(key.clone()));
        assert_eq!(trusted("nas.example", 23), None);
        assert_eq!(trusted("other.example", 22), None);
        let path = state.join(STATE).join(key.server.known_file());
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("{LINE}\n"));

        // A new key takes the place of the old one.
        let mut new = key.clone();
        *new.key.last_mut().unwrap() ^= 1;
        new.trust(&state).unwrap();
        assert_eq!(trusted("nas.example", 22), Some(new));
        // Nothing else stays behind.
        assert_eq!(fs::read_dir(state.join(STATE)).unwrap().count(), 1);

        // A damaged file, or one about another server, means that nobody has confirmed.
        for text in ["", "rubbish", &LINE.replace("nas.", "evil."), "\0\u{ff}"] {
            fs::write(&path, text).unwrap();
            assert_eq!(trusted("nas.example", 22), None, "{text:?}");
        }
        assert!(HostKey::trusted(&state, "-x", 22).is_err());
    }

    #[test]
    fn nothing_happens_without_a_confirmed_key() {
        let dir = tempfile::tempdir().unwrap();
        let login = Login::new("127.0.0.1", 1, "anna", None, dir.path()).unwrap();
        let trouble = login.run("ls\n", KEY_TIME, None).unwrap_err();
        let error = trouble.error.to_string();
        assert!(error.contains("confirm its fingerprint first"), "{error}");
        assert!(!trouble.passing);

        let key_file = dir.path().join("gone");
        let login = Login::new("127.0.0.1", 1, "anna", Some(&key_file), dir.path()).unwrap();
        let error = login.run("ls\n", KEY_TIME, None).unwrap_err().error;
        assert!(error.to_string().contains("is not there"), "{error}");
    }

    #[test]
    fn complaints_are_explained() {
        let plain = login("anna", None).unwrap();
        let with_key = login("anna", Some(&whole_path("id"))).unwrap();
        let with_pub = login("anna", Some(&whole_path("id.pub"))).unwrap();
        let with_ppk = login("anna", Some(&whole_path("id.PPK"))).unwrap();
        // The texts of the real programs, with invented names.
        let changed = "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\r\n\
             Host key for nas.example has changed and you have requested strict checking.\r\n\
             Host key verification failed.\r\nConnection closed\r\n";
        let unknown = "No ED25519 host key is known for nas.example and you have requested \
             strict checking.\r\nHost key verification failed.\r\nConnection closed\r\n";
        let refused = "anna@nas.example: Permission denied (publickey).\r\nConnection closed\r\n";
        let too_open = format!("@ WARNING: UNPROTECTED PRIVATE KEY FILE! @\n{refused}");
        for (login, complaints, words) in [
            (&plain, changed, "another key than the one you confirmed"),
            (&plain, unknown, "another key than the one you confirmed"),
            (&plain, refused, "or choose the key file"),
            (&with_key, refused, "ssh-add"),
            (&with_pub, refused, "without .pub"),
            (&with_pub, &too_open, "without .pub"),
            (&with_ppk, refused, "PuTTYgen"),
            (&with_key, &too_open, "change its permissions"),
            (
                &plain,
                "Unable to negotiate with 192.0.2.1 port 22: no matching key exchange method",
                "needs an update",
            ),
            (
                &plain,
                "subsystem request failed on channel 0\nConnection closed",
                "does not offer access to files",
            ),
        ] {
            let trouble = login.explain(complaints);
            let error = trouble.error.to_string();
            assert!(error.contains(words), "{words}: {error}");
            assert!(!trouble.passing);
        }
        assert!(matches!(
            plain.explain(refused).error,
            RemoteError::Denied(_)
        ));
    }

    #[test]
    fn without_a_known_complaint_we_look_ourselves() {
        let explain = |port: u16| {
            let login = Login::new("127.0.0.1", port, "anna", None, Path::new("x")).unwrap();
            login.explain("Connection closed")
        };
        // Somebody answers at this port, but the connection broke off.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let open = listener.local_addr().unwrap();
        let trouble = explain(open.port());
        assert!(trouble.passing);
        assert!(trouble.error.to_string().contains("broke off"));
        // Nobody listens at the own port of a client. More tries would only let the person wait
        // for longer.
        let client = TcpStream::connect(open).unwrap();
        let trouble = explain(client.local_addr().unwrap().port());
        assert!(!trouble.passing);
        let error = trouble.error.to_string();
        assert!(error.contains("nothing answers"), "{error}");
    }
}
