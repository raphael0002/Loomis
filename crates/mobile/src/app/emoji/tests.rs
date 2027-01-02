use domain::PictureId;
use uuid::Uuid;

use super::*;

fn own(name: &str) -> OwnEmoji {
    OwnEmoji {
        name: name.into(),
        picture: PictureId::from_uuid(Uuid::now_v7()),
        by: None,
    }
}

#[test]
fn a_new_emoji_gets_a_name_nobody_else_uses() {
    let all = [own("party_cat")];
    assert_eq!(new_name(&all, " :Ship-it now: ").unwrap(), "ship_it_now");
    for taken in ["party cat", ":PARTY_CAT:", "tada"] {
        assert_eq!(new_name(&all, taken).unwrap_err(), TAKEN, "{taken}");
    }
    for wrong in ["", "a", "caf\u{e9}", "what?", &"a".repeat(33)] {
        let why = new_name(&all, wrong).unwrap_err();
        assert_eq!(why, "Use 2 to 32 letters, digits or underscores.");
    }
    let full: Vec<_> = (0..WORKSPACE_EMOJI_MAX)
        .map(|at| own(&format!("cat_{at}")))
        .collect();
    assert!(new_name(&full, "our_dog").unwrap_err().contains("200"));
}
