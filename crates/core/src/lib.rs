//! The heart of Mytopus: keys, signed change log, merge, local store, brain folder,
//! git history, chats and sync. This crate never opens a network connection.
//!
//! See `docs/design.md` for the design this code follows.

pub mod chat;
pub mod guard;
pub mod history;
pub mod names;
pub mod remote;
pub mod secrets;
