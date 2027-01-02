use super::Habits;

#[test]
fn what_was_kept_is_there_next_time_and_a_missing_file_is_none() {
    let dir = std::env::temp_dir().join(format!("loomis-habits-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut habits = Habits::open(Some(&dir));
    assert!(!habits.quiet && !habits.told);
    habits.quiet = true;
    habits.keep();
    habits.told = true;
    habits.keep();
    let again = Habits::open(Some(&dir));
    assert!(again.quiet && again.told);
    habits.quiet = false;
    habits.keep();
    assert!(!Habits::open(Some(&dir)).quiet);
    assert!(!Habits::open(None).told);
    Habits::open(None).keep();
    std::fs::remove_dir_all(&dir).unwrap();
}
