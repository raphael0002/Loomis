use super::*;

const fn look(seconds: u64, locked: bool) -> Look {
    Look {
        idle: Duration::from_secs(seconds),
        locked,
    }
}

#[test]
fn five_minutes_without_a_key_or_the_mouse_are_away() {
    assert_eq!(here(Some(look(0, false))), Here::ACTIVE);
    assert_eq!(here(Some(look(299, false))), Here::ACTIVE);
    assert_eq!(here(Some(look(300, false))), Here::IDLE);
    assert_eq!(here(Some(look(90_000, false))), Here::IDLE);
}

#[test]
fn a_locked_screen_is_away_at_once() {
    assert_eq!(here(Some(look(0, true))), Here::LOCKED);
    assert_eq!(here(Some(look(900, true))), Here::LOCKED);
}

#[test]
fn a_system_that_does_not_say_leaves_people_here() {
    assert_eq!(here(None), Here::ACTIVE);
}

#[cfg(windows)]
#[test]
fn windows_answers() {
    let look = system::look().unwrap();
    assert!(look.idle < Duration::from_hours(24 * 49));
    assert!(!system::is_asleep());
}

#[cfg(windows)]
#[test]
fn the_idle_time_outlives_the_clock_starting_again() {
    let ms = |tick, now| system::since(tick, now).as_millis();
    assert_eq!(ms(1_000, 4_000), 3_000);
    assert_eq!(ms(u32::MAX - 999, 2_000), 3_000);
    assert_eq!(ms(4_016, 4_000), 0, "input a program made");
    assert_eq!(ms(0, 3_000_000_000), 3_000_000_000, "away for a month");
}
