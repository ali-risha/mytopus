//! One careful way to talk to the web server of a tool.
//!
//! The login is for this server and for nobody else. So it only travels encrypted or inside this
//! computer, it does not follow a redirect to another server, and no error repeats the address or a
//! header. If the server repeats the login, it is taken out before the agent reads it.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use mytopus_app::{Answer, ApiError, Code};
use serde_json::Value;
use ureq::http::header::{
    AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, LOCATION,
};
use ureq::http::{Request, Response, Uri};
use ureq::{Agent, Body, Timeout};

use super::logins::Logins;
use crate::mcp::folder::decode;
use crate::mcp::message::{INTERNAL, Refusal, parse};

const TIME_TO_CONNECT: Duration = Duration::from_secs(20);
const TIME_TO_WRITE: Duration = Duration::from_secs(60);
/// How long a server may be silent. Some tools work for minutes before they say anything.
pub const LONGEST_SILENCE: Duration = Duration::from_secs(15 * 60);
/// Many servers close a connection that was silent for five seconds. A request that is sent at
/// that very moment would be lost, so we stop using it a little earlier.
const LONGEST_BREAK: Duration = Duration::from_secs(4);
const MAX_REDIRECTS: usize = 5;
/// The most bytes that we read of an error.
const MAX_ERROR: usize = 1 << 20;
/// These belong to the connection, not to the tool.
const NOT_FOR_TOOLS: [&str; 7] = [
    "connection",
    "content-length",
    "expect",
    "host",
    "te",
    "transfer-encoding",
    "upgrade",
];

/// Why there is no answer.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// The server sent this status instead of a result. Some also say why in the words of the
    /// protocol, and that is what the agent gets.
    Refused { status: u16, error: Option<Value> },
    /// Everything else, in plain words.
    Failed(String),
}

impl Trouble {
    pub fn failed(why: &str) -> Self {
        Self::Failed(why.to_owned())
    }

    /// As the error of a JSON-RPC message.
    pub fn into_error(self) -> Value {
        let why = match self {
            Self::Refused {
                error: Some(error), ..
            } => return error,
            Self::Refused { status, .. } => explain_status(status),
            Self::Failed(why) => why,
        };
        Refusal::new(INTERNAL, why).to_error()
    }
}

pub struct Server {
    /// Without a login in it.
    address: Uri,
    /// What the person has set up, including the login.
    headers: HeaderMap,
    /// It runs on this computer, and the connection to it is not encrypted.
    is_here: bool,
    logins: Logins,
}

/// Is there a name for this very computer in the address?
fn is_this_computer(address: &Uri) -> bool {
    let host = address.host().unwrap_or_default();
    let number = host.trim_start_matches('[').trim_end_matches(']');
    let is_own = |ip: IpAddr| ip.to_canonical().is_loopback();
    host.eq_ignore_ascii_case("localhost") || number.parse().is_ok_and(is_own)
}

/// Takes `me:password@` out of an address.
fn split_login(url: &str) -> (String, Option<String>) {
    let whole = || (url.to_owned(), None);
    let Some((scheme, rest)) = url.split_once("://") else {
        return whole();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (server, path) = rest.split_at(end);
    match server.rsplit_once('@') {
        Some((login, server)) => (format!("{scheme}://{server}{path}"), decode(login)),
        None => whole(),
    }
}

/// Scheme, server name and port. Together they say who gets to see a request.
fn origin(address: &Uri) -> Option<(String, String, u16)> {
    let scheme = address.scheme_str()?.to_ascii_lowercase();
    let port = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let host = address.host().filter(|host| !host.is_empty())?;
    let port = address.port_u16().unwrap_or(port);
    Some((scheme, host.to_ascii_lowercase(), port))
}

impl Server {
    /// `name` is the one of the tool, for errors. `logins` are parts of the address and of the
    /// headers.
    pub fn new(
        name: &str,
        url: &str,
        headers: &BTreeMap<String, String>,
        logins: &[String],
    ) -> Answer<Self> {
        let wrong = |problem: &str, hint: &str| {
            let problem = format!("The tool “{name}” {problem}");
            Err(ApiError::new(Code::Invalid, problem).hint(hint))
        };
        let correct = "The person can correct it in the Mytopus app.";
        let (url, login) = split_login(url.trim());
        let address = url.parse::<Uri>().ok();
        let Some((address, (scheme, ..))) = address.and_then(|a| Some((a.clone(), origin(&a)?)))
        else {
            return wrong("has a web address that is not valid.", correct);
        };
        let is_here = scheme == "http";
        if is_here && !is_this_computer(&address) {
            return wrong(
                "has an address that starts with http://, so others could read the login on its \
                 way.",
                "The person can change it to https:// in the Mytopus app.",
            );
        }
        // These two are always logins, no matter where they come from.
        let is_login = |(name, _): &(&String, &String)| name.eq_ignore_ascii_case("authorization");
        let in_headers = headers.iter().filter(is_login).map(|(_, value)| value);
        let all = logins.iter().chain(&login).chain(in_headers);
        let logins = Logins::new(all.map(String::as_str));
        let mut map = HeaderMap::new();
        if let Some(login) = login {
            let login = format!("Basic {}", BASE64.encode(login));
            map.extend(HeaderValue::from_str(&login).map(|login| (AUTHORIZATION, login)));
        }
        for (header, value) in headers {
            // A line break at the end is easily copied together with a login.
            let value = HeaderValue::from_bytes(value.trim().as_bytes());
            let (Ok(header), Ok(value)) = (HeaderName::from_bytes(header.as_bytes()), value) else {
                return wrong(
                    "has a login or a header with a sign in it that can't be sent.",
                    correct,
                );
            };
            if !NOT_FOR_TOOLS.contains(&header.as_str()) && map.try_insert(header, value).is_err() {
                return wrong("has too many headers.", correct);
            }
        }
        for value in map.values_mut() {
            value.set_sensitive(true);
        }
        Ok(Self {
            address,
            headers: map,
            is_here,
            logins,
        })
    }

    /// Takes the logins out of something that the server has said. Says whether there was one.
    pub fn hide_logins(&self, message: &mut Value) -> bool {
        self.logins.hide(message)
    }

    /// Why the server did not accept a request.
    pub fn refused(&self, answer: Response<Body>) -> Trouble {
        let status = answer.status().as_u16();
        let text = read(answer, MAX_ERROR).unwrap_or_default();
        let error = parse(&text).ok();
        let error = error.and_then(|mut answer| Some(answer.get_mut("error")?.take()));
        let error = error.filter(|error| {
            // We know better than the server what the person can do about a login.
            !matches!(status, 401 | 403)
                && error.get("code").is_some_and(Value::is_i64)
                && error.get("message").is_some_and(Value::is_string)
        });
        let error = error.map(|mut error| {
            self.hide_logins(&mut error);
            error
        });
        Trouble::Refused { status, error }
    }

    /// A new connection, which can be ended without touching any other.
    pub fn connection(&self) -> Agent {
        let mut config = Agent::config_builder()
            .https_only(!self.is_here)
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent(concat!("Mytopus/", env!("CARGO_PKG_VERSION")))
            .accept_encoding("")
            .max_idle_age(LONGEST_BREAK)
            .timeout_resolve(Some(TIME_TO_CONNECT))
            .timeout_connect(Some(TIME_TO_CONNECT))
            .timeout_per_write(Some(TIME_TO_WRITE))
            .timeout_per_read(Some(LONGEST_SILENCE));
        if self.is_here {
            // Without encryption nobody may be in between.
            config = config.proxy(None);
        }
        Agent::new_with_config(config.build())
    }

    /// Sends one request, and follows redirects as long as they stay on this server. `headers` go
    /// before those of the person. `time` is for everything together.
    pub fn send(
        &self,
        connection: &Agent,
        method: &str,
        headers: &HeaderMap,
        body: Option<&str>,
        time: Option<Duration>,
    ) -> Result<Response<Body>, Trouble> {
        let mut address = self.address.clone();
        for _ in 0..=MAX_REDIRECTS {
            let mut request = Request::builder().method(method).uri(address.clone());
            if let Some(all) = request.headers_mut() {
                all.clone_from(&self.headers);
                for (name, value) in headers {
                    all.insert(name, value.clone());
                }
            }
            let answer = match body {
                Some(text) => connection.run(with_time(connection, request, text, time)?),
                None => connection.run(with_time(connection, request, (), time)?),
            };
            let answer = answer.map_err(|error| explain(&error))?;
            if !matches!(answer.status().as_u16(), 301 | 302 | 307 | 308) {
                return Ok(answer);
            }
            let next = answer.headers().get(LOCATION);
            let next = next.and_then(|next| next.to_str().ok());
            address = self.follow(&address, next.ok_or_else(not_understood)?)?;
        }
        Err(Trouble::failed(
            "The server of this tool sends us from one address to the next.",
        ))
    }

    /// The address that a redirect leads to, if it is on the same server.
    fn follow(&self, from: &Uri, next: &str) -> Result<Uri, Trouble> {
        let is_address = next
            .split_once("://")
            .is_some_and(|(scheme, _)| scheme.chars().all(|letter| letter.is_ascii_alphanumeric()));
        let target = if is_address {
            next.to_owned()
        } else if next.starts_with("//") {
            format!("{}:{next}", from.scheme_str().unwrap_or_default())
        } else {
            let folder = match next.starts_with(['/', '?']) {
                true => "",
                false => from
                    .path()
                    .rsplit_once('/')
                    .map_or("", |(folder, _)| folder),
            };
            let slash = if folder.is_empty() && next.starts_with('/') {
                ""
            } else {
                "/"
            };
            let server = from.authority().map_or("", |server| server.as_str());
            let scheme = from.scheme_str().unwrap_or_default();
            format!("{scheme}://{server}{folder}{slash}{next}")
        };
        let target = target.parse::<Uri>().ok();
        let target = target.filter(|target| origin(target) == origin(&self.address));
        // The name of the other server helps nobody, but it could be a trap.
        let path = target.and_then(|target| target.path_and_query().cloned());
        let mut parts = self.address.clone().into_parts();
        parts.path_and_query = path;
        match parts
            .path_and_query
            .is_some()
            .then(|| Uri::from_parts(parts))
        {
            Some(Ok(address)) => Ok(address),
            _ => Err(Trouble::failed(
                "The server of this tool wants to send us to another address. The login was not \
                 sent there. The person can correct the address in the Mytopus app.",
            )),
        }
    }
}

/// The finished request, with a limit for its time if there is one.
fn with_time<S: ureq::AsSendBody>(
    connection: &Agent,
    request: ureq::http::request::Builder,
    body: S,
    time: Option<Duration>,
) -> Result<Request<S>, Trouble> {
    let request = request.body(body).map_err(|_| not_understood())?;
    Ok(match time {
        None => request,
        Some(_) => {
            let request = connection.configure_request(request);
            request.timeout_global(time).build()
        }
    })
}

/// What a server sends us back in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// One JSON text.
    Json,
    /// A stream of events.
    Stream,
    Other,
}

pub fn form(answer: &Response<Body>) -> Form {
    let kind = answer.headers().get(CONTENT_TYPE);
    let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    match kind.to_ascii_lowercase().as_str() {
        "application/json" => Form::Json,
        "text/event-stream" => Form::Stream,
        _ => Form::Other,
    }
}

/// Reads the whole content.
pub fn read(answer: Response<Body>, max: usize) -> Result<Vec<u8>, Trouble> {
    let mut body = answer.into_body();
    let max = u64::try_from(max).unwrap_or(u64::MAX);
    match body.with_config().limit(max).read_to_vec() {
        Err(ureq::Error::BodyExceedsLimit(_)) => Err(too_big()),
        content => content.map_err(|error| explain(&error)),
    }
}

pub fn not_understood() -> Trouble {
    Trouble::failed("The server of this tool gave an answer that Mytopus does not understand.")
}

pub fn too_big() -> Trouble {
    Trouble::failed("The answer of this tool is too big.")
}

pub fn broke_off() -> Trouble {
    Trouble::failed("The connection to the server of this tool broke off before the answer came.")
}

/// Says in plain words why the request did not work.
fn explain(error: &ureq::Error) -> Trouble {
    use ureq::Error;
    let is_certificate = |error: &std::io::Error| error.to_string().contains("certificate");
    match error {
        Error::Tls(_) | Error::Rustls(_) => not_secure(),
        Error::Io(error) if is_certificate(error) => not_secure(),
        Error::Io(error) if error.kind() == ErrorKind::InvalidData => Trouble::failed(
            "No secure connection to the server of this tool is possible. The address can be wrong.",
        ),
        Error::Io(error) if is_break(error.kind()) => broke_off(),
        // This includes a name that nobody knows.
        Error::Io(_)
        | Error::HostNotFound
        | Error::ConnectionFailed
        | Error::Timeout(Timeout::Resolve | Timeout::Connect) => not_there(),
        Error::Timeout(_) => Trouble::failed("The server of this tool took too long to answer."),
        Error::ConnectProxyFailed(_) | Error::InvalidProxyUrl => Trouble::failed(
            "The proxy server of this computer did not let us through to the server of this tool.",
        ),
        _ => not_understood(),
    }
}

/// Did somebody hang up in the middle of it?
fn is_break(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::BrokenPipe
            | ErrorKind::ConnectionAborted
            | ErrorKind::ConnectionReset
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof
            | ErrorKind::WriteZero
    )
}

fn not_there() -> Trouble {
    Trouble::failed(
        "The server of this tool can't be reached. The internet connection or the address can be \
         the reason.",
    )
}

fn not_secure() -> Trouble {
    Trouble::failed(
        "The server of this tool could not prove who it is, because its security certificate is \
         not valid. So nothing was sent to it.",
    )
}

/// What it means when the server answers with such a number instead of a result.
fn explain_status(status: u16) -> String {
    match status {
        401 | 403 => "The server of this tool did not accept the login. The person can enter a \
                      new one in the Mytopus app."
            .to_owned(),
        404 | 405 | 410 => format!(
            "The server has no such tool at this address (error {status}). The person can correct \
             the address in the Mytopus app."
        ),
        413 => "This request is too big for the server of this tool.".to_owned(),
        429 => "The server of this tool gets too many requests. Try it again later.".to_owned(),
        500..=599 => format!(
            "The server of this tool has a problem of its own (error {status}). Try it again later."
        ),
        _ => format!("The server of this tool did not accept the request (error {status})."),
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    fn server(url: &str) -> Answer<Server> {
        Server::new("search", url, &BTreeMap::new(), &[])
    }

    /// An invented login, put together here so that no scanner mistakes it for a real one.
    fn login() -> String {
        "s3".repeat(12)
    }

    #[test]
    fn plain_http_is_only_for_this_computer() {
        for url in [
            "https://example.com/mcp",
            "HTTPS://example.com",
            "https://192.168.1.5:8443/mcp?x=1",
            "http://localhost:8000/mcp",
            "http://LOCALHOST/",
            "http://127.0.0.1:1/x",
            "http://127.9.9.9",
            "http://[::1]:5000/mcp",
            "http://[::ffff:127.0.0.1]/",
        ] {
            assert!(server(url).is_ok(), "{url}");
        }
        for url in [
            "http://example.com/mcp",
            "http://192.168.1.5/mcp",
            "http://10.0.0.1",
            "http://0.0.0.0/",
            "http://localhost.example.com/",
            "http://example.com:80@evil.example/",
            "http://127.0.0.1.example.com",
            "http://foo.localhost/",
        ] {
            let error = server(url).err().unwrap();
            assert!(
                error.message.contains("http://"),
                "{url}: {}",
                error.message
            );
            assert!(
                !error.message.contains("example"),
                "{url}: {}",
                error.message
            );
        }
        for url in [
            "",
            "x",
            "/mcp",
            "ftp://example.com",
            "https://",
            "https://a b/",
            "//x/y",
        ] {
            let error = server(url).err().unwrap();
            assert!(
                error.message.contains("not valid"),
                "{url}: {}",
                error.message
            );
        }
    }

    #[test]
    fn a_login_in_the_address_becomes_a_header() {
        let basic = |url: &str| {
            let server = server(url).unwrap();
            let header = server.headers.get(AUTHORIZATION).cloned();
            let header = header.map(|value| value.to_str().unwrap().to_owned());
            (server.address.to_string(), header)
        };
        let expected = |login: &str| Some(format!("Basic {}", BASE64.encode(login)));
        let (address, header) = basic("https://me:p%40ss%20w@example.com/mcp?a=b@c");
        assert_eq!(address, "https://example.com/mcp?a=b@c");
        assert_eq!(header, expected("me:p@ss w"));
        // Everything up to the last sign belongs to the login.
        let (address, header) = basic("https://me@home:x@example.com");
        assert_eq!(address, "https://example.com/");
        assert_eq!(header, expected("me@home:x"));
        assert_eq!(basic("https://example.com/@x").1, None);

        // A header that the person has set up is more exact.
        let headers = BTreeMap::from([("authorization".to_owned(), "Bearer x".to_owned())]);
        let server = Server::new("t", "https://a:b@example.com", &headers, &[]).unwrap();
        assert_eq!(server.headers.get(AUTHORIZATION).unwrap(), "Bearer x");
    }

    #[test]
    fn headers_are_checked() {
        let with = |name: &str, value: &str| {
            let headers = BTreeMap::from([(name.to_owned(), value.to_owned())]);
            Server::new("search", "https://example.com", &headers, &[])
        };
        let secret = login();
        let server = with("X-Api-Key", &format!(" {secret}\r\n")).unwrap();
        let value = server.headers.get("x-api-key").unwrap();
        assert_eq!(value, secret.as_str());
        assert!(!format!("{:?}", server.headers).contains(&secret));
        assert!(with("X-Name", "Zoë").is_ok());
        for name in ["Host", "content-length", "Transfer-Encoding"] {
            assert!(with(name, "5").unwrap().headers.is_empty(), "{name}");
        }
        let broken = format!("{secret}\r\nX-Evil: 1");
        for (name, value) in [
            ("X-Api-Key", broken.as_str()),
            ("", "x"),
            ("a b", "x"),
            ("a:", "x"),
        ] {
            let error = with(name, value).err().unwrap();
            assert!(error.message.contains("“search”"));
            assert!(!format!("{error:?}").contains(&secret));
        }
    }

    #[test]
    fn redirects_stay_on_the_same_server() {
        let here = server("https://example.com:8443/a/mcp").unwrap();
        for (next, expected) in [
            ("/a/mcp/", "/a/mcp/"),
            ("mcp/", "/a/mcp/"),
            ("https://example.com:8443/b?c=d", "/b?c=d"),
            ("HTTPS://EXAMPLE.com:8443", "/"),
            ("//example.com:8443/x", "/x"),
            (
                "/?next=https://evil.example/",
                "/?next=https://evil.example/",
            ),
            // A login in there is not taken over.
            ("https://x:y@example.com:8443/z", "/z"),
        ] {
            let address = here.follow(&here.address, next).unwrap();
            let expected = format!("https://example.com:8443{expected}");
            assert_eq!(address.to_string(), expected, "{next}");
        }
        for next in [
            "https://evil.example/",
            "//evil.example/",
            "https://example.com/a/mcp",
            "http://example.com:8443/a/mcp",
            "https://example.com:8443@evil.example/",
            "https://example.com:8443.evil.example/",
            "javascript://example.com:8443/",
            "https://exa mple/",
        ] {
            let error = here.follow(&here.address, next).unwrap_err();
            let text = error.into_error().to_string();
            assert!(text.contains("another address"), "{next}: {text}");
            assert!(!text.contains("evil"), "{next}: {text}");
        }
        // From the main folder, too.
        let here = server("https://example.com").unwrap();
        for (next, expected) in [("mcp", "/mcp"), ("/mcp", "/mcp"), ("?a", "/?a"), ("", "/")] {
            let address = here.follow(&here.address, next).unwrap();
            assert_eq!(address.path_and_query().unwrap(), expected, "{next}");
        }
    }

    #[test]
    fn errors_are_plain_and_keep_secrets() {
        let secret = login();
        let io = |kind| ureq::Error::Io(io::Error::new(kind, secret.clone()));
        let certificate = io::Error::other("invalid peer certificate: UnknownIssuer");
        for (error, words) in [
            (io(ErrorKind::ConnectionRefused), "can't be reached"),
            (io(ErrorKind::ConnectionReset), "broke off"),
            (io(ErrorKind::UnexpectedEof), "broke off"),
            (io(ErrorKind::InvalidData), "No secure connection"),
            (ureq::Error::Io(certificate), "prove who it is"),
            (ureq::Error::Tls("x"), "prove who it is"),
            (
                ureq::Error::Io(io::Error::from_raw_os_error(11001)),
                "can't be reached",
            ),
            (ureq::Error::HostNotFound, "can't be reached"),
            (ureq::Error::Timeout(Timeout::Connect), "can't be reached"),
            (ureq::Error::Timeout(Timeout::Global), "too long"),
            (ureq::Error::BadUri(secret.clone()), "does not understand"),
        ] {
            let text = explain(&error).into_error()["message"].to_string();
            assert!(text.contains(words), "{error:?}: {text}");
            assert!(!text.contains(&secret), "{text}");
        }
        for (status, words) in [
            (401, "did not accept the login"),
            (403, "did not accept the login"),
            (404, "no such tool"),
            (429, "too many requests"),
            (503, "problem of its own (error 503)"),
            (418, "(error 418)"),
        ] {
            let error = Trouble::Refused {
                status,
                error: None,
            }
            .into_error();
            assert_eq!(error["code"], INTERNAL);
            let text = error["message"].as_str().unwrap();
            assert!(text.contains(words) && text.ends_with('.'), "{text}");
        }
    }
}
