//! A bucket as the place of the copy, tested with a server inside the test program.

use std::path::Path;

use mytopus_core::remote::{Remote, RemoteError};
use mytopus_storage::{Place, check, open};
use zeroize::Zeroizing;

use crate::contract::{self, Race, file, noise};
use crate::http::{Answer, Cut, Server};
use crate::s3_server::{BUCKET, Bucket, Condition, REGION, error, key_id, secret};

/// Codes, spaces and accents in the folder, because the signature depends on every character.
const PREFIX: &str = "Zoë's + files/100%/Mytopus";

fn place(url: &str) -> Place {
    Place::S3 {
        endpoint: url.into(),
        region: REGION.into(),
        bucket: BUCKET.into(),
        prefix: PREFIX.into(),
        access_key_id: key_id(),
        path_style: true,
    }
}

fn open_place(place: &Place, secret: String) -> Box<dyn Remote> {
    open(place, Some(Zeroizing::new(secret)), Path::new("not used")).unwrap()
}

fn start(condition: Condition) -> (Server<Bucket>, Box<dyn Remote>) {
    let server = Server::start(Bucket::new(condition, 1_000));
    let remote = open_place(&place(&server.url()), secret());
    (server, remote)
}

fn follows_the_contract(condition: Condition, race: Race) {
    // Two names per page, so that every list needs several pages.
    let server = Server::start(Bucket::new(condition, 2));
    server
        .site
        .add("Zoë's + files/100%/Mytopus-old/1.age", b"x");
    server.site.add("packs/outside.age", b"x");
    let open = || open_place(&place(&server.url()), secret());
    contract::run(&open, race);
    let untouched = ["Zoë's + files/100%/Mytopus-old/1.age", "packs/outside.age"];
    assert_eq!(server.site.keys(), untouched);
}

#[test]
fn follows_the_contract_with_conditions() {
    follows_the_contract(Condition::Works, Race::TwoComputers);
}

#[test]
fn follows_the_contract_if_conditions_are_refused() {
    follows_the_contract(Condition::Refused, Race::OneProgram);
}

#[test]
fn follows_the_contract_if_conditions_are_ignored() {
    follows_the_contract(Condition::Ignored, Race::OneProgram);
}

#[test]
fn a_bucket_without_a_folder_works_too() {
    let server = Server::start(Bucket::new(Condition::Works, 1_000));
    let place = Place::S3 {
        endpoint: format!("{}/", server.url()),
        region: REGION.into(),
        bucket: BUCKET.into(),
        prefix: String::new(),
        access_key_id: key_id(),
        // This way is taken anyway, because the address is a number.
        path_style: false,
    };
    let remote = open_place(&place, secret());
    check(&*remote).unwrap();
    remote.put_new("packs/1.age", b"x").unwrap();
    assert_eq!(server.site.keys(), ["packs/1.age"]);
    assert_eq!(
        remote.describe(),
        format!("bucket {BUCKET} at 127.0.0.1"),
        "nothing secret, and no empty folder"
    );
}

#[test]
fn foreign_files_are_left_out() {
    let (server, remote) = start(Condition::Works);
    for name in [
        "packs/1.age",
        "packs/1.age ",
        "",
        "packs/",
        "/packs/2.age",
        "../3.age",
        "Photo.jpg",
        "packs/<4>&.age",
    ] {
        server.site.add(&format!("{PREFIX}/{name}"), b"hello");
    }
    assert_eq!(remote.list("").unwrap(), [file("packs/1.age", 5)]);
}

#[test]
fn a_broken_upload_is_repeated() {
    let (server, remote) = start(Condition::Works);
    let data = noise(200_000, 7);
    server.cut("PUT", Cut::Request(100_000));
    server.cut("PUT", Cut::Answer(0));
    // The third try hears that the name is taken: by our own second try.
    remote.put_new("packs/1.age", &data).unwrap();
    server.assert_nothing_planned();
    assert!(remote.get("packs/1.age", 200_000).unwrap() == data);
    assert_eq!(server.site.keys().len(), 1);

    for _ in 0..4 {
        server.cut("PUT", Cut::Request(1_000));
    }
    let error = remote.put_new("packs/2.age", &data).unwrap_err();
    assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
    assert_eq!(server.site.keys().len(), 1);
}

#[test]
fn another_file_is_not_taken_for_ours_after_a_lost_answer() {
    let (server, remote) = start(Condition::Works);
    server
        .site
        .add(&format!("{PREFIX}/packs/1.age"), b"not ours");
    server.plan("GET", error(404, "NoSuchKey"));
    server.cut("PUT", Cut::Request(10));
    let answer = remote.put_new("packs/1.age", b"not o");
    assert!(matches!(answer, Err(RemoteError::AlreadyExists(_))));
    assert_eq!(remote.get("packs/1.age", 100).unwrap(), b"not ours");
    server.assert_nothing_planned();
}

#[test]
fn a_faster_computer_is_noticed_without_conditions() {
    let (server, remote) = start(Condition::Refused);
    // Somebody else uploads the same name right after us, and the later file wins.
    server.plan("GET", error(404, "NoSuchKey"));
    server.plan("GET", Answer::with(200, "not ours, and longer"));
    let answer = remote.put_new("packs/1.age", b"ours");
    assert!(matches!(answer, Err(RemoteError::AlreadyExists(_))));
    server.assert_nothing_planned();
}

#[test]
fn passing_trouble_passes() {
    let (server, remote) = start(Condition::Works);
    server.plan("GET", error(503, "SlowDown"));
    server.plan("PUT", error(409, "ConditionalRequestConflict"));
    server.plan("PUT", error(500, "InternalError"));
    server.plan("PUT", error(400, "RequestTimeout"));
    // A 400 can also mean that conditions are unknown, so the next upload goes without one.
    remote.put_new("packs/1.age", b"x").unwrap();
    server.plan("DELETE", error(503, "SlowDown"));
    remote.delete("packs/1.age").unwrap();
    server.assert_nothing_planned();
}

#[test]
fn downloads_stop_at_the_limit() {
    let (server, remote) = start(Condition::Works);
    let endless = || Answer {
        chunked: true,
        ..Answer::with(200, vec![b'x'; 30_000_000])
    };
    server.plan("GET", endless());
    let start = std::time::Instant::now();
    let answer = remote.get("packs/1.age", 1_000);
    assert!(matches!(answer, Err(RemoteError::TooLarge(_))));
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn refusals_are_explained() {
    let (server, remote) = start(Condition::Works);
    for (answer, words) in [
        (error(403, "InvalidAccessKeyId"), "access key was not"),
        (error(403, "SignatureDoesNotMatch"), "copy both again"),
        (error(403, "AccessDenied"), "not allowed to use the bucket"),
        (Answer::status(403), "not allowed to use the bucket"),
        (error(403, "RequestTimeTooSkewed"), "clock of this computer"),
        (error(404, "NoSuchBucket"), "no bucket called my-bucket"),
        (
            error(301, "PermanentRedirect").header("x-amz-bucket-region", "eu-north-1"),
            "in the region eu-north-1",
        ),
        (
            Answer::with(
                400,
                "<Error><Code>AuthorizationHeaderMalformed</Code><Region>eu-west-1</Region></Error>",
            ),
            "in the region eu-west-1",
        ),
        (
            error(301, "PermanentRedirect").header("x-amz-bucket-region", "<b>evil</b> text"),
            "check the region",
        ),
        (
            Answer::status(307).header("Location", "https://evil.example/"),
            "check the region",
        ),
        (Answer::with(200, "<html>hi</html>"), "does not understand"),
        (Answer::with(418, "teapot"), "did not answer like S3"),
        (error(507, "XMinioStorageFull"), "no space left"),
    ] {
        server.plan("GET", answer);
        let error = remote.list("").unwrap_err().to_string();
        assert!(error.contains(words), "{words}: {error}");
        for hidden in ["text of the server", "evil", &secret(), "Signature="] {
            assert!(!error.contains(hidden), "{error}");
        }
    }
    server.assert_nothing_planned();
    // The same for a file, where a 404 usually only means that the file is missing.
    server.plan("GET", error(404, "NoSuchBucket"));
    let error = remote.get("packs/1.age", 1).unwrap_err();
    assert!(matches!(error, RemoteError::Other(_)), "{error}");
}

#[test]
fn a_wrong_secret_is_noticed() {
    let (server, _) = start(Condition::Works);
    let remote = open_place(&place(&server.url()), "wrong".into());
    let error = check(&*remote).unwrap_err();
    assert!(matches!(error, RemoteError::Denied(_)), "{error}");
}

#[test]
fn hostile_lists_end() {
    let (server, remote) = start(Condition::Works);
    let page =
        |inner: &str| Answer::with(200, format!("<ListBucketResult>{inner}</ListBucketResult>"));
    // More is promised, but there is no way to get it.
    server.plan("GET", page("<IsTruncated>true</IsTruncated>"));
    assert!(remote.list("").is_err());
    // Round and round.
    let same = "<IsTruncated>true</IsTruncated><NextContinuationToken>x</NextContinuationToken>";
    server.plan("GET", page(same));
    server.plan("GET", page(same));
    assert!(remote.list("").is_err());
    // A new page again and again.
    for n in 0..1_001 {
        server.plan("GET", page(&same.replace(">x<", &format!(">{n}<"))));
    }
    let error = remote.list("").unwrap_err().to_string();
    assert!(error.contains("far too many files"), "{error}");
}

#[test]
fn a_broken_page_is_asked_for_again() {
    let server = Server::start(Bucket::new(Condition::Works, 2));
    let remote = open_place(&place(&server.url()), secret());
    for n in 0..5 {
        remote.put_new(&format!("packs/{n}.age"), b"x").unwrap();
    }
    server.cut("GET", Cut::Answer(400));
    server.plan("GET", error(500, "InternalError"));
    assert_eq!(remote.list("").unwrap().len(), 5);
    server.assert_nothing_planned();
}
