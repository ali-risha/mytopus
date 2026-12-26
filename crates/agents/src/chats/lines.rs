//! Reads chat files that hold one JSON object per line, packed (zstd) or not.
//!
//! Such files can be huge, damaged or half written, and an agent may be adding to them right now.
//! So they are read line by line with fixed limits, and a line that makes no sense is skipped.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, ErrorKind, Read};
use std::path::Path;

use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use serde_json::Value;

use super::builder::Builder;
use super::files;
use crate::AgentError;

/// Longest line that is read. Pictures inside a message make lines very long.
const LONGEST_LINE: u64 = 64 * 1024 * 1024;
/// Most values in one line. Each needs far more memory than its text, so a small hostile line of
/// `[0,0,0,…]` could otherwise fill the memory.
const MOST_VALUES: usize = 2_000_000;
/// Reading buffer, and how much memory is kept from one line to the next.
const BUFFER: usize = 64 * 1024;

/// How much a packed file may unpack to: at least [`UNPACKED_ANYWAY`], and above that so many
/// times its own size. Real chats shrink to between a fifth and a fiftieth. A file that grows
/// much more was made to fill the memory or the time of whoever opens it.
const UNPACKED_ANYWAY: u64 = 64 * 1024 * 1024;
const UNPACKED_TIMES: u64 = 200;
const UNPACKED_AT_MOST: u64 = 4 * 1024 * 1024 * 1024;

/// What a reader does with the lines of a chat file.
pub trait Collector {
    /// Take one JSON object. Returns whether it is a kind of line that belongs to this agent's
    /// chats, no matter if it was used.
    fn take(&mut self, line: &Value) -> bool;
    fn chat(&mut self) -> &mut Builder;
}

/// Reads a whole chat file. Fails if nothing in it is familiar.
pub fn read(base: &Path, path: &Path, into: &mut impl Collector) -> Result<(), AgentError> {
    let mut lines = Lines::open(base, path)?;
    let mut familiar = false;
    let mut strange = false;
    while let Some(line) = lines.next().map_err(|e| files::io_error(path, e))? {
        let (bytes, whole) = match line {
            Line::Whole(bytes) => (bytes, true),
            Line::Unfinished(bytes) => (bytes, false),
            Line::TooLong => {
                strange = true;
                into.chat()
                    .note("Mytopus left out one entry here, because it is too large.");
                continue;
            }
            Line::TooMuch => {
                strange = true;
                into.chat()
                    .note("Mytopus left out the rest of this chat, because it is too large.");
                break;
            }
        };
        if bytes.trim_ascii().is_empty() {
            continue;
        }
        match parse(bytes) {
            Some(value) if value.is_object() && into.take(&value) => familiar = true,
            // The agent may be writing the last line at this moment.
            None if !whole && bytes.starts_with(b"{") => {}
            _ => strange = true,
        }
    }
    if strange && !familiar {
        return Err(files::unknown(path, "nothing in it looks like a chat"));
    }
    Ok(())
}

/// The first line of a chat file, if it is a JSON object. Reads no more than that line.
pub fn first(base: &Path, path: &Path) -> Option<Value> {
    let mut lines = Lines::open(base, path).ok()?;
    lines.longest = LONGEST_FIRST_LINE;
    match lines.next().ok()?? {
        Line::Whole(bytes) | Line::Unfinished(bytes) => parse(bytes).filter(Value::is_object),
        Line::TooLong | Line::TooMuch => None,
    }
}

/// Listing chats must stay fast, so it gives up on a longer first line.
const LONGEST_FIRST_LINE: u64 = 4 * 1024 * 1024;

/// JSON from an agent's file. Damaged letters are replaced, everything else must be right.
pub fn parse(bytes: &[u8]) -> Option<Value> {
    let separators = bytes
        .iter()
        .filter(|byte| matches!(byte, b',' | b'[' | b'{'))
        .count();
    if separators > MOST_VALUES {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => serde_json::from_str(text).ok(),
        Err(_) => serde_json::from_str(&String::from_utf8_lossy(bytes)).ok(),
    }
}

/// Ids of the lines that were already read, each with a number that the reader chooses.
#[derive(Default)]
pub struct Seen {
    ids: HashMap<u64, usize>,
    hasher: RandomState,
}

impl Seen {
    /// Most ids that are remembered. More only appear in damaged or hostile files.
    const MOST: usize = 1_000_000;

    /// Remembers an id. Returns `false` if it was already there.
    pub fn add(&mut self, id: &str, number: usize) -> bool {
        if self.ids.len() >= Self::MOST {
            self.ids.clear();
        }
        match self.ids.entry(self.hasher.hash_one(id)) {
            Entry::Occupied(_) => false,
            Entry::Vacant(place) => {
                place.insert(number);
                true
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<usize> {
        self.ids.get(&self.hasher.hash_one(id)).copied()
    }
}

/// One line of a file.
#[derive(Debug, PartialEq, Eq)]
pub enum Line<'a> {
    /// A line, without its line break.
    Whole(&'a [u8]),
    /// The end of the file, without a line break.
    Unfinished(&'a [u8]),
    /// A line over the limit. It was skipped.
    TooLong,
    /// The file unpacks to more than is allowed. Nothing follows.
    TooMuch,
}

/// The lines of a file.
pub struct Lines {
    source: Box<dyn BufRead>,
    longest: u64,
    buffer: Vec<u8>,
}

impl Lines {
    /// Open a chat file inside the agent's folder `base`. Files whose names end in `.zst` or
    /// `.zstd` are unpacked.
    pub fn open(base: &Path, path: &Path) -> Result<Self, AgentError> {
        let file = files::open(base, path)?;
        let packed = path
            .extension()
            .is_some_and(|end| end == "zst" || end == "zstd");
        let source: Box<dyn BufRead> = if packed {
            let size = file.metadata().map_or(0, |data| data.len());
            let most = size
                .saturating_mul(UNPACKED_TIMES)
                .clamp(UNPACKED_ANYWAY, UNPACKED_AT_MOST);
            let unpacked = Unpacked::new(file, most);
            Box::new(BufReader::with_capacity(BUFFER, unpacked))
        } else {
            Box::new(BufReader::with_capacity(BUFFER, file))
        };
        Ok(Self::new(source, LONGEST_LINE))
    }

    fn new(source: Box<dyn BufRead>, longest: u64) -> Self {
        Self {
            source,
            longest,
            buffer: Vec::new(),
        }
    }

    /// The next line, or `None` at the end.
    pub fn next(&mut self) -> io::Result<Option<Line<'_>>> {
        // One huge line must not keep its memory until the end of the file.
        if self.buffer.capacity() > BUFFER {
            self.buffer = Vec::new();
        }
        self.buffer.clear();
        let mut limited = self.source.by_ref().take(self.longest);
        match limited.read_until(b'\n', &mut self.buffer) {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::FileTooLarge => return Ok(Some(Line::TooMuch)),
            Err(e) => return Err(e),
        }
        if self.buffer.last() == Some(&b'\n') {
            self.buffer.pop();
            return Ok(Some(Line::Whole(&self.buffer)));
        }
        if (self.buffer.len() as u64) < self.longest {
            return Ok(Some(Line::Unfinished(&self.buffer)));
        }
        match self.source.skip_until(b'\n') {
            Ok(_) => Ok(Some(Line::TooLong)),
            Err(e) if e.kind() == ErrorKind::FileTooLarge => Ok(Some(Line::TooMuch)),
            Err(e) => Err(e),
        }
    }
}

/// Unpacks zstd data: one or more frames after each other, as agents add a new frame each time
/// they save. A frame that is damaged or not completely written yet ends the file.
struct Unpacked {
    source: BufReader<File>,
    decoder: FrameDecoder,
    ended: bool,
    /// How many more bytes may be unpacked.
    left: u64,
}

impl Unpacked {
    fn new(file: File, most: u64) -> Self {
        Self {
            source: BufReader::with_capacity(BUFFER, file),
            decoder: FrameDecoder::new(),
            ended: false,
            left: most,
        }
    }

    /// Goes to the next frame. Returns `false` at the end of the file.
    fn next_frame(&mut self) -> io::Result<bool> {
        loop {
            if self.source.fill_buf()?.is_empty() {
                return Ok(false);
            }
            match self.decoder.reset(&mut self.source) {
                Ok(()) => return Ok(true),
                // Frames with notes of the program that packed the file.
                Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                    length,
                    ..
                })) => {
                    let mut note = self.source.by_ref().take(length.into());
                    io::copy(&mut note, &mut io::sink())?;
                }
                Err(_) => return Ok(false),
            }
        }
    }
}

impl Read for Unpacked {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while !self.ended && !out.is_empty() {
            if self.decoder.can_collect() > 0 {
                let count = self.decoder.read(out)?;
                self.left = self.left.checked_sub(count as u64).ok_or_else(|| {
                    self.ended = true;
                    io::Error::from(ErrorKind::FileTooLarge)
                })?;
                return Ok(count);
            }
            if self.decoder.is_finished() {
                self.ended = !self.next_frame()?;
            } else {
                let next = BlockDecodingStrategy::UptoBlocks(1);
                self.ended = self.decoder.decode_blocks(&mut self.source, next).is_err();
            }
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

    use super::*;

    fn lines(text: &[u8], longest: u64) -> Vec<String> {
        let mut lines = Lines::new(Box::new(Cursor::new(text.to_vec())), longest);
        let mut all = Vec::new();
        while let Some(line) = lines.next().unwrap() {
            all.push(match line {
                Line::Whole(b) => format!("whole {}", String::from_utf8_lossy(b)),
                Line::Unfinished(b) => format!("unfinished {}", String::from_utf8_lossy(b)),
                Line::TooLong => "too long".to_string(),
                Line::TooMuch => "too much".to_string(),
            });
        }
        all
    }

    fn unpacked(data: &[u8], most: u64) -> (Vec<u8>, Option<ErrorKind>) {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(data).unwrap();
        io::Seek::rewind(&mut file).unwrap();
        let mut out = Vec::new();
        let result = Unpacked::new(file, most).read_to_end(&mut out);
        (out, result.err().map(|e| e.kind()))
    }

    fn pack(data: &[u8]) -> Vec<u8> {
        compress_to_vec(data, CompressionLevel::Fastest)
    }

    #[test]
    fn lines_are_told_apart() {
        assert_eq!(lines(b"", 10), Vec::<String>::new());
        assert_eq!(lines(b"a\n\nb", 10), ["whole a", "whole ", "unfinished b"]);
        assert_eq!(lines(b"a\r\n", 10), ["whole a\r"]);
    }

    #[test]
    fn a_line_over_the_limit_is_skipped_and_the_next_one_is_read() {
        assert_eq!(
            lines(b"short\n0123456789\nnext\n01234567", 8),
            ["whole short", "too long", "whole next", "too long"]
        );
        assert_eq!(lines(b"1234567\n", 8), ["whole 1234567"]);
    }

    #[test]
    fn frames_after_each_other_are_one_file() {
        let mut data = pack(b"one\n");
        data.extend(pack(b""));
        // A frame that programs may use for their own notes: a fixed number, the length, bytes.
        data.extend([0x50, 0x2A, 0x4D, 0x18, 3, 0, 0, 0, 1, 2, 3]);
        data.extend(pack(b"two\n"));
        assert_eq!(unpacked(&data, 1_000), (b"one\ntwo\n".to_vec(), None));
    }

    #[test]
    fn a_torn_frame_ends_the_file() {
        let mut data = pack(b"one\n");
        let second = pack("two is a longer line\n".repeat(50).as_bytes());
        for cut in 0..second.len() {
            let mut torn = data.clone();
            torn.extend(&second[..cut]);
            let (out, error) = unpacked(&torn, 100_000);
            assert!(out.starts_with(b"one\n"), "cut at {cut}");
            assert_eq!(error, None, "cut at {cut}");
        }
        data.extend(b"no zstd at all");
        assert_eq!(unpacked(&data, 1_000), (b"one\n".to_vec(), None));
    }

    #[test]
    fn a_file_that_unpacks_to_far_too_much_is_stopped() {
        let bomb = pack(&vec![b'x'; 3_000_000]);
        assert!(bomb.len() < 3_000);
        let (out, error) = unpacked(&bomb, 1_000_000);
        assert!(out.len() <= 1_000_000);
        assert_eq!(error, Some(ErrorKind::FileTooLarge));
    }

    #[test]
    fn the_end_of_a_too_large_file_is_reported() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&pack("line\n".repeat(100_000).as_bytes()))
            .unwrap();
        io::Seek::rewind(&mut file).unwrap();
        let source = BufReader::new(Unpacked::new(file, 1_000));
        let mut lines = Lines::new(Box::new(source), 100);
        let mut last = String::new();
        while let Some(line) = lines.next().unwrap() {
            last = format!("{line:?}");
        }
        assert_eq!(last, "TooMuch");
    }

    #[test]
    fn hostile_json_is_refused() {
        assert!(parse(b"{\"a\":1}").is_some());
        assert!(parse(&[b"[".repeat(100_000), b"]".repeat(100_000)].concat()).is_none());
        assert!(
            parse(&[b"[0".to_vec(), b",0".repeat(MOST_VALUES), b"]".to_vec()].concat()).is_none()
        );
        assert!(parse(b"{\"a\":1e999}").is_none());
        let broken = parse(b"{\"a\":\"caf\xe9\"}").unwrap();
        assert_eq!(broken["a"], "caf\u{fffd}");
    }
}
