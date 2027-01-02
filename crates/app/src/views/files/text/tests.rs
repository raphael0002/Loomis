use super::*;

fn read(name: &str, text: &str) -> Text {
    Text::read(name, "text/plain", text.as_bytes(), text.len() as u64)
}

#[test]
fn lines_have_their_numbers_and_long_ones_go_on() {
    let long = "x".repeat(LINE + 5);
    let text = read("log.txt", &format!("one\r\n\ttwo\u{7}\n{long}\nlast"));
    let Body::Lines { rows, widest } = &text.body else {
        panic!("expected lines");
    };
    let seen: Vec<_> = rows
        .iter()
        .map(|row| (row.number, row.text.len()))
        .collect();
    assert_eq!(
        seen,
        [
            (Some(1), 3),
            (Some(2), 8),
            (Some(3), LINE),
            (None, 5),
            (Some(4), 4)
        ]
    );
    assert_eq!(rows[1].text.as_ref(), "    two ");
    assert_eq!(*widest, 2);
    assert!(!text.is_cut());
}

#[test]
fn the_beginning_of_a_large_file_ends_with_a_whole_line() {
    let text = Text::read("big.log", "text/plain", b"one\ntwo\nthr", 5000);
    let Body::Lines { rows, .. } = &text.body else {
        panic!("expected lines");
    };
    assert_eq!(rows.len(), 2);
    assert!(text.is_cut());
}

#[test]
fn every_kind_of_text_is_shown_its_own_way() {
    assert!(is_markdown(&read("README.MD", "# Hello")));
    let html = read("page.html", "<script>alert(1)</script>");
    assert!(matches!(html.body, Body::Lines { .. }));
    assert!(matches!(read("empty.txt", " \n ").body, Body::Empty));
    let huge = "word ".repeat(MARKDOWN_MAX / 5 + 1);
    assert!(!is_markdown(&read("huge.md", &huge)));
}

#[test]
fn a_table_is_as_wide_as_its_cells_and_no_wider_than_allowed() {
    let long = "y".repeat(CELL + 20);
    let text = read(
        "hours.csv",
        &format!("Task;Hours\nLOO-1;1,5\n{long};2;extra"),
    );
    let Body::Table(table) = &text.body else {
        panic!("expected a table");
    };
    assert_eq!(table.widths, [40, 5, 5]);
    assert_eq!(table.rows[1][1].as_ref(), "1,5");
    assert!(table.rows[2][0].ends_with('…'));
    assert_eq!(table.rows[2][0].chars().count(), CELL);
}

fn is_markdown(text: &Text) -> bool {
    matches!(text.body, Body::Markdown(_))
}
