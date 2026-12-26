//! Shows the real screens with an empty, throw-away brain. Nothing outside of a temporary folder is
//! read or changed. For working on the screens, and for tests of everything together.
//!
//! `cargo run -p mytopus --example try_the_screens [<folder>]`
//!
//! The folder must be empty. It gets a made-up personal folder, in which tests can put files of
//! agents. The address of the page is the only thing that is printed. It works once. Each line that
//! comes in (press Enter) makes a new one. With `MYTOPUS_ELSEWHERE` it is a name below `localhost`,
//! like on a Mac and for tunnels.

#[allow(dead_code)] // the program needs a little more of it
#[path = "../src/page.rs"]
mod page;

use std::path::PathBuf;
use std::sync::Arc;
use std::{env, fs, io, thread};

use mytopus_agents::Machine;
use mytopus_app::{App, Places};
use page::{Browser, Page};

fn main() -> io::Result<()> {
    let temporary = tempfile::tempdir()?;
    let named = env::args_os().nth(1).map(PathBuf::from);
    let dir = named.unwrap_or_else(|| temporary.path().to_owned());
    let mut machine = Machine::this_computer().expect("there is a personal folder");
    machine.home = dir.join("user");
    machine.vars.clear();
    fs::create_dir_all(dir.join("home"))?;
    fs::create_dir_all(&machine.home)?;
    // The keys are in files, not in the real keychain.
    fs::write(dir.join("home/keychain"), "file\n")?;
    let app = App::new(Places {
        home: dir.join("home"),
        brain: machine.home.join("Mytopus"),
        program: env::current_exe()?,
        machine,
    });
    let browser = match env::var_os("MYTOPUS_ELSEWHERE") {
        Some(_) => Browser::Elsewhere,
        None => Browser::Here,
    };
    let page = Arc::new(Page::open(app, browser)?);
    page.app().start_working();
    let server = page.clone();
    let serving = thread::spawn(move || server.serve());
    println!("{}", page.address());
    for _ in io::stdin().lines() {
        println!("{}", page.address());
    }
    let _ = serving.join();
    Ok(())
}
