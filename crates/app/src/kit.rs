//! The recovery kit: one key that opens the brain when all computers are lost.
//!
//! It is only ever in memory here. The person saves it, and proves that by typing its end.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use mytopus_core::keys::SecretKey;
use mytopus_core::setup::{keep_keys_of, kit_fits, kit_opens, replace_kit};
use mytopus_core::store::now_ms;
use qrcode::{Color, EcLevel, QrCode};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::brain::check_member;
use crate::config::Config;
use crate::copy::Told;
use crate::error::{Answer, ApiError, Code};
use crate::{Brain, Inner, hold};

const START: &str = "AGE-SECRET-KEY-PQ-1";
/// Letters after the start.
const LETTERS: usize = 58;
/// Letters that the person types to show that the kit was saved.
const TYPED: usize = 6;

/// A kit that was shown to the person, but not confirmed yet.
pub(crate) struct NewKit {
    key: SecretKey,
    /// The brain was made with it. Otherwise it replaces the kit that is valid now.
    is_first: bool,
}

impl NewKit {
    pub fn first(key: SecretKey) -> Self {
        Self {
            key,
            is_first: true,
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct NewKitAnswer {
    pub kit: Kit,
}

/// What the screens show of a kit.
#[derive(Debug, Serialize)]
pub(crate) struct Kit {
    key: String,
    groups: Vec<String>,
    qr: String,
    ask: &'static str,
    file_name: &'static str,
    file_text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConfirmRequest {
    typed: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TestRequest {
    key: Zeroizing<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct TestAnswer {
    /// It is the kit of this brain that is valid now.
    works: bool,
    /// Whether it also opens the encrypted copy: `off` if there is no copy.
    copy: &'static str,
    /// Why it does not.
    problem: Option<ApiError>,
}

pub(crate) fn day(ms: i64) -> String {
    match OffsetDateTime::from_unix_timestamp(ms / 1000) {
        Ok(t) => format!("{:04}-{:02}-{:02}", t.year(), u8::from(t.month()), t.day()),
        Err(_) => "an unknown day".into(),
    }
}

fn groups(key: &str) -> Vec<String> {
    let rest = key.strip_prefix(START).unwrap_or(key);
    let letters: Vec<char> = rest.chars().collect();
    let groups = letters.chunks(6).map(|c| c.iter().collect::<String>());
    [START.to_owned()].into_iter().chain(groups).collect()
}

impl Kit {
    pub fn of(key: &SecretKey, computer: &str) -> Self {
        let text = key.expose_text();
        let groups = groups(text);
        let file_text = format!(
            "MYTOPUS RECOVERY KIT\n\
             ====================\n\
             \n\
             This key opens your brain when all your computers are lost, stolen or broken.\n\
             Nobody can make it again for you, not even the makers of Mytopus.\n\
             \n\
             Your recovery key:\n\
             \n    {text}\n\
             \n\
             The same key in groups, to read it or type it:\n\
             \n    {grouped}\n\
             \n\
             KEEP IT SAFE\n\
             - Keep it in two places, for example printed at home and in a password manager.\n\
             - Whoever has this key and gets your encrypted copy can read everything in it.\n\
             - So never send it to anybody, and don't keep it next to the encrypted copy.\n\
             \n\
             HOW TO USE IT\n\
             1. Install Mytopus on a computer: https://github.com/ali-risha/mytopus\n\
             2. Start it and choose to get your brain back with a recovery kit.\n\
             3. Choose the place where your encrypted copy is, and enter this key.\n\
             \n\
             Without Mytopus, the free program \"age\" opens the copy too. How to do that is\n\
             written in the file docs/recovery-by-hand.md at the address above.\n\
             \n\
             Made on {day} on the computer \"{computer}\".\n",
            grouped = groups.join(" "),
            day = day(now_ms()),
        );
        Self {
            key: text.to_owned(),
            qr: qr(text),
            groups,
            ask: "Type the last 6 letters",
            file_name: "Mytopus recovery kit.txt",
            file_text: if cfg!(windows) {
                file_text.replace('\n', "\r\n")
            } else {
                file_text
            },
        }
    }
}

/// A QR code as a small picture.
pub(crate) fn qr(text: &str) -> String {
    let code = QrCode::with_error_correction_level(text, EcLevel::M)
        .expect("a short text fits into a QR code");
    let width = code.width();
    let mut path = String::new();
    for (i, color) in code.to_colors().into_iter().enumerate() {
        if color == Color::Dark {
            // A border of four light fields belongs to every QR code.
            let (x, y) = (i % width + 4, i / width + 4);
            write!(path, "M{x} {y}h1v1h-1z").expect("writing to memory does not fail");
        }
    }
    let side = width + 8;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" \
         shape-rendering=\"crispEdges\"><path fill=\"#fff\" d=\"M0 0h{side}v{side}H0z\"/>\
         <path fill=\"#000\" d=\"{path}\"/></svg>"
    )
}

/// Letters that never appear in a key, and what a person who reads them most likely sees.
fn read_letter(c: char) -> Option<char> {
    match c.to_ascii_uppercase() {
        'O' => Some('0'),
        'I' | '1' => Some('L'),
        'B' => Some('8'),
        c if c.is_ascii_alphanumeric() => Some(c),
        _ => None,
    }
}

/// Read a key that a person typed or pasted. The whole text of the kit works too.
pub(crate) fn read_key(typed: &str) -> Answer<SecretKey> {
    let wrong = |message: &str| {
        ApiError::new(Code::Wrong, message)
            .hint("Compare every group with your recovery kit, or paste the whole key.")
    };
    let text: Zeroizing<String> = Zeroizing::new(
        typed
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_ascii_uppercase())
            .collect(),
    );
    let rest = match text.find(START) {
        Some(at) => &text[at + START.len()..],
        // The start is always the same, so somebody may have left it out.
        None if !text.contains("SECRET") => &text[..],
        None => return Err(wrong("This is not a recovery key.")),
    };
    let letters: Zeroizing<String> =
        Zeroizing::new(rest.chars().filter_map(read_letter).take(LETTERS).collect());
    if letters.len() < LETTERS {
        return Err(wrong("This recovery key is not complete."));
    }
    let key = Zeroizing::new(format!("{START}{}", letters.as_str()));
    SecretKey::from_text(&key).map_err(|_| wrong("This recovery key has a typing mistake in it."))
}

impl Inner {
    pub(crate) fn recovery_new(&self) -> Answer<NewKitAnswer> {
        let computer = self.brain(|brain| Ok(brain.show().computer(brain.store.me())))?;
        let key = SecretKey::generate();
        let kit = Kit::of(&key, &computer);
        *hold(&self.kit) = Some(NewKit {
            key,
            is_first: false,
        });
        Ok(NewKitAnswer { kit })
    }

    pub(crate) fn recovery_confirm(&self, request: ConfirmRequest) -> Answer<Told> {
        self.check_ready()?;
        let mut waiting = hold(&self.kit);
        let Some(kit) = &*waiting else {
            return Err(
                ApiError::new(Code::NotReady, "There is no new recovery kit to confirm.")
                    .hint("Make a new recovery kit."),
            );
        };
        let typed: String = request.typed.chars().filter_map(read_letter).collect();
        let text = kit.key.expose_text();
        if typed.len() != TYPED || !text.ends_with(&typed) {
            return Err(
                ApiError::new(Code::Wrong, "These are not the last 6 letters of the key.")
                    .hint("Look at the kit that you saved, not at an older one."),
            );
        }
        let home = &self.places.home;
        let mut told = Told { told: true };
        if !kit.is_first {
            told = self.own_brain(|brain| {
                self.change_members(brain, |brain| {
                    check_member(brain.store)?;
                    // Perhaps only the last step has failed before.
                    if !kit_fits(brain.store, &kit.key) {
                        replace_kit(brain.store, brain.ring, &kit.key)?;
                    }
                    // The person knows about it, so this computer does not have to tell them.
                    Config::change(home, |config| {
                        if let Some(known) = &mut config.known_keys {
                            known.kits = BTreeSet::from([kit.key.public().kit_id()]);
                        }
                    })
                })
            })?;
            self.signal.changed();
        }
        Config::change(home, |config| config.kit_saved = true)?;
        *waiting = None;
        Ok(told)
    }

    /// This computer never got some keys, for example because it was out for a while. The kit can
    /// open them. Returns whether there are more keys now.
    fn keep_keys_of(&self, brain: &mut Brain, kit: &SecretKey) -> bool {
        let before = brain.ring.keys().count();
        if kit_fits(brain.store, kit)
            && let Ok(remote) = self.remote(&brain.config)
        {
            // If this does not work, then it is as before.
            let _ = keep_keys_of(kit, brain.store, brain.ring, &*remote);
        }
        brain.ring.keys().count() > before
    }

    pub(crate) fn recovery_test(&self, request: TestRequest) -> Answer<TestAnswer> {
        let key = read_key(&request.key)?;
        let (works, config, vault, newest, reached) = self.own_brain(|brain| {
            // Perhaps this kit was made on another computer, or it was replaced there.
            let mut reached = self.catch_up(brain).and_then(|()| self.check_locked());
            if reached.is_err() && self.keep_keys_of(brain, &key) {
                reached = self.catch_up(brain).and_then(|()| self.check_locked());
            }
            brain.store.refresh()?;
            let store = &*brain.store;
            let newest = brain.ring.current(&store.state().membership);
            Ok((
                kit_fits(store, &key),
                brain.config.clone(),
                store.vault().clone(),
                newest.map(|key| key.id().clone()),
                reached,
            ))
        })?;
        let without_copy = TestAnswer {
            works,
            copy: "off",
            problem: None,
        };
        if !works {
            // Without the newest changes, it could also be a kit that is too new for this computer.
            // The person must not throw it away.
            return reached.map(|()| without_copy);
        }
        if config.place.is_none() {
            return Ok(without_copy);
        }
        let opened = match (reached, newest) {
            (Err(problem), _) => Err(problem),
            // After a new kit, the next copy brings a new vault key. Until then there is none.
            (Ok(()), None) => Ok(false),
            (Ok(()), Some(newest)) => self
                .remote(&config)
                .and_then(|remote| Ok(kit_opens(&*remote, &key, &vault, &newest)?)),
        };
        let problem = match opened {
            Ok(true) => None,
            Ok(false) => {
                // Most likely the kit is so new that the copy has not heard of it yet.
                self.signal.copy_now();
                Some(
                    ApiError::new(
                        Code::Changed,
                        "The encrypted copy does not know this recovery kit yet.",
                    )
                    .hint("Mytopus is updating the copy now. Test the kit again in a minute."),
                )
            }
            Err(e) => Some(e),
        };
        Ok(TestAnswer {
            works,
            copy: if problem.is_none() { "works" } else { "failed" },
            problem,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_can_be_typed_in_many_ways() {
        let key = SecretKey::generate();
        let text = key.expose_text();
        assert_eq!(text.len(), START.len() + LETTERS);
        let kit = Kit::of(&key, "Laptop");
        assert_eq!(kit.groups.concat(), text);
        for typed in [
            text.to_owned(),
            text.to_lowercase(),
            kit.groups.join(" "),
            text[START.len()..].to_owned(),
            text[START.len()..].replace('0', "o").replace('L', "1"),
            kit.file_text.clone(),
        ] {
            let read = read_key(&typed).unwrap();
            assert_eq!(read.expose_text(), text, "{typed}");
        }
    }

    #[test]
    fn mistakes_are_found() {
        let key = SecretKey::generate();
        let text = key.expose_text();
        let last = if text.ends_with('Q') { "P" } else { "Q" };
        let typo = format!("{}{last}", &text[..text.len() - 1]);
        for typed in ["", "hello", &typo, &text[..text.len() - 2]] {
            assert_eq!(read_key(typed).unwrap_err().code, Code::Wrong, "{typed}");
        }
    }

    #[test]
    fn days() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(1_798_243_200_000), "2026-12-26");
    }

    #[test]
    fn pictures_are_plain() {
        let picture = qr("ABCDE-FGHJK");
        assert!(picture.starts_with("<svg xmlns=") && picture.ends_with("</svg>"));
        assert!(!picture.contains("<script") && !picture.contains("href"));
    }
}
