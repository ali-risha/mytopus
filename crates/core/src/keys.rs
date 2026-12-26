//! Keys, signatures and encryption.
//!
//! Nothing here is home-made: encryption is the age file format with its post-quantum hybrid
//! keys, signatures are Ed25519, and the signing key is derived from the age key with
//! HKDF-SHA256. So one line of text is a complete device key or recovery key, and the official
//! `age` program can open the data with it.

use std::fmt;
use std::io::{Read, Write};
use std::str::FromStr;

use age::secrecy::{ExposeSecret, SecretString};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use thiserror::Error;
use zeroize::Zeroizing;

use crate::ids::{DeviceId, KeyId, hex, unhex};

/// Why a key or an encrypted file could not be used. Never says anything about its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum KeyError {
    #[error("this is not a valid key")]
    BadKey,
    #[error("this file can't be opened with this key")]
    CantOpen,
    #[error("this file is larger than allowed")]
    TooLarge,
}

/// HKDF-SHA256 (RFC 5869) for one 32-byte output.
fn derive(secret: &[u8], purpose: &str) -> Zeroizing<[u8; 32]> {
    let mac = |key: &[u8], parts: &[&[u8]]| -> Zeroizing<[u8; 32]> {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes keys of any length");
        for part in parts {
            mac.update(part);
        }
        Zeroizing::new(mac.finalize().into_bytes().into())
    };
    let prk = mac(b"mytopus/v1", &[secret]);
    mac(&*prk, &[purpose.as_bytes(), &[1]])
}

/// The secret key of a device or of the recovery kit. It can sign and open files.
#[derive(Clone)]
pub struct SecretKey {
    text: SecretString,
    identity: age::pq::Identity,
    signing: SigningKey,
}

impl SecretKey {
    pub fn generate() -> Self {
        let text = age::pq::Identity::generate().to_string();
        Self::from_text(text.expose_secret()).expect("a new key is valid")
    }

    /// Read a key from text. Spaces, line breaks and lower case are fine, because people type it.
    pub fn from_text(text: &str) -> Result<Self, KeyError> {
        if text.len() > 1000 {
            return Err(KeyError::BadKey);
        }
        let clean: Zeroizing<String> = Zeroizing::new(
            text.chars()
                .filter(|c| !c.is_whitespace())
                .map(|c| c.to_ascii_uppercase())
                .collect(),
        );
        let identity = age::pq::Identity::from_str(&clean).map_err(|_| KeyError::BadKey)?;
        let seed = derive(clean.as_bytes(), "mytopus/sign/v1");
        Ok(Self {
            text: SecretString::from(clean.as_str()),
            identity,
            signing: SigningKey::from_bytes(&seed),
        })
    }

    /// The whole secret as text. Only for the keychain and the recovery kit.
    pub fn expose_text(&self) -> &str {
        self.text.expose_secret()
    }

    pub fn public(&self) -> PublicKey {
        PublicKey {
            age: self.identity.to_public().to_string(),
            sign: hex(self.signing.verifying_key().as_bytes()),
        }
    }

    pub fn sign(&self, message: &[u8]) -> String {
        hex(&self.signing.sign(message).to_bytes())
    }

    /// Open a file that was encrypted for this key.
    pub fn open(&self, data: &[u8], max: u64) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        open(&self.identity, data, max)
    }

    /// Another secret for one purpose that can't be traced back to this key.
    pub fn derive(&self, purpose: &str) -> Zeroizing<[u8; 32]> {
        derive(self.expose_text().as_bytes(), purpose)
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(hidden)")
    }
}

/// The public half of a [`SecretKey`]. Safe to show to anyone who may write to the brain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicKey {
    /// age recipient, starts with `age1pq1`.
    pub age: String,
    /// Ed25519 public key.
    pub sign: String,
}

impl PublicKey {
    /// The id is a hash of both halves, so nobody can use a known id with another key.
    ///
    /// It is the id of a device with this key. The names of wrapped vault keys have it, too, no
    /// matter whether they are for a device or for a recovery kit.
    pub fn id(&self) -> DeviceId {
        DeviceId::of(self.both_halves().as_bytes())
    }

    /// The id of a recovery kit with this key, wherever changes and members are concerned.
    pub fn kit_id(&self) -> DeviceId {
        DeviceId::of_kit(self.both_halves().as_bytes())
    }

    fn both_halves(&self) -> String {
        format!("{}\n{}", self.sign, self.age)
    }

    /// Whether both halves are well-formed.
    pub fn is_valid(&self) -> bool {
        self.verifying().is_some() && self.recipient().is_ok()
    }

    pub fn verify(&self, message: &[u8], signature: &str) -> bool {
        let (Some(key), Some(sig)) = (self.verifying(), unhex::<64>(signature)) else {
            return false;
        };
        key.verify_strict(message, &Signature::from_bytes(&sig))
            .is_ok()
    }

    /// Encrypt so that only the owner of this key can open it.
    pub fn seal(&self, data: &[u8]) -> Result<Vec<u8>, KeyError> {
        seal(&self.recipient()?, data)
    }

    fn verifying(&self) -> Option<VerifyingKey> {
        VerifyingKey::from_bytes(&unhex::<32>(&self.sign)?).ok()
    }

    fn recipient(&self) -> Result<age::pq::Recipient, KeyError> {
        self.age.parse().map_err(|_| KeyError::BadKey)
    }
}

/// The key that encrypts packs and chats. All devices of a brain share it.
#[derive(Clone)]
pub struct VaultKey {
    text: SecretString,
    identity: age::pq::Identity,
    recipient: age::pq::Recipient,
    id: KeyId,
}

impl VaultKey {
    pub fn generate() -> Self {
        let text = age::pq::Identity::generate().to_string();
        Self::from_text(text.expose_secret()).expect("a new key is valid")
    }

    pub fn from_text(text: &str) -> Result<Self, KeyError> {
        let identity = age::pq::Identity::from_str(text.trim()).map_err(|_| KeyError::BadKey)?;
        let recipient = identity.to_public();
        Ok(Self {
            text: SecretString::from(text.trim()),
            id: KeyId::of(recipient.to_string().as_bytes()),
            identity,
            recipient,
        })
    }

    pub fn id(&self) -> &KeyId {
        &self.id
    }

    pub fn seal(&self, data: &[u8]) -> Result<Vec<u8>, KeyError> {
        seal(&self.recipient, data)
    }

    pub fn open(&self, data: &[u8], max: u64) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        open(&self.identity, data, max)
    }

    /// Encrypt this key for one device or for the recovery kit.
    pub fn wrap(&self, holder: &PublicKey) -> Result<Vec<u8>, KeyError> {
        holder.seal(self.key_file().as_bytes())
    }

    /// A plain age key file, so that the official program can use it directly.
    fn key_file(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("{}\n", self.text.expose_secret()))
    }

    /// Whether this can be the key, encrypted for somebody else. Only the holder can know it for
    /// sure. But a file that was cut off never has the right length, nor has one that is something
    /// else.
    pub(crate) fn may_be_in(&self, data: &[u8]) -> bool {
        // After the head come 16 random bytes, the content, and 16 bytes that protect it.
        let expected = 16 + self.key_file().len() + 16;
        data.starts_with(b"age-encryption.org/v1\n") && size_after_head(data) == Some(expected)
    }

    pub fn unwrap(holder: &SecretKey, data: &[u8]) -> Result<Self, KeyError> {
        let file = holder.open(data, 4096)?;
        Self::from_text(std::str::from_utf8(&file).map_err(|_| KeyError::BadKey)?)
    }

    /// Another secret for one purpose that can't be traced back to this key.
    pub fn derive(&self, purpose: &str) -> Zeroizing<[u8; 32]> {
        derive(self.text.expose_secret().as_bytes(), purpose)
    }

    /// Shows everybody who has this key that a device has it as well. It says nothing about the key
    /// itself, and no other device can use it as its own.
    pub fn proof(&self, device: &DeviceId) -> String {
        hex(&*self.derive(&format!("mytopus/epoch/v1/{device}")))
    }
}

impl fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VaultKey({}, hidden)", self.id.short())
    }
}

fn seal(recipient: &impl age::Recipient, data: &[u8]) -> Result<Vec<u8>, KeyError> {
    age::encrypt(recipient, data).map_err(|_| KeyError::BadKey)
}

/// Room for the head of an encrypted file. A file of Mytopus has one receiver, and that takes about
/// 1,900 bytes.
const MAX_HEAD: usize = 4096;

/// Where the last line of the head of an encrypted file starts. It begins with three hyphens, and no
/// other line does. `None` if it does not come soon enough.
///
/// The library reads the head again from its start with every further line. So a file that names
/// very many receivers would keep a computer busy for hours, and it takes no key to write one.
fn end_of_head(data: &[u8]) -> Option<usize> {
    let start = &data[..data.len().min(MAX_HEAD)];
    let place = start.windows(4).position(|part| part == b"\n---")?;
    Some(place + 1)
}

/// How many bytes of an encrypted file come after its head.
fn size_after_head(data: &[u8]) -> Option<usize> {
    let last_line = &data[end_of_head(data)?..];
    let end = last_line.iter().position(|byte| *byte == b'\n')?;
    Some(last_line.len() - end - 1)
}

fn open(
    identity: &impl age::Identity,
    data: &[u8],
    max: u64,
) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    end_of_head(data).ok_or(KeyError::CantOpen)?;
    let decryptor = age::Decryptor::new_buffered(data).map_err(|_| KeyError::CantOpen)?;
    let reader = decryptor
        .decrypt(std::iter::once(identity as &dyn age::Identity))
        .map_err(|_| KeyError::CantOpen)?;
    // The content is never longer than the file, so this also bounds the memory used.
    let mut out = Zeroizing::new(Vec::with_capacity(data.len()));
    reader
        .take(max.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|_| KeyError::CantOpen)?;
    if out.len() as u64 > max {
        return Err(KeyError::TooLarge);
    }
    Ok(out)
}

/// The one-time code for adding a device: 125 random bits, shown as five groups of five.
///
/// Letters and digits that look alike are left out, and what people type instead is accepted.
#[derive(Clone)]
pub struct PairCode(Zeroizing<String>);

const CODE_LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LEN: usize = 25;

impl PairCode {
    pub fn generate() -> Self {
        let random = Zeroizing::new(crate::ids::random_bytes::<CODE_LEN>());
        // 32 letters divide 256 evenly, so every letter is equally likely.
        Self(Zeroizing::new(
            random
                .iter()
                .map(|b| CODE_LETTERS[usize::from(b % 32)] as char)
                .collect(),
        ))
    }

    pub fn from_text(text: &str) -> Option<Self> {
        if text.len() > 200 {
            return None;
        }
        let mut clean = Zeroizing::new(String::with_capacity(CODE_LEN));
        for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            if !c.is_ascii() || !CODE_LETTERS.contains(&(c as u8)) {
                return None;
            }
            clean.push(c);
        }
        (clean.len() == CODE_LEN).then_some(Self(clean))
    }

    /// `ABCDE-FGHJK-...` for the screen.
    pub fn show(&self) -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::with_capacity(CODE_LEN + 4));
        for (i, c) in self.0.chars().enumerate() {
            if i > 0 && i % 5 == 0 {
                out.push('-');
            }
            out.push(c);
        }
        out
    }

    /// Name of this exchange in the storage. Says nothing about the code itself.
    pub fn meeting_id(&self) -> String {
        hex(&derive(self.0.as_bytes(), "mytopus/pair-id/v1")[..8])
    }

    pub fn seal(&self, data: &[u8]) -> Result<Vec<u8>, KeyError> {
        let mut recipient = age::scrypt::Recipient::new(self.passphrase());
        // The code already has 125 random bits. Slowing down guesses would add nothing.
        recipient.set_work_factor(CODE_WORK);
        let encryptor =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .map_err(|_| KeyError::BadKey)?;
        let mut out = Vec::with_capacity(data.len() + 512);
        let mut writer = encryptor
            .wrap_output(&mut out)
            .map_err(|_| KeyError::BadKey)?;
        writer.write_all(data).map_err(|_| KeyError::BadKey)?;
        writer.finish().map_err(|_| KeyError::BadKey)?;
        Ok(out)
    }

    pub fn open(&self, data: &[u8], max: u64) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        let mut identity = age::scrypt::Identity::new(self.passphrase());
        identity.set_max_work_factor(CODE_WORK);
        open(&identity, data, max)
    }

    fn passphrase(&self) -> SecretString {
        SecretString::from(hex(&*derive(self.0.as_bytes(), "mytopus/pair-key/v1")))
    }
}

const CODE_WORK: u8 = 10;

impl fmt::Debug for PairCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairCode(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hkdf_matches_rfc_5869_construction() {
        // Same result as extract-then-expand written out by hand with separate calls.
        let one = |key: &[u8], data: &[u8]| -> [u8; 32] {
            let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
            mac.update(data);
            mac.finalize().into_bytes().into()
        };
        let prk = one(b"mytopus/v1", b"secret");
        assert_eq!(*derive(b"secret", "p"), one(&prk, b"p\x01"));
    }

    #[test]
    fn a_key_survives_being_typed() {
        let key = SecretKey::generate();
        let typed = key
            .expose_text()
            .to_lowercase()
            .as_bytes()
            .chunks(7)
            .map(|c| String::from_utf8(c.to_vec()).unwrap())
            .collect::<Vec<_>>()
            .join(" \n");
        assert_eq!(SecretKey::from_text(&typed).unwrap().public(), key.public());

        let mut wrong = key.expose_text().to_owned();
        let last = wrong.pop().unwrap();
        wrong.push(if last == 'Q' { 'P' } else { 'Q' });
        assert_eq!(SecretKey::from_text(&wrong).unwrap_err(), KeyError::BadKey);
        assert!(SecretKey::from_text("").is_err());
        assert!(SecretKey::from_text(&"A".repeat(5000)).is_err());
    }

    #[test]
    fn signatures() {
        let key = SecretKey::generate();
        let sig = key.sign(b"hello");
        assert!(key.public().verify(b"hello", &sig));
        assert!(!key.public().verify(b"hellp", &sig));
        assert!(!SecretKey::generate().public().verify(b"hello", &sig));
        assert!(!key.public().verify(b"hello", "00"));
        assert!(!key.public().verify(b"hello", &"é".repeat(64)));
    }

    #[test]
    fn sealed_files() {
        let (a, b) = (SecretKey::generate(), SecretKey::generate());
        let sealed = a.public().seal(b"content").unwrap();
        assert_eq!(a.open(&sealed, 100).unwrap().as_slice(), b"content");
        assert_eq!(b.open(&sealed, 100).unwrap_err(), KeyError::CantOpen);
        assert_eq!(a.open(&sealed, 3).unwrap_err(), KeyError::TooLarge);
        for i in [0, sealed.len() / 2, sealed.len() - 1] {
            let mut broken = sealed.clone();
            broken[i] ^= 1;
            assert!(a.open(&broken, 100).is_err());
        }
        assert!(a.open(&sealed[..sealed.len() - 1], 100).is_err());
        assert!(a.open(b"", 100).is_err());
    }

    /// The library adds a receiver of random length to every file, so one try is not enough.
    #[test]
    fn the_head_of_a_real_file_is_far_below_the_limit() {
        let head = |file: &[u8]| end_of_head(file).unwrap();
        let (key, vault) = (SecretKey::generate(), VaultKey::generate());
        for _ in 0..200 {
            let files = [
                key.public().seal(b"content").unwrap(),
                vault.seal(b"content").unwrap(),
            ];
            assert!(files.iter().all(|file| head(file) < MAX_HEAD * 2 / 3));
        }
        assert!(head(&PairCode::generate().seal(b"content").unwrap()) < MAX_HEAD / 2);
    }

    #[test]
    fn a_file_with_very_many_receivers_is_refused_at_once() {
        let key = SecretKey::generate();
        let sealed = key.public().seal(b"content").unwrap();
        let first = b"age-encryption.org/v1\n";
        let mut many = first.to_vec();
        many.extend(b"-> x\n\n".repeat(5_000_000));
        many.extend(&sealed[first.len()..]);
        let start = std::time::Instant::now();
        assert_eq!(key.open(&many, 100).unwrap_err(), KeyError::CantOpen);
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn vault_key_wrapping() {
        let (device, other, vault) = (
            SecretKey::generate(),
            SecretKey::generate(),
            VaultKey::generate(),
        );
        let wrapped = vault.wrap(&device.public()).unwrap();
        let opened = VaultKey::unwrap(&device, &wrapped).unwrap();
        assert_eq!(opened.id(), vault.id());
        assert!(VaultKey::unwrap(&other, &wrapped).is_err());
        let sealed = vault.seal(b"pack").unwrap();
        assert_eq!(opened.open(&sealed, 10).unwrap().as_slice(), b"pack");
    }

    #[test]
    fn a_wrapped_key_that_was_cut_off_is_noticed_without_opening_it() {
        let (holder, vault) = (SecretKey::generate().public(), VaultKey::generate());
        // The head has a random length.
        for _ in 0..20 {
            let mut wrapped = vault.wrap(&holder).unwrap();
            assert!(vault.may_be_in(&wrapped) && VaultKey::generate().may_be_in(&wrapped));
            assert!((0..wrapped.len()).all(|len| !vault.may_be_in(&wrapped[..len])));
            assert!((1..wrapped.len()).all(|from| !vault.may_be_in(&wrapped[from..])));
            wrapped.push(0);
            assert!(!vault.may_be_in(&wrapped));
        }
        assert!(!vault.may_be_in(&holder.seal(b"something else").unwrap()));
    }

    #[test]
    fn pair_codes() {
        let code = PairCode::generate();
        let shown = code.show();
        assert_eq!(shown.len(), CODE_LEN + 4);
        let typed = PairCode::from_text(&format!(" {} ", shown.to_lowercase())).unwrap();
        assert_eq!(typed.meeting_id(), code.meeting_id());
        let sealed = code.seal(b"hi").unwrap();
        assert_eq!(typed.open(&sealed, 10).unwrap().as_slice(), b"hi");
        assert!(PairCode::generate().open(&sealed, 10).is_err());
        assert!(PairCode::from_text("ABC").is_none());
        assert!(PairCode::from_text(&"U".repeat(25)).is_none());
        assert_eq!(
            PairCode::from_text(&"oil".repeat(8).chars().chain(['1']).collect::<String>())
                .unwrap()
                .show()
                .as_str(),
            "01101-10110-11011-01101-10111"
        );
    }

    #[test]
    fn debug_hides_secrets() {
        let key = SecretKey::generate();
        let shown = format!(
            "{key:?} {:?} {:?}",
            VaultKey::generate(),
            PairCode::generate()
        );
        assert!(!shown.contains("AGE-SECRET"));
        assert!(shown.contains("hidden"));
    }
}
