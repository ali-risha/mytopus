//! One careful way to talk to a web server, used for WebDAV and S3.
//!
//! - Encrypted connections only. Plain http has to be allowed, and even then works only with this
//!   computer and private networks.
//! - Redirects are never followed blindly, so a login can't end up at another server.
//! - Everything has a time limit and a size limit.
//! - Errors are written for people, and never repeat what the server said.

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use mytopus_core::remote::RemoteError;
use ureq::http::header::{CONTENT_LENGTH, HOST, HeaderMap, HeaderValue, LOCATION};
use ureq::http::{Request, Uri};
use ureq::{Agent, Body};

use crate::trouble::{self, Trouble};

const CONNECT_TIME: Duration = Duration::from_secs(20);
/// How long a connection may stand still. Big uploads can keep a server busy for a while.
const STILL_TIME: Duration = Duration::from_secs(120);
/// How often a server may send us on to another path on the same server.
const MAX_REDIRECTS: usize = 3;
/// No real address is longer than this.
const MAX_ADDRESS: usize = 2_000;

/// An address typed in by a person, checked and taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    https: bool,
    /// In lower case. An IPv6 address keeps its brackets.
    host: String,
    port: u16,
    /// The folders of the path, decoded.
    pub(crate) path: Vec<String>,
}

impl Address {
    pub(crate) fn parse(text: &str) -> Result<Address, RemoteError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(bad_address("it is empty"));
        }
        if text.len() > MAX_ADDRESS {
            return Err(bad_address("it is too long"));
        }
        // People leave out what the browser does not show either.
        let (scheme, rest) = text.split_once("://").unwrap_or(("https", text));
        let https = match scheme.to_ascii_lowercase().as_str() {
            "https" | "davs" | "webdavs" => true,
            "http" | "dav" | "webdav" => false,
            _ => return Err(bad_address("it must start with https://")),
        };
        if rest.contains(['?', '#']) {
            return Err(bad_address(
                "it must not contain ? or #. Is it the address of a web page instead of a folder?",
            ));
        }
        let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
        if server.contains('@') {
            return Err(bad_address(
                "it must not contain a user name or password. There are separate fields for them",
            ));
        }
        let (host, port) = split_port(server)?;
        let mut folders = Vec::new();
        for part in path.split('/').filter(|part| !matches!(*part, "" | ".")) {
            let part = percent_decode(part);
            if part == ".." || part.contains(['/', '\u{fffd}']) || part.contains(char::is_control) {
                return Err(bad_address(
                    "the part after the server name is not a folder",
                ));
            }
            folders.push(part);
        }
        Ok(Address {
            https,
            host,
            port: port.unwrap_or(if https { 443 } else { 80 }),
            path: folders,
        })
    }

    /// Can something be put before the name of the server? Not before a number or a name without
    /// dots. And without encryption we are in a private network, where hardly anybody sets up
    /// such names.
    pub(crate) fn can_have_subdomains(&self) -> bool {
        let is_number = self.host.starts_with('[') || self.host.parse::<Ipv4Addr>().is_ok();
        self.https && self.host.contains('.') && !is_number
    }

    /// The same address with `name` before the name of the server.
    pub(crate) fn subdomain(&self, name: &str) -> Result<Address, RemoteError> {
        let host = format!("{name}.{}", self.host);
        check_host(&host)?;
        Ok(Address {
            host: host.to_ascii_lowercase(),
            ..self.clone()
        })
    }

    /// Server name for people.
    pub(crate) fn host(&self) -> &str {
        &self.host
    }

    /// Server name and port, the way the `Host` header needs them.
    pub(crate) fn host_and_port(&self) -> String {
        if self.port == if self.https { 443 } else { 80 } {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    fn scheme(&self) -> &'static str {
        if self.https { "https" } else { "http" }
    }

    /// Without the path, for example `https://cloud.example.org:8443`.
    pub(crate) fn server(&self) -> String {
        format!("{}://{}", self.scheme(), self.host_and_port())
    }
}

fn split_port(server: &str) -> Result<(String, Option<u16>), RemoteError> {
    // The colons inside [..] belong to an IPv6 address.
    let name_end = server.rfind(']').map_or(0, |end| end + 1);
    let (host, port) = match server.get(name_end..).and_then(|rest| rest.find(':')) {
        Some(colon) => {
            let (host, port) = server.split_at(name_end + colon);
            let port = port.get(1..).unwrap_or_default();
            let number = port
                .parse::<u16>()
                .ok()
                .filter(|number| *number > 0 && port.bytes().all(|b| b.is_ascii_digit()))
                .ok_or_else(|| bad_address("the number after the colon is not a valid port"))?;
            (host, Some(number))
        }
        None => (server, None),
    };
    check_host(host)?;
    Ok((host.to_ascii_lowercase(), port))
}

/// Letters, digits, dots, hyphens and underscores, or an IPv6 address in brackets.
pub(crate) fn check_host(host: &str) -> Result<(), RemoteError> {
    let is_ipv6 = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .is_some_and(|ip| ip.parse::<Ipv6Addr>().is_ok());
    let is_name = !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        && !host.starts_with(['-', '.'])
        && !host.contains("..");
    if is_ipv6 || is_name {
        Ok(())
    } else {
        Err(bad_address("the name of the server is not valid"))
    }
}

pub(crate) fn bad_address(why: &str) -> RemoteError {
    RemoteError::Other(format!("this address can't be used: {why}"))
}

/// This computer, or a private network such as the one at home. Link-local IPv6 addresses are
/// left out, because a web address can't name the network they belong to.
fn is_nearby(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    }
}

/// One request.
pub(crate) struct Ask<'a> {
    pub(crate) method: &'a str,
    /// Path and query, already encoded, starting with a slash.
    pub(crate) target: &'a str,
    pub(crate) headers: &'a [(&'a str, HeaderValue)],
    pub(crate) body: Option<&'a [u8]>,
    /// How many bytes come back at most. More bytes get more time.
    pub(crate) expect: u64,
}

/// The beginning of an answer. The content has not been read yet.
pub(crate) struct Answer {
    pub(crate) status: u16,
    headers: HeaderMap,
    body: Body,
    host: String,
}

impl Answer {
    /// A header, if it is there and plain text.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }

    /// Read the content, but never more than `max` bytes. `name` is only for the error.
    pub(crate) fn read(mut self, name: &str, max: u64) -> Result<Vec<u8>, Trouble> {
        let announced = self
            .header(CONTENT_LENGTH.as_str())
            .and_then(|length| length.parse::<u64>().ok());
        if announced.is_some_and(|length| length > max) {
            return Err(RemoteError::TooLarge(name.into()).into());
        }
        match self.body.with_config().limit(max).read_to_vec() {
            Ok(data) => Ok(data),
            Err(ureq::Error::BodyExceedsLimit(_)) => Err(RemoteError::TooLarge(name.into()).into()),
            Err(error) => Err(explain(&error, &self.host)),
        }
    }
}

/// The connection to one server.
pub(crate) struct Client {
    agent: Agent,
    address: Address,
    /// For plain http: the network address in use, checked to be a private one.
    nearby: Mutex<Option<SocketAddr>>,
}

impl Client {
    /// `allow_http` is the person's permission for an unencrypted connection.
    pub(crate) fn new(address: Address, allow_http: bool) -> Result<Client, RemoteError> {
        Client::with_patience(address, allow_http, STILL_TIME)
    }

    fn with_patience(
        address: Address,
        allow_http: bool,
        still: Duration,
    ) -> Result<Client, RemoteError> {
        if !address.https && !allow_http {
            return Err(RemoteError::Other(format!(
                "the address starts with http://, so the connection to {} would not be \
                 encrypted. Please use https://",
                address.host
            )));
        }
        let mut config = Agent::config_builder()
            .https_only(address.https)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .max_redirects(0)
            .user_agent(concat!("Mytopus/", env!("CARGO_PKG_VERSION")))
            .accept_encoding("")
            .timeout_resolve(Some(CONNECT_TIME))
            .timeout_connect(Some(CONNECT_TIME))
            .timeout_per_read(Some(still))
            .timeout_per_write(Some(still));
        if !address.https {
            // Without encryption nobody else may be in between.
            config = config.proxy(None);
        }
        Ok(Client {
            agent: Agent::new_with_config(config.build()),
            address,
            nearby: Mutex::new(None),
        })
    }

    pub(crate) fn address(&self) -> &Address {
        &self.address
    }

    /// Send one request. Redirects come back like any other answer.
    pub(crate) fn send(&self, ask: &Ask) -> Result<Answer, Trouble> {
        let server = if self.address.https {
            self.address.server()
        } else {
            format!("http://{}", self.nearby()?)
        };
        let mut request = Request::builder()
            .method(ask.method)
            .uri(format!("{server}{}", ask.target))
            .header(HOST, self.address.host_and_port());
        for (name, value) in ask.headers {
            request = request.header(*name, value);
        }
        let bytes = ask.expect.max(ask.body.map_or(0, |body| body.len() as u64));
        let time = Some(trouble::time_for(bytes));
        let unusable = |_| bad_address("it contains characters that are not allowed");
        // A request without content and one with empty content are not the same.
        let answer = match ask.body {
            Some(body) => {
                let request = request.body(body).map_err(unusable)?;
                let request = self.agent.configure_request(request);
                self.agent.run(request.timeout_global(time).build())
            }
            None => {
                let request = request.body(()).map_err(unusable)?;
                let request = self.agent.configure_request(request);
                self.agent.run(request.timeout_global(time).build())
            }
        };
        match answer {
            Ok(answer) => {
                let (parts, body) = answer.into_parts();
                Ok(Answer {
                    status: parts.status.as_u16(),
                    headers: parts.headers,
                    body,
                    host: self.address.host.clone(),
                })
            }
            Err(error) => {
                // The server may have got another network address.
                *self.lock_nearby() = None;
                Err(explain(&error, &self.address.host))
            }
        }
    }

    /// Send a request, and follow redirects as long as they stay on this very server.
    pub(crate) fn send_and_follow(&self, ask: &Ask) -> Result<Answer, Trouble> {
        let mut target = ask.target.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let answer = self.send(&Ask {
                target: &target,
                ..*ask
            })?;
            if !matches!(answer.status, 301 | 302 | 307 | 308) {
                return Ok(answer);
            }
            target = self.stay_here(answer.header(LOCATION.as_str()).unwrap_or_default())?;
        }
        Err(RemoteError::Other(format!(
            "{} keeps sending us from one address to the next. Please check the address",
            self.address.host
        ))
        .into())
    }

    /// The new path of a redirect, if it stays on this server.
    fn stay_here(&self, location: &str) -> Result<String, RemoteError> {
        if location.starts_with('/') && !location.starts_with("//") {
            return Ok(location.into());
        }
        let host = &self.address.host;
        let Ok(uri) = location.parse::<Uri>() else {
            return Err(RemoteError::Other(format!(
                "{host} sent us on to an address that can't be used"
            )));
        };
        let server = format!(
            "{}://{}",
            uri.scheme_str().unwrap_or_default(),
            uri.authority().map_or("", |authority| authority.as_str())
        );
        match Address::parse(&server) {
            Ok(there)
                if there
                    == (Address {
                        path: Vec::new(),
                        ..self.address.clone()
                    }) =>
            {
                Ok(uri
                    .path_and_query()
                    .map_or("/", |path| path.as_str())
                    .into())
            }
            Ok(there) => Err(RemoteError::Other(format!(
                "{host} wants to send us on to {}. Your login was not sent there. If you know \
                 that address, please use it from the start",
                there.server()
            ))),
            Err(_) => Err(RemoteError::Other(format!(
                "{host} sent us on to an address that can't be used"
            ))),
        }
    }

    fn lock_nearby(&self) -> std::sync::MutexGuard<'_, Option<SocketAddr>> {
        self.nearby.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For plain http: a network address of the server that answers and that is on this
    /// computer or in a private network. The request then goes to exactly this address, so the
    /// answer of a name server can't lead it out into the internet later.
    fn nearby(&self) -> Result<SocketAddr, Trouble> {
        if let Some(address) = *self.lock_nearby() {
            return Ok(address);
        }
        let host = &self.address.host;
        let name = host.trim_start_matches('[').trim_end_matches(']');
        let addresses = (name, self.address.port)
            .to_socket_addrs()
            .map_err(|_| trouble::not_found(host))?
            .filter(|address| is_nearby(address.ip()));
        let Some(answer) = trouble::knock(addresses, CONNECT_TIME, host) else {
            return Err(RemoteError::Other(format!(
                "{host} is not in your own network, so an unencrypted connection with http:// is \
                 not allowed. Please use https://"
            ))
            .into());
        };
        let address = answer?;
        *self.lock_nearby() = Some(address);
        Ok(address)
    }
}

/// Say in plain words why a request failed.
fn explain(error: &ureq::Error, host: &str) -> Trouble {
    match error {
        // The security layer hands its complaints over as text inside another error.
        ureq::Error::Io(error) if error.to_string().contains("certificate") => {
            not_secure(host).into()
        }
        ureq::Error::Io(error) if error.kind() == ErrorKind::InvalidData => {
            RemoteError::Unreachable(format!(
                "no secure connection to {host} is possible. Please check the address and the port"
            ))
            .into()
        }
        ureq::Error::Io(error) => trouble::explain_io(error, host),
        ureq::Error::HostNotFound | ureq::Error::Timeout(ureq::Timeout::Resolve) => {
            trouble::not_found(host).into()
        }
        // The system has knocked several times before the time was up.
        ureq::Error::ConnectionFailed | ureq::Error::Timeout(ureq::Timeout::Connect) => {
            trouble::nobody_there(host).into()
        }
        ureq::Error::Timeout(_) | ureq::Error::BodyStalled => trouble::too_slow(host),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => not_secure(host).into(),
        ureq::Error::ConnectProxyFailed(_) | ureq::Error::InvalidProxyUrl => {
            RemoteError::Unreachable(format!(
                "the proxy server of this computer did not let us through to {host}"
            ))
            .into()
        }
        _ => trouble::not_understood(host).into(),
    }
}

fn not_secure(host: &str) -> RemoteError {
    RemoteError::Unreachable(format!(
        "{host} could not prove who it is (its security certificate is not valid), so nothing \
         was sent. Please check the address, or ask the person who runs the server"
    ))
}

/// What every server means by these numbers. Nothing for all others.
pub(crate) fn explain_status(status: u16, host: &str) -> Option<Trouble> {
    let error = match status {
        413 => RemoteError::Other(format!("{host} does not accept files of this size")),
        429 | 503 => {
            return Some(Trouble::passing(RemoteError::Unreachable(format!(
                "{host} is busy or is being serviced. Please try again later"
            ))));
        }
        507 => RemoteError::Other(format!("there is no space left on {host}")),
        500 | 502 | 504 => {
            return Some(Trouble::passing(RemoteError::Unreachable(format!(
                "{host} has a problem of its own (error {status}). Please try again later"
            ))));
        }
        _ => return None,
    };
    Some(error.into())
}

/// Encode everything except letters, digits and `-._~`.
pub(crate) fn percent_encode(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Writing into a String can't fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The other way round. A `%` without two digits stays as it is, and bytes that are not UTF-8
/// become the character U+FFFD.
pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let code = bytes
            .get(at + 1..at + 3)
            .filter(|digits| byte == b'%' && digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(code.unwrap_or(byte));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    fn address(text: &str) -> Address {
        Address::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    fn client(text: &str) -> Client {
        Client::new(address(text), true).unwrap()
    }

    #[test]
    fn addresses_as_people_type_them() {
        for (text, server, path) in [
            ("https://cloud.example.org", "https://cloud.example.org", ""),
            (
                "  HTTPS://Cloud.Example.org/dav/ ",
                "https://cloud.example.org",
                "dav",
            ),
            (
                "cloud.example.org/remote.php/dav/files/anna",
                "https://cloud.example.org",
                "remote.php|dav|files|anna",
            ),
            (
                "https://nas.example:5006//home/./My%20Brain/",
                "https://nas.example:5006",
                "home|My Brain",
            ),
            (
                "https://nas.example:443/Zoë und Söhne/100% mine",
                "https://nas.example",
                "Zoë und Söhne|100% mine",
            ),
            ("https://nas.example/Zo%C3%AB", "https://nas.example", "Zoë"),
            ("http://localhost:8080/x", "http://localhost:8080", "x"),
            ("http://192.168.1.5:80", "http://192.168.1.5", ""),
            ("http://[::1]:5005/a", "http://[::1]:5005", "a"),
            ("https://[FD00::1]", "https://[fd00::1]", ""),
        ] {
            let parsed = address(text);
            assert_eq!(parsed.server(), server, "{text}");
            assert_eq!(parsed.path.join("|"), path, "{text}");
        }
    }

    #[test]
    fn strange_addresses_are_refused() {
        for text in [
            "",
            "https://",
            "https:///path",
            "ftp://example.org",
            "file:///etc/passwd",
            "https://anna@example.org",
            "https://anna:secret@example.org/dav",
            "https://example.org:0",
            "https://example.org:+80",
            "https://example.org:99999",
            "https://example.org:80:80",
            "https://exa mple.org",
            "https://example..org",
            "https://-example.org",
            "https://example.org\\@evil.example",
            "https://ex%61mple.org",
            "https://[::1",
            "https://[::1]x",
            "https://::1",
            "https://bücher.example",
            "https://example.org/a?b=c",
            "https://example.org/a#b",
            "https://example.org/a/../b",
            "https://example.org/a/%2e%2e/b",
            "https://example.org/a%2Fb",
            "https://example.org/a%0d%0ab",
            "https://example.org/a\nb",
            "https://example.org/%ff",
            &format!("https://example.org{}", "/a".repeat(2_000)),
        ] {
            let error = Address::parse(text).unwrap_err().to_string();
            assert!(!error.contains("secret"), "{error}");
        }
    }

    #[test]
    fn plain_http_needs_permission_and_a_private_network() {
        let http = address("http://127.0.0.1:1");
        assert!(Client::new(http, false).is_err());
        assert!(Client::new(address("https://example.org"), false).is_ok());
        // Addresses that belong to the internet, in different ways of writing. No request is
        // sent to them.
        for text in [
            "http://192.0.2.1",
            "http://[2001:db8::1]",
            "http://[::ffff:192.0.2.1]",
            "http://100.64.0.1",
        ] {
            let error = client(text).nearby().unwrap_err();
            assert!(!error.passing);
            let error = error.error.to_string();
            assert!(error.contains("not in your own network"), "{text}: {error}");
        }
    }

    #[test]
    fn which_addresses_are_private() {
        for (ip, expected) in [
            ("127.0.0.1", true),
            ("127.8.8.8", true),
            ("10.1.2.3", true),
            ("172.16.0.1", true),
            ("172.31.255.255", true),
            ("192.168.178.1", true),
            ("169.254.1.1", true),
            ("::1", true),
            ("fd12:3456::1", true),
            ("::ffff:10.0.0.1", true),
            ("172.32.0.1", false),
            ("8.8.8.8", false),
            ("0.0.0.0", false),
            ("::", false),
            ("::ffff:8.8.8.8", false),
            ("2001:4860:4860::8888", false),
        ] {
            assert_eq!(is_nearby(ip.parse().unwrap()), expected, "{ip}");
        }
    }

    #[test]
    fn redirects_stay_on_the_same_server() {
        let here = client("https://cloud.example.org:8443/dav");
        for (location, target) in [
            ("/dav/x/", "/dav/x/"),
            ("/", "/"),
            ("https://cloud.example.org:8443/new?a=b", "/new?a=b"),
            ("https://CLOUD.example.org:8443", "/"),
        ] {
            assert_eq!(here.stay_here(location).unwrap(), target);
        }
        for location in [
            "",
            "x",
            "//evil.example/dav",
            "https://evil.example/dav",
            "https://cloud.example.org/dav",
            "http://cloud.example.org:8443/dav",
            "https://cloud.example.org.evil.example:8443/dav",
            "https://cloud.example.org:8443@evil.example/dav",
            "https://evil.example\\@cloud.example.org:8443/",
            "javascript:alert(1)",
        ] {
            let error = here.stay_here(location).unwrap_err().to_string();
            assert!(error.contains("sen"), "{location}: {error}");
        }
        let error = here.stay_here("https://evil.example/?token=hidden");
        let error = error.unwrap_err().to_string();
        assert!(error.contains("https://evil.example"), "{error}");
        assert!(!error.contains("hidden"), "{error}");
    }

    #[test]
    fn a_silent_server_does_not_block_for_ever() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let address = address(&format!("http://127.0.0.1:{port}"));
        let client = Client::with_patience(address, true, Duration::from_millis(200)).unwrap();
        let start = std::time::Instant::now();
        for body in [None, Some(&b"x"[..])] {
            let answer = client.send(&Ask {
                method: "PUT",
                target: "/",
                headers: &[],
                body,
                expect: 0,
            });
            let trouble = answer.err().unwrap();
            assert!(trouble.passing);
            let error = trouble.error.to_string();
            assert!(error.contains("took too long"), "{error}");
        }
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn percent_codes() {
        for (plain, coded) in [
            ("abc-._~XYZ09", "abc-._~XYZ09"),
            ("a b/c", "a%20b%2Fc"),
            ("100% + é", "100%25%20%2B%20%C3%A9"),
            ("", ""),
        ] {
            assert_eq!(percent_encode(plain), coded);
            assert_eq!(percent_decode(coded), plain);
        }
        for (coded, plain) in [
            ("%", "%"),
            ("%2", "%2"),
            ("%zz", "%zz"),
            ("%+1", "%+1"),
            ("%2f%2F", "//"),
            ("%ff", "\u{fffd}"),
            ("é%é", "é%é"),
        ] {
            assert_eq!(percent_decode(coded), plain);
        }
    }

    #[test]
    fn errors_are_plain() {
        let certificate = io::Error::new(
            ErrorKind::InvalidData,
            "invalid peer certificate: UnknownIssuer",
        );
        let lookup = io::Error::other("failed to lookup address information: Name not known");
        for (error, words, passing) in [
            (ureq::Error::Io(certificate), "prove who it is", false),
            (ureq::Error::Io(lookup), "was not found", false),
            (
                ureq::Error::Io(ErrorKind::ConnectionRefused.into()),
                "nothing answers",
                false,
            ),
            (
                ureq::Error::Io(ErrorKind::ConnectionReset.into()),
                "broke off",
                true,
            ),
            (ureq::Error::HostNotFound, "was not found", false),
            (
                ureq::Error::Timeout(ureq::Timeout::Resolve),
                "was not found",
                false,
            ),
            (
                ureq::Error::Timeout(ureq::Timeout::Connect),
                "switched on",
                false,
            ),
            (
                ureq::Error::Timeout(ureq::Timeout::Global),
                "too long",
                true,
            ),
            (ureq::Error::Tls("x"), "prove who it is", false),
            (ureq::Error::BadUri("secret".into()), "understand", false),
        ] {
            let trouble = explain(&error, "nas.example");
            let text = trouble.error.to_string();
            assert!(
                text.contains(words) && text.contains("nas.example"),
                "{text}"
            );
            assert!(!text.contains("secret"));
            assert_eq!(trouble.passing, passing, "{text}");
        }
    }
}
