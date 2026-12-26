//! Where the copy of a brain is kept: a folder, a web folder (WebDAV), a bucket (S3) or a computer
//! that is reached through SFTP.
//!
//! Every kind of place follows the same contract, [`Remote`](mytopus_core::remote::Remote): list,
//! read, create a new file and delete. Files are encrypted before they get here. What this crate
//! has to protect are the logins, this computer (against wrong or hostile answers of a server) and
//! the promise that a file is never replaced and never seen half-written.

// The tests of `sftp` use the shared tests of the folder `tests`, which know this crate only from
// the outside.
#[cfg(test)]
extern crate self as mytopus_storage;

mod check;
mod cloud;
mod folder;
mod names;
mod openssh;
mod place;
mod program;
mod s3;
mod sftp;
mod sigv4;
mod trouble;
mod turns;
mod web;
mod webdav;
mod xml;

pub use check::check;
pub use cloud::{CloudFolder, cloud_folders};
pub use openssh::HostKey;
pub use place::{Place, open};
