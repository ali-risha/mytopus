//! Reads lines that can have any length, without keeping more than a limit in memory.

use std::io::{BufRead, BufReader, ErrorKind, Read};

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// Without the sign at its end.
    Text(Vec<u8>),
    /// It was longer than the limit, so it was skipped.
    TooLong,
    /// Nothing comes any more.
    End,
}

pub struct Lines<R> {
    input: BufReader<R>,
    max: usize,
}

impl<R: Read> Lines<R> {
    pub fn new(input: R, max: usize) -> Self {
        Self {
            input: BufReader::new(input),
            max,
        }
    }

    /// Waits for the next line. The last one does not need a line end.
    pub fn read(&mut self) -> Line {
        let mut line = Vec::new();
        let mut is_too_long = false;
        loop {
            let part = match self.input.fill_buf() {
                Ok(part) => part,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                // The other side is gone. That is the same as the end.
                Err(_) => &[],
            };
            if part.is_empty() && line.is_empty() && !is_too_long {
                return Line::End;
            }
            let end = part.iter().position(|byte| *byte == b'\n');
            let text = &part[..end.unwrap_or(part.len())];
            if is_too_long || line.len() + text.len() > self.max {
                is_too_long = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(text);
            }
            let is_last = part.is_empty();
            let used = end.map_or(part.len(), |end| end + 1);
            self.input.consume(used);
            if end.is_some() || is_last {
                return if is_too_long {
                    Line::TooLong
                } else {
                    Line::Text(line)
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(input: &[u8], max: usize) -> Vec<Line> {
        let mut lines = Lines::new(input, max);
        let mut all = Vec::new();
        loop {
            match lines.read() {
                Line::End => return all,
                line => all.push(line),
            }
        }
    }

    fn text(text: &str) -> Line {
        Line::Text(text.into())
    }

    #[test]
    fn lines_come_one_by_one() {
        assert_eq!(all(b"", 9), []);
        assert_eq!(all(b"one\ntwo\n", 9), [text("one"), text("two")]);
        assert_eq!(all(b"\n\r\nlast", 9), [text(""), text("\r"), text("last")]);
        // Nothing comes back to life after the end.
        let mut lines = Lines::new(&b"x"[..], 9);
        assert_eq!(lines.read(), text("x"));
        assert_eq!([lines.read(), lines.read()], [Line::End, Line::End]);
    }

    #[test]
    fn a_line_that_is_too_long_is_skipped() {
        assert_eq!(
            all(b"12345\n123456\n1\n", 5),
            [text("12345"), Line::TooLong, text("1")]
        );
        // Also when it is much longer than everything that is read at once, and at the very end.
        let long = "x".repeat(100_000);
        let input = format!("{long}\nfine\n{long}");
        let expected = [Line::TooLong, text("fine"), Line::TooLong];
        assert_eq!(all(input.as_bytes(), 99_999), expected);
        assert_eq!(
            all(input.as_bytes(), 100_000),
            [text(&long), text("fine"), text(&long)]
        );
    }

    #[test]
    fn a_broken_connection_is_the_end() {
        struct Broken(u8);
        impl Read for Broken {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => Err(ErrorKind::Interrupted.into()),
                    2 => {
                        buf[..3].copy_from_slice(b"a\nb");
                        Ok(3)
                    }
                    _ => Err(ErrorKind::BrokenPipe.into()),
                }
            }
        }
        let mut lines = Lines::new(Broken(0), 9);
        assert_eq!([lines.read(), lines.read()], [text("a"), text("b")]);
        assert_eq!([lines.read(), lines.read()], [Line::End, Line::End]);
    }
}
