use super::*;

#[test]
fn a_line_is_cut_at_the_words_that_were_found() {
    let cut = |line: &str| {
        let pieces = pieces(line).into_iter();
        pieces.map(|it| (it.text, it.found)).collect::<Vec<_>>()
    };
    assert_eq!(
        cut(" the \u{2}payment\u{3}\n\t \u{2}terms\u{3} are"),
        [
            ("the ".to_owned(), false),
            ("payment terms".to_owned(), true),
            (" are".to_owned(), false),
        ]
    );
    assert_eq!(cut("  "), []);
}
