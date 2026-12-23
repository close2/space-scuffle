//! Integers, bounds and errors of the binary encoding.
//!
//! # Responsibility
//! [`Writer`] and [`Reader`], the only code that touches encoded bytes. Unsigned integers are
//! LEB128 varints (seven bits a byte, low bits first), signed ones are zigzag-mapped first, and
//! digests are eight little-endian bytes.
//!
//! # Invariants
//! - Every value has one encoding: a varint with a needless last byte is refused.
//! - A reader never reads past its input and never allocates by a length it has not bounded.
//! - [`WireError::Truncated`] means that more bytes could complete the value; every other error is
//!   final.

/// Why bytes are not a valid encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    /// The input ended inside a value.
    #[error("the input ends inside a value")]
    Truncated,
    /// A varint is longer than its value needs, or than 64 bits.
    #[error("an integer is not in its shortest form")]
    Overlong,
    /// A value lies outside its meaning.
    #[error("{0} is out of range")]
    OutOfRange(&'static str),
    /// A tag names no known variant.
    #[error("unknown {what} {tag}")]
    Unknown {
        /// What the tag selects.
        what: &'static str,
        /// The tag read.
        tag: u8,
    },
    /// Bytes follow a complete message.
    #[error("bytes follow the message")]
    Trailing,
    /// The integrity tag does not match: damaged, forged or meant for another session.
    #[error("the integrity tag does not match")]
    Tag,
}

/// Appends encoded values to a byte buffer.
#[derive(Debug, Default)]
pub(crate) struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// A writer that appends to `bytes`.
    pub(crate) fn appending(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// The encoded bytes.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The bytes encoded so far.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn byte(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub(crate) fn flag(&mut self, value: bool) {
        self.byte(u8::from(value));
    }

    pub(crate) fn unsigned(&mut self, mut value: u64) {
        loop {
            let low = value.to_le_bytes()[0] & 0x7F;
            value >>= 7;
            if value == 0 {
                self.byte(low);
                return;
            }
            self.byte(low | 0x80);
        }
    }

    pub(crate) fn signed(&mut self, value: i64) {
        self.unsigned((value.cast_unsigned() << 1) ^ (value >> 63).cast_unsigned());
    }

    /// Eight little-endian bytes, for values with no small common case.
    pub(crate) fn digest(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Bytes as they are, for the caller to delimit.
    pub(crate) fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// A length and the text's bytes.
    pub(crate) fn text(&mut self, text: &str) {
        self.unsigned(text.len() as u64);
        self.raw(text.as_bytes());
    }
}

/// Takes encoded values off the front of a byte slice.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// What has not been read yet.
    pub(crate) const fn rest(&self) -> &'a [u8] {
        self.bytes
    }

    /// Succeeds only when everything was read.
    pub(crate) const fn finish(self) -> Result<(), WireError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(WireError::Trailing)
        }
    }

    pub(crate) fn byte(&mut self) -> Result<u8, WireError> {
        let (&first, rest) = self.bytes.split_first().ok_or(WireError::Truncated)?;
        self.bytes = rest;
        Ok(first)
    }

    pub(crate) fn flag(&mut self) -> Result<bool, WireError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(WireError::Unknown { what: "flag", tag }),
        }
    }

    pub(crate) fn unsigned(&mut self) -> Result<u64, WireError> {
        let mut value = 0_u64;
        for shift in (0..u64::BITS).step_by(7) {
            let byte = self.byte()?;
            let low = u64::from(byte & 0x7F);
            // The tenth byte has room for one bit only.
            if (low << shift) >> shift != low || (byte == 0 && shift > 0) {
                return Err(WireError::Overlong);
            }
            value |= low << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(WireError::Overlong)
    }

    pub(crate) fn signed(&mut self) -> Result<i64, WireError> {
        let mapped = self.unsigned()?;
        Ok((mapped >> 1).cast_signed() ^ -(mapped & 1).cast_signed())
    }

    /// An unsigned integer that fits `T`; `what` names it in the error.
    pub(crate) fn narrow<T: TryFrom<u64>>(&mut self, what: &'static str) -> Result<T, WireError> {
        T::try_from(self.unsigned()?).map_err(|_| WireError::OutOfRange(what))
    }

    /// A count of at most `limit`; `what` names it in the error.
    pub(crate) fn count(&mut self, limit: usize, what: &'static str) -> Result<usize, WireError> {
        let count: usize = self.narrow(what)?;
        if count > limit {
            return Err(WireError::OutOfRange(what));
        }
        Ok(count)
    }

    pub(crate) fn digest(&mut self) -> Result<u64, WireError> {
        let (head, rest) = self
            .bytes
            .split_first_chunk::<8>()
            .ok_or(WireError::Truncated)?;
        self.bytes = rest;
        Ok(u64::from_le_bytes(*head))
    }

    /// Text of at most `limit` bytes; `what` names it in the error.
    pub(crate) fn text(&mut self, limit: usize, what: &'static str) -> Result<&'a str, WireError> {
        let length = self.count(limit, what)?;
        let (head, rest) = self
            .bytes
            .split_at_checked(length)
            .ok_or(WireError::Truncated)?;
        self.bytes = rest;
        std::str::from_utf8(head).map_err(|_| WireError::OutOfRange(what))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_at_the_edges_survive_the_round_trip() {
        let mut writer = Writer::default();
        let unsigned = [0, 1, 127, 128, 16_383, 16_384, u64::MAX];
        let signed = [0, -1, 1, 63, -64, 64, i64::MIN, i64::MAX];
        for value in unsigned {
            writer.unsigned(value);
        }
        for value in signed {
            writer.signed(value);
        }
        let bytes = writer.into_bytes();
        let mut reader = Reader::new(&bytes);
        for value in unsigned {
            assert_eq!(reader.unsigned(), Ok(value));
        }
        for value in signed {
            assert_eq!(reader.signed(), Ok(value));
        }
        assert_eq!(reader.finish(), Ok(()));
    }

    #[test]
    fn a_second_spelling_of_a_number_is_refused() {
        let read = |bytes: &[u8]| Reader::new(bytes).unsigned();
        assert_eq!(read(&[0x80, 0x00]), Err(WireError::Overlong));
        assert_eq!(read(&[0xFF; 10]), Err(WireError::Overlong));
        assert_eq!(read(&[0x80; 11]), Err(WireError::Overlong));
        assert_eq!(read(&[0x80]), Err(WireError::Truncated));
        assert_eq!(read(&[]), Err(WireError::Truncated));
    }

    #[test]
    fn lengths_are_bounded_before_anything_is_read() {
        let mut writer = Writer::default();
        writer.unsigned(u64::MAX);
        let bytes = writer.into_bytes();
        let too_long = Err(WireError::OutOfRange("name"));
        assert_eq!(Reader::new(&bytes).text(16, "name"), too_long);
        assert_eq!(
            Reader::new(&[3, b'a']).text(16, "name"),
            Err(WireError::Truncated)
        );
        assert_eq!(Reader::new(&[2, 0xC3, 0x28]).text(16, "name"), too_long);
    }
}
