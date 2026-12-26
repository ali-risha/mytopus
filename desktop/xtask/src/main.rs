//! `cargo xtask prepare` makes what is installed together with the app, and puts it into `binaries`:
//! the `mytopus` program that agents start, and the list of all libraries with their licences.
//!
//! `cargo tauri build` does this by itself. It is only needed before the first `cargo run`,
//! `cargo test` or `cargo clippy`.

mod notices;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "cargo xtask prepare [--target <target>]";
/// What Tauri calls an app that runs on both kinds of Mac.
const BOTH_MACS: &str = "universal-apple-darwin";
const MACS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
/// Nobody has to know in which folder of whose computer the program was built.
const NO_PATHS: &str = "profile.release.trim-paths='all'";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["prepare"] => prepare(None),
        ["prepare", "--target", target] => prepare(Some(target)),
        _ => Err(format!("Usage: {USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn prepare(target: Option<&str>) -> Result<(), String> {
    same_version()?;
    let target = match (target, env::var("TAURI_ENV_TARGET_TRIPLE")) {
        (Some(named), _) => named.to_owned(),
        (None, Ok(from_tauri)) => from_tauri,
        (None, Err(_)) => this_computer()?,
    };
    if target != BOTH_MACS {
        write_notices(&[&target])?;
        return build(&target).map(|_| ());
    }
    write_notices(&MACS)?;
    let built = MACS
        .iter()
        .map(|mac| build(mac))
        .collect::<Result<Vec<_>, _>>()?;
    let both = place(BOTH_MACS);
    run(Command::new("lipo")
        .args(["-create", "-output"])
        .arg(both)
        .args(built))
}

/// The app replaces an older program by a newer one, so both have to say the same version.
fn same_version() -> Result<(), String> {
    let question = ["pkgid", "--package", "mytopus", "--manifest-path"];
    let id = ask(cargo().args(question).arg(main_manifest()))?;
    let version = id.trim().rsplit(['@', '#']).next().unwrap_or_default();
    let ours = env!("CARGO_PKG_VERSION");
    if version == ours {
        return Ok(());
    }
    Err(format!(
        "The program has version {version}, but the app has {ours}. Correct it in desktop/Cargo.toml."
    ))
}

/// Writes down which libraries are in the app and in the program on these kinds of computers.
fn write_notices(targets: &[&str]) -> Result<(), String> {
    let mut packages = Vec::new();
    for target in targets {
        let question = [
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            target,
        ];
        for (package, manifest) in [
            ("mytopus", main_manifest()),
            ("mytopus-desktop", app_folder().join("Cargo.toml")),
        ] {
            let about = ask(cargo().args(question).arg("--manifest-path").arg(manifest))?;
            let about = serde_json::from_str(&about)
                .map_err(|e| format!("cargo said something unexpected about {package}: {e}"))?;
            packages.push((package, about));
        }
    }
    let text = notices::text(&packages)?;
    let file = binaries().join("libraries.txt");
    put(&file, text.as_bytes(), |file| fs::write(file, &text))
}

/// Builds the program for one kind of computer. Returns where it is.
fn build(target: &str) -> Result<PathBuf, String> {
    // This runs in the folder of the app, so the settings in .cargo/config.toml count here too.
    run(cargo()
        .args([
            "build",
            "--release",
            "--locked",
            "--package",
            "mytopus",
            "--target",
            target,
        ])
        .args(["--config", NO_PATHS])
        .arg("--manifest-path")
        .arg(main_manifest())
        .arg("--target-dir")
        .arg(target_dir()?))?;
    let name = format!("mytopus{}", ending(target));
    let built = target_dir()?.join(target).join("release").join(name);
    let program = fs::read(&built).map_err(|e| format!("{}: {e}", built.display()))?;
    let place = place(target);
    // A copy may be started, like the original.
    put(&place, &program, |place| {
        fs::copy(&built, place).map(|_| ())
    })?;
    Ok(place)
}

/// Writes a file, but leaves an equal one alone. Otherwise the app would be built again every time.
fn put(
    file: &Path,
    content: &[u8],
    write: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    if fs::read(file).is_ok_and(|old| old == content) {
        return Ok(());
    }
    fs::create_dir_all(binaries())
        .and_then(|()| write(file))
        .map_err(|e| format!("{} can't be written: {e}", file.display()))
}

fn binaries() -> PathBuf {
    app_folder().join("binaries")
}

fn place(target: &str) -> PathBuf {
    binaries().join(format!("mytopus-{target}{}", ending(target)))
}

fn ending(target: &str) -> &'static str {
    if target.contains("windows") {
        ".exe"
    } else {
        ""
    }
}

fn app_folder() -> PathBuf {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask.parent().unwrap_or(xtask).to_owned()
}

fn main_manifest() -> PathBuf {
    let app = app_folder();
    app.parent().unwrap_or(&app).join("Cargo.toml")
}

/// A folder next to the ones of the app, because the two are built with different settings.
fn target_dir() -> Result<PathBuf, String> {
    let own = env::current_exe().map_err(|e| e.to_string())?;
    let folder = own.ancestors().nth(2);
    let folder = folder.ok_or("The build folder was not found.")?;
    Ok(folder.join("program"))
}

fn this_computer() -> Result<String, String> {
    let about = ask(Command::new("rustc").arg("-vV"))?;
    let host = about.lines().find_map(|line| line.strip_prefix("host: "));
    host.map(str::to_owned)
        .ok_or_else(|| "rustc does not say what computer this is.".into())
}

fn cargo() -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(app_folder());
    cargo
}

fn run(command: &mut Command) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|e| failed(command, &e.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(failed(command, &status.to_string()))
    }
}

fn ask(command: &mut Command) -> Result<String, String> {
    let output = command.stderr(Stdio::inherit()).output();
    let output = output.map_err(|e| failed(command, &e.to_string()))?;
    if !output.status.success() {
        return Err(failed(command, &output.status.to_string()));
    }
    String::from_utf8(output.stdout).map_err(|e| failed(command, &e.to_string()))
}

fn failed(command: &Command, why: &str) -> String {
    format!(
        "{} did not work: {why}",
        command.get_program().to_string_lossy()
    )
}
