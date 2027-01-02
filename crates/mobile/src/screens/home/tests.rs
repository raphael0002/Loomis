use super::*;

#[test]
fn one_line_is_the_first_that_says_something() {
    assert_eq!(one_line("\n## Plan\nmore"), "Plan");
    assert_eq!(one_line("- first\n- second"), "first");
    assert_eq!(one_line("***"), "");
    assert_eq!(one_line(&"é".repeat(400)).chars().count(), LINE_MAX);
}
