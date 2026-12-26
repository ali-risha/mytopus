//! The copy in a bucket of S3-compatible storage, as Amazon, Backblaze, Cloudflare, Hetzner and
//! many other providers offer it, or a program such as MinIO at home.
//!
//! In a bucket, a file appears only when its upload is complete, so no temporary names are needed.

use mytopus_core::remote::{Remote, RemoteError, RemoteFile, check_name};
use time::OffsetDateTime;
use ureq::http::HeaderValue;
use zeroize::Zeroizing;

use crate::names;
use crate::sigv4::{self, Request, Signer};
use crate::trouble::{self, Outcome, Trouble};
use crate::turns::Turns;
use crate::web::{self, Address, Answer, Ask, Client};
use crate::xml::{self, Malformed};

/// Lists come in pages of up to 1,000 files.
const MAX_PAGE: u64 = 16 * 1024 * 1024;
const MAX_PAGES: usize = 1_000;
const MAX_ERROR: u64 = 64 * 1024;
/// Names in a bucket can have 1,024 bytes. This leaves enough room for our own part.
const MAX_PREFIX: usize = 800;
/// Many providers don't have regions and accept this one.
const DEFAULT_REGION: &str = "us-east-1";

/// The settings as a person typed them in.
pub(crate) struct Settings<'a> {
    pub(crate) endpoint: &'a str,
    pub(crate) region: &'a str,
    pub(crate) bucket: &'a str,
    pub(crate) prefix: &'a str,
    pub(crate) access_key_id: &'a str,
    pub(crate) path_style: bool,
}

pub(crate) struct S3 {
    client: Client,
    /// The encoded path of the bucket. Empty if the bucket is a part of the server name.
    path: String,
    region: String,
    bucket: String,
    /// The folder in the bucket, such as `backup/mytopus/`, or empty.
    prefix: String,
    key_id: String,
    secret: Zeroizing<String>,
    turns: Turns,
}

impl S3 {
    pub(crate) fn open(settings: &Settings, secret: Option<&str>) -> Result<S3, RemoteError> {
        let bucket = settings.bucket.trim();
        let is_bucket = (1..=255).contains(&bucket.len())
            && bucket
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !bucket.starts_with('.');
        if !is_bucket {
            return Err(RemoteError::Other(
                "the name of the bucket is missing or not valid. It can only have letters, \
                 digits, dots and hyphens"
                    .into(),
            ));
        }
        let mut address = Address::parse(settings.endpoint)?;
        // Some providers show the address together with the bucket.
        if address.path.last().is_some_and(|last| last == bucket) {
            address.path.pop();
        }

        // The bucket can stand before the name of the server or behind it. The first way needs a
        // server name that allows it, and a bucket name that is possible there.
        let is_plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        let behind = settings.path_style
            || !address.can_have_subdomains()
            || !bucket.bytes().all(is_plain)
            || bucket.starts_with('-');
        if behind {
            address.path.push(bucket.to_string());
        } else {
            address = address.subdomain(bucket)?;
        }
        let path = address.path.iter().map(|part| web::percent_encode(part));
        let path = path.map(|part| format!("/{part}")).collect();
        Ok(S3 {
            path,
            // An address with http:// is the permission itself. It works only in private networks.
            client: Client::new(address, true)?,
            region: checked_region(settings.region)?,
            bucket: bucket.to_string(),
            prefix: checked_prefix(settings.prefix)?,
            key_id: checked_key_id(settings.access_key_id)?,
            secret: checked_secret(secret)?,
            turns: Turns::default(),
        })
    }

    fn host(&self) -> &str {
        self.client.address().host()
    }

    /// Sign and send a request. `key` is the whole name in the bucket, or empty for the bucket.
    fn send(
        &self,
        method: &str,
        key: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
        expect: u64,
    ) -> Result<Answer, Trouble> {
        let mut path = self.path.clone();
        if !key.is_empty() || path.is_empty() {
            path.push('/');
        }
        let key: Vec<String> = key.split('/').map(web::percent_encode).collect();
        path += &key.join("/");

        let host = self.client.address().host_and_port();
        let now = OffsetDateTime::now_utc();
        let time = sigv4::timestamp(now);
        let content = sigv4::hash(body.unwrap_or_default());
        let mut headers = headers.to_vec();
        headers.push(("x-amz-content-sha256", &content));
        headers.push(("x-amz-date", &time));
        // The client itself sends the name of the server.
        let mut signed = headers.clone();
        signed.push(("host", &host));
        let signer = Signer {
            key_id: &self.key_id,
            secret: &self.secret,
            region: &self.region,
            service: "s3",
        };
        let authorization = signer.sign(&Request {
            method,
            path: &path,
            query,
            headers: &signed,
            content: &content,
            time: now,
        });
        headers.push(("authorization", &authorization));

        let mut sent = Vec::new();
        for (name, value) in headers {
            let mut value = HeaderValue::from_str(value)
                .map_err(|_| RemoteError::Denied("these keys can't be used".into()))?;
            value.set_sensitive(name == "authorization");
            sent.push((name, value));
        }
        let query = sigv4::query_string(query);
        let target = if query.is_empty() {
            path
        } else {
            format!("{path}?{query}")
        };
        self.client.send(&Ask {
            method,
            target: &target,
            headers: &sent,
            body,
            expect,
        })
    }

    /// The whole name of a file in the bucket.
    fn key(&self, name: &str) -> String {
        format!("{}{name}", self.prefix)
    }

    /// Say in plain words why a request failed.
    fn explain(&self, failure: &Failure) -> Trouble {
        let (host, bucket) = (self.host(), &self.bucket);
        let error = match (failure.code.as_str(), failure.status) {
            ("InvalidAccessKeyId", _) => {
                RemoteError::Denied("the access key was not accepted. Please check it".into())
            }
            ("SignatureDoesNotMatch", _) => RemoteError::Denied(
                "the secret key does not belong to the access key. Please copy both again".into(),
            ),
            ("RequestTimeTooSkewed" | "RequestExpired", _) => RemoteError::Other(format!(
                "the clock of this computer is wrong, so {host} refuses all requests. Please set \
                 the right date and time"
            )),
            ("NoSuchBucket", _) | ("", 404) => RemoteError::Other(format!(
                "there is no bucket called {bucket} at {host}. Please check its name, the region \
                 and the address"
            )),
            ("RequestTimeout", _) => {
                return Trouble::passing(RemoteError::Unreachable(format!(
                    "the connection to {host} was too slow. Please try again later"
                )));
            }
            ("QuotaExceeded" | "XMinioStorageFull", _) => {
                RemoteError::Other(format!("there is no space left on {host}"))
            }
            (
                "AuthorizationHeaderMalformed"
                | "PermanentRedirect"
                | "TemporaryRedirect"
                | "IllegalLocationConstraintException",
                _,
            )
            | (_, 301 | 302 | 307 | 308) => RemoteError::Other(match &failure.region {
                Some(region) => format!(
                    "the bucket {bucket} is in the region {region}, not in {}. Please change the \
                     region, and the address if it contains the region",
                    self.region
                ),
                None => format!(
                    "the bucket {bucket} is not at {host} or not in the region {}. Please check \
                     the region and the address",
                    self.region
                ),
            }),
            (_, status) => match web::explain_status(status, host) {
                Some(trouble) => return trouble,
                None if matches!(status, 401 | 403) => RemoteError::Denied(format!(
                    "these keys are not allowed to use the bucket {bucket}"
                )),
                None => RemoteError::Other(format!(
                    "{host} did not answer like S3 storage. Please check the address"
                )),
            },
        };
        error.into()
    }

    fn page(&self, prefix: &str, token: Option<&str>) -> Result<Page, Trouble> {
        let prefix = self.key(prefix);
        let mut query = vec![
            ("list-type", "2"),
            ("max-keys", "1000"),
            ("prefix", prefix.as_str()),
        ];
        if let Some(token) = token {
            query.push(("continuation-token", token));
        }
        let answer = self.send("GET", "", &query, &[], None, MAX_PAGE)?;
        if answer.status != 200 {
            return Err(self.explain(&Failure::read(answer)));
        }
        let xml = answer.read("", MAX_PAGE).map_err(|trouble| {
            if matches!(trouble.error, RemoteError::TooLarge(_)) {
                trouble::not_understood(self.host()).into()
            } else {
                trouble
            }
        })?;
        Ok(read_page(&xml).map_err(|_| trouble::not_understood(self.host()))?)
    }

    /// Ask for a file. Nothing if there is no such file.
    fn find(&self, name: &str, max: u64) -> Result<Option<Answer>, Trouble> {
        let answer = self.send("GET", &self.key(name), &[], &[], None, max)?;
        if answer.status == 200 {
            return Ok(Some(answer));
        }
        let failure = Failure::read(answer);
        if failure.is_missing_file() {
            Ok(None)
        } else {
            Err(self.explain(&failure))
        }
    }

    fn download(&self, name: &str, max: u64) -> Result<Vec<u8>, Trouble> {
        match self.find(name, max)? {
            Some(answer) => answer.read(name, max),
            None => Err(RemoteError::NotFound(name.into()).into()),
        }
    }

    fn upload(&self, name: &str, data: &[u8], only_new: bool) -> Result<Outcome, RemoteError> {
        let mut headers = vec![("content-type", "application/octet-stream")];
        if only_new {
            headers.push(("if-none-match", "*"));
        }
        let step = |_| {
            let key = self.key(name);
            let answer = self.send("PUT", &key, &[], &headers, Some(data), 0)?;
            match answer.status {
                200 | 201 | 204 => Ok(Outcome::Done),
                412 => Ok(Outcome::Taken),
                // Somebody else is uploading the same name right now.
                409 => Err(Trouble::passing(RemoteError::Other(format!(
                    "another computer is using the file {name}. Please try again"
                )))),
                400 | 501 if only_new => Ok(Outcome::Unsupported),
                _ => Err(self.explain(&Failure::read(answer))),
            }
        };
        let holds = || {
            self.download(name, data.len() as u64)
                .is_ok_and(|found| found == data)
        };
        trouble::settle(step, holds)
    }
}

impl Remote for S3 {
    fn describe(&self) -> String {
        let mut text = format!("bucket {} at {}", self.bucket, self.host());
        if !self.prefix.is_empty() {
            text += &format!(", folder {}", self.prefix.trim_end_matches('/'));
        }
        text
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        names::check_prefix(prefix)?;
        let mut files = Vec::new();
        let mut token = None;
        for _ in 0..MAX_PAGES {
            let page = trouble::patiently(|| self.page(prefix, token.as_deref()))?;
            for (key, size) in page.files {
                if let Some(name) = key.strip_prefix(&self.prefix)
                    && name.starts_with(prefix)
                    && check_name(name).is_ok()
                {
                    files.push(RemoteFile {
                        name: name.into(),
                        size,
                    });
                }
            }
            if files.len() > names::MAX_FILES {
                break;
            }
            if !page.is_cut {
                return Ok(names::tidy(files));
            }
            // Without a way to go on, the list would look complete although it is not.
            if page.next.is_none() || page.next == token {
                return Err(trouble::not_understood(self.host()));
            }
            token = page.next;
        }
        Err(names::too_many())
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        check_name(name)?;
        trouble::patiently(|| self.download(name, max))
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        check_name(name)?;
        let taken = || RemoteError::AlreadyExists(name.into());
        let _turn = self.turns.wait(name);
        // Some servers ignore the condition "only if the name is free" without a word, so always
        // look first.
        if trouble::patiently(|| Ok(self.find(name, 0)?.is_some()))? {
            return Err(taken());
        }
        let mut outcome = self.upload(name, data, true)?;
        if outcome == Outcome::Unsupported {
            outcome = self.upload(name, data, false)?;
            // If two computers uploaded this name in the same moment, the later file has won,
            // and the other computer has to notice it.
            match trouble::patiently(|| self.download(name, data.len() as u64)) {
                Ok(found) if found == data => {}
                Ok(_) | Err(RemoteError::TooLarge(_)) => outcome = Outcome::Taken,
                Err(error) => return Err(error),
            }
        }
        match outcome {
            Outcome::Done => Ok(()),
            Outcome::Taken => Err(taken()),
            Outcome::Unsupported => Err(trouble::not_understood(self.host())),
        }
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        check_name(name)?;
        trouble::patiently(|| {
            let answer = self.send("DELETE", &self.key(name), &[], &[], None, 0)?;
            if matches!(answer.status, 200 | 202 | 204) {
                return Ok(());
            }
            let failure = Failure::read(answer);
            if failure.is_missing_file() {
                Ok(())
            } else {
                Err(self.explain(&failure))
            }
        })
    }
}

fn checked_region(region: &str) -> Result<String, RemoteError> {
    let region = region.trim();
    if region.is_empty() {
        Ok(DEFAULT_REGION.into())
    } else if is_region(region) {
        Ok(region.into())
    } else {
        Err(RemoteError::Other(
            "the region is not valid. It looks like eu-central-1".into(),
        ))
    }
}

fn is_region(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

/// The folder in the bucket, always with a slash at the end, or empty.
fn checked_prefix(prefix: &str) -> Result<String, RemoteError> {
    let parts: Vec<&str> = prefix
        .trim()
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let is_good = |part: &&str| !matches!(*part, "." | "..") && !part.contains(char::is_control);
    if prefix.len() > MAX_PREFIX || !parts.iter().all(is_good) {
        return Err(RemoteError::Other(
            "the folder in the bucket has a name that is not possible".into(),
        ));
    }
    Ok(parts.iter().map(|part| format!("{part}/")).collect())
}

fn checked_key_id(id: &str) -> Result<String, RemoteError> {
    let id = id.trim();
    let is_good = |b: u8| b.is_ascii_graphic() && !b"/,=".contains(&b);
    if id.is_empty() {
        Err(RemoteError::Denied("the access key is missing".into()))
    } else if id.len() > 256 || !id.bytes().all(is_good) {
        Err(RemoteError::Denied(
            "the access key contains a character that is not possible there".into(),
        ))
    } else {
        Ok(id.into())
    }
}

/// Copying a key often picks up a space or a line end, and no key has one.
fn checked_secret(secret: Option<&str>) -> Result<Zeroizing<String>, RemoteError> {
    match secret.map(str::trim) {
        None | Some("") => Err(RemoteError::Denied("the secret key is missing".into())),
        Some(secret) => Ok(Zeroizing::new(secret.into())),
    }
}

/// What a server says when it refuses a request. Never shown to people as it is.
#[derive(Debug, Default)]
struct Failure {
    status: u16,
    code: String,
    /// Where the bucket really is.
    region: Option<String>,
}

impl Failure {
    fn read(answer: Answer) -> Failure {
        let mut failure = Failure {
            status: answer.status,
            region: answer.header("x-amz-bucket-region").map(str::to_string),
            ..Failure::default()
        };
        if let Ok(xml) = answer.read("", MAX_ERROR) {
            // If this is no XML, the status has to do.
            let _ = xml::read(&xml, |path, text| {
                match path.iter().map(|tag| tag.name.as_str()).collect::<Vec<_>>()[..] {
                    ["Error", "Code"] => failure.code = text.trim().into(),
                    ["Error", "Region"] => failure.region = Some(text.trim().into()),
                    _ => {}
                }
            });
        }
        failure.region = failure.region.filter(|region| is_region(region));
        failure
    }

    /// Only the file is missing, not the whole bucket.
    fn is_missing_file(&self) -> bool {
        self.status == 404 && self.code != "NoSuchBucket"
    }
}

/// One page of a list.
#[derive(Debug, Default)]
struct Page {
    /// Whole names in the bucket, and sizes.
    files: Vec<(String, u64)>,
    /// There are more pages.
    is_cut: bool,
    next: Option<String>,
}

fn read_page(answer: &[u8]) -> Result<Page, Malformed> {
    let mut page = Page::default();
    let mut file = (String::new(), 0);
    let mut is_coded = false;
    let mut is_list = false;
    xml::read(answer, |path, text| {
        let path: Vec<&str> = path.iter().map(|tag| tag.name.as_str()).collect();
        let Some(("ListBucketResult", inner)) =
            path.split_first().map(|(top, inner)| (*top, inner))
        else {
            return;
        };
        match inner {
            [] => is_list = true,
            ["Contents"] => page.files.push(std::mem::take(&mut file)),
            ["Contents", "Key"] => file.0 = text.into(),
            // A size that can't be read is too large for everything.
            ["Contents", "Size"] => file.1 = text.trim().parse().unwrap_or(u64::MAX),
            ["IsTruncated"] => page.is_cut = text.trim() == "true",
            ["NextContinuationToken"] => page.next = Some(text.trim().into()),
            ["EncodingType"] => is_coded = text.trim() == "url",
            _ => {}
        }
    })?;
    if is_coded {
        for (key, _) in &mut page.files {
            *key = web::percent_decode(&key.replace('+', " "));
        }
    }
    if is_list { Ok(page) } else { Err(Malformed) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings<'a>(endpoint: &'a str, bucket: &'a str) -> Settings<'a> {
        Settings {
            endpoint,
            region: "",
            bucket,
            prefix: "",
            access_key_id: "invented",
            path_style: false,
        }
    }

    fn open(settings: &Settings) -> Result<S3, RemoteError> {
        S3::open(settings, Some("invented too"))
    }

    #[test]
    fn the_bucket_stands_where_it_can() {
        for (endpoint, bucket, host, path) in [
            ("s3.example.org", "brain", "brain.s3.example.org", ""),
            (
                "https://S3.example.org/",
                "brain-1",
                "brain-1.s3.example.org",
                "",
            ),
            (
                "https://s3.example.org/base",
                "brain",
                "brain.s3.example.org",
                "/base",
            ),
            // Shown together with the bucket.
            (
                "https://s3.example.org/brain",
                "brain",
                "brain.s3.example.org",
                "",
            ),
            // Names that are not possible before a server name.
            ("s3.example.org", "my.brain", "s3.example.org", "/my.brain"),
            ("s3.example.org", "My_Brain", "s3.example.org", "/My_Brain"),
            // Servers that can't have anything before their name.
            ("http://192.168.1.5:9000", "brain", "192.168.1.5", "/brain"),
            ("http://localhost:9000", "brain", "localhost", "/brain"),
            ("https://nas:9000/s3", "brain", "nas", "/s3/brain"),
            ("https://[fd00::1]:9000", "brain", "[fd00::1]", "/brain"),
        ] {
            let s3 = open(&settings(endpoint, bucket)).unwrap();
            assert_eq!(s3.host(), host, "{endpoint}");
            assert_eq!(s3.path, path, "{endpoint}");
        }
        let behind = Settings {
            path_style: true,
            ..settings("s3.example.org", "brain")
        };
        let s3 = open(&behind).unwrap();
        assert_eq!((s3.host(), s3.path.as_str()), ("s3.example.org", "/brain"));
    }

    #[test]
    fn settings_are_checked() {
        for bucket in ["", " ", "a/b", "..", "a b", "b\u{fc}cher", "a?b", "a:b"] {
            assert!(open(&settings("s3.example.org", bucket)).is_err());
        }
        let good = || settings("s3.example.org", "brain");
        for region in ["eu/central", "a b", "a\nb", &"x".repeat(100)] {
            assert!(open(&Settings { region, ..good() }).is_err(), "{region:?}");
        }
        for prefix in ["..", "a/../b", "./a", "a\nb", &"x".repeat(1_000)] {
            assert!(open(&Settings { prefix, ..good() }).is_err(), "{prefix:?}");
        }
        for (prefix, expected) in [
            ("", ""),
            ("/", ""),
            ("Mytopus", "Mytopus/"),
            ("/a//Zoë und ich/", "a/Zoë und ich/"),
        ] {
            assert_eq!(checked_prefix(prefix).unwrap(), expected);
        }
        for access_key_id in ["", "a/b", "a b", "a,b", "a\u{e9}"] {
            let bad = Settings {
                access_key_id,
                ..good()
            };
            assert!(matches!(open(&bad), Err(RemoteError::Denied(_))));
        }
        for secret in [None, Some(""), Some(" \n")] {
            assert!(matches!(
                S3::open(&good(), secret),
                Err(RemoteError::Denied(_))
            ));
        }
        let pasted = S3::open(&good(), Some(" invented\r\n")).unwrap();
        assert_eq!(pasted.secret.as_str(), "invented");
        assert_eq!(pasted.region, "us-east-1");
    }

    #[test]
    fn pages() {
        let page = read_page(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>brain</Name><Prefix></Prefix>
<KeyCount>2</KeyCount><MaxKeys>1000</MaxKeys><IsTruncated>true</IsTruncated>
<Contents><Key>packs/1.age</Key><LastModified>2026-12-26T04:30:00.000Z</LastModified><Size>17</Size>
<Owner><ID>x</ID></Owner></Contents>
<Contents><Key>a &amp; b </Key><Size>x</Size></Contents>
<NextContinuationToken>1ueGcxLPRx1Tr/XYExHnhbYLgveDs2J==</NextContinuationToken></ListBucketResult>"#,
        )
        .unwrap();
        assert_eq!(
            page.files,
            [
                ("packs/1.age".into(), 17),
                // The space at the end belongs to the name.
                ("a & b ".into(), u64::MAX)
            ]
        );
        assert!(page.is_cut);
        assert_eq!(
            page.next.as_deref(),
            Some("1ueGcxLPRx1Tr/XYExHnhbYLgveDs2J==")
        );

        let coded = read_page(
            b"<ListBucketResult><EncodingType>url</EncodingType><Contents><Key>a+b%2Fc%2B</Key>\
              </Contents></ListBucketResult>",
        )
        .unwrap();
        assert_eq!(coded.files, [("a b/c+".into(), 0)]);
        assert!(!coded.is_cut);

        for other in [
            "",
            "<html></html>",
            "<ListAllMyBucketsResult/>",
            "<ListBucketResult><Contents>",
        ] {
            assert!(read_page(other.as_bytes()).is_err(), "{other}");
        }
    }
}
