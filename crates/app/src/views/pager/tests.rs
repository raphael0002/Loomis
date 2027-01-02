use super::{Paging, numbers};

fn paging(page: u32, size: u16) -> Paging {
    Paging { page, size }
}

#[test]
fn a_page_holds_its_rows_and_the_last_one_what_is_left() {
    assert_eq!(paging(0, 50).range(120), 0..50);
    assert_eq!(paging(2, 50).range(120), 100..120);
    assert_eq!(paging(0, 50).range(0), 0..0);
    assert_eq!(paging(1, 50).range(100), 50..100);
    assert_eq!(paging(0, 50).pages(100), 2, "no empty page at the end");
    assert_eq!(paging(0, 50).pages(0), 1);
}

#[test]
fn a_page_past_the_end_is_the_last_one() {
    assert_eq!(paging(9, 50).within(120), paging(2, 50));
    assert_eq!(paging(3, 25).within(0), paging(0, 25));
    assert_eq!(paging(1, 50).within(120), paging(1, 50));
}

#[test]
fn another_size_keeps_the_first_row_in_sight() {
    // Rows 101 to 150 become part of 101 to 200, and of 101 to 125.
    assert_eq!(paging(2, 50).resized(100), paging(1, 100));
    assert_eq!(paging(2, 50).resized(25), paging(4, 25));
    assert_eq!(paging(1, 25).resized(100), paging(0, 100));
}

#[test]
fn the_numbers_take_the_same_room_on_every_page() {
    let shown = |at, pages| -> String {
        let numbers = numbers(at, pages).into_iter();
        let words = numbers.map(|page| page.map_or("…".into(), |page| (page + 1).to_string()));
        words.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(shown(0, 3), "1 2 3");
    assert_eq!(shown(6, 7), "1 2 3 4 5 6 7");
    assert_eq!(shown(0, 20), "1 2 3 4 5 … 20");
    assert_eq!(shown(3, 20), "1 2 3 4 5 … 20");
    assert_eq!(shown(4, 20), "1 … 4 5 6 … 20");
    assert_eq!(shown(15, 20), "1 … 15 16 17 … 20");
    assert_eq!(shown(16, 20), "1 … 16 17 18 19 20");
    assert_eq!(shown(19, 20), "1 … 16 17 18 19 20");
}
