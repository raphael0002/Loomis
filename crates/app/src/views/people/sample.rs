//! What the server would answer in the sample workspace, which has none.
use std::time::Duration;

use client::now_ms;
use domain::UserId;
use gpui_kit::Context;
use protocol::{ApiTokenRow, AuditEntry, AuditKind, AuditPage, AuditQuery, InviteLink, SessionRow};
use uuid::Uuid;

use super::{super::Workspace, ask::Got};

const HOUR_MS: i64 = 60 * 60 * 1000;

/// Who did it (by their place in the sample), what about, how many hours ago, what and from
/// where.
const ENTRIES: [(u128, AuditKind, i64, &str, &str); 8] = [
    (
        2,
        AuditKind::Role,
        1,
        "Changed Mina Tamang from Guest to Member",
        "ROHAN-LAPTOP",
    ),
    (
        1,
        AuditKind::Private,
        20,
        "Exported the audit log",
        "ASHA-DESKTOP",
    ),
    (
        1,
        AuditKind::Member,
        24,
        "Invited sita@himalfoods.example as Guest",
        "ASHA-DESKTOP",
    ),
    (
        2,
        AuditKind::SignIn,
        27,
        "Signed in with Google",
        "ROHAN-LAPTOP",
    ),
    (
        1,
        AuditKind::Private,
        42,
        "Exported the audit log",
        "ASHA-DESKTOP",
    ),
    (
        1,
        AuditKind::Security,
        69,
        "Turned on the invite link",
        "ASHA-DESKTOP",
    ),
    (
        3,
        AuditKind::SignIn,
        74,
        "Signed in with Microsoft",
        "MINA-PC",
    ),
    (
        1,
        AuditKind::Role,
        164,
        "Created the role Sales",
        "ASHA-DESKTOP",
    ),
];

fn person(place: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(
        0x0190_f000_0000_7000_8000_0000_0000_0000 + place,
    ))
}

impl Workspace {
    /// Puts the sample's answers where the server's go.
    pub(super) fn fill_sample(&mut self, cx: &Context<Self>) {
        let names = |user| {
            let model = self.engine.model();
            model.member(user).map(|member| member.name.to_lowercase())
        };
        let Some(people) = &self.people else {
            return;
        };
        let query = people.log.query(cx);
        let log = audit(&query, names);
        if let Some(people) = &mut self.people {
            people.log.found.got = Got::Here(log);
            if people.link.here().is_none() {
                people.link.got = Got::Here(InviteLink {
                    url: Some("https://loomis.example/join/k7mq-92xd".to_owned()),
                    domain: Some("example.com".to_owned()),
                    expires_ms: Some(now_ms() + 7 * 24 * HOUR_MS),
                });
                people.devices.got = Got::Here(devices());
                people.tokens.got = Got::Here(tokens());
            }
        }
    }
}

fn audit(query: &AuditQuery, name: impl Fn(UserId) -> Option<String>) -> AuditPage {
    let words = query.q.as_deref().unwrap_or_default().to_lowercase();
    let entries = (1..)
        .zip(ENTRIES)
        .map(|(id, (by, kind, ago, what, from))| AuditEntry {
            id: Uuid::from_u128(id),
            at_ms: now_ms() - ago * HOUR_MS,
            actor: Some(person(by)),
            kind,
            what: what.to_owned(),
            device: from.to_owned(),
        });
    let of_kind = |entry: &AuditEntry| match query.kind {
        Some(AuditKind::Security) => {
            matches!(entry.kind, AuditKind::Security | AuditKind::SignIn)
        }
        kind => kind.is_none_or(|kind| kind == entry.kind),
    };
    let found = |entry: &AuditEntry| {
        let by = entry.actor.and_then(&name).unwrap_or_default();
        format!("{} {by}", entry.what.to_lowercase()).contains(&words)
    };
    AuditPage {
        entries: entries
            .filter(|entry| of_kind(entry) && found(entry))
            .collect(),
        more: false,
    }
}

fn tokens() -> Vec<ApiTokenRow> {
    let token = |id, name: &str, ago: Option<i64>| ApiTokenRow {
        id: Uuid::from_u128(id),
        name: name.to_owned(),
        last_used_ms: ago.map(|hours| now_ms() - hours * HOUR_MS),
        revoked: false,
    };
    vec![
        token(1, "Invoice script", Some(26)),
        token(2, "Office dashboard", None),
    ]
}

fn devices() -> Vec<SessionRow> {
    let device = |id, name: &str, ago: Duration, current| {
        let ago = i64::try_from(ago.as_millis()).unwrap_or(0);
        SessionRow {
            id: Uuid::from_u128(id),
            device: name.to_owned(),
            created_ms: now_ms() - ago,
            last_used_ms: now_ms() - ago,
            current,
        }
    };
    vec![
        device(1, "ASHA-DESKTOP", Duration::ZERO, true),
        device(2, "ASHA-LAPTOP", Duration::from_hours(2), false),
        device(3, "STUDIO-PC", Duration::from_hours(120), false),
    ]
}
