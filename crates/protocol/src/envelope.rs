//! Versioned envelope around every message.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROTOCOL_VERSION: u16 = 1;

/// One WebSocket binary frame: protocol version, message id, body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub v: u16,
    pub id: Uuid,
    pub body: T,
}

/// The server serves the current and the previous protocol version.
pub fn accepts(v: u16) -> bool {
    v == PROTOCOL_VERSION || v.checked_add(1) == Some(PROTOCOL_VERSION)
}
