//! One file per agent, and the shared code that plans and writes changes.

mod apply;
mod edit;
mod files;

pub use apply::{apply, backup_file};
