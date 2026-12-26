//! A web folder as the place of the copy, tested with a server inside the test program.

use std::net::{TcpListener, TcpStream};
use std::path::Path;

use mytopus_core::remote::{Remote, RemoteError};
use mytopus_storage::{Place, check, open};
use zeroize::Zeroizing;

use crate::contract::{self, Race, file, noise};
use crate::dav_server::{Dav, Moves, NEXTCLOUD, Style, USER, password};
use crate::http::{Answer, Cut, Server};

const OLD_UPLOAD: &str = ".mytopus-00112233445566778899aabbccddeeff.tmp";
const NEW_UPLOAD: &str = ".mytopus-ffeeddccbbaa99887766554433221100.tmp";

fn open_at(url: &str, password: &str) -> Box<dyn Remote> {
    let place = Place::WebDav {
        url: url.into(),
        user: USER.into(),
        allow_http: true,
    };
    let secret = Some(Zeroizing::new(password.to_string()));
    open(&place, secret, Path::new("not used")).unwrap()
}

fn start(style: Style) -> (Server<Dav>, Box<dyn Remote>) {
    let server = Server::start(Dav::new(style));
    let remote = open_at(&format!("{}{}", server.url(), style.folder), &password());
    (server, remote)
}

fn follows_the_contract(style: Style) {
    let server = Server::start(Dav::new(style));
    let url = format!("{}{}/", server.url(), style.folder);
    contract::run(&|| open_at(&url, &password()), Race::TwoComputers);
    assert_eq!(server.site.files(), [""; 0], "nothing may stay behind");
    let uploads_to_real_names = server
        .asked_briefly()
        .iter()
        .filter(|ask| ask.starts_with("PUT ") && !ask.contains("/.mytopus-"))
        .count();
    let has_moves = style.moves != Moves::Unknown;
    assert_eq!(uploads_to_real_names == 0, has_moves);
}

#[test]
fn follows_the_contract_like_nextcloud() {
    follows_the_contract(NEXTCLOUD);
}

#[test]
fn follows_the_contract_like_apache() {
    follows_the_contract(Style {
        folder: "/dav/100% Zoë & Söhne <1>",
        listed_as: "/dav/100% Zoë & Söhne <1>",
        prefix: "D:",
        no_folder: 409,
        ..NEXTCLOUD
    });
}

#[test]
fn follows_the_contract_with_whole_addresses() {
    follows_the_contract(Style {
        folder: "/Mytopus",
        listed_as: "/Mytopus",
        prefix: "",
        whole_addresses: true,
        ..NEXTCLOUD
    });
}

#[test]
fn follows_the_contract_like_old_network_drives() {
    // They write names as they are, without any codes.
    follows_the_contract(Style {
        folder: "/home/ملفاتي/المخ",
        listed_as: "/home/ملفاتي/المخ",
        prefix: "lp1:",
        encoded: false,
        no_folder: 409,
        ..NEXTCLOUD
    });
}

#[test]
fn follows_the_contract_behind_another_server() {
    follows_the_contract(Style {
        folder: "/dav/brain",
        listed_as: "/srv/internal/7/brain",
        moves: Moves::OnlyWithPath,
        ..NEXTCLOUD
    });
}

#[test]
fn follows_the_contract_without_renaming() {
    follows_the_contract(Style {
        moves: Moves::Unknown,
        keeps_half: true,
        ..NEXTCLOUD
    });
}

#[test]
fn a_broken_upload_is_repeated() {
    for keeps_half in [false, true] {
        let (server, remote) = start(Style {
            keeps_half,
            ..NEXTCLOUD
        });
        let data = noise(200_000, 7);
        server.cut("PUT", Cut::Request(100_000));
        server.cut("PUT", Cut::Answer(0));
        remote.put_new("packs/1.age", &data).unwrap();
        server.assert_nothing_planned();
        assert!(remote.get("packs/1.age", 200_000).unwrap() == data);
        assert_eq!(remote.list("").unwrap(), [file("packs/1.age", 200_000)]);
        // A server that keeps halves may store one after we have tried to remove it.
        if !keeps_half {
            assert_eq!(server.site.files(), ["packs/1.age"]);
        }
    }
}

#[test]
fn a_broken_list_is_never_taken_for_the_whole_list() {
    let (server, remote) = start(NEXTCLOUD);
    for name in ["1.age", "2.age", "3.age"] {
        remote.put_new(name, b"x").unwrap();
    }
    for limit in [0, 100, 500, 1_000] {
        server.cut("PROPFIND", Cut::Answer(limit));
        assert_eq!(remote.list("").unwrap().len(), 3);
    }
    server.assert_nothing_planned();
}

#[test]
fn an_upload_that_never_works_is_an_error() {
    let (server, remote) = start(NEXTCLOUD);
    for _ in 0..4 {
        server.cut("PUT", Cut::Request(1_000));
    }
    let error = remote.put_new("packs/1.age", &noise(5_000, 1)).unwrap_err();
    assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
    assert!(error.to_string().contains("broke off"), "{error}");
    assert_eq!(server.site.files(), [""; 0]);
    server.assert_nothing_planned();
}

#[test]
fn a_lost_answer_to_the_last_step_is_no_error() {
    for cut in [Cut::Request(10), Cut::Answer(0), Cut::Answer(5)] {
        let (server, remote) = start(NEXTCLOUD);
        server.cut("MOVE", cut);
        remote.put_new("packs/1.age", b"hello").unwrap();
        assert_eq!(remote.get("packs/1.age", 5).unwrap(), b"hello");
        assert_eq!(server.site.files(), ["packs/1.age"]);
        server.assert_nothing_planned();
    }
}

#[test]
fn another_file_is_not_taken_for_ours_after_a_lost_answer() {
    for moves in [Moves::Work, Moves::Unknown] {
        let (server, remote) = start(Style { moves, ..NEXTCLOUD });
        // The name looks free at first. Then the wire breaks, and it is not free any more.
        server.site.add("packs/1.age", b"not ours", 0);
        server.plan("PROPFIND", Answer::status(404));
        server.cut("MOVE", Cut::Request(10));
        let answer = remote.put_new("packs/1.age", b"not o");
        assert!(matches!(answer, Err(RemoteError::AlreadyExists(_))));
        assert_eq!(remote.get("packs/1.age", 100).unwrap(), b"not ours");
        assert_eq!(server.site.files(), ["packs/1.age"]);
        server.assert_nothing_planned();
    }
}

#[test]
fn without_renaming_half_files_are_removed() {
    let style = Style {
        moves: Moves::Unknown,
        keeps_half: true,
        ..NEXTCLOUD
    };
    let data = noise(200_000, 7);
    // Upload directly to the real name. The first upload always goes to a temporary name.
    let directly = "PUT /remote.php/dav/files/anna%40example.org/Mein%20Gehirn/packs/1.age";

    let (server, remote) = start(style);
    server.cut(directly, Cut::Request(100_000));
    server.cut(directly, Cut::Request(150_000));
    server.cut(directly, Cut::Answer(0));
    remote.put_new("packs/1.age", &data).unwrap();
    server.assert_nothing_planned();
    assert!(remote.get("packs/1.age", 200_000).unwrap() == data);
    assert_eq!(server.site.files(), ["packs/1.age"]);

    // It never works, and the first half has already arrived.
    let (server, remote) = start(style);
    server.site.add("packs/1.age", &data[..1_000], 0);
    server.plan("PROPFIND", Answer::status(404));
    for _ in 0..4 {
        server.plan(directly, Answer::status(500));
    }
    let error = remote.put_new("packs/1.age", &data).unwrap_err();
    assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
    server.assert_nothing_planned();
    assert_eq!(server.site.files(), [""; 0]);
}

#[test]
fn a_broken_download_is_never_taken_for_the_whole_file() {
    let (server, remote) = start(NEXTCLOUD);
    let data = noise(100_000, 3);
    remote.put_new("packs/1.age", &data).unwrap();
    server.cut("GET", Cut::Answer(50_000));
    assert!(remote.get("packs/1.age", 100_000).unwrap() == data);
    for _ in 0..4 {
        server.cut("GET", Cut::Answer(50_000));
    }
    let error = remote.get("packs/1.age", 100_000).unwrap_err();
    assert!(matches!(error, RemoteError::Unreachable(_)), "{error}");
    server.assert_nothing_planned();
}

#[test]
fn downloads_stop_at_the_limit() {
    let (server, remote) = start(NEXTCLOUD);
    // The length is not told before, or is a lie in the good direction.
    server.plan(
        "GET",
        Answer {
            chunked: true,
            ..Answer::with(200, vec![b'x'; 30_000_000])
        },
    );
    let start = std::time::Instant::now();
    let answer = remote.get("packs/1.age", 1_000);
    assert!(matches!(answer, Err(RemoteError::TooLarge(_))));
    assert!(start.elapsed().as_secs() < 5);
    // Without a length, exactly the limit is still fine.
    server.plan(
        "GET",
        Answer {
            chunked: true,
            ..Answer::with(200, vec![b'x'; 1_000])
        },
    );
    assert_eq!(remote.get("packs/1.age", 1_000).unwrap().len(), 1_000);
}

#[test]
fn passing_trouble_passes() {
    let (server, remote) = start(NEXTCLOUD);
    server.plan("PROPFIND", Answer::status(503));
    server.plan("PUT", Answer::status(423));
    server.plan("PUT", Answer::status(500));
    server.plan("MOVE", Answer::status(504));
    remote.put_new("packs/1.age", b"x").unwrap();
    server.plan("GET", Answer::status(429));
    assert_eq!(remote.get("packs/1.age", 1).unwrap(), b"x");
    server.plan("DELETE", Answer::status(502));
    remote.delete("packs/1.age").unwrap();
    server.assert_nothing_planned();
    assert_eq!(server.site.files(), [""; 0]);
}

#[test]
fn a_folder_that_disappears_is_made_again() {
    let (server, remote) = start(NEXTCLOUD);
    remote.put_new("packs/1.age", b"x").unwrap();
    server.site.start_again();
    assert_eq!(remote.list("").unwrap(), []);
    remote.put_new("packs/2.age", b"y").unwrap();
    assert_eq!(server.site.files(), ["packs/2.age"]);
}

#[test]
fn a_wrong_login_is_explained() {
    let server = Server::start(Dav::new(NEXTCLOUD));
    let url = format!("{}{}", server.url(), NEXTCLOUD.folder);
    let remote = open_at(&url, "wrong secret");
    for answer in [
        check(&*remote),
        remote.list("").map(|_| ()),
        remote.get("a", 1).map(|_| ()),
        remote.put_new("a", b""),
        remote.delete("a"),
    ] {
        let error = answer.unwrap_err();
        assert!(matches!(error, RemoteError::Denied(_)), "{error}");
        let error = error.to_string();
        assert!(error.contains("password was not accepted"), "{error}");
        assert!(!error.contains("wrong secret") && !error.contains("Basic"));
    }

    let place = Place::WebDav {
        url,
        user: String::new(),
        allow_http: true,
    };
    let nobody = open(&place, None, Path::new("not used")).unwrap();
    let error = nobody.list("").unwrap_err().to_string();
    assert!(
        error.contains("asks for a user name and a password"),
        "{error}"
    );
}

#[test]
fn the_login_never_goes_to_another_server() {
    let (server, remote) = start(NEXTCLOUD);
    let other = Server::start(Dav::new(NEXTCLOUD));
    for status in [301, 302, 303, 307, 308] {
        for method in ["PROPFIND", "GET"] {
            let there = format!("{}/dav/?token=hidden", other.url());
            server.plan(method, Answer::status(status).header("Location", &there));
            let error = match method {
                "GET" => remote.get("mytopus.json", 100).unwrap_err(),
                _ => remote.list("").unwrap_err(),
            };
            assert!(!error.to_string().contains(&password()));
            assert!(!error.to_string().contains("hidden"));
            if status != 303 {
                assert!(error.to_string().contains(&other.url()), "{error}");
            }
        }
    }
    server.assert_nothing_planned();
    assert_eq!(other.asked_briefly(), [""; 0], "nobody may ask over there");
}

#[test]
fn a_new_path_on_the_same_server_is_fine() {
    let (server, remote) = start(NEXTCLOUD);
    remote.put_new("packs/1.age", b"x").unwrap();
    let path = format!("{}/packs/1.age", NEXTCLOUD.folder).replace(' ', "%20");
    for location in [path.clone(), format!("{}{path}", server.url())] {
        server.plan("GET", Answer::status(302).header("Location", &location));
        assert_eq!(remote.get("moved.age", 1).unwrap(), b"x");
    }
    // Round and round.
    for _ in 0..4 {
        server.plan("GET", Answer::status(302).header("Location", "/again"));
    }
    let error = remote.get("packs/1.age", 1).unwrap_err().to_string();
    assert!(error.contains("from one address to the next"), "{error}");
}

#[test]
fn left_over_uploads_are_cleaned_up_later() {
    let (server, remote) = start(NEXTCLOUD);
    let old = |name: &str| format!("packs/{name}");
    server.site.add(&old(OLD_UPLOAD), b"half", 2);
    server.site.add(&old(NEW_UPLOAD), b"half", 0);
    server.site.add("packs/letter.tmp", b"not ours", 400);
    server
        .site
        .add("packs/.mytopus-letter.tmp", b"not ours", 400);
    server.site.add("packs/1.age", b"old but fine", 400);
    let listed = remote.list("").unwrap();
    assert_eq!(
        listed,
        [file("packs/1.age", 12), file("packs/letter.tmp", 8)]
    );
    assert_eq!(
        server.site.files(),
        [
            "packs/.mytopus-ffeeddccbbaa99887766554433221100.tmp",
            "packs/.mytopus-letter.tmp",
            "packs/1.age",
            "packs/letter.tmp"
        ]
    );
}

#[test]
fn a_folder_is_never_deleted() {
    let (server, remote) = start(NEXTCLOUD);
    remote.put_new("packs/1.age", b"x").unwrap();
    assert!(remote.delete("packs").is_err());
    assert_eq!(server.site.files(), ["packs/1.age"]);
}

#[test]
fn hostile_lists_do_no_harm() {
    let (server, remote) = start(NEXTCLOUD);
    let list = |inner: &str| {
        let folder = format!(
            "<D:response><D:href>{}/</D:href><D:propstat><D:prop><D:resourcetype>\
             <D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status>\
             </D:propstat></D:response>",
            NEXTCLOUD.folder
        );
        format!("<D:multistatus xmlns:D=\"DAV:\">{folder}{inner}</D:multistatus>")
    };
    let entry = |href: &str, size: &str| {
        format!(
            "<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:getcontentlength>{size}\
             </D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>\
             </D:response>"
        )
    };
    let inside = |name: &str| format!("{}/{name}", NEXTCLOUD.folder);
    // Only good names inside our folder count, each only once.
    let names = [
        "/etc/passwd".to_string(),
        "http://evil.example/x.age".into(),
        "../../x.age".into(),
        inside("../../x.age"),
        inside("%2e%2e%2f%2e%2e%2fx.age"),
        inside("packs%2fx.age"),
        inside("..%5cx.age"),
        inside("%00.age"),
        inside("line%0abreak"),
        inside("%ff%fe"),
        inside(".hidden"),
        inside("C:x"),
        inside("Upper.age"),
        inside("\u{202e}txt.exe"),
        inside("&lt;script&gt;"),
        inside(&"n".repeat(500)),
        inside("good.age"),
        inside("good.age"),
        inside("huge.age"),
        "%".into(),
        String::new(),
    ];
    let entries: String = names
        .iter()
        .map(|name| {
            let size = if name.ends_with("huge.age") {
                "18446744073709551615"
            } else {
                "5"
            };
            entry(name, size)
        })
        .collect();
    server.plan("PROPFIND", Answer::with(207, list(&entries)));
    let files = remote.list("").unwrap();
    let found: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(found, ["good.age", "huge.age"]);
    assert!(files[1].size < u64::MAX);

    // Folders that lie about where they are, or have no end.
    let folder = entry(&inside("a/"), "").replace(
        "<D:prop>",
        "<D:prop><D:resourcetype><D:collection/></D:resourcetype>",
    );
    server.plan("PROPFIND", Answer::with(207, list(&folder)));
    server.plan("PROPFIND", Answer::with(207, list(&folder)));
    assert!(remote.list("").unwrap().is_empty());

    // Not a list at all, or not one of our folder.
    let bomb = "<!DOCTYPE a [<!ENTITY b \"bbbb\">]>".to_string() + &list("&b;");
    let deep = "<D:x xmlns:D=\"DAV:\">".repeat(10_000);
    for body in [
        String::new(),
        "<html><body>Welcome!<br></body></html>".into(),
        bomb,
        deep,
        "<D:multistatus xmlns:D=\"DAV:\"/>".into(),
        format!(
            "<D:multistatus xmlns:D=\"DAV:\">{}</D:multistatus>",
            entry("/somewhere/else.age", "5")
        ),
    ] {
        server.plan("PROPFIND", Answer::with(207, body.as_bytes()));
        let error = remote.list("").unwrap_err().to_string();
        assert!(error.contains("does not understand"), "{error}");
    }
    server.assert_nothing_planned();
}

#[test]
fn a_web_page_is_not_a_web_folder() {
    let (server, remote) = start(NEXTCLOUD);
    for status in [200, 400, 405, 501, 303, 418] {
        server.plan("PROPFIND", Answer::with(status, "<html>hello</html>"));
        let error = remote.list("").unwrap_err().to_string();
        assert!(
            error.contains("does not offer a web folder"),
            "{status}: {error}"
        );
    }
    for (status, words) in [
        (403, "does not allow you"),
        (413, "files of this size"),
        (507, "no space left"),
    ] {
        server.plan("PUT", Answer::status(status));
        let error = remote.put_new("a.age", b"x").unwrap_err().to_string();
        assert!(error.contains(words), "{status}: {error}");
    }
    server.assert_nothing_planned();
}

#[test]
fn nobody_there() {
    // Nobody listens at the own port of a client, and no other test can take it.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let port = client.local_addr().unwrap().port();
    let remote = open_at(&format!("http://127.0.0.1:{port}/x"), &password());
    let error = check(&*remote).unwrap_err().to_string();
    assert!(error.contains("nothing answers"), "{error}");
}

#[test]
fn only_harmless_things_are_shown() {
    let (_server, remote) = start(NEXTCLOUD);
    let shown = remote.describe();
    assert!(shown.starts_with("web folder http://127.0.0.1:"), "{shown}");
    assert!(shown.ends_with("/Mein Gehirn"), "{shown}");
    assert!(!shown.contains(&password()));

    // A password in the address is refused before it can be saved anywhere.
    let place = Place::WebDav {
        url: "https://anna:geheim@cloud.example.org/dav".into(),
        user: String::new(),
        allow_http: false,
    };
    let error = open(&place, None, Path::new("x")).err().unwrap();
    assert!(!error.to_string().contains("geheim"), "{error}");
    // Without permission there is no unencrypted connection.
    let place = Place::WebDav {
        url: "http://127.0.0.1/dav".into(),
        user: String::new(),
        allow_http: false,
    };
    let error = open(&place, None, Path::new("x")).err().unwrap();
    assert!(error.to_string().contains("not be encrypted"), "{error}");
}
