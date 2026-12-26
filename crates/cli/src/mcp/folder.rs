//! The folder an agent works in, in all the ways in which agents write it down.

use std::path::PathBuf;

/// Understands a normal path and an address such as `file:///C:/My%20Work`. `None` if it is not
/// the full path of a folder on this computer or in its network.
pub fn read(text: &str) -> Option<PathBuf> {
    full_path(text, cfg!(windows)).map(PathBuf::from)
}

fn full_path(text: &str, is_windows: bool) -> Option<String> {
    let is_address = text
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("file:"));
    let path = if is_address {
        local_part(&text[5..], is_windows)?
    } else {
        text.to_owned()
    };
    if path.contains('\0') {
        return None;
    }
    if !is_windows {
        return path.starts_with('/').then_some(path);
    }
    // Some agents write `/c:/Users/…`, which is how it looks inside of an address.
    let path = match path.strip_prefix('/') {
        Some(rest) if starts_with_drive(rest) => rest,
        _ => &path,
    };
    let path = path.replace('/', "\\");
    (starts_with_drive(&path) || path.starts_with("\\\\")).then_some(path)
}

/// What comes after `file:`, as a path. The signs `?` and `#` belong to the name of the folder,
/// because some agents just put `file://` before a path.
fn local_part(rest: &str, is_windows: bool) -> Option<String> {
    let Some(rest) = rest.strip_prefix("//") else {
        return decode(rest);
    };
    let rest = decode(rest)?;
    if rest.starts_with('/') || (is_windows && starts_with_drive(&rest)) {
        return Some(rest);
    }
    let (computer, path) = rest.split_once('/')?;
    if computer.eq_ignore_ascii_case("localhost") {
        Some(format!("/{path}"))
    } else {
        // A folder in the network. Only Windows has paths for them.
        is_windows.then(|| format!("//{computer}/{path}"))
    }
}

/// `C:\` or `C:/`.
fn starts_with_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

/// Replaces codes such as `%20`. A `%` that does not begin a code stays.
pub fn decode(text: &str) -> Option<String> {
    let digit = |byte: Option<&u8>| char::from(*byte?).to_digit(16);
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let code = match (byte, digit(bytes.get(at + 1)), digit(bytes.get(at + 2))) {
            (b'%', Some(high), Some(low)) => u8::try_from(high * 16 + low).ok(),
            _ => None,
        };
        out.push(code.unwrap_or(byte));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_windows() {
        for (text, expected) in [
            ("file:///C:/a%20b", r"C:\a b"),
            ("file:///c%3A/Users/Zo%C3%AB/%E6%96%87", r"c:\Users\Zoë\文"),
            ("FILE:///C:/", r"C:\"),
            ("file:/C:/x", r"C:\x"),
            ("file://localhost/C:/x", r"C:\x"),
            ("file://server/share/x%20y", r"\\server\share\x y"),
            (
                "file://wsl.localhost/Ubuntu/home",
                r"\\wsl.localhost\Ubuntu\home",
            ),
            // Not correct, but it happens.
            ("file://C:/x", r"C:\x"),
            (r"file://C:\My Work\C#", r"C:\My Work\C#"),
            ("file:///C:/100% mine", r"C:\100% mine"),
            (r"C:\a%20b", r"C:\a%20b"),
            ("C:/x", r"C:\x"),
            ("/c:/Users/x", r"c:\Users\x"),
            (r"\\server\share", r"\\server\share"),
        ] {
            assert_eq!(full_path(text, true).as_deref(), Some(expected), "{text}");
        }
        for text in [
            "",
            "x",
            r"..\x",
            "C:",
            "C:x",
            r"\x",
            "/home/me",
            "file:",
            "file://",
            "file:///",
            "file:///home/me",
            "file:///C:/a%00b",
            "file:///C:/%ff",
            "https://example.com/C:/x",
        ] {
            assert_eq!(full_path(text, true), None, "{text}");
        }
    }

    #[test]
    fn on_other_systems() {
        for (text, expected) in [
            ("file:///home/me/a%20b", "/home/me/a b"),
            ("file:///home/%D7%A9%D7%9C%D7%95%D7%9D", "/home/שלום"),
            ("file:///", "/"),
            ("file:/x", "/x"),
            ("file://localhost/x", "/x"),
            ("file:///x/a#b?c", "/x/a#b?c"),
            ("/home/me/a%20b", "/home/me/a%20b"),
            (r"/a\b", r"/a\b"),
        ] {
            assert_eq!(full_path(text, false).as_deref(), Some(expected), "{text}");
        }
        for text in [
            "",
            "x",
            "~/x",
            r"C:\x",
            "file:x",
            "file://server/x",
            "file:///a%00b",
            "file:///%ff",
        ] {
            assert_eq!(full_path(text, false), None, "{text}");
        }
    }

    #[test]
    fn it_is_a_full_path_here() {
        let here = if cfg!(windows) {
            "file:///C:/x"
        } else {
            "file:///x"
        };
        assert!(read(here).unwrap().is_absolute());
        assert_eq!(read("x"), None);
        // Letters of several bytes at the beginning must not be cut in the middle.
        assert_eq!(read("fil€:///x"), None);
    }
}
