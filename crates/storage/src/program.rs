//! Run a program of the system, but never wait for ever: there are limits on the time, on how much
//! it may print, and on the size of the file that it writes.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use mytopus_core::programs;

/// Error texts are only searched for a few well-known words, so the beginning is enough.
const MAX_COMPLAINTS: usize = 64 * 1024;
/// How often to look after the program.
const PAUSE: Duration = Duration::from_millis(5);
/// How long to wait for the last words of a program that has ended. A helper program that it
/// started may keep the line open much longer.
const LAST_WORDS: Duration = Duration::from_secs(5);

pub(crate) struct Run<'a> {
    pub(crate) program: &'a Path,
    pub(crate) args: &'a [OsString],
    /// The folder in which the program works.
    pub(crate) dir: &'a Path,
    /// What the program reads as if somebody typed it in.
    pub(crate) input: &'a str,
    pub(crate) time: Duration,
    /// How many bytes it may print.
    pub(crate) print_limit: usize,
    /// Stop as soon as this file grows beyond this size.
    pub(crate) file_limit: Option<(PathBuf, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// The program ended with this number. No number means that somebody stopped it.
    Exit(Option<i32>),
    /// The rest are reasons why we stopped it.
    TooSlow,
    PrintedTooMuch,
    FileTooLarge,
}

#[derive(Debug)]
pub(crate) struct Finished {
    pub(crate) end: End,
    pub(crate) printed: String,
    /// What it printed as errors, at least the beginning.
    pub(crate) complaints: String,
}

/// Run a program until it ends or breaks a limit. An error means that it could not be started.
pub(crate) fn run(run: &Run) -> io::Result<Finished> {
    let mut command = programs::of_the_system(run.program);
    command
        .args(run.args)
        .current_dir(run.dir)
        // The same texts on every computer, whatever language the person speaks.
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_window(&mut command);
    let mut program = Program(command.spawn()?);

    // Reading and writing happen in threads of their own, because each of them can get stuck.
    // The threads end by themselves when the program has ended.
    if let Some(mut stdin) = program.0.stdin.take() {
        let input = run.input.to_string();
        // A program that ends early does not read everything. That is no error.
        thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
    let mut printed = Listener::new(program.0.stdout.take());
    let mut complaints = Listener::new(program.0.stderr.take());

    let start = Instant::now();
    let mut end = loop {
        let status = program.0.try_wait()?;
        printed.listen(run.print_limit);
        complaints.listen(MAX_COMPLAINTS);
        if let Some(status) = status {
            break End::Exit(status.code());
        }
        if printed.too_much {
            break End::PrintedTooMuch;
        }
        if start.elapsed() > run.time {
            break End::TooSlow;
        }
        if is_too_large(run) {
            break End::FileTooLarge;
        }
        thread::sleep(PAUSE);
    };
    drop(program);

    if let End::Exit(_) = end {
        let ended = Instant::now();
        while (printed.is_open || complaints.is_open) && ended.elapsed() < LAST_WORDS {
            thread::sleep(PAUSE);
            printed.listen(run.print_limit);
            complaints.listen(MAX_COMPLAINTS);
        }
        // Nobody may take the first half of a list for the whole list.
        if printed.too_much {
            end = End::PrintedTooMuch;
        } else if printed.is_open {
            end = End::TooSlow;
        }
        if is_too_large(run) {
            end = End::FileTooLarge;
        }
    }
    Ok(Finished {
        end,
        printed: printed.into_text(),
        complaints: complaints.into_text(),
    })
}

fn is_too_large(run: &Run) -> bool {
    run.file_limit
        .as_ref()
        .is_some_and(|(path, max)| fs::metadata(path).is_ok_and(|found| found.len() > *max))
}

/// Stops the program when nobody is interested in it any more, whatever the reason.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        // If it has already ended, both do nothing.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Collects what a program prints.
struct Listener {
    pieces: Receiver<Vec<u8>>,
    heard: Vec<u8>,
    is_open: bool,
    too_much: bool,
}

impl Listener {
    fn new(source: Option<impl Read + Send + 'static>) -> Listener {
        // If we don't listen, the program has to wait. So it can't fill up our memory.
        let (sender, pieces) = sync_channel(64);
        if let Some(source) = source {
            thread::spawn(move || pass_on(source, &sender));
        }
        Listener {
            pieces,
            heard: Vec::new(),
            is_open: true,
            too_much: false,
        }
    }

    /// Take everything that has arrived, but keep at most `max` bytes in all.
    fn listen(&mut self, max: usize) {
        loop {
            match self.pieces.try_recv() {
                Ok(piece) => {
                    let room = max.saturating_sub(self.heard.len());
                    self.too_much |= piece.len() > room;
                    self.heard.extend(piece.into_iter().take(room));
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.is_open = false;
                    return;
                }
            }
        }
    }

    fn into_text(self) -> String {
        String::from_utf8_lossy(&self.heard).into_owned()
    }
}

fn pass_on(mut source: impl Read, pieces: &SyncSender<Vec<u8>>) {
    let mut piece = vec![0; 64 * 1024];
    loop {
        let count = match source.read(&mut piece) {
            Ok(0) => return,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let heard = piece.iter().take(count).copied().collect();
        if pieces.send(heard).is_err() {
            // Nobody listens any more.
            return;
        }
    }
}

/// No black window may pop up.
#[cfg(windows)]
fn hide_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// Not a test of its own. The tests below start this test program once more, with only this
    /// part of it, in a folder with a file that says which role to play.
    #[test]
    fn plays_another_program() {
        let Ok(role) = fs::read_to_string("role.txt") else {
            return;
        };
        match role.as_str() {
            "parrot" => {
                let mut heard = String::new();
                io::stdin().read_to_string(&mut heard).unwrap();
                print!("{heard}");
                eprint!("I said: {heard}");
                std::process::exit(3);
            }
            "sleeper" => thread::sleep(Duration::from_secs(60)),
            "chatterbox" => loop {
                println!("{}", "bla ".repeat(1_000));
            },
            "deaf" => std::process::exit(0),
            "hoarder" => {
                let mut file = fs::File::create("hoard.bin").unwrap();
                loop {
                    file.write_all(&[7; 10_000]).unwrap();
                    thread::sleep(Duration::from_millis(1));
                }
            }
            "quick hoarder" => {
                fs::write("hoard.bin", [7; 200_000]).unwrap();
                std::process::exit(0);
            }
            other => panic!("unknown role {other}"),
        }
    }

    fn play(role: &str, input: &str, time: Duration) -> (TempDir, Finished) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("role.txt"), role).unwrap();
        let args = [
            "--exact",
            "program::tests::plays_another_program",
            "--nocapture",
        ];
        let finished = run(&Run {
            program: &std::env::current_exe().unwrap(),
            args: &args.map(OsString::from),
            dir: dir.path(),
            input,
            time,
            print_limit: 500_000,
            file_limit: Some((dir.path().join("hoard.bin"), 100_000)),
        })
        .unwrap();
        (dir, finished)
    }

    const LONG: Duration = Duration::from_secs(50);

    #[test]
    fn input_output_errors_and_number_arrive() {
        let input = "Grüße\nund noch eine Zeile\n".repeat(10_000);
        let (_, finished) = play("parrot", &input, LONG);
        assert_eq!(finished.end, End::Exit(Some(3)));
        assert!(finished.printed.ends_with(&input));
        assert!(finished.complaints.starts_with("I said: Grüße"));
        assert!(finished.complaints.len() <= MAX_COMPLAINTS + 3);
    }

    #[test]
    fn a_program_may_ignore_its_input() {
        let (_, finished) = play("deaf", &"x".repeat(1_000_000), LONG);
        assert_eq!(finished.end, End::Exit(Some(0)));
    }

    #[test]
    fn every_limit_works() {
        let start = Instant::now();
        let (_, finished) = play("sleeper", "", Duration::from_millis(300));
        assert_eq!(finished.end, End::TooSlow);

        let (_, finished) = play("chatterbox", "", LONG);
        assert_eq!(finished.end, End::PrintedTooMuch);
        assert_eq!(finished.printed.len(), 500_000);

        for role in ["hoarder", "quick hoarder"] {
            let (_, finished) = play(role, "", LONG);
            assert_eq!(finished.end, End::FileTooLarge, "{role}");
        }
        assert!(start.elapsed() < Duration::from_secs(40));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let answer = run(&Run {
            program: Path::new("mytopus-no-such-program"),
            args: &[],
            dir: &std::env::temp_dir(),
            input: "",
            time: LONG,
            print_limit: 0,
            file_limit: None,
        });
        assert_eq!(answer.unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
