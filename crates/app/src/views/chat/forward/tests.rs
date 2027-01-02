use uuid::Uuid;

use super::*;

fn place(name: &str) -> Place {
    Place {
        to: To::Channel(ChannelId::from_uuid(Uuid::now_v7())),
        name: name.to_owned(),
        kind: ChannelKind::Public,
        voice: false,
        person: None,
    }
}

fn names(places: Vec<Place>, query: &str) -> Vec<String> {
    let found = found(places, query);
    found.into_iter().map(|place| place.name).collect()
}

#[test]
fn a_name_that_starts_with_the_query_goes_first() {
    let all = || vec![place("Anna Design"), place("#design"), place("#budget")];
    assert_eq!(names(all(), "des"), ["#design", "Anna Design"]);
    assert_eq!(names(all(), " #Des "), ["#design", "Anna Design"]);
    assert_eq!(names(all(), "zz"), [""; 0]);
    assert_eq!(names(all(), "").len(), 3);
}

#[test]
fn the_list_stays_short() {
    let many = (0..200).map(|n| place(&format!("#room-{n}"))).collect();
    assert_eq!(found(many, "room").len(), LISTED);
}
