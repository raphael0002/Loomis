//! Loomis wire protocol: sync messages shared by client and server (ADR 0002, ADR 0005).
//!
//! Adding a variant to any wire-visible enum (here or in `domain`) is a protocol version bump:
//! older clients reject the whole frame, so the server keeps sending them the previous form.

mod codec;
mod envelope;
mod message;
mod mutation;
mod row;

pub use codec::{MAX_DEPTH, MAX_FRAME, ProtocolError, decode, decode_row, encode, encode_row};
pub use envelope::{Envelope, PROTOCOL_VERSION, accepts};
pub use message::{Change, ClientMessage, RejectCode, ServerMessage};
pub use mutation::{Assignee, IssuePatch, Mutation, Op};
pub use row::{IssueRow, MemberRow, ProjectRow, Row, StateRow};
