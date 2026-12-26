//! Nobody has to see in a finished program in which folder of whose computer it was built.
//!
//! For code in Rust, Cargo leaves that out (`trim-paths`). Libraries in C are different: wherever
//! their code says `__FILE__`, the compiler writes down the whole name of the file, and with it the
//! name of the person whose home folder it is in. So the compilers are told to leave out the
//! beginning. Because there are many compilers, the finished programs are looked at, too.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf, absolute};
#[cfg(windows)]
use std::process::Command;

/// Here, Cargo keeps the code of all libraries, below the home folder. This finds a home folder
/// whose name is written in letters that nobody would look for. The second one is a short name.
const LIBRARIES: [&str; 2] = ["/.cargo/registry/", "/cargo~1/registry/"];

/// The folders that a build uses, the inner ones first. Compilers take the first one that fits.
/// A folder that also has a short name is there twice.
pub fn folders(code: &Path, target_dir: &Path) -> Vec<PathBuf> {
    let home = env::home_dir();
    let cargo = env::var_os("CARGO_HOME").map(PathBuf::from);
    let cargo = cargo.or_else(|| Some(home.as_ref()?.join(".cargo")));
    let all = [
        cargo,
        Some(target_dir.to_owned()),
        Some(code.to_owned()),
        home,
    ];
    let all = all.into_iter().flatten();
    all.map(|folder| absolute(&folder).unwrap_or(folder))
        .flat_map(|folder| [short_name(&folder), Some(folder)])
        .flatten()
        .filter(|folder| !names(folder).is_empty())
        .collect()
}

/// What old programs call a folder, for example `C:\Users\JOHNSM~1`. Some libraries are built from
/// there, because old programs can't read long names.
#[cfg(windows)]
fn short_name(folder: &Path) -> Option<PathBuf> {
    // The folder itself is not in the line, so nothing in its name can be mistaken for a command.
    let line = ["/d", "/u", "/c", "for %I in (.) do @echo %~fsI"];
    let said = Command::new("cmd").args(line).current_dir(folder).output();
    let said = said.ok()?.stdout;
    let letters = said.as_chunks::<2>().0.iter();
    let letters: Vec<u16> = letters.map(|two| u16::from_le_bytes(*two)).collect();
    let short = PathBuf::from(String::from_utf16(&letters).ok()?.trim());
    (short != folder && short.is_dir()).then_some(short)
}

#[cfg(not(windows))]
fn short_name(_: &Path) -> Option<PathBuf> {
    None
}

/// Settings for Cargo, with which the compilers for C leave out these folders.
///
/// They have to count more than what is already in the environment. That can be the last settings:
/// Cargo hands them on to this program, and this program to the Cargo that it starts.
pub fn settings(folders: &[PathBuf], targets: &[&str]) -> Result<String, String> {
    let mut lines = vec![
        "# Made by `cargo xtask prepare`. It names folders of this computer: never put it into Git."
            .to_owned(),
        "[env]".to_owned(),
        // Names of folders may contain spaces.
        "CC_SHELL_ESCAPED_FLAGS = { value = \"1\", force = true }".to_owned(),
    ];
    for target in targets {
        let flags: Vec<String> = folders.iter().map(|f| leave_out(target, f)).collect();
        // What JSON calls a text is also one in these settings.
        let flags = serde_json::to_string(&flags.join(" ")).map_err(|e| e.to_string())?;
        let target = target.replace('-', "_");
        for language in ["CFLAGS", "CXXFLAGS"] {
            lines.push(format!(
                "{language}_{target} = {{ value = {flags}, force = true }}"
            ));
        }
    }
    Ok(lines.join("\n") + "\n")
}

/// The option of the compiler for one folder, in quotes like in a shell.
fn leave_out(target: &str, folder: &Path) -> String {
    let folder = folder.display();
    let option = if target.ends_with("-msvc") {
        format!("/d1trimfile:{folder}\\")
    } else {
        format!("-ffile-prefix-map={folder}/=")
    };
    format!("'{}'", option.replace('\'', r"'\''"))
}

/// Fails if one of the files says in which of the folders it was built.
pub fn none_in(files: &[PathBuf], folders: &[PathBuf]) -> Result<(), String> {
    for file in files {
        let content = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        if let Some(folder) = trace(&content, folders) {
            return Err(format!(
                "{} contains the name of a folder of this computer ({folder}), so everybody could see who built it. \
                 Don't give it to anybody. If you have set CFLAGS yourself, try it without them.",
                file.display()
            ));
        }
    }
    Ok(())
}

/// The first of the folders that the content of a file names.
fn trace(content: &[u8], folders: &[PathBuf]) -> Option<String> {
    let content = plain(content);
    let has = |wanted: &[u8]| {
        let wanted = plain(wanted);
        content.windows(wanted.len()).any(|part| part == wanted)
    };
    if let Some(place) = LIBRARIES.iter().find(|place| has(place.as_bytes())) {
        return Some((*place).to_owned());
    }
    folders.iter().find_map(|folder| {
        let name = format!("/{}/", names(folder).join("/"));
        // Some compilers write one byte for each letter, like old programs for Western Europe do.
        let western: Option<Vec<u8>> = name.chars().map(|c| u8::try_from(c).ok()).collect();
        let found = has(name.as_bytes()) || western.is_some_and(|name| has(&name));
        found.then(|| folder.display().to_string())
    })
}

/// The names in a path, without its beginning. That is different in many places, for example `\\?\C:\`.
fn names(folder: &Path) -> Vec<String> {
    let parts = folder.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    });
    parts.collect()
}

/// There are many ways to write the same path: with `/`, `\` or `\\`, with small and capital
/// letters, and with two bytes for each letter, of which one is zero. Here, they are all equal.
fn plain(bytes: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(bytes.len());
    for byte in bytes {
        match byte {
            0 => {}
            b'/' | b'\\' => {
                if all.last() != Some(&b'/') {
                    all.push(b'/');
                }
            }
            other => all.push(other.to_ascii_lowercase()),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn a_folder_is_found_in_every_way_to_write_it() {
        let folders = [PathBuf::from("/home/Mia Müller")];
        let file = "/home/Mia Müller/code/a.c";
        let one_byte: Vec<u8> = file.chars().map(|c| u8::try_from(c).unwrap()).collect();
        let ways = [
            file.as_bytes().to_vec(),
            file.replace('/', "\\").into_bytes(),
            file.replace('/', "\\\\").into_bytes(),
            file.replace("/home", "D:/HOME").into_bytes(),
            wide(file),
            one_byte,
        ];
        for way in ways {
            let program = [b"MZ\0\x01 begin ", &way[..], b"\0 end"].concat();
            let found = trace(&program, &folders);
            assert_eq!(found.as_deref(), Some("/home/Mia Müller"), "{way:?}");
        }
    }

    #[test]
    fn a_home_folder_in_foreign_letters_is_found_by_what_is_in_it() {
        let unreadable = b"C:\\Users\\\xcc\xe8\xff\\.cargo\\registry\\src\\crypto\\a.c";
        assert!(trace(unreadable, &[]).is_some());
        let short = b"C:\\Users\\\xcc\xe8\xff~1\\CARGO~1\\registry\\src\\INDEXC~1.IO-\\a.c";
        assert!(trace(short, &[]).is_some());
    }

    #[test]
    fn a_short_name_leads_to_the_same_folder() {
        let folder = env::temp_dir().join(format!("mytopus & xtask {}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let all = folders(&folder, &folder);
        // Not every disk has short names.
        let short = short_name(&folder);
        let real = |folder: &Path| fs::canonicalize(folder).unwrap();
        let same = short
            .as_ref()
            .is_none_or(|short| real(short) == real(&folder));
        fs::remove_dir_all(&folder).unwrap();
        assert!(same, "{short:?}");
        assert!(short.is_none_or(|short| all.contains(&short)));
        assert_eq!(short_name(&folder), None);
    }

    #[test]
    fn other_texts_are_fine() {
        let folders = [PathBuf::from("/home/mia"), PathBuf::from("/root")];
        for text in [
            "/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/a/src/lib.rs",
            "registry\\src\\index.crates.io-1949cf8c6b5b557f\\a\\b.c",
            "/home/miasma/a.c",
            "/rootfs/home",
            "",
        ] {
            assert_eq!(trace(text.as_bytes(), &folders), None, "{text}");
        }
    }

    #[test]
    fn a_file_with_a_trace_is_refused_by_name() {
        let folder = env::temp_dir().join(format!("mytopus-xtask-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (clean, bad) = (folder.join("clean.exe"), folder.join("bad.exe"));
        fs::write(&clean, "nothing").unwrap();
        fs::write(&bad, wide(&format!("{}/a.c", folder.display()))).unwrap();
        let folders = [folder.clone()];
        assert_eq!(none_in(std::slice::from_ref(&clean), &folders), Ok(()));
        let refused = none_in(&[clean, bad], &folders).unwrap_err();
        let missing = none_in(&[folder.join("nowhere")], &folders);
        fs::remove_dir_all(&folder).unwrap();
        assert!(refused.contains("bad.exe"), "{refused}");
        assert!(missing.is_err());
    }

    #[test]
    fn every_compiler_gets_its_own_option() {
        let folders = [PathBuf::from("/home/Mia O'Neil/.cargo"), "/code".into()];
        let text = settings(&folders, &["x86_64-unknown-linux-gnu"]).unwrap();
        let flags =
            r"'-ffile-prefix-map=/home/Mia O'\\''Neil/.cargo/=' '-ffile-prefix-map=/code/='";
        assert!(
            text.contains(&format!(
                "\nCFLAGS_x86_64_unknown_linux_gnu = {{ value = \"{flags}\", force = true }}\n"
            )),
            "{text}"
        );
        let text = settings(&["C:\\a b".into()], &["x86_64-pc-windows-msvc"]).unwrap();
        let line =
            r#"CXXFLAGS_x86_64_pc_windows_msvc = { value = "'/d1trimfile:C:\\a b\\'", force"#;
        assert!(text.contains(line), "{text}");
    }

    #[test]
    fn the_folders_of_a_build_begin_with_the_inner_ones() {
        let home = env::home_dir().unwrap();
        let all = folders(&home.join("code"), &home.join("code").join("target"));
        assert_eq!(all.last(), Some(&home));
        assert!(all.contains(&home.join("code").join("target")));
        let least = folders(Path::new("/"), Path::new("/"));
        assert!(least.iter().all(|folder| !names(folder).is_empty()));
    }
}
