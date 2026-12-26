//! The heart of Mytopus: keys, signed change log, merge, local store, brain folder,
//! git history, chats and sync. This crate never opens a network connection.
//!
//! See `docs/design.md` for the design this code follows.

pub mod blobs;
pub mod body;
pub mod chat;
pub mod chats;
pub mod files;
pub mod folder;
mod graph;
pub mod guard;
pub mod history;
pub mod ids;
mod intake;
pub mod items;
pub mod keychain;
pub mod keys;
pub mod membership;
pub mod names;
pub mod op;
pub mod pack;
pub mod pairing;
pub mod programs;
pub mod remote;
pub mod ring;
pub mod screen;
pub mod search;
pub mod secrets;
pub mod setup;
pub mod spaces;
pub mod state;
pub mod store;
pub mod sync;
pub mod take_over;
pub mod tasks;
