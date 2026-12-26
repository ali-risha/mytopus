//! Writes down which libraries are in the app and in the program that agents start. Nearly every
//! licence asks for that, with its text, when somebody gets a copy of a program.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::Deserialize;

const TITLE: &str = "\
Mytopus is built from the work of many people. Thank you!

These are the libraries in it, with their licences. The source code of each one is at
https://crates.io/crates/NAME/VERSION. Mytopus uses all of them as they are.

Where a library lets everybody choose between several licences, Mytopus never takes the GPL.
";
const LINE: &str =
    "================================================================================";

/// The files with licences are called so, with some ending.
const NAMES: [&str; 5] = ["licen", "copying", "copyright", "notice", "unlicense"];
/// Code that a library brings along but that is not used: the app takes the D-Bus of the system.
const NOT_USED: (&str, &str) = ("libdbus-sys", "vendor");
/// This library brings along a part of WebView2, but does not say so.
const HAS_WEBVIEW2: &str = "webview2-com-sys";

/// What `cargo metadata` says about a package and everything that it needs.
#[derive(Deserialize)]
pub struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    authors: Vec<String>,
    /// Empty for the packages of Mytopus itself.
    source: Option<String>,
    manifest_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
}

/// A library, and the licence texts that come with it.
struct Library {
    name: String,
    licence: String,
    authors: Vec<String>,
    texts: Vec<String>,
}

/// The text about everything in these packages. Each comes with what cargo says about it.
pub fn text(packages: &[(&str, Metadata)]) -> Result<String, String> {
    let mut libraries = BTreeMap::new();
    for (package, metadata) in packages {
        for library in used_by(package, metadata)? {
            let key = (library.name.clone(), library.version.clone());
            if library.name == HAS_WEBVIEW2 {
                libraries.insert(("webview2".into(), String::new()), webview2());
            }
            if let Entry::Vacant(place) = libraries.entry(key) {
                place.insert(read(library)?);
            }
        }
    }
    Ok(write(libraries.values()))
}

fn webview2() -> Library {
    Library {
        name: "WebView2 loader by Microsoft".into(),
        licence: "BSD-3-Clause".into(),
        authors: vec!["Microsoft Corporation".into()],
        texts: vec![include_str!("webview2.txt").into()],
    }
}

/// Everything that ends up in the program, without what is only needed to build or to test it.
fn used_by<'a>(package: &str, metadata: &'a Metadata) -> Result<Vec<&'a Package>, String> {
    let nodes: HashMap<_, _> = metadata
        .resolve
        .nodes
        .iter()
        .map(|n| (&n.id, &n.deps))
        .collect();
    let mut own = metadata.packages.iter().filter(|p| p.source.is_none());
    let first = own
        .find(|p| p.name == package)
        .ok_or(format!("There is no {package}."))?;
    let mut found = BTreeSet::from([&first.id]);
    let mut open = vec![&first.id];
    while let Some(id) = open.pop() {
        for dependency in nodes.get(id).into_iter().copied().flatten() {
            let is_part = dependency.dep_kinds.iter().any(|k| k.kind.is_none());
            if is_part && found.insert(&dependency.pkg) {
                open.push(&dependency.pkg);
            }
        }
    }
    let is_library = |p: &&Package| p.source.is_some() && found.contains(&p.id);
    Ok(metadata.packages.iter().filter(is_library).collect())
}

fn read(package: &Package) -> Result<Library, String> {
    let name = format!("{} {}", package.name, package.version);
    let folder = package.manifest_path.parent().unwrap_or(Path::new("."));
    let not_used = (package.name == NOT_USED.0).then(|| folder.join(NOT_USED.1));
    let mut texts = Vec::new();
    find_texts(folder, not_used.as_deref(), &mut texts)
        .map_err(|e| format!("The licence of {name} can't be read: {e}"))?;
    let licence = package
        .license
        .clone()
        .unwrap_or_else(|| "see its text".into());
    Ok(Library {
        name,
        licence,
        authors: package.authors.clone(),
        texts,
    })
}

/// Also looks into the folders, because some libraries bring along the code of others.
fn find_texts(folder: &Path, not_used: Option<&Path>, texts: &mut Vec<String>) -> io::Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let (path, kind) = (entry.path(), entry.file_type()?);
        if kind.is_dir() && not_used != Some(&path) {
            find_texts(&path, not_used, texts)?;
        } else if kind.is_file() && is_licence(&entry.file_name().to_string_lossy()) {
            texts.push(String::from_utf8_lossy(&fs::read(path)?).into_owned());
        }
    }
    Ok(())
}

fn is_licence(file: &str) -> bool {
    let file = file.to_lowercase();
    NAMES.iter().any(|name| file.starts_with(name)) && !file.ends_with(".rs")
}

fn write<'a>(libraries: impl Iterator<Item = &'a Library> + Clone) -> String {
    let mut out = format!("{TITLE}\n");
    // Hundreds of libraries have the same text, so it is there only once.
    let mut texts: BTreeMap<String, (&str, Vec<&str>)> = BTreeMap::new();
    let mut without = Vec::new();
    for library in libraries {
        out += &format!("  {} ({})\n", library.name, library.licence);
        for text in &library.texts {
            let words: Vec<_> = text.split_whitespace().collect();
            let known = texts.entry(words.join(" ")).or_insert((text, Vec::new()));
            if !known.1.contains(&library.name.as_str()) {
                known.1.push(&library.name);
            }
        }
        if library.texts.is_empty() {
            let authors = library.authors.join(", ");
            let by = if authors.is_empty() {
                "the authors named at crates.io"
            } else {
                &authors
            };
            without.push(format!("{} ({}), by {by}", library.name, library.licence));
        }
    }
    for (text, names) in texts.values() {
        out += &format!("\n{LINE}\n{}\n\n", names.join(", "));
        for line in text.trim_matches(['\r', '\n']).lines() {
            out += line.trim_end();
            out.push('\n');
        }
    }
    if !without.is_empty() {
        out += &format!("\n{LINE}\nThese libraries name their licence, but bring no text of it. ");
        out += "The texts of all these licences are above.\n\n";
        out += &without.join("\n");
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(name: &str, texts: &[&str]) -> Library {
        Library {
            name: name.into(),
            licence: "MIT".into(),
            authors: vec!["Somebody".into()],
            texts: texts.iter().map(|t| (*t).to_owned()).collect(),
        }
    }

    #[test]
    fn finds_what_is_in_the_program() {
        let package = |name: &str, source: Option<&str>| {
            serde_json::json!({
                "id": name, "name": name, "version": "1.0.0", "license": "MIT", "authors": [],
                "source": source, "manifest_path": format!("/{name}/Cargo.toml"),
            })
        };
        let needs = |id: &str, what: &[(&str, Option<&str>)]| {
            let deps = what.iter().map(|(pkg, kind)| {
                serde_json::json!({ "pkg": pkg, "dep_kinds": [{ "kind": kind, "target": null }] })
            });
            serde_json::json!({ "id": id, "deps": deps.collect::<Vec<_>>() })
        };
        let metadata = serde_json::from_value(serde_json::json!({
            "packages": [
                package("app", None), package("own", None), package("other-app", None),
                package("a", Some("registry")), package("b", Some("registry")),
                package("for-tests", Some("registry")), package("for-building", Some("registry")),
                package("not-needed", Some("registry")),
            ],
            "resolve": { "nodes": [
                needs("app", &[("own", None), ("for-tests", Some("dev"))]),
                needs("own", &[("a", None), ("for-building", Some("build"))]),
                needs("a", &[("b", None)]),
                // Libraries can need each other in a circle.
                needs("b", &[("a", None)]),
                needs("other-app", &[("not-needed", None)]),
                needs("for-tests", &[("not-needed", None)]),
            ] },
        }))
        .unwrap();
        let names: Vec<_> = used_by("app", &metadata)
            .unwrap()
            .iter()
            .map(|p| p.name.clone())
            .collect();
        assert_eq!(names, ["a", "b"]);
        assert!(
            used_by("a", &metadata).is_err(),
            "it is not a package of Mytopus"
        );
    }

    #[test]
    fn writes_each_text_once() {
        let libraries = [
            library("a 1.0.0", &["Be nice.\r\n  And fair.  \r\n"]),
            library("b 2.0.0", &["\nBe nice. And\nfair.", "Another one."]),
            library("c 3.0.0", &[]),
        ];
        let text = write(libraries.iter());
        assert_eq!(text.matches("Be nice.").count(), 1);
        assert!(
            text.contains("\na 1.0.0, b 2.0.0\n\nBe nice.\n  And fair.\n"),
            "{text}"
        );
        assert!(text.contains("\nb 2.0.0\n\nAnother one.\n"), "{text}");
        assert!(text.contains("  c 3.0.0 (MIT)\n"), "{text}");
        assert!(text.ends_with("\nc 3.0.0 (MIT), by Somebody\n"), "{text}");
    }

    #[test]
    fn knows_the_files_with_licences() {
        for file in [
            "LICENSE",
            "LICENSE-MIT",
            "license.md",
            "LICENCE.txt",
            "COPYING",
            "UNLICENSE",
        ] {
            assert!(is_licence(file), "{file}");
        }
        for file in ["README.md", "copying.rs", "src", "deny.toml"] {
            assert!(!is_licence(file), "{file}");
        }
    }
}
