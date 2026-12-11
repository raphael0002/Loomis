//! Project attributes used by rules.

/// Public projects are readable by every workspace member; private ones only by project members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Visibility {
    Public,
    Private,
}
