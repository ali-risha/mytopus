//! Reads an event stream, the form in which web servers send several messages in one answer. The
//! rules are those of the HTML standard, section "Server-sent events".

use std::io::{self, BufRead, BufReader, ErrorKind, Read};
use std::time::Duration;

pub struct Events<R> {
    input: BufReader<R>,
    /// The most bytes that one message may have.
    max: usize,
    is_first_line: bool,
    /// The last line ended with a carriage return, so a line feed may still belong to it.
    may_skip_line_feed: bool,
    /// Where the stream can go on after a break. The server decides what is in it.
    pub last_id: Option<String>,
    /// How long the server wants us to wait before we come back after a break.
    pub retry: Option<Duration>,
}

impl<R: Read> Events<R> {
    pub fn new(input: R, max: usize) -> Self {
        Self {
            input: BufReader::new(input),
            max,
            is_first_line: true,
            may_skip_line_feed: false,
            last_id: None,
            retry: None,
        }
    }

    /// Waits for the next message. `None` is the end of the stream. A message that is not complete
    /// at the end does not count.
    pub fn next(&mut self) -> io::Result<Option<String>> {
        let mut data: Option<String> = None;
        let mut kind = String::new();
        let mut id = self.last_id.clone();
        while let Some(line) = self.line()? {
            if line.is_empty() {
                self.last_id.clone_from(&id);
                let is_message = matches!(kind.as_str(), "" | "message");
                kind.clear();
                // Servers send events without any data so that we know an id early.
                match data.take().filter(|data| is_message && !data.is_empty()) {
                    Some(data) => return Ok(Some(data)),
                    None => continue,
                }
            }
            let (field, value) = line.split_once(':').unwrap_or((&line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "data" => match &mut data {
                    None => data = Some(value.to_owned()),
                    Some(data) if data.len() + value.len() < self.max => {
                        data.push('\n');
                        data.push_str(value);
                    }
                    Some(_) => return Err(ErrorKind::FileTooLarge.into()),
                },
                "event" => value.clone_into(&mut kind),
                "id" if !value.contains('\0') => {
                    id = Some(value.to_owned()).filter(|id| !id.is_empty());
                }
                "retry" if value.bytes().all(|byte| byte.is_ascii_digit()) => {
                    let wait = value.parse().ok().map(Duration::from_millis);
                    self.retry = wait.or(self.retry);
                }
                // Lines that begin with a colon only keep the connection alive.
                _ => {}
            }
        }
        Ok(None)
    }

    /// One line without its end, which can be CR, LF or both. `None` after the last one.
    fn line(&mut self) -> io::Result<Option<String>> {
        let mut line = Vec::new();
        loop {
            let part = match self.input.fill_buf() {
                Ok(part) => part,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if part.is_empty() {
                return Ok(None);
            }
            if self.may_skip_line_feed {
                self.may_skip_line_feed = false;
                if part.first() == Some(&b'\n') {
                    self.input.consume(1);
                    continue;
                }
            }
            let end = part.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
            let text = part.get(..end.unwrap_or(part.len())).unwrap_or(part);
            if line.len() + text.len() > self.max {
                return Err(ErrorKind::FileTooLarge.into());
            }
            line.extend_from_slice(text);
            let Some(end) = end else {
                let used = part.len();
                self.input.consume(used);
                continue;
            };
            self.may_skip_line_feed = part.get(end) == Some(&b'\r');
            self.input.consume(end + 1);
            let line = String::from_utf8(line).map_err(|_| ErrorKind::InvalidData)?;
            let is_first = std::mem::take(&mut self.is_first_line);
            return Ok(Some(match line.strip_prefix('\u{feff}') {
                Some(rest) if is_first => rest.to_owned(),
                _ => line,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives its bytes in parts of this size, as a network does.
    struct Parts<'a>(&'a [u8], usize);

    impl Read for Parts<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let size = self.1.min(buf.len()).min(self.0.len());
            self.0.read(&mut buf[..size])
        }
    }

    /// Reads the text in parts of different sizes, which must not make a difference.
    fn read(text: &str) -> (Vec<String>, Option<String>, Option<Duration>) {
        let mut results = [1, 2, 3, 7, 10_000].map(|size| {
            let mut events = Events::new(Parts(text.as_bytes(), size), 1_000);
            let mut all = Vec::new();
            while let Some(data) = events.next().unwrap() {
                all.push(data);
            }
            assert_eq!(events.next().unwrap(), None);
            (all, events.last_id, events.retry)
        });
        for result in &results {
            assert_eq!(result, &results[0], "{text}");
        }
        std::mem::take(&mut results[0])
    }

    #[test]
    fn messages_come_one_by_one() {
        for (text, expected) in [
            ("", vec![]),
            ("data: a\n\ndata:b\n\n", vec!["a", "b"]),
            (
                "event: message\r\ndata: {\"x\": 1}\r\n\r\n",
                vec!["{\"x\": 1}"],
            ),
            ("data: a\rdata: b\r\rdata: c\r\r", vec!["a\nb", "c"]),
            ("data: a\r\n\ndata: b\n\r\n", vec!["a", "b"]),
            ("\u{feff}data: a\n\n", vec!["a"]),
            ("data:  two  \n\n", vec![" two  "]),
            (": still here\n\ndata: é文\n: here\n\n", vec!["é文"]),
            ("data: one\ndata\ndata: two\n\n", vec!["one\n\ntwo"]),
            // Other kinds of events are not for us, and neither are unknown fields.
            ("event: ping\ndata: x\n\ndata: y\nother: z\n\n", vec!["y"]),
            ("event: endpoint\ndata: /x\n\n", vec![]),
            ("Data: x\n data: y\n\n", vec![]),
            ("data\n\ndata:\n\n", vec![]),
            // The end came too early.
            ("data: a\n\ndata: b\n", vec!["a"]),
            ("data: a", vec![]),
        ] {
            assert_eq!(read(text).0, expected, "{text:?}");
        }
    }

    #[test]
    fn where_to_go_on_after_a_break() {
        for (text, id, retry) in [
            ("id: 1\ndata: a\n\n", Some("1"), None),
            // An event without data still counts, and an id stays until there is a new one.
            ("id: 7/x y\nretry: 250\ndata:\n\n", Some("7/x y"), Some(250)),
            ("id: 1\ndata: a\n\ndata: b\n\n", Some("1"), None),
            ("id: 1\ndata: a\n\nid\ndata: b\n\n", None, None),
            ("id: 1\ndata: a\n\nid: 2\0\ndata: b\n\n", Some("1"), None),
            // The last event was not complete.
            ("id: 1\ndata: a\n\nid: 2\ndata: b\n", Some("1"), None),
            ("retry: 1x\n\nretry: -5\n\nretry:\n\n", None, None),
            ("retry: 5\nretry\nretry: x\n\n", None, Some(5)),
            ("retry: 99999999999999999999999\n\n", None, None),
        ] {
            let (_, last_id, wait) = read(text);
            assert_eq!(last_id.as_deref(), id, "{text:?}");
            assert_eq!(wait, retry.map(Duration::from_millis), "{text:?}");
        }
    }

    #[test]
    fn hostile_streams_are_refused() {
        let long_line = format!("data: {}\n\n", "x".repeat(1_000));
        let many_lines = "data: xxxxxxxxx\n".repeat(101);
        let no_end = "x".repeat(5_000);
        for text in [&long_line, &many_lines, &no_end] {
            let error = Events::new(text.as_bytes(), 1_000).next().unwrap_err();
            assert_eq!(error.kind(), ErrorKind::FileTooLarge);
        }
        let fits = format!("data: {}\n\n", "x".repeat(994));
        assert_eq!(read(&fits).0, ["x".repeat(994)]);
        let broken = Events::new(&b"data: \xff\n\n"[..], 1_000).next();
        assert_eq!(broken.unwrap_err().kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn a_broken_connection_is_an_error() {
        struct Broken(bool);
        impl Read for Broken {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(ErrorKind::ConnectionReset.into());
                }
                let text = b"id: 5\ndata: a\n\nda";
                buf[..text.len()].copy_from_slice(text);
                Ok(text.len())
            }
        }
        let mut events = Events::new(Broken(false), 1_000);
        assert_eq!(events.next().unwrap().as_deref(), Some("a"));
        assert!(events.next().is_err());
        assert_eq!(events.last_id.as_deref(), Some("5"));
    }
}
