//! Reads data in the format Protocol Buffers, in which some agents store parts of their chats.
//! The data itself only has numbers for its fields, so each reader must know what they mean.

/// Most fields that are read from one message. More only appear in damaged or hostile data.
const MOST_FIELDS: usize = 1_000_000;

/// The value of a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field<'a> {
    Number(u64),
    /// A text, a file, or a message inside the message. The data does not say which.
    Bytes(&'a [u8]),
}

/// The fields of a message with their numbers, in the order in which they were written.
#[derive(Debug, PartialEq, Eq)]
pub struct Message<'a>(Vec<(u64, Field<'a>)>);

impl<'a> Message<'a> {
    /// Reads the fields, up to the point where the data makes no sense.
    pub fn new(data: &'a [u8]) -> Self {
        let mut fields = Vec::new();
        let mut rest = data;
        while fields.len() < MOST_FIELDS
            && let Some((number, field, after)) = next_field(rest)
        {
            fields.push((number, field));
            rest = after;
        }
        Self(fields)
    }

    pub fn fields(&self) -> &[(u64, Field<'a>)] {
        &self.0
    }

    /// The values of a field that can be there several times.
    pub fn all(&self, number: u64) -> impl DoubleEndedIterator<Item = &'a [u8]> {
        self.0.iter().filter_map(move |field| match field {
            (own, Field::Bytes(bytes)) if *own == number => Some(*bytes),
            _ => None,
        })
    }

    /// The value of a field. If it is there several times, the last one counts.
    pub fn bytes(&self, number: u64) -> Option<&'a [u8]> {
        self.all(number).next_back()
    }

    /// A message inside this one. It is empty if there is none.
    pub fn message(&self, number: u64) -> Message<'a> {
        Message::new(self.bytes(number).unwrap_or_default())
    }

    /// A text, with damaged letters replaced. It is empty if there is none.
    pub fn text(&self, number: u64) -> String {
        String::from_utf8_lossy(self.bytes(number).unwrap_or_default()).into_owned()
    }

    /// A number, or 0 if there is none, as the format wants it.
    pub fn number(&self, number: u64) -> u64 {
        let mut numbers = self.0.iter().filter_map(|field| match field {
            (own, Field::Number(value)) if *own == number => Some(*value),
            _ => None,
        });
        numbers.next_back().unwrap_or(0)
    }
}

fn next_field(data: &[u8]) -> Option<(u64, Field<'_>, &[u8])> {
    let (key, rest) = varint(data)?;
    let (field, rest) = match key & 7 {
        0 => {
            let (number, rest) = varint(rest)?;
            (Field::Number(number), rest)
        }
        1 => {
            let (bytes, rest) = rest.split_first_chunk()?;
            (Field::Number(u64::from_le_bytes(*bytes)), rest)
        }
        2 => {
            let (length, rest) = varint(rest)?;
            let (bytes, rest) = rest.split_at_checked(usize::try_from(length).ok()?)?;
            (Field::Bytes(bytes), rest)
        }
        5 => {
            let (bytes, rest) = rest.split_first_chunk()?;
            (Field::Number(u32::from_le_bytes(*bytes).into()), rest)
        }
        _ => return None,
    };
    Some((key >> 3, field, rest))
}

/// A number of variable length: seven bits per byte, the lowest first.
fn varint(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut number = 0;
    for (place, byte) in data.iter().take(10).enumerate() {
        number |= u64::from(byte & 0x7F) << (7 * place);
        if byte & 0x80 == 0 {
            return Some((number, data.get(place + 1..)?));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_of_every_kind_are_read() {
        let data = [
            &[0x08, 0xAC, 0x02][..],
            &[0x12, 2, b'h', b'i'],
            &[0x1D, 1, 0, 0, 0],
            &[0x21, 0, 0, 0, 0, 0, 0, 0xF0, 0x3F],
            &[0x12, 3, 0x0A, 1, 0xFF],
        ]
        .concat();
        let message = Message::new(&data);
        assert_eq!(message.fields().len(), 5);
        assert_eq!(message.number(1), 300);
        assert_eq!(message.number(3), 1);
        assert_eq!(f64::from_bits(message.number(4)), 1.0);
        assert_eq!(message.number(9), 0);
        assert_eq!(message.all(2).count(), 2);
        assert_eq!(message.message(2).text(1), "\u{fffd}");
        assert_eq!(message.text(9), "");
        assert_eq!(message.message(9).fields(), []);
    }

    #[test]
    fn damaged_data_does_no_harm() {
        let whole = [0x08, 5, 0x12, 3, b'a', b'b', b'c'];
        for end in 0..whole.len() {
            assert!(Message::new(&whole[..end]).fields().len() < 2);
        }
        assert_eq!(Message::new(&[0xFF; 50]).fields(), []);
        let too_long = [
            0x0A, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F, b'x',
        ];
        assert_eq!(Message::new(&too_long).fields(), []);
        // Groups, a form that nobody uses any more.
        assert_eq!(Message::new(&[0x08, 1, 0x0B, 0x08, 1]).fields().len(), 1);
        let many = [0x08, 0].repeat(MOST_FIELDS + 5);
        assert_eq!(Message::new(&many).fields().len(), MOST_FIELDS);
    }
}
