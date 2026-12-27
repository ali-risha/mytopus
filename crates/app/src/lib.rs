//! Everything behind the screens: one function that the desktop app, the web page and the commands
//! use, and the work in the background.
//!
//! What can be asked is written down in `docs/app-api.md`.

mod activity;
mod agents;
mod areas;
mod brain;
mod brief;
mod chats;
mod computers;
mod config;
mod copy;
mod doubles;
mod error;
mod export;
mod history;
mod items;
mod kit;
mod moving;
mod place;
mod program;
mod session;
mod setup;
mod show;
mod state;
mod sync;
mod tasks;
mod waiting;
mod worker;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use mytopus_agents::connectors::secrets::Ready;
use mytopus_agents::{ChatReader, Connector, Machine};
use mytopus_core::ring::Ring;
use mytopus_core::setup::Opened;
use mytopus_core::store::Store;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use config::{Config, Custom, KnownKeys, Mode, Options, Status, Sync, Theme};
pub use error::{Answer, ApiError, Code};
pub use session::{Session, ToolInfo};

use brain::{Access, check_member};
use show::Show;

/// Where Mytopus keeps things on this computer.
#[derive(Debug, Clone)]
pub struct Places {
    /// Keys, history and settings. Nobody has to look in here.
    pub home: PathBuf,
    /// The readable folder.
    pub brain: PathBuf,
    pub machine: Machine,
    /// The `mytopus` program that agents start.
    pub program: PathBuf,
}

impl Places {
    /// The normal places. `MYTOPUS_HOME` and `MYTOPUS_BRAIN` can replace them.
    pub fn of_this_computer(program: PathBuf) -> Option<Self> {
        let machine = Machine::this_computer()?;
        let place = |var: &str, name: &str| {
            let named = std::env::var_os(var).filter(|v| !v.is_empty());
            named.map_or_else(|| machine.home.join(name), PathBuf::from)
        };
        Some(Self {
            home: place("MYTOPUS_HOME", ".mytopus"),
            brain: place("MYTOPUS_BRAIN", "Mytopus"),
            program,
            machine,
        })
    }
}

/// The agents that Mytopus knows.
pub struct Known {
    pub connectors: Vec<Box<dyn Connector>>,
    pub readers: Vec<Box<dyn ChatReader>>,
}

impl Default for Known {
    fn default() -> Self {
        Self {
            connectors: mytopus_agents::connectors::all(),
            readers: mytopus_agents::chats::all(),
        }
    }
}

impl Known {
    fn connector(&self, id: &str) -> Answer<&dyn Connector> {
        let found = self.connectors.iter().find(|c| c.id() == id);
        found
            .map(|c| &**c)
            .ok_or_else(|| ApiError::new(Code::NotFound, "Mytopus does not know this agent."))
    }

    /// The name of an agent for people.
    fn name(&self, config: &Config, id: &str) -> String {
        match self.connectors.iter().find(|c| c.id() == id) {
            Some(connector) => connector.name().into(),
            None => {
                let custom = config.custom_agents.get(id).map(|custom| &custom.name);
                let name = custom.or_else(|| config.other_agents.get(id));
                name.cloned().unwrap_or_else(|| id.into())
            }
        }
    }
}

/// Mytopus on this computer.
pub struct App {
    inner: Arc<Inner>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

pub(crate) struct Inner {
    places: Places,
    known: Known,
    brain: Mutex<Access>,
    /// A new recovery kit that the person has not confirmed yet.
    kit: Mutex<Option<kit::NewKit>>,
    /// The brain in the storage was opened with the recovery kit.
    recovering: Mutex<Option<setup::Recovering>>,
    joining: Mutex<Option<setup::Join>>,
    /// What everybody can use of it while the next step is on its way.
    join_talk: Mutex<Option<Arc<setup::JoinTalk>>>,
    /// Codes for other computers, the newest one last.
    adding: Mutex<Vec<computers::Adding>>,
    /// What everybody can use of the newest one while a yes is on its way.
    added: Mutex<Option<Arc<computers::Talk>>>,
    /// Chats that could not be read the last time: the agent and its name for the chat.
    unreadable: Mutex<BTreeSet<(String, String)>>,
    seen: Mutex<state::Seen>,
    signal: worker::Signal,
}

/// The brain while somebody works with it.
pub(crate) struct Brain<'a> {
    store: &'a mut Store,
    ring: &'a mut Ring,
    config: Config,
    known: &'a Known,
}

impl Brain<'_> {
    fn show(&self) -> Show<'_> {
        Show {
            store: self.store,
            config: &self.config,
            known: self.known,
        }
    }
}

/// A thread that failed must not make everything else fail too.
pub(crate) fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub fn new(places: Places) -> Self {
        Self::with_agents(places, Known::default())
    }

    /// The same with other agents, for tests.
    pub fn with_agents(places: Places, known: Known) -> Self {
        let inner = Inner {
            brain: Mutex::new(Access::new(&places.home)),
            places,
            known,
            kit: Mutex::default(),
            recovering: Mutex::default(),
            joining: Mutex::default(),
            join_talk: Mutex::default(),
            adding: Mutex::default(),
            added: Mutex::default(),
            unreadable: Mutex::default(),
            seen: Mutex::default(),
            signal: worker::Signal::default(),
        };
        // Without this, a brain that was put aside when the power failed would seem to be gone.
        inner.end_a_move();
        Self {
            inner: Arc::new(inner),
            worker: Mutex::default(),
        }
    }

    pub fn places(&self) -> &Places {
        &self.inner.places
    }

    /// Answer one request of the screens.
    pub fn call(&self, method: &str, params: Value) -> Answer<Value> {
        self.inner.call(method, params)
    }

    /// Keep folder, agents and copy up to date from now on, until [`stop`](Self::stop).
    pub fn start_working(&self) {
        let mut worker = hold(&self.worker);
        if worker.is_none() {
            let inner = self.inner.clone();
            *worker = Some(std::thread::spawn(move || worker::run(inner)));
        }
    }

    /// Do everything once that is otherwise done in the background.
    pub fn work_once(&self) {
        worker::once(&self.inner);
    }

    /// Take everything back that Mytopus wrote into the files of agents, for example before it is
    /// uninstalled. Returns the names of agents for which that did not work, and why.
    pub fn disconnect_all(&self) -> Answer<Vec<(String, ApiError)>> {
        self.inner.disconnect_all()
    }

    /// A tool connection with its logins filled in, for the program that starts it for an agent.
    pub fn ready_tool(&self, agent: &str, name: &str) -> Answer<Ready> {
        self.inner.ready_tool(agent, name)
    }

    /// Ends the background work soon. Nothing is lost when the program ends before that. If
    /// somebody is adding a computer just now, that counts as a no, and the other computer hears
    /// of it. Only then this can take a few seconds.
    pub fn stop(&self) {
        self.inner.signal.stop();
        self.inner.leave_codes();
        // Don't leave a brain here that the person has not decided about.
        if let Ok(mut recovering) = self.inner.recovering.try_lock() {
            *recovering = None;
        }
        if let Ok(mut joining) = self.inner.joining.try_lock() {
            *joining = None;
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop();
    }
}

/// An empty request or answer.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Empty {}

/// A request about one thing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OneId {
    pub id: String,
}

/// A request about several things.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ids {
    pub ids: Vec<String>,
}

/// A request to move things to another area.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Move {
    pub ids: Vec<String>,
    pub area: String,
}

fn ask<P: DeserializeOwned, A: Serialize>(
    params: Value,
    work: impl FnOnce(P) -> Answer<A>,
) -> Answer<Value> {
    let params = match params {
        Value::Null => Value::Object(Default::default()),
        other => other,
    };
    // The reason can contain what was sent, for example a password. So it is not passed on.
    let params = serde_json::from_value(params)
        .map_err(|_| ApiError::invalid("Mytopus did not understand this request."))?;
    let answer = work(params)?;
    serde_json::to_value(answer)
        .map_err(|_| ApiError::new(Code::Internal, "The answer can't be written."))
}

fn done<P: DeserializeOwned>(params: Value, work: impl FnOnce(P) -> Answer<()>) -> Answer<Value> {
    ask(params, |p| work(p).map(|()| Empty {}))
}

impl Inner {
    fn call(&self, method: &str, params: Value) -> Answer<Value> {
        match method {
            "state" => ask(params, |Empty {}| self.state()),
            "notices.close" => done(params, |p| self.notices_close(p)),

            "setup.look" => ask(params, |Empty {}| self.setup_look()),
            "setup.create" => ask(params, |p| self.setup_create(p)),
            "setup.recover_open" => ask(params, |p| self.setup_recover_open(p)),
            "setup.recover_look" => ask(params, |p| self.setup_recover_look(p)),
            "setup.recover" => done(params, |p| self.setup_recover(p)),
            "setup.join_start" => done(params, |p| self.setup_join_start(p)),
            "setup.join_status" => ask(params, |Empty {}| self.setup_join_status()),
            "setup.join_answer" => done(params, |p| self.setup_join_answer(p)),

            "items.list" => ask(params, |p| self.items_list(p)),
            "items.get" => ask(params, |p: OneId| self.items_get(&p.id)),
            "items.version" => ask(params, |p| self.items_version(p)),
            "items.save" => ask(params, |p| self.items_save(p)),
            "items.delete" => done(params, |p: Ids| self.items_delete(&p.ids)),
            "items.restore" => done(params, |p: Ids| self.items_restore(&p.ids)),
            "items.move" => done(params, |p| self.items_move(p)),
            "items.erase" => ask(params, |p: OneId| self.items_erase(&p.id)),

            "waiting.list" => ask(params, |Empty {}| self.waiting_list()),
            "waiting.approve" => done(params, |p| self.waiting_approve(p)),
            "waiting.reject" => done(params, |p| self.waiting_reject(p)),
            "waiting.choose" => done(params, |p| self.waiting_choose(p)),
            "waiting.keep" => done(params, |p| self.waiting_keep(p)),

            "activity.list" => ask(params, |p| self.activity_list(p)),
            "activity.undo" => done(params, |p| self.activity_undo(p)),
            "activity.undo_chat" => ask(params, |p| self.activity_undo_chat(p)),

            "areas.list" => ask(params, |Empty {}| self.areas_list()),
            "areas.save" => ask(params, |p| self.areas_save(p)),
            "areas.delete" => done(params, |p| self.areas_delete(p)),

            "agents.list" => ask(params, |Empty {}| self.agents_list()),
            "agents.preview" => ask(params, |p| self.agents_preview(p)),
            "agents.connect" => ask(params, |p| self.agents_connect(p)),
            "agents.disconnect" => ask(params, |p| self.agents_disconnect(p)),
            "agents.disconnect_all" => ask(params, |Empty {}| self.agents_disconnect_all()),
            "agents.look" => ask(params, |p: OneId| self.agents_look(&p.id)),
            "agents.bring_in" => ask(params, |p| self.agents_bring_in(p)),
            "agents.other" => ask(params, |p| self.agents_other(p)),
            "agents.forget" => done(params, |p: OneId| self.agents_forget(&p.id)),
            "agents.text" => ask(params, |p: OneId| self.agents_text(&p.id)),
            "secrets.list" => ask(params, |Empty {}| self.secrets_list()),
            "secrets.set" => done(params, |p| self.secrets_set(p)),
            "secrets.delete" => done(params, |p| self.secrets_delete(p)),

            "tasks.list" => ask(params, |p| self.tasks_list(p)),
            "tasks.save" => ask(params, |p| self.tasks_save(p)),
            "tasks.set" => done(params, |p| self.tasks_set(p)),

            "chats.list" => ask(params, |p| self.chats_list(p)),
            "chats.get" => ask(params, |p| self.chats_get(p)),
            "chats.move" => done(params, |p| self.chats_move(p)),
            "chats.erase" => done(params, |p: OneId| self.chats_erase(&p.id)),
            "chats.continue" => ask(params, |p: OneId| self.chats_continue(&p.id)),
            "chats.bring_in" => ask(params, |Empty {}| self.chats_bring_in()),

            "computers.list" => ask(params, |Empty {}| self.computers_list()),
            "computers.add_start" => ask(params, |Empty {}| self.computers_add_start()),
            "computers.add_status" => ask(params, |Empty {}| self.computers_add_status()),
            "computers.add_answer" => ask(params, |p| self.computers_add_answer(p)),
            "computers.look" => ask(params, |p| self.computers_look(p)),
            "computers.remove" => ask(params, |p| self.computers_remove(p)),
            "recovery.new" => ask(params, |Empty {}| self.recovery_new()),
            "recovery.confirm" => ask(params, |p| self.recovery_confirm(p)),
            "recovery.test" => ask(params, |p| self.recovery_test(p)),

            "copy.get" => ask(params, |Empty {}| self.copy_get()),
            "copy.check" => ask(params, |p| self.copy_check(p)),
            "copy.set" => done(params, |p| self.copy_set(p)),
            "copy.now" => done(params, |Empty {}| self.copy_now()),

            "settings.get" => ask(params, |Empty {}| self.settings_get()),
            "settings.set" => done(params, |p| self.settings_set(p)),
            "export" => ask(params, |p| self.export(p)),
            "open" => done(params, |p| self.open(p)),

            _ => Err(ApiError::invalid("Mytopus does not know this request.")),
        }
    }

    /// Use the brain. Don't wait for the network in here, because everybody else waits for this.
    fn brain<T>(&self, work: impl FnOnce(&mut Brain) -> Answer<T>) -> Answer<T> {
        self.with(&mut hold(&self.brain), work)
    }

    /// Use the brain through an access of its own, for work that takes longer.
    fn own_brain<T>(&self, work: impl FnOnce(&mut Brain) -> Answer<T>) -> Answer<T> {
        self.with(&mut Access::new(&self.places.home), work)
    }

    fn with<T>(
        &self,
        access: &mut Access,
        work: impl FnOnce(&mut Brain) -> Answer<T>,
    ) -> Answer<T> {
        self.with_any(access, |brain| {
            check_member(brain.store)?;
            work(brain)
        })
    }

    /// The same on a computer that does not belong to the brain any more. What it has can still be
    /// looked at there, but nothing in it can be changed without the recovery kit.
    fn with_any<T>(
        &self,
        access: &mut Access,
        work: impl FnOnce(&mut Brain) -> Answer<T>,
    ) -> Answer<T> {
        let (Opened { store, ring }, config) = access.open()?;
        work(&mut Brain {
            store,
            ring,
            config,
            known: &self.known,
        })
    }

    /// Change something in the brain, and tell the background work about it.
    fn change<T>(&self, work: impl FnOnce(&mut Brain) -> Answer<T>) -> Answer<T> {
        let result = self.brain(work)?;
        self.signal.changed();
        Ok(result)
    }

    /// Fails if nothing is set up yet, or if this computer can't use the brain any more.
    fn check_ready(&self) -> Answer<()> {
        self.brain(|_| Ok(()))
    }
}
