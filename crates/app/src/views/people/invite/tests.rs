use super::split_addresses;

fn split(text: &str) -> (Vec<String>, String) {
    let (done, rest) = split_addresses(text);
    (done, rest.to_owned())
}

#[test]
fn a_finished_address_leaves_the_field() {
    assert_eq!(split("mina@acme"), (vec![], "mina@acme".to_owned()));
    assert_eq!(
        split("Mina@Acme.studio, sam@acme.studio; ki"),
        (
            vec!["mina@acme.studio".to_owned(), "sam@acme.studio".to_owned()],
            "ki".to_owned()
        )
    );
    assert_eq!(split(" ,\n"), (vec![], String::new()));
}

#[test]
fn a_pasted_list_with_names_keeps_only_the_addresses() {
    assert_eq!(
        split("Mina Tamang <mina@acme.studio>, Sam <sam@acme.studio>").0,
        ["mina@acme.studio", "sam@acme.studio"]
    );
}
