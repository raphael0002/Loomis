//! Typed entity IDs. Minted (`UUIDv7`) by client or server, never here: the domain has no clock.
//! Text input must be the canonical form: lowercase, hyphenated, version 7.
use std::{fmt, str::FromStr};

use uuid::Uuid;

use crate::DomainError;

macro_rules! ids {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            pub const fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            pub const fn as_uuid(self) -> Uuid {
                self.0
            }

            /// When it was minted, in milliseconds since 1970.
            pub fn made_ms(self) -> Option<i64> {
                let (secs, nanos) = self.0.get_timestamp()?.to_unix();
                let ms = i64::try_from(secs).ok()?.checked_mul(1000)?;
                ms.checked_add(i64::from(nanos / 1_000_000))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = DomainError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match Uuid::try_parse(s) {
                    Ok(id) if id.get_version_num() == 7 && id.to_string() == s => Ok(Self(id)),
                    _ => Err(DomainError::InvalidId),
                }
            }
        }
    )+};
}

ids!(
    WorkspaceId,
    PictureId,
    UserId,
    ProjectId,
    IssueId,
    WorkflowStateId,
    ViewId,
    CommentId,
    NotificationId,
    LabelId,
    MilestoneId,
    AttachmentId,
    FolderId,
    TimeEntryId,
    RateId,
    RepoId,
    GitLinkId,
    CycleId,
    ExpenseId,
    SubscriptionId,
    TemplateId,
    RecurringId,
    WebhookId,
    RoleId,
    InvitationId,
    ChannelId,
    MessageId
);

#[cfg(test)]
mod tests;
