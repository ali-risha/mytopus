//! Small checked types for the ids used everywhere. Each one is lower-case hexadecimal text of a
//! fixed length, checked when it is read, so a strange id from outside can never become a file
//! name or be confused with another kind of id.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

macro_rules! hex_id {
    ($(#[$doc:meta])* $name:ident, $len:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub const LEN: usize = $len;

            /// Accepts exactly the right number of lower-case hexadecimal digits.
            pub fn parse(text: &str) -> Option<Self> {
                let ok = text.len() == $len
                    && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
                ok.then(|| Self(text.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// The first eight digits, for people to read.
            pub fn short(&self) -> &str {
                &self.0[..8]
            }
        }

        impl TryFrom<String> for $name {
            type Error = &'static str;
            fn try_from(text: String) -> Result<Self, Self::Error> {
                Self::parse(&text).ok_or(concat!("not a valid ", stringify!($name)))
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

hex_id!(
    /// Hash of the first signed record. Names one brain.
    VaultId,
    64
);
hex_id!(
    /// Hash of both public keys of a device or of a recovery kit.
    DeviceId,
    32
);
hex_id!(
    /// Hash of a vault key's public part.
    KeyId,
    32
);
hex_id!(
    /// Hash of one signed change.
    OpId,
    64
);
hex_id!(
    /// Hash of one stored content, including its random salt.
    Digest,
    64
);
hex_id!(
    /// Random name of one item.
    ItemId,
    24
);
hex_id!(
    /// Name of one chat. Made from a secret and the agent's own chat id, so it says nothing.
    ChatId,
    32
);

impl ItemId {
    pub fn random() -> Self {
        Self(hex(&random_bytes::<12>()))
    }
}

/// SHA-256 with its own prefix, so that hashes for different purposes never mix.
fn hash(context: &str, data: &[u8]) -> String {
    let mut hash = Sha256::new();
    hash.update(context.as_bytes());
    hash.update([0]);
    hash.update(data);
    hex(&hash.finalize())
}

macro_rules! hash_id {
    ($name:ident, $context:expr) => {
        impl $name {
            pub fn of(data: &[u8]) -> Self {
                Self(hash($context, data)[..$name::LEN].to_owned())
            }
        }
    };
}

hash_id!(VaultId, "mytopus/genesis/v1");
hash_id!(DeviceId, "mytopus/device-id/v1");
hash_id!(KeyId, "mytopus/key-id/v1");
hash_id!(OpId, "mytopus/op-id/v1");

impl DeviceId {
    /// The id of a recovery kit. It is another one than that of a device with the same key, so
    /// nobody can be both at once.
    pub fn of_kit(data: &[u8]) -> Self {
        Self(hash("mytopus/kit-id/v1", data)[..Self::LEN].to_owned())
    }
}

impl Digest {
    /// Plain SHA-256 of the salted content.
    pub fn of(salt: &[u8; 32], data: &[u8]) -> Self {
        let mut hash = Sha256::new();
        hash.update(salt);
        hash.update(data);
        Self(hex(&hash.finalize()))
    }
}

impl ChatId {
    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self(hex(bytes)[..Self::LEN].to_owned())
    }
}

/// Lower-case hexadecimal text.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 15)] as char);
    }
    out
}

/// The reverse of [`hex`]. `None` for anything that is not exactly `N` bytes in lower case.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != N * 2 {
        return None;
    }
    let value = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let mut out = [0; N];
    for (byte, pair) in out.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = value(pair[0])? << 4 | value(pair[1])?;
    }
    Some(out)
}

/// Random bytes from the operating system. Without a source of randomness nothing here would be
/// safe, so the program stops in that case.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the operating system must provide random numbers");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_checks() {
        let bytes = random_bytes::<32>();
        assert_eq!(unhex::<32>(&hex(&bytes)), Some(bytes));
        assert_eq!(unhex::<2>("00FF"), None);
        assert_eq!(unhex::<2>("00f"), None);
        assert_eq!(unhex::<1>("é"), None);
        assert!(ItemId::parse("../../etc/passwd/aaaaaaaa").is_none());
        assert!(serde_json::from_str::<DeviceId>("\"abc\"").is_err());
        let id = ItemId::random();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(serde_json::from_str::<ItemId>(&json).unwrap(), id);
    }

    #[test]
    fn hashes_for_different_purposes_differ() {
        assert_ne!(OpId::of(b"x").as_str(), VaultId::of(b"x").as_str());
        assert_ne!(DeviceId::of(b"x").as_str(), KeyId::of(b"x").as_str());
        assert_ne!(DeviceId::of(b"x"), DeviceId::of_kit(b"x"));
    }
}
