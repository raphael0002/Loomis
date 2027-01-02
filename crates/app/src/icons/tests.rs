use super::Icon;

#[test]
fn every_icon_is_served_at_its_own_path() {
    for icon in [
        Icon::Mark,
        Icon::MarkLarge,
        Icon::Minimize,
        Icon::Search,
        Icon::StatusDone,
    ] {
        let svg = Icon::svg(icon.path()).expect("served");
        let text = std::str::from_utf8(svg).expect("utf-8");
        assert!(
            text.starts_with("<svg xmlns=") && text.ends_with("</svg>"),
            "{text}"
        );
    }
    assert_ne!(Icon::Back.path(), Icon::Forward.path());
    assert!(Icon::svg("ui/Nope.svg").is_none());
    assert!(
        Icon::svg("icons/x.svg").is_none(),
        "library paths pass through"
    );
}

/// One drawing everywhere: the app's large mark and the page after sign-in.
#[test]
fn the_large_mark_is_the_one_on_the_sign_in_page() {
    let path = |svg: &str| {
        svg.split(" d=\"")
            .nth(1)
            .and_then(|d| d.split('"').next())
            .map(str::to_owned)
    };
    let mark = path(
        std::str::from_utf8(Icon::svg(Icon::MarkLarge.path()).expect("served")).expect("utf-8"),
    );
    assert!(mark.is_some());
    assert_eq!(
        mark,
        path(include_str!("../../../client/src/auth/finish.rs"))
    );
}
