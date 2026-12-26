//! A pack: one encrypted file in the storage that carries changes and contents.
//!
//! Inside is gzip-compressed text, one JSON record per line, so a person can open a pack with the
//! official `age` program and `gunzip`. Zeros after the end hide the exact size. `gunzip`
//! ignores them.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::blobs::Blob;
use crate::ids::{Digest, VaultId};
use crate::keys::{KeyError, VaultKey};
use crate::op::{FORMAT, Signed};

/// Start a new pack when this much text is collected.
pub const FULL: usize = 24 << 20;
/// Largest file that is read from the storage.
pub const MAX_SEALED: u64 = 72 << 20;
/// Largest text inside a pack. Stops files that would grow without end when they are unpacked.
const MAX_TEXT: u64 = 64 << 20;
/// Smaller packs are filled up to this size.
const MIN_SIZE: usize = 4 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PackError {
    #[error("no key of this computer opens this file")]
    CantOpen,
    #[error("this file is damaged")]
    Damaged,
    #[error("this file belongs to another brain")]
    OtherBrain,
    #[error("this file was written by a newer version of Mytopus")]
    Newer,
}

/// Changes and contents on their way between computers.
#[derive(Debug, Default, Clone)]
pub struct Pack {
    pub ops: Vec<Signed>,
    pub blobs: HashMap<Digest, Blob>,
}

#[derive(Serialize, Deserialize)]
struct Head {
    mytopus: u32,
    vault: VaultId,
}

impl Pack {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty() && self.blobs.is_empty()
    }

    /// About how much memory it takes, in bytes.
    pub fn size(&self) -> usize {
        let ops = self.ops.iter().map(|signed| signed.op.len());
        let blobs = self.blobs.values().map(|blob| blob.data.len());
        ops.chain(blobs).map(|len| len + 300).sum()
    }

    pub fn seal(&self, vault: &VaultId, key: &VaultKey) -> Result<Vec<u8>, KeyError> {
        let head = Head {
            mytopus: FORMAT,
            vault: vault.clone(),
        };
        let mut lines = vec![serde_json::to_string(&head).expect("the head is valid JSON")];
        for signed in &self.ops {
            lines.push(serde_json::to_string(signed).expect("a change is valid JSON"));
        }
        let mut blobs: Vec<_> = self.blobs.iter().collect();
        blobs.sort_by_key(|(digest, _)| *digest);
        lines.extend(blobs.into_iter().map(|(_, blob)| blob.to_line()));
        let mut zip = GzEncoder::new(Vec::new(), Compression::default());
        for line in lines {
            zip.write_all(line.as_bytes())
                .and_then(|()| zip.write_all(b"\n"))
                .expect("writing to memory does not fail");
        }
        let data = zip.finish().expect("writing to memory does not fail");
        key.seal(&pad(data))
    }

    /// Open a pack with whichever of the keys fits.
    pub fn open<'a>(
        vault: &VaultId,
        keys: impl Iterator<Item = &'a VaultKey>,
        data: &[u8],
    ) -> Result<Self, PackError> {
        let (_, opened) = open_with(keys, data, MAX_SEALED)?;
        Self::read(vault, &opened)
    }

    /// Read a pack that was decrypted with [`open_with`].
    pub(crate) fn read(vault: &VaultId, opened: &[u8]) -> Result<Self, PackError> {
        let mut lines = BufReader::new(GzDecoder::new(opened).take(MAX_TEXT)).lines();
        let mut next = || match lines.next() {
            None => Ok(None),
            Some(line) => line.map(Some).map_err(|_| PackError::Damaged),
        };
        let head = next()?.ok_or(PackError::Damaged)?;
        let head: Head = serde_json::from_str(&head).map_err(|_| PackError::Damaged)?;
        if head.mytopus > FORMAT {
            return Err(PackError::Newer);
        }
        if head.vault != *vault {
            return Err(PackError::OtherBrain);
        }
        let mut pack = Self::default();
        while let Some(line) = next()? {
            if let Some((digest, blob)) = Blob::from_line(&line) {
                pack.blobs.insert(digest, blob);
            } else if let Ok(signed) = serde_json::from_str::<Signed>(&line) {
                pack.ops.push(signed);
            }
            // Anything else comes from a newer version, or is damaged and then missing. Both
            // are noticed when the changes are taken in.
        }
        Ok(pack)
    }
}

/// Decrypt with whichever of the keys fits. Returns that key as well.
pub(crate) fn open_with<'a>(
    keys: impl Iterator<Item = &'a VaultKey>,
    data: &[u8],
    max: u64,
) -> Result<(&'a VaultKey, Zeroizing<Vec<u8>>), PackError> {
    for key in keys {
        match key.open(data, max) {
            Ok(opened) => return Ok((key, opened)),
            Err(KeyError::TooLarge) => return Err(PackError::Damaged),
            Err(_) => {}
        }
    }
    Err(PackError::CantOpen)
}

/// Fill up with zeros, so that the size says little about the content. This is the Padmé rule:
/// it adds at most 12%, and leaves only a few possible sizes.
pub(crate) fn pad(mut data: Vec<u8>) -> Vec<u8> {
    let size = padded_size(data.len());
    data.resize(size, 0);
    data
}

fn padded_size(size: usize) -> usize {
    if size <= MIN_SIZE {
        return MIN_SIZE;
    }
    let exponent = size.ilog2();
    let free_bits = exponent - (exponent.ilog2() + 1);
    let mask = (1 << free_bits) - 1;
    (size + mask) & !mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::random_bytes;

    fn sample() -> Pack {
        let blobs = [
            b"text".to_vec(),
            vec![0xff, 0],
            random_bytes::<9000>().to_vec(),
        ]
        .map(Blob::new)
        .map(|b| (b.digest(), b));
        Pack {
            ops: vec![Signed {
                op: "{}".into(),
                sig: "x".into(),
            }],
            blobs: blobs.into(),
        }
    }

    #[test]
    fn round_trip() {
        let (vault, key, other) = (
            VaultId::of(b"v"),
            VaultKey::generate(),
            VaultKey::generate(),
        );
        let pack = sample();
        let sealed = pack.seal(&vault, &key).unwrap();
        let opened = Pack::open(&vault, [&other, &key].into_iter(), &sealed).unwrap();
        assert_eq!(opened.ops, pack.ops);
        assert_eq!(opened.blobs, pack.blobs);
        let open = |vault: &VaultId, key: &VaultKey, data: &[u8]| {
            Pack::open(vault, std::iter::once(key), data).unwrap_err()
        };
        assert_eq!(open(&vault, &other, &sealed), PackError::CantOpen);
        assert_eq!(
            open(&VaultId::of(b"w"), &key, &sealed),
            PackError::OtherBrain
        );
        assert_eq!(open(&vault, &key, &sealed[..100]), PackError::CantOpen);
        assert_eq!(
            open(&vault, &key, &key.seal(b"no gzip").unwrap()),
            PackError::Damaged
        );
    }

    #[test]
    fn a_pack_that_grows_without_end_is_stopped() {
        let key = VaultKey::generate();
        let mut zip = GzEncoder::new(Vec::new(), Compression::best());
        let head = format!("{{\"mytopus\":1,\"vault\":\"{}\"}}\n", VaultId::of(b"v"));
        zip.write_all(head.as_bytes()).unwrap();
        let zeros = vec![b' '; 1 << 20];
        for _ in 0..200 {
            zip.write_all(&zeros).unwrap();
        }
        let bomb = key.seal(&zip.finish().unwrap()).unwrap();
        assert!(bomb.len() < 1 << 20);
        let pack = Pack::open(&VaultId::of(b"v"), std::iter::once(&key), &bomb).unwrap();
        assert!(pack.is_empty());
    }

    #[test]
    fn sizes_are_rounded() {
        assert_eq!(padded_size(0), MIN_SIZE);
        assert_eq!(padded_size(MIN_SIZE), MIN_SIZE);
        let mut sizes = std::collections::BTreeSet::new();
        for size in MIN_SIZE..200_000 {
            let padded = padded_size(size);
            assert!(padded >= size && padded <= size + size / 8);
            sizes.insert(padded);
        }
        assert!(sizes.len() < 200, "{}", sizes.len());
    }
}
