use super::*;
use crate::DomainError;

#[test]
fn display_parse_roundtrip() {
    let raw = Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_0001);
    let id = IssueId::from_uuid(raw);
    let text = id.to_string();
    assert_eq!(text, raw.to_string());
    assert_eq!(text.parse::<IssueId>(), Ok(id));
    assert_eq!(id.as_uuid(), raw);
}

#[test]
fn parse_rejects_garbage() {
    assert_eq!(
        "not-a-uuid".parse::<ProjectId>(),
        Err(DomainError::InvalidId)
    );
    assert_eq!("".parse::<UserId>(), Err(DomainError::InvalidId));
}

#[test]
fn parse_accepts_only_canonical_v7() {
    let v7 = "01900000-0000-7000-8000-000000000001";
    assert!(v7.parse::<WorkspaceId>().is_ok());
    for bad in [
        "01900000-0000-7000-8000-00000000000A",
        "01900000000070008000000000000001",
        "{01900000-0000-7000-8000-000000000001}",
        "urn:uuid:01900000-0000-7000-8000-000000000001",
        "01900000-0000-4000-8000-000000000001",
        "00000000-0000-0000-0000-000000000000",
    ] {
        assert_eq!(
            bad.parse::<WorkspaceId>(),
            Err(DomainError::InvalidId),
            "{bad}"
        );
    }
}

#[test]
fn an_id_knows_when_it_was_minted() {
    let id = GitLinkId::from_uuid(Uuid::from_u128(0x019f_4a5b_6c7d_7000_8000_0000_0000_0001));
    assert_eq!(id.made_ms(), Some(0x019f_4a5b_6c7d));
    assert_eq!(GitLinkId::from_uuid(Uuid::nil()).made_ms(), None);
}
