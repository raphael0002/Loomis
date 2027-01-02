use std::path::Path;

use super::*;

#[test]
fn profiles_are_plain_names() {
    let base = Path::new("C:/data");
    assert_eq!(
        profile_dir(base, "default").unwrap(),
        base.join("Loomis").join("default")
    );
    assert!(profile_dir(base, "work-2_b").is_ok());
    for bad in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "c:",
        "x y",
        &"p".repeat(33),
        "CON",
        "nul",
        "Com1",
        "LPT9",
    ] {
        assert!(profile_dir(base, bad).is_err(), "{bad:?}");
    }
}

#[test]
fn data_goes_where_each_system_keeps_it() {
    let (local, home) = (Some("C:/local".into()), Some("/Users/ana".into()));
    assert_eq!(
        local_data(true, None, home.clone()),
        Some(PathBuf::from("/Users/ana/Library/Application Support"))
    );
    assert_eq!(
        local_data(false, local, home.clone()),
        Some("C:/local".into())
    );
    assert_eq!(local_data(false, None, home), Some("/Users/ana".into()));
    assert_eq!(local_data(true, Some("C:/local".into()), None), None);
}
