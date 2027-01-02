use super::{Chip, asked_by, marks};

#[test]
fn a_filter_is_read_from_the_text_once_it_is_whole() {
    assert_eq!(
        asked_by("budget from:"),
        Some((Chip::From, "budget ".into()))
    );
    assert_eq!(asked_by("in: "), Some((Chip::In, String::new())));
    assert_eq!(
        asked_by("plan has:file"),
        Some((Chip::Files, "plan ".into()))
    );
    assert_eq!(asked_by("Before:"), Some((Chip::Before, String::new())));
    assert_eq!(asked_by("we begin: now"), None);
    assert_eq!(asked_by("begin:"), None, "only a word of its own");
    assert_eq!(asked_by(""), None);
}

#[test]
fn words_that_begin_as_typed_are_marked() {
    let text = "The Harbour, harbours and a harp";
    let marked =
        |query| -> Vec<&str> { marks(text, query).into_iter().map(|at| &text[at]).collect() };
    assert_eq!(marked("harb"), ["Harbour", "harbours"]);
    assert_eq!(marked("har a"), ["Harbour", "harbours", "and", "a", "harp"]);
    assert_eq!(marked("arbour"), [] as [&str; 0]);
    assert_eq!(marks("Größe zählt", "grö").len(), 1);
    assert_eq!(marked(""), [] as [&str; 0]);
}
