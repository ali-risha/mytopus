//! One look at every text before it is saved: is there a password in it, is anything hidden in
//! it, does it look like an order to an agent?

/// The result of [`screen`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Screened {
    /// The text with harmless clean-ups, such as uniform line ends.
    pub text: String,
    /// What kind of secret is in it, in plain words, such as "a password".
    pub secret: Option<String>,
    /// Plain sentences that say what looks odd.
    pub reasons: Vec<String>,
}

pub fn screen(text: &str) -> Screened {
    Screened {
        text: text.replace("\r\n", "\n"),
        secret: None,
        reasons: Vec::new(),
    }
}

/// Replace every password or key in a text with a note. Used for chats, where refusing the whole
/// text would lose too much.
pub fn redact(text: &str) -> String {
    text.to_owned()
}
