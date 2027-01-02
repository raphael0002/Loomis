use super::*;
use domain::{ChannelId, IssueId};
use protocol::MessageEvent;
use uuid::Uuid;

const DAY: i64 = 86_400_000;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(0x0190_f000_0000_7000_8000_0000_0000_0000 + n)
}

fn message(n: u128, author: u128, at: i64) -> MessageRow {
    MessageRow {
        id: MessageId::from_uuid(id(n)),
        channel: ChannelId::from_uuid(id(1)),
        author: UserId::from_uuid(id(author)),
        number: i64::try_from(n).unwrap(),
        text: "Hello".to_owned(),
        thread: None,
        created_ms: at,
        edited_ms: None,
        deleted: false,
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        shared: None,
        pinned: None,
        decided: None,
        reactions: Vec::new(),
        replies: 0,
        repliers: Vec::new(),
        last_reply_ms: None,
        reply_to: None,
        poll: None,
        shout: None,
        event: None,
        call: None,
    }
}

fn shape(lines: &[Line]) -> String {
    lines
        .iter()
        .map(|line| match line {
            Line::Start => 's',
            Line::Day(_) => 'd',
            Line::New => 'n',
            Line::Message { head: true, .. } => 'H',
            Line::Message { head: false, .. } => 'm',
            Line::Replies(_) => 'r',
            Line::Event(_) => 'e',
        })
        .collect()
}

const ME: u128 = 900;

fn me() -> UserId {
    UserId::from_uuid(id(ME))
}

#[test]
fn an_author_a_day_and_a_card_start_a_new_head() {
    let mut rows = [
        message(1, 10, DAY),
        message(2, 10, DAY + 1),
        message(3, 11, DAY + 2),
        message(4, 11, 3 * DAY),
        message(5, 11, 3 * DAY + 1),
        message(6, 11, 3 * DAY + 2),
    ];
    rows[4].card = Some(IssueId::from_uuid(id(50)));
    let rows: Vec<&MessageRow> = rows.iter().collect();
    assert_eq!(shape(&lines(&rows, Some(6), me())), "sdHmHdHHH");
}

#[test]
fn new_stands_once_over_the_first_unread_message_of_someone_else() {
    let rows = [
        message(1, 10, DAY),
        message(2, ME, DAY),
        message(3, 10, DAY),
        message(4, 10, DAY),
    ];
    let rows: Vec<&MessageRow> = rows.iter().collect();
    assert_eq!(shape(&lines(&rows, Some(1), me())), "sdHHnHm");
    assert_eq!(shape(&lines(&rows, Some(4), me())), "sdHHHm");
    assert_eq!(shape(&lines(&rows, None, me())), "sdHHHm");
}

#[test]
fn seven_minutes_a_reply_and_an_event_end_a_run() {
    let mut rows = [
        message(1, 10, DAY),
        message(2, 10, DAY + GROUPED_MS - 1),
        message(3, 10, DAY + 2 * GROUPED_MS - 1),
        message(4, 10, DAY + 2 * GROUPED_MS),
        message(5, 10, DAY + 2 * GROUPED_MS + 1),
        message(6, 10, DAY + 2 * GROUPED_MS + 2),
        message(7, 10, DAY + 2 * GROUPED_MS + 3),
    ];
    rows[3].reply_to = Some(rows[0].id);
    rows[5].event = Some(MessageEvent::Pin);
    let rows: Vec<&MessageRow> = rows.iter().collect();
    assert_eq!(shape(&lines(&rows, None, me())), "sdHmHHmeH");
    // What someone did is never new, what they wrote after it is.
    assert_eq!(shape(&lines(&rows, Some(5), me())), "sdHmHHmenH");
}

#[test]
fn a_thread_shows_its_first_message_then_how_many_answers() {
    let (root, a, b) = (
        message(1, 10, DAY),
        message(2, 11, DAY),
        message(3, 11, DAY),
    );
    assert_eq!(shape(&thread_lines(&root, &[&a, &b], me())), "HrHm");
}

#[test]
fn only_the_lines_that_changed_are_measured_again() {
    let of = |ids: &[u128]| -> Vec<Line> {
        ids.iter()
            .map(|n| Line::Message {
                id: MessageId::from_uuid(id(*n)),
                head: true,
            })
            .collect()
    };
    assert_eq!(changed(&of(&[1, 2]), &of(&[1, 2])), None);
    assert_eq!(changed(&of(&[1, 2]), &of(&[1, 2, 3])), Some((2..2, 1)));
    assert_eq!(changed(&of(&[3, 4]), &of(&[1, 2, 3, 4])), Some((0..0, 2)));
    assert_eq!(changed(&of(&[1, 2, 3]), &of(&[1, 3])), Some((1..2, 0)));
    assert_eq!(changed(&of(&[1, 1]), &of(&[1, 1, 1])), Some((2..2, 1)));
    assert_eq!(changed(&[], &of(&[1])), Some((0..0, 1)));
}

#[test]
fn ten_thousand_messages_become_lines_within_a_frame() {
    let rows: Vec<MessageRow> = (1..=10_000).map(|n| message(n, 10 + n % 3, DAY)).collect();
    let rows: Vec<&MessageRow> = rows.iter().collect();
    let started = std::time::Instant::now();
    assert_eq!(lines(&rows, Some(9_990), me()).len(), 10_003);
    // A debug build under load; a release build takes a small part of this.
    assert!(started.elapsed().as_millis() < 400);
}
