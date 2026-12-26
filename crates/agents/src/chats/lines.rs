//! Reads chat files that hold one JSON object per line, packed (zstd) or not.
//!
//! Such files can be huge, damaged or half written, and an agent may be adding to them right now.
//! So they are read line by line with fixed limits, and a line that makes no sense is skipped.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Take};
use std::mem;
use std::path::Path;

use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use serde_json::Value;

use super::builder::Builder;
use super::files;
use crate::AgentError;

const MIB: u64 = 1024 * 1024;

/// How much is read at most.
struct Limits {
    /// Longest line, in bytes.
    line: u64,
    /// Most values in one line. Each needs far more memory than its text, so a small hostile
    /// line of `[0,0,0,…]` could otherwise fill the memory.
    values: usize,
    /// How much of a packed file is read, in bytes.
    packed: u64,
    /// Most memory that a packed file can ask for to be unpacked, in bytes.
    window: u64,
}

/// To read a chat. Pictures inside a message make lines very long.
const READING: Limits = Limits {
    line: 64 * MIB,
    values: 2_000_000,
    packed: u64::MAX,
    window: 128 * MIB,
};

/// To list chats. There can be thousands of them, and several are opened at the same time. The
/// facts about a chat are far smaller than this, and the zstd standard advises programs against
/// asking for more than 8 MiB.
const LISTING: Limits = Limits {
    line: 4 * MIB,
    values: 100_000,
    packed: 16 * MIB,
    window: 8 * MIB,
};

/// Reading buffer, and how much memory is kept from one line to the next.
const BUFFER: usize = 64 * 1024;

/// How much a packed file may unpack to: at least [`UNPACKED_ANYWAY`], and above that so many
/// times its own size. Real chats shrink to between a fifth and a fiftieth. A file that grows
/// much more was made to fill the memory or the time of whoever opens it.
const UNPACKED_ANYWAY: u64 = 64 * MIB;
const UNPACKED_TIMES: u64 = 200;
const UNPACKED_AT_MOST: u64 = 4096 * MIB;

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
            Line::Damaged => {
                strange = true;
                into.chat().note(
                    "Mytopus could not read some messages here, because the file of this chat is \
                     damaged.",
                );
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

/// The first line of a chat file, if it is a JSON object. It reads no more than that line, and
/// gives up if the line is unusually long.
///
/// This is for listing chats, right after the file was found with [`files::chat`] in a folder
/// that [`files::entries`] gave. So nothing on the way is a link, and that is not checked again:
/// with thousands of chats it would take most of the time.
pub fn first(path: &Path) -> Option<Value> {
    let mut lines = Lines::of(File::open(path).ok()?, path, &LISTING).ok()?;
    let (Line::Whole(bytes) | Line::Unfinished(bytes)) = lines.next().ok()?? else {
        return None;
    };
    parse_within(&LISTING, bytes).filter(Value::is_object)
}

/// JSON from an agent's file. Damaged letters are replaced, everything else must be right.
pub fn parse(bytes: &[u8]) -> Option<Value> {
    parse_within(&READING, bytes)
}

fn parse_within(limits: &Limits, bytes: &[u8]) -> Option<Value> {
    let separators = bytes
        .iter()
        .filter(|byte| matches!(byte, b',' | b'[' | b'{'))
        .count();
    if separators > limits.values {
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
    /// A line over the limit. The next line is the one after it.
    TooLong,
    /// The file unpacks to more than is allowed. Nothing follows.
    TooMuch,
    /// The rest of a packed file makes no sense. Nothing follows.
    Damaged,
}

/// The lines of a file.
pub struct Lines {
    source: Box<dyn BufRead>,
    longest: u64,
    buffer: Vec<u8>,
    /// Whether the last line was too long, so that its rest has to be skipped.
    is_inside_line: bool,
}

impl Lines {
    /// Open a chat file inside the agent's folder `base`. Files whose names end in `.zst` or
    /// `.zstd` are unpacked.
    pub fn open(base: &Path, path: &Path) -> Result<Self, AgentError> {
        Self::of(files::open(base, path)?, path, &READING)
    }

    fn of(file: File, path: &Path, limits: &Limits) -> Result<Self, AgentError> {
        let packed = path
            .extension()
            .is_some_and(|end| end == "zst" || end == "zstd");
        let source: Box<dyn BufRead> = if packed {
            let data = file.metadata().map_err(|e| files::io_error(path, e))?;
            let most = data
                .len()
                .saturating_mul(UNPACKED_TIMES)
                .clamp(UNPACKED_ANYWAY, UNPACKED_AT_MOST);
            // Without what the agent adds from now on. The second half of something that it is
            // writing at this moment would look like damage.
            let now = file.take(data.len().min(limits.packed));
            let unpacked = Unpacked::new(now, most, limits.window);
            Box::new(BufReader::with_capacity(BUFFER, unpacked))
        } else {
            Box::new(BufReader::with_capacity(BUFFER, file))
        };
        Ok(Self::new(source, limits.line))
    }

    fn new(source: Box<dyn BufRead>, longest: u64) -> Self {
        Self {
            source,
            longest,
            buffer: Vec::new(),
            is_inside_line: false,
        }
    }

    /// The next line, or `None` at the end.
    pub fn next(&mut self) -> io::Result<Option<Line<'_>>> {
        // One huge line must not keep its memory until the end of the file.
        if self.buffer.capacity() > BUFFER {
            self.buffer = Vec::new();
        }
        self.buffer.clear();
        if mem::take(&mut self.is_inside_line)
            && let Err(error) = self.source.skip_until(b'\n')
        {
            return rest(error);
        }
        let mut limited = self.source.by_ref().take(self.longest);
        match limited.read_until(b'\n', &mut self.buffer) {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(error) => return rest(error),
        }
        if self.buffer.last() == Some(&b'\n') {
            self.buffer.pop();
            return Ok(Some(Line::Whole(&self.buffer)));
        }
        if (self.buffer.len() as u64) < self.longest {
            return Ok(Some(Line::Unfinished(&self.buffer)));
        }
        // A line can be as long as a huge file. Its rest is only read if the next one is wanted.
        self.is_inside_line = true;
        Ok(Some(Line::TooLong))
    }
}

/// What the errors of [`Unpacked`] mean for the rest of a file.
fn rest(error: io::Error) -> io::Result<Option<Line<'static>>> {
    match error.kind() {
        ErrorKind::FileTooLarge => Ok(Some(Line::TooMuch)),
        ErrorKind::InvalidData => Ok(Some(Line::Damaged)),
        _ => Err(error),
    }
}

/// Unpacks zstd data: one or more frames after each other, as agents add a new frame each time
/// they save. The last one may not be completely written yet. That just ends the file.
struct Unpacked {
    source: BufReader<Take<File>>,
    decoder: FrameDecoder,
    ended: bool,
    /// How many more bytes may be unpacked.
    left: u64,
}

impl Unpacked {
    fn new(file: Take<File>, most: u64, window: u64) -> Self {
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(window);
        Self {
            source: BufReader::with_capacity(BUFFER, file),
            decoder,
            ended: false,
            left: most,
        }
    }

    /// Goes to the next frame, or ends the file if there is none.
    fn next_frame(&mut self) -> io::Result<()> {
        while !self.source.fill_buf()?.is_empty() {
            match self.decoder.reset(&mut self.source) {
                Ok(()) => return Ok(()),
                // Frames with notes of the program that packed the file.
                Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                    length,
                    ..
                })) => {
                    let mut note = self.source.by_ref().take(length.into());
                    io::copy(&mut note, &mut io::sink())?;
                }
                Err(_) => return self.stop(),
            }
        }
        self.ended = true;
        Ok(())
    }

    /// Ends the file at a place that makes no sense. If nothing follows, the agent was just
    /// writing there. Otherwise the file is damaged.
    fn stop(&mut self) -> io::Result<()> {
        self.ended = true;
        match self.source.fill_buf()?.is_empty() {
            true => Ok(()),
            false => Err(ErrorKind::InvalidData.into()),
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
            let next = BlockDecodingStrategy::UptoBlocks(1);
            if self.decoder.is_finished() {
                self.next_frame()?;
            } else if self.decoder.decode_blocks(&mut self.source, next).is_err() {
                self.stop()?;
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
                Line::Damaged => "damaged".to_string(),
            });
        }
        all
    }

    fn packed_file(data: &[u8], most: u64) -> Unpacked {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(data).unwrap();
        io::Seek::rewind(&mut file).unwrap();
        Unpacked::new(file.take(u64::MAX), most, READING.window)
    }

    fn unpacked(data: &[u8], most: u64) -> (Vec<u8>, Option<ErrorKind>) {
        let mut out = Vec::new();
        let result = packed_file(data, most).read_to_end(&mut out);
        (out, result.err().map(|e| e.kind()))
    }

    fn pack(data: &[u8]) -> Vec<u8> {
        compress_to_vec(data, CompressionLevel::Fastest)
    }

    /// The simplest frame there is, made by hand: the mark of the format, no options, the memory
    /// it asks for (two to the power of `window`, in KiB), and one block of the kind `block`.
    /// Kind 0 is text as it is, kind 3 does not exist.
    fn frame(window: u8, block: usize, text: &[u8]) -> Vec<u8> {
        let block = (text.len() << 3 | block << 1 | 1).to_le_bytes();
        let start = [0x28, 0xB5, 0x2F, 0xFD, 0, window << 3];
        [&start[..], &block[..3], text].concat()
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
    fn the_rest_of_a_long_line_is_only_read_for_the_next_one() {
        struct TooFar;
        impl Read for TooFar {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("this was read"))
            }
        }
        let source = BufReader::new(io::repeat(b'x').take(100).chain(TooFar));
        let mut lines = Lines::new(Box::new(source), 100);
        assert_eq!(lines.next().unwrap(), Some(Line::TooLong));
        assert_eq!(lines.next().unwrap_err().to_string(), "this was read");
    }

    #[test]
    fn listing_gives_up_early() {
        let folder = tempfile::tempdir().unwrap();
        let has_first = |name: &str, content: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, content).unwrap();
            // To read the chat itself, much more is allowed.
            let mut lines = Lines::open(folder.path(), &path).unwrap();
            assert!(
                matches!(lines.next().unwrap(), Some(Line::Whole(bytes)) if parse(bytes).is_some())
            );
            first(&path).is_some()
        };
        assert!(has_first("a.jsonl", b"{}\n[]\n"));
        assert!(!has_first("b.jsonl", b"[]\n{}\n"));
        let spaces = b" ".repeat(usize::try_from(LISTING.line).unwrap());
        assert!(!has_first("c.jsonl", &[b"{}", &spaces[..], b"\n"].concat()));
        let full = [&b"{\"a\":[0"[..], &b",0".repeat(LISTING.values), b"]}\n"].concat();
        assert!(!has_first("d.jsonl", &full));
        assert!(has_first("e.zst", &frame(13, 0, b"{}\n")));
        assert!(!has_first("f.zst", &frame(14, 0, b"{}\n")));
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
        let whole = pack(b"one\n");
        let long = "two is a longer line\n".repeat(50);
        for second in [
            pack(long.as_bytes()),
            frame(1, 0, long.as_bytes()),
            [&[0x50, 0x2A, 0x4D, 0x18, 9, 0, 0, 0][..], b"123456789"].concat(),
        ] {
            for cut in 0..second.len() {
                let torn = [&whole[..], &second[..cut]].concat();
                let (out, error) = unpacked(&torn, 100_000);
                assert!(out.starts_with(b"one\n"), "cut at {cut}");
                assert_eq!(error, None, "cut at {cut}");
            }
        }
    }

    #[test]
    fn a_damaged_frame_is_reported() {
        let (one, two) = (pack(b"one\n"), pack(b"two\n"));
        for damaged in [&b"no zstd at all"[..], &frame(1, 3, b"???")] {
            let data = [&one[..], damaged, &two].concat();
            let expected = (b"one\n".to_vec(), Some(ErrorKind::InvalidData));
            assert_eq!(unpacked(&data, 1_000), expected);
        }
        let data = [&one[..], &frame(1, 3, b"???"), &two].concat();
        let source = BufReader::new(packed_file(&data, 1_000));
        let mut lines = Lines::new(Box::new(source), 100);
        assert_eq!(lines.next().unwrap(), Some(Line::Whole(b"one")));
        assert_eq!(lines.next().unwrap(), Some(Line::Damaged));
        assert_eq!(lines.next().unwrap(), None);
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
        let data = pack("line\n".repeat(100_000).as_bytes());
        let source = BufReader::new(packed_file(&data, 1_000));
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
        let full = [&b"[0"[..], &b",0".repeat(READING.values), b"]"].concat();
        assert!(parse(&full).is_none());
        assert!(parse(b"{\"a\":1e999}").is_none());
        let broken = parse(b"{\"a\":\"caf\xe9\"}").unwrap();
        assert_eq!(broken["a"], "caf\u{fffd}");
    }
}
