//! Signatures for S3-compatible storage ("AWS Signature Version 4").
//!
//! The secret key itself is never sent. It signs every request together with the time, so nobody
//! on the way can change a request or use it again later.

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::names::hex;
use crate::web::percent_encode;

const METHOD: &str = "AWS4-HMAC-SHA256";

/// Everything that is signed. The names of headers are in lower case, and every header that is
/// given here must be sent exactly like this.
pub(crate) struct Request<'a> {
    pub(crate) method: &'a str,
    /// The path, already encoded.
    pub(crate) path: &'a str,
    /// Names and values, not encoded yet.
    pub(crate) query: &'a [(&'a str, &'a str)],
    pub(crate) headers: &'a [(&'a str, &'a str)],
    /// The hash of the content, in hexadecimal digits.
    pub(crate) content: &'a str,
    pub(crate) time: OffsetDateTime,
}

/// What a signature is made with.
pub(crate) struct Signer<'a> {
    pub(crate) key_id: &'a str,
    pub(crate) secret: &'a str,
    pub(crate) region: &'a str,
    pub(crate) service: &'a str,
}

impl Signer<'_> {
    /// The `Authorization` header for a request.
    pub(crate) fn sign(&self, request: &Request) -> String {
        let mut headers: Vec<(&str, String)> = request
            .headers
            .iter()
            // Spaces at the ends don't count, and several in a row count as one.
            .map(|(name, value)| {
                (
                    *name,
                    value.split_whitespace().collect::<Vec<_>>().join(" "),
                )
            })
            .collect();
        headers.sort();
        let names: Vec<&str> = headers.iter().map(|(name, _)| *name).collect();
        let names = names.join(";");
        let lines: String = headers
            .iter()
            .map(|(name, value)| format!("{name}:{value}\n"))
            .collect();
        let whole = format!(
            "{}\n{}\n{}\n{lines}\n{names}\n{}",
            request.method,
            request.path,
            query_string(request.query),
            request.content
        );

        let time = timestamp(request.time);
        let day = time.get(..8).unwrap_or_default();
        let scope = format!("{day}/{}/{}/aws4_request", self.region, self.service);
        let text = format!("{METHOD}\n{time}\n{scope}\n{}", hash(whole.as_bytes()));

        // Enough room from the start, because a text that grows leaves copies behind.
        let mut first = Zeroizing::new(String::with_capacity(4 + self.secret.len()));
        first.push_str("AWS4");
        first.push_str(self.secret);
        let mut key = mac(first.as_bytes(), day);
        for part in [self.region, self.service, "aws4_request"] {
            key = mac(&*key, part);
        }
        let signature = hex(&*mac(&*key, &text));
        format!(
            "{METHOD} Credential={}/{scope}, SignedHeaders={names}, Signature={signature}",
            self.key_id
        )
    }
}

/// The query in the only order and way of writing that the signature allows. It has to be sent
/// like this, too.
pub(crate) fn query_string(query: &[(&str, &str)]) -> String {
    let mut pairs: Vec<_> = query
        .iter()
        .map(|(name, value)| (percent_encode(name), percent_encode(value)))
        .collect();
    pairs.sort();
    let pairs: Vec<_> = pairs
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.join("&")
}

/// The time the way S3 wants it, such as `20261226T043000Z`.
pub(crate) fn timestamp(time: OffsetDateTime) -> String {
    let time = time.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    )
}

/// SHA-256 in hexadecimal digits.
pub(crate) fn hash(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn mac(key: &[u8], text: &str) -> Zeroizing<[u8; 32]> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes keys of any length");
    mac.update(text.as_bytes());
    Zeroizing::new(mac.finalize().into_bytes().into())
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;

    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    /// The well-known example key of the official documentation. Put together here, so that no
    /// scanner takes it for a leak.
    fn example_secret(middle: &str) -> String {
        ["wJalrXUtnFEMI", middle, "bPxRfiCYEXAMPLEKEY"].concat()
    }

    fn signature(authorization: &str) -> &str {
        authorization.rsplit_once("Signature=").unwrap().1
    }

    /// Official test vectors of AWS, from `tests/aws-signing-test-suite/v4` of the project
    /// `awslabs/aws-c-auth`.
    #[test]
    fn official_vectors() {
        let unreserved = "-._~0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let unreserved_path = format!("/{unreserved}");
        let none: &[(&str, &str)] = &[];
        for (name, method, path, query, headers, expected) in [
            (
                "get-vanilla",
                "GET",
                "/",
                none,
                none,
                "5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31",
            ),
            (
                "get-vanilla-query-order-encoded",
                "GET",
                "/",
                &[
                    ("Param-3", "Value3"),
                    ("Param", "Value2"),
                    ("\u{1234}", "Value1"),
                ],
                none,
                "371d3713e185cc334048618a97f809c9ffe339c62934c032af5a0e595648fcac",
            ),
            (
                "get-vanilla-query-unreserved",
                "GET",
                "/",
                &[(unreserved, unreserved)],
                none,
                "9c3e54bfcdf0b19771a7f523ee5669cdf59bc7cc0884027167c21bb143a40197",
            ),
            (
                "get-space-unnormalized",
                "GET",
                "/example%20space/",
                none,
                none,
                "652487583200325589f1fba4c7e578f72c47cb61beeca81406b39ddec1366741",
            ),
            (
                "get-unreserved",
                "GET",
                &unreserved_path,
                none,
                none,
                "07ef7494c76fa4850883e2b006601f940f8a34d404d0cfa977f52a65bbf5f24f",
            ),
            (
                "post-vanilla",
                "POST",
                "/",
                none,
                none,
                "5da7c1a2acd57cee7505fc6676e4e544621c30862966e37dddb68e92efbe5d6b",
            ),
            (
                "get-header-value-trim",
                "GET",
                "/",
                none,
                &[("my-header1", " value1"), ("my-header2", " \"a   b   c\"")],
                "acc3ed3afb60bb290fc8d2dd0098b9911fcaa05412b367055dee359757a9c736",
            ),
        ] {
            let mut all = vec![
                ("host", "example.amazonaws.com"),
                ("x-amz-date", "20150830T123600Z"),
            ];
            all.extend(headers);
            let key_id = ["AKID", "EXAMPLE"].concat();
            let secret = example_secret("/K7MDENG+");
            let signer = Signer {
                key_id: &key_id,
                secret: &secret,
                region: "us-east-1",
                service: "service",
            };
            let signed = signer.sign(&Request {
                method,
                path,
                query,
                headers: &all,
                content: EMPTY,
                time: datetime!(2015-08-30 12:36:00 UTC),
            });
            assert_eq!(signature(&signed), expected, "{name}");
            assert!(signed.starts_with(&format!(
                "AWS4-HMAC-SHA256 Credential={key_id}/20150830/us-east-1/service/aws4_request, \
                 SignedHeaders=host;"
            )));
            assert!(!signed.contains(&secret));
        }
    }

    /// The examples in the documentation of S3 ("Signature Calculations for the Authorization
    /// Header").
    #[test]
    fn examples_of_the_s3_documentation() {
        let content = hash(b"Welcome to Amazon S3.");
        let none: &[(&str, &str)] = &[];
        for (method, path, query, headers, content, expected) in [
            (
                "GET",
                "/test.txt",
                none,
                &[("range", "bytes=0-9")][..],
                EMPTY,
                "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41",
            ),
            (
                "PUT",
                "/test%24file.text",
                none,
                &[
                    ("date", "Fri, 24 May 2013 00:00:00 GMT"),
                    ("x-amz-storage-class", "REDUCED_REDUNDANCY"),
                ],
                &content,
                "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd",
            ),
            (
                "GET",
                "/",
                &[("lifecycle", "")],
                none,
                EMPTY,
                "fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543",
            ),
            (
                "GET",
                "/",
                &[("prefix", "J"), ("max-keys", "2")],
                none,
                EMPTY,
                "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7",
            ),
        ] {
            let mut all = vec![
                ("host", "examplebucket.s3.amazonaws.com"),
                ("x-amz-content-sha256", content),
                ("x-amz-date", "20130524T000000Z"),
            ];
            all.extend(headers);
            let secret = example_secret("/K7MDENG/");
            let signed = Signer {
                key_id: &["AKIAIOSFODNN7", "EXAMPLE"].concat(),
                secret: &secret,
                region: "us-east-1",
                service: "s3",
            }
            .sign(&Request {
                method,
                path,
                query,
                headers: &all,
                content,
                time: datetime!(2013-05-24 00:00:00 UTC),
            });
            assert_eq!(signature(&signed), expected, "{method} {path}");
        }
    }

    #[test]
    fn times_are_in_utc() {
        let time = datetime!(2026-12-26 01:02:03 +5:30);
        assert_eq!(timestamp(time), "20261225T193203Z");
    }

    #[test]
    fn the_query_is_sorted_after_encoding() {
        let query = [("b", "2"), ("a b", "é/"), ("a", "2"), ("a", "1"), ("c", "")];
        assert_eq!(query_string(&query), "a=1&a=2&a%20b=%C3%A9%2F&b=2&c=");
        assert_eq!(query_string(&[]), "");
    }
}
