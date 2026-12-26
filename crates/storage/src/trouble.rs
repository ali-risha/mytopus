//! What can go wrong with a connection: when trying again may help, how long to wait, and how to
//! say it in plain words.

use std::io::{self, ErrorKind};
use std::net::{SocketAddr, TcpStream};
use std::thread;
use std::time::Duration;

use mytopus_core::remote::RemoteError;

/// Every step gets this much time, plus a second for every [`SLOWEST`] bytes, but never more than
/// [`MOST_TIME`].
const BASE_TIME: Duration = Duration::from_secs(300);
const SLOWEST: u64 = 10_000;
const MOST_TIME: Duration = Duration::from_secs(24 * 60 * 60);
/// More network addresses than any server needs. A strange answer of a name server must not keep
/// us busy for hours.
const MAX_ADDRESSES: usize = 8;

/// Something went wrong. If `passing` is set, trying again may help.
#[derive(Debug)]
pub(crate) struct Trouble {
    pub(crate) error: RemoteError,
    pub(crate) passing: bool,
}

impl Trouble {
    pub(crate) fn passing(error: RemoteError) -> Trouble {
        Trouble {
            error,
            passing: true,
        }
    }
}

impl From<RemoteError> for Trouble {
    fn from(error: RemoteError) -> Trouble {
        Trouble {
            error,
            passing: false,
        }
    }
}

/// Try again a few times if the trouble may pass, with growing pauses. The pauses differ a
/// little by chance, so that several computers don't all come back at the same moment.
pub(crate) fn patiently<T>(
    mut attempt: impl FnMut() -> Result<T, Trouble>,
) -> Result<T, RemoteError> {
    for pause in [300, 900, 2700] {
        match attempt() {
            Ok(done) => return Ok(done),
            Err(trouble) if !trouble.passing => return Err(trouble.error),
            Err(_) => {
                let mut chance = [0];
                // Without random numbers the pauses are just all the same.
                let _ = getrandom::fill(&mut chance);
                thread::sleep(Duration::from_millis(pause + u64::from(chance[0])));
            }
        }
    }
    attempt().map_err(|trouble| trouble.error)
}

/// How the last step of saving a file ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Done,
    /// The name belongs to another file.
    Taken,
    /// The server does not know how to do this.
    Unsupported,
}

/// Do the last step of saving a file, patiently. If the connection breaks at this moment, nobody
/// knows whether the server did it, and trying again would only say "the name is taken". So
/// `holds` looks whether our content is there. `step` is told whether an earlier try broke off.
pub(crate) fn settle(
    mut step: impl FnMut(bool) -> Result<Outcome, Trouble>,
    holds: impl Fn() -> bool,
) -> Result<Outcome, RemoteError> {
    let mut unsure = false;
    patiently(|| {
        let result = step(unsure);
        if unsure && !matches!(result, Ok(Outcome::Done)) && holds() {
            return Ok(Outcome::Done);
        }
        unsure |= matches!(&result, Err(trouble) if trouble.passing);
        result
    })
}

/// How long a step may take that moves this many bytes.
pub(crate) fn time_for(bytes: u64) -> Duration {
    BASE_TIME
        .saturating_add(Duration::from_secs(bytes / SLOWEST))
        .min(MOST_TIME)
}

/// Find the first of these network addresses at which somebody answers. If nobody does, the first
/// address tells the reason, because the system puts the most promising one first. Nothing comes
/// back if there are no addresses.
pub(crate) fn knock(
    addresses: impl Iterator<Item = SocketAddr>,
    time: Duration,
    host: &str,
) -> Option<Result<SocketAddr, Trouble>> {
    let mut reason = None;
    for address in addresses.take(MAX_ADDRESSES) {
        match TcpStream::connect_timeout(&address, time) {
            Ok(_) => return Some(Ok(address)),
            Err(error) => {
                reason.get_or_insert_with(|| match error.kind() {
                    // The system has knocked several times by now. More tries would only let the
                    // person wait for longer.
                    ErrorKind::TimedOut => nobody_there(host).into(),
                    _ => explain_io(&error, host),
                });
            }
        }
    }
    reason.map(Err)
}

/// Say in plain words why there is no connection.
pub(crate) fn explain_io(error: &io::Error, host: &str) -> Trouble {
    let unknown_name = match error.raw_os_error() {
        Some(code) => cfg!(windows) && (11001..=11004).contains(&code),
        None => error.to_string().contains("lookup address information"),
    };
    if unknown_name {
        return not_found(host).into();
    }
    match error.kind() {
        // Linux and Mac say "host unreachable" about a computer at home that is switched off.
        ErrorKind::ConnectionRefused | ErrorKind::HostUnreachable => nobody_there(host).into(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => too_slow(host),
        ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe
        | ErrorKind::NotConnected
        | ErrorKind::UnexpectedEof => broke_off(host),
        ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => {
            RemoteError::Unreachable(format!(
                "there is no way to {host}. Is this computer connected to the internet, and is the \
             server switched on?"
            ))
            .into()
        }
        _ => RemoteError::Unreachable(format!(
            "the connection to {host} did not work. Please check the address and your internet \
             connection"
        ))
        .into(),
    }
}

pub(crate) fn not_found(host: &str) -> RemoteError {
    RemoteError::Unreachable(format!(
        "the address {host} was not found. Please check the spelling and your internet connection"
    ))
}

pub(crate) fn nobody_there(host: &str) -> RemoteError {
    RemoteError::Unreachable(format!(
        "nothing answers at {host}. Is the server switched on, and is the address right?"
    ))
}

pub(crate) fn too_slow(host: &str) -> Trouble {
    Trouble::passing(RemoteError::Unreachable(format!(
        "{host} took too long to answer. Please try again later"
    )))
}

pub(crate) fn broke_off(host: &str) -> Trouble {
    Trouble::passing(RemoteError::Unreachable(format!(
        "the connection to {host} broke off"
    )))
}

pub(crate) fn not_understood(host: &str) -> RemoteError {
    RemoteError::Other(format!(
        "{host} gave an answer that Mytopus does not understand. Please check the address"
    ))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn patience_has_an_end() {
        let count = Cell::new(0);
        let attempt = |good_at: u32| {
            let count = &count;
            count.set(0);
            move || {
                count.set(count.get() + 1);
                if count.get() == good_at {
                    Ok(good_at)
                } else {
                    Err(too_slow("example.org"))
                }
            }
        };
        assert_eq!(patiently(attempt(2)).unwrap(), 2);
        assert_eq!(count.get(), 2);
        assert!(patiently(attempt(99)).is_err());
        assert_eq!(count.get(), 4);

        count.set(0);
        let hopeless = patiently::<()>(|| {
            count.set(count.get() + 1);
            Err(not_found("example.org").into())
        });
        assert!(hopeless.is_err());
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn the_last_step_is_checked_if_nobody_knows() {
        // Works at once: nobody has to look.
        let done = settle(|_| Ok(Outcome::Done), || panic!("no need to look"));
        assert_eq!(done.unwrap(), Outcome::Done);
        // Somebody else was faster, and our first try did not break off.
        let taken = settle(|_| Ok(Outcome::Taken), || panic!("no need to look"));
        assert_eq!(taken.unwrap(), Outcome::Taken);
        // The first try worked, but we never heard of it.
        for (holds, expected) in [(true, Outcome::Done), (false, Outcome::Taken)] {
            let mut tries = 0;
            let result = settle(
                |unsure| {
                    tries += 1;
                    assert_eq!(unsure, tries > 1);
                    if unsure {
                        Ok(Outcome::Taken)
                    } else {
                        Err(broke_off("example.org"))
                    }
                },
                || holds,
            );
            assert_eq!(result.unwrap(), expected);
            assert_eq!(tries, 2);
        }
    }

    #[test]
    fn big_files_get_more_time() {
        assert_eq!(time_for(0), BASE_TIME);
        assert_eq!(time_for(100_000_000), Duration::from_secs(10_300));
        assert_eq!(time_for(u64::MAX), MOST_TIME);
    }

    #[test]
    fn the_first_address_that_answers_is_taken() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let open = listener.local_addr().unwrap();
        // Nobody listens at the own port of a client, and no other test can take it.
        let client = TcpStream::connect(open).unwrap();
        let closed = client.local_addr().unwrap();
        let knock = |addresses: &[SocketAddr], millis| {
            let time = Duration::from_millis(millis);
            super::knock(addresses.iter().copied(), time, "nas.example")
        };
        assert_eq!(knock(&[closed, open], 1_000).unwrap().unwrap(), open);
        assert!(knock(&[], 1_000).is_none());

        // The first address counts, whatever is wrong with the others. The second one here is
        // reserved for documentation, and many computers have no way to it at all.
        let nobody = "[2001:db8::1]:22".parse().unwrap();
        for addresses in [&[closed][..], &[closed, nobody]] {
            let trouble = knock(addresses, 100).unwrap().unwrap_err();
            let text = trouble.error.to_string();
            assert!(text.contains("nothing answers at nas.example"), "{text}");
            assert!(!trouble.passing);
        }

        // Far too many addresses.
        let mut many = vec![closed; MAX_ADDRESSES];
        many.push(open);
        assert!(knock(&many, 20).unwrap().is_err());
    }

    #[test]
    fn broken_connections_are_explained() {
        for (kind, words, passing) in [
            (ErrorKind::ConnectionRefused, "nothing answers", false),
            (ErrorKind::HostUnreachable, "switched on", false),
            (ErrorKind::ConnectionReset, "broke off", true),
            (ErrorKind::TimedOut, "too long", true),
            (ErrorKind::NetworkUnreachable, "connected to the", false),
            (ErrorKind::InvalidInput, "did not work", false),
        ] {
            let trouble = explain_io(&kind.into(), "nas.example");
            let text = trouble.error.to_string();
            assert!(text.contains(words), "{text}");
            assert!(text.contains("nas.example"), "{text}");
            assert_eq!(trouble.passing, passing, "{text}");
        }
        let lookup = io::Error::other("failed to lookup address information: Name not known");
        let trouble = explain_io(&lookup, "nas.example");
        assert!(trouble.error.to_string().contains("was not found"));
    }
}
