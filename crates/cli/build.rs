//! Puts the files of the screens (`ui/app`) into the program.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn collect(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let pages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/app");
    println!("cargo::rerun-if-changed={}", pages.display());
    let mut files = Vec::new();
    collect(&pages, &mut files)?;
    files.sort();
    let mut table = String::from("&[\n");
    for file in &files {
        let name = file.strip_prefix(&pages).expect("it is in this folder");
        let name = name.to_str().expect("our file names are simple");
        let address = format!("/{}", name.replace('\\', "/"));
        let _ = writeln!(table, "    ({address:?}, include_bytes!({file:?})),");
    }
    table.push(']');
    let out = env::var_os("OUT_DIR").expect("Cargo sets this");
    fs::write(Path::new(&out).join("pages.rs"), table)
}
