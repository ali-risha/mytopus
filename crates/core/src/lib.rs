//! The heart of Mytopus: keys, signed change log, merge, local store, brain folder,
//! git history, chats and sync. This crate never opens a network connection.
//!
//! See `docs/design.md` for the design this code follows.

pub mod blobs;
pub mod body;
pub mod chat;
<<<<<<< HEAD
pub mod files;
pub mod ids;
pub mod keys;
pub mod op;
=======
pub mod names;
>>>>>>> work/guard
pub mod remote;
pub mod state;
pub mod store;
