use super::*;

fn cut(text: &str, query: &str) -> Vec<(String, bool)> {
    let pieces = pieces(text, query).into_iter();
    pieces.map(|piece| (piece.text, piece.hit)).collect()
}

#[test]
fn found_words_stand_apart() {
    let all = cut("The invoice for Ada", "INV ada");
    let all: Vec<_> = all.iter().map(|(t, hit)| (t.as_str(), *hit)).collect();
    assert_eq!(
        all,
        [
            ("The ", false),
            ("invoice", true),
            (" for ", false),
            ("Ada", true)
        ]
    );
    assert_eq!(cut("Nothing here", "xyz"), [("Nothing here".into(), false)]);
    assert_eq!(cut("", "xyz").len(), 0);
}

#[test]
fn a_long_text_begins_near_the_first_hit() {
    let text = "We talked for a very long time about many things before the invoice came";
    let all = cut(text, "invoice");
    assert_eq!(all[0].0, "…many things before the ");
    assert_eq!(all[1], ("invoice".into(), true));
}

#[test]
fn letters_of_any_length_do_not_break_it() {
    let text = "नमस्ते ".repeat(12) + "invoice é";
    assert!(
        cut(&text, "invoice")
            .iter()
            .any(|(text, hit)| *hit && text == "invoice")
    );
    assert_eq!(cut("İstanbul Éclair", "éc")[1], ("Éclair".into(), true));
}

#[test]
fn every_word_has_to_be_there() {
    assert!(holds("The invoice for Ada", "ada inv"));
    assert!(!holds("The invoice for Ada", "ada bill"));
    assert!(holds("Anything", ""));
}

#[test]
fn it_looks_once_enough_is_asked_for() {
    let asked = |text: &str, files| MessageSearch {
        text: text.into(),
        files,
        ..MessageSearch::default()
    };
    assert!(enough(&asked("inv", false)));
    assert!(!enough(&asked("i", false)));
    assert!(!enough(&asked("i", true)));
    assert!(enough(&asked(" ", true)));
    assert!(!enough(&asked("", false)));
}
