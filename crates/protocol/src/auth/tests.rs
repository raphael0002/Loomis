use super::*;

#[test]
fn an_app_is_named_with_its_version_and_system() {
    let named = |app: &str| {
        let entry = AuditEntry {
            id: Uuid::nil(),
            at_ms: 0,
            actor: None,
            kind: AuditKind::Work,
            what: String::new(),
            device: String::new(),
            app: app.to_owned(),
            ip: None,
            provider: None,
            session: None,
        };
        entry.app_text()
    };
    assert_eq!(named("Loomis/0.4.0 (windows)"), "Loomis 0.4.0 on Windows");
    assert_eq!(named("Loomis/0.4.0 (macos)"), "Loomis 0.4.0 on macOS");
    assert_eq!(named("curl/8.9"), "curl/8.9");
    assert_eq!(named(""), "");
}
