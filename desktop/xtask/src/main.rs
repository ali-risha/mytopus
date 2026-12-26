//! `cargo xtask prepare` makes what is installed together with the app, and puts it into `binaries`:
//! the `mytopus` program that agents start, and the list of all libraries with their licences.
//!
//! `cargo tauri build` does this by itself. It is only needed before the first `cargo run`,
//! `cargo test` or `cargo clippy`.
//!
//! `cargo xtask check` looks whether the finished app says who built it. Tauri calls it before it
//! makes an installer, so there never is an installer with such an app.

mod notices;
mod traces;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "cargo xtask prepare|check [--target <target>]";
/// What Tauri calls an app that runs on both kinds of Mac.
const BOTH_MACS: &str = "universal-apple-darwin";
const MACS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
/// This is not in the main Cargo.toml, because then an older Cargo could not build the program.
const NO_PATHS: &str = "profile.release.trim-paths='all'";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["prepare"] => prepare(None),
        ["prepare", "--target", target] => prepare(Some(target)),
        ["check"] => check(None),
        ["check", "--target", target] => check(Some(target)),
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
    let target = asked(target)?;
    let targets = match target.as_str() {
        BOTH_MACS => MACS.to_vec(),
        one => vec![one],
    };
    write_notices(&targets)?;
    let folders = folders()?;
    write_settings(&folders, &targets)?;
    let built = targets
        .iter()
        .map(|target| build(target))
        .collect::<Result<Vec<_>, _>>()?;
    traces::none_in(&built, &folders)?;
    if target != BOTH_MACS {
        return Ok(());
    }
    run(Command::new("lipo")
        .args(["-create", "-output"])
        .arg(place(BOTH_MACS))
        .args(built))
}

/// Looks at everything that was made here and gets into the installer.
fn check(target: Option<&str>) -> Result<(), String> {
    if env::var("TAURI_ENV_DEBUG").is_ok_and(|debug| debug == "true") {
        println!(
            "This is only for trying it out. It says who built it, so don't give it to anybody."
        );
        return Ok(());
    }
    let target = asked(target)?;
    let app = format!("mytopus-desktop{}", ending(&target));
    let folder = build_folder()?;
    // It is in one of these folders, depending on how Tauri was called.
    let places = [folder.clone(), folder.join(&target)];
    let apps = places.map(|place| place.join("release").join(&app));
    let mut files: Vec<PathBuf> = apps.into_iter().filter(|app| app.is_file()).collect();
    if files.is_empty() {
        return Err("There is no app yet. Build it with: cargo tauri build".into());
    }
    files.extend([place(&target), binaries().join("libraries.txt")]);
    traces::none_in(&files, &folders()?)
}

/// The kind of computer that was named, or else the one for which Tauri builds.
fn asked(target: Option<&str>) -> Result<String, String> {
    match (target, env::var("TAURI_ENV_TARGET_TRIPLE")) {
        (Some(named), _) => Ok(named.to_owned()),
        (None, Ok(from_tauri)) => Ok(from_tauri),
        (None, Err(_)) => this_computer(),
    }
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

/// Cargo reads these settings because of .cargo/config.toml, also when Tauri builds the app.
fn write_settings(folders: &[PathBuf], targets: &[&str]) -> Result<(), String> {
    let mut text = traces::settings(folders, targets)?;
    if targets.iter().any(|target| MACS.contains(target)) {
        // Tauri cares for this only when it builds the app. Without it, the libraries in C would
        // need the newest macOS.
        let oldest = oldest_mac()?;
        text += &format!("MACOSX_DEPLOYMENT_TARGET = {{ value = {oldest}, force = true }}\n");
    }
    let file = app_folder().join(".cargo").join("this-computer.toml");
    put(&file, text.as_bytes(), |file| fs::write(file, &text))
}

/// The oldest macOS that the app is made for, in quotes.
fn oldest_mac() -> Result<String, String> {
    let file = app_folder().join("tauri.conf.json");
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let settings: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let version = &settings["bundle"]["macOS"]["minimumSystemVersion"];
    if version.is_string() {
        Ok(version.to_string())
    } else {
        Err(format!("{} names no macOS version.", file.display()))
    }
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
    fs::create_dir_all(file.parent().unwrap_or(file))
        .and_then(|()| write(file))
        .map_err(|e| format!("{} can't be written: {e}", file.display()))
}

/// The folders of this computer that nobody has to see in a finished program.
fn folders() -> Result<Vec<PathBuf>, String> {
    Ok(traces::folders(&code_folder(), &build_folder()?))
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

fn code_folder() -> PathBuf {
    let app = app_folder();
    app.parent().unwrap_or(&app).to_owned()
}

fn main_manifest() -> PathBuf {
    code_folder().join("Cargo.toml")
}

/// Where Cargo puts everything that it builds here, also this program.
fn build_folder() -> Result<PathBuf, String> {
    let own = env::current_exe().map_err(|e| e.to_string())?;
    let folder = own.ancestors().nth(2);
    let folder = folder.ok_or("The build folder was not found.")?;
    Ok(folder.to_owned())
}

/// A folder next to the ones of the app, because the two are built with different settings.
fn target_dir() -> Result<PathBuf, String> {
    Ok(build_folder()?.join("program"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_needs_no_newer_mac_than_the_app() {
        assert_eq!(oldest_mac(), Ok("\"12.0\"".to_owned()));
    }
}
