//! `MessagePack` codec with named fields, a frame cap and a structural pre-scan.
//!
//! Decoded values are untrusted: strings, numbers and ids are only shape-checked here; the
//! server validates them against domain rules before applying anything.
use serde::{Serialize, de::DeserializeOwned, de::IgnoredAny};
use uuid::Uuid;

use crate::{Envelope, Mutation, Row, accepts};

/// Largest frame either side sends or accepts (1 MiB); snapshots are chunked below it.
pub const MAX_FRAME: usize = 1 << 20;
/// Deepest container nesting accepted. Real messages nest at most 6 deep.
pub const MAX_DEPTH: usize = 16;

type Source = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ProtocolError {
    #[error("frame larger than 1 MiB")]
    TooLarge,
    #[error("frame is not well-formed MessagePack within limits")]
    Malformed,
    #[error("bytes left after the message")]
    TrailingBytes,
    #[error("protocol version {v} not supported")]
    UnsupportedVersion { v: u16, id: Uuid },
    #[error("encode failed")]
    Encode(#[source] Source),
    #[error("decode failed")]
    Decode(#[source] Source),
}

pub fn encode<T: Serialize>(envelope: &Envelope<T>) -> Result<Vec<u8>, ProtocolError> {
    encode_value(envelope)
}

/// One row on its own: the `change_log` payload the server stores and streams.
pub fn encode_row(row: &Row) -> Result<Vec<u8>, ProtocolError> {
    encode_value(row)
}

/// Decodes a stored row with the same size and structure checks as a frame.
pub fn decode_row(bytes: &[u8]) -> Result<Row, ProtocolError> {
    decode_stored(bytes)
}

/// One write on its own: what a client keeps on disk while the server cannot be reached.
pub fn encode_mutation(mutation: &Mutation) -> Result<Vec<u8>, ProtocolError> {
    encode_value(mutation)
}

/// Decodes a stored write with the same size and structure checks as a frame.
pub fn decode_mutation(bytes: &[u8]) -> Result<Mutation, ProtocolError> {
    decode_stored(bytes)
}

fn decode_stored<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, ProtocolError> {
    if bytes.len() > MAX_FRAME {
        return Err(ProtocolError::TooLarge);
    }
    check_structure(bytes)?;
    deserialize(bytes)
}

fn encode_value<T: Serialize>(value: &T) -> Result<Vec<u8>, ProtocolError> {
    let bytes = rmp_serde::to_vec_named(value).map_err(|e| ProtocolError::Encode(e.into()))?;
    if bytes.len() > MAX_FRAME {
        return Err(ProtocolError::TooLarge);
    }
    Ok(bytes)
}

/// Checks size and structure, then the version, then decodes the body.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<Envelope<T>, ProtocolError> {
    if bytes.len() > MAX_FRAME {
        return Err(ProtocolError::TooLarge);
    }
    check_structure(bytes)?;
    let header: Envelope<IgnoredAny> = deserialize(bytes)?;
    if !accepts(header.v) {
        return Err(ProtocolError::UnsupportedVersion {
            v: header.v,
            id: header.id,
        });
    }
    deserialize(bytes)
}

fn deserialize<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, ProtocolError> {
    let mut rest = bytes;
    let mut de = rmp_serde::Deserializer::new(&mut rest);
    de.set_max_depth(MAX_DEPTH);
    T::deserialize(&mut de).map_err(|e| ProtocolError::Decode(e.into()))
}

/// Walks the encoding without allocating per element. Exactly one value, nesting at most
/// `MAX_DEPTH`, and no length that claims more than the bytes left, so a small frame can't
/// make serde pre-allocate or buffer large structures.
fn check_structure(bytes: &[u8]) -> Result<(), ProtocolError> {
    let mut reader = Reader { bytes, pos: 0 };
    let mut open: Vec<u64> = vec![1];
    while let Some(left) = open.last_mut() {
        if *left == 0 {
            open.pop();
            continue;
        }
        *left -= 1;
        let (skip, items) = reader.item()?;
        reader.skip(skip)?;
        if items > 0 {
            if items > reader.remaining() || open.len() > MAX_DEPTH {
                return Err(ProtocolError::Malformed);
            }
            open.push(items);
        }
    }
    if reader.remaining() > 0 {
        return Err(ProtocolError::TrailingBytes);
    }
    Ok(())
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn remaining(&self) -> u64 {
        (self.bytes.len() - self.pos) as u64
    }

    fn skip(&mut self, n: u64) -> Result<(), ProtocolError> {
        if n > self.remaining() {
            return Err(ProtocolError::Malformed);
        }
        self.pos += usize::try_from(n).map_err(|_| ProtocolError::Malformed)?;
        Ok(())
    }

    /// Big-endian unsigned integer of `n` bytes.
    fn uint(&mut self, n: usize) -> Result<u64, ProtocolError> {
        let field = self
            .bytes
            .get(self.pos..self.pos + n)
            .ok_or(ProtocolError::Malformed)?;
        self.pos += n;
        Ok(field.iter().fold(0, |acc, &b| (acc << 8) | u64::from(b)))
    }

    /// Reads one marker: returns (payload bytes to skip, child values that follow).
    fn item(&mut self) -> Result<(u64, u64), ProtocolError> {
        let marker = self.uint(1)?;
        Ok(match marker {
            0x00..=0x7f | 0xc0 | 0xc2 | 0xc3 | 0xe0..=0xff => (0, 0),
            0x80..=0x8f => (0, (marker & 0x0f) * 2),
            0x90..=0x9f => (0, marker & 0x0f),
            0xa0..=0xbf => (marker & 0x1f, 0),
            0xc4 | 0xd9 => (self.uint(1)?, 0),
            0xc5 | 0xda => (self.uint(2)?, 0),
            0xc6 | 0xdb => (self.uint(4)?, 0),
            0xc7 => (self.uint(1)? + 1, 0),
            0xc8 => (self.uint(2)? + 1, 0),
            0xc9 => (self.uint(4)? + 1, 0),
            0xcc | 0xd0 => (1, 0),
            0xcd | 0xd1 | 0xd4 => (2, 0),
            0xd5 => (3, 0),
            0xca | 0xce | 0xd2 => (4, 0),
            0xd6 => (5, 0),
            0xcb | 0xcf | 0xd3 => (8, 0),
            0xd7 => (9, 0),
            0xd8 => (17, 0),
            0xdc => (0, self.uint(2)?),
            0xdd => (0, self.uint(4)?),
            0xde => (0, self.uint(2)? * 2),
            0xdf => (0, self.uint(4)? * 2),
            _ => return Err(ProtocolError::Malformed),
        })
    }
}

#[cfg(test)]
mod tests;
