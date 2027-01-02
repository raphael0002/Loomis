use super::*;

const DAY: i64 = 24 * 60 * 60;

fn rules(domains: &[String]) -> EntryRules<'_, &'static str> {
    EntryRules {
        methods: &["google", "github"],
        domains,
        session_days: Some(7),
        second_step: true,
    }
}

const GOOD: SignIn<'static, &'static str> = SignIn {
    method: Some(&"google"),
    email: "maya@acme.test",
    age: 6 * DAY,
    signed_out: false,
    second_step: true,
};

#[test]
fn each_rule_keeps_out_by_itself() {
    let domains = [String::from("acme.test")];
    let rules = rules(&domains);
    assert_eq!(closed_to(&rules, &GOOD), None);
    let cases = [
        (
            SignIn {
                email: "maya@evil-acme.test",
                ..GOOD
            },
            Closed::Address,
        ),
        (
            SignIn {
                email: "maya@acme.test.evil.test",
                ..GOOD
            },
            Closed::Address,
        ),
        (
            SignIn {
                email: "acme.test",
                ..GOOD
            },
            Closed::Address,
        ),
        (
            SignIn {
                method: Some(&"microsoft"),
                ..GOOD
            },
            Closed::Method,
        ),
        (
            SignIn {
                age: 7 * DAY,
                ..GOOD
            },
            Closed::SignIn,
        ),
        (
            SignIn {
                signed_out: true,
                ..GOOD
            },
            Closed::SignIn,
        ),
        (
            SignIn {
                second_step: false,
                ..GOOD
            },
            Closed::SecondStep,
        ),
    ];
    for (sign_in, why) in cases {
        assert_eq!(closed_to(&rules, &sign_in), Some(why), "{sign_in:?}");
    }
    let two = SignIn {
        second_step: false,
        signed_out: true,
        ..GOOD
    };
    assert_eq!(
        closed_to(&rules, &two),
        Some(Closed::SignIn),
        "sign in first"
    );
}

#[test]
fn no_rules_let_everybody_in() {
    let open = EntryRules {
        methods: &["google"],
        domains: &[],
        session_days: None,
        second_step: false,
    };
    let old = SignIn {
        age: 900 * DAY,
        second_step: false,
        ..GOOD
    };
    assert_eq!(closed_to(&open, &old), None);
}

#[test]
fn domains_are_a_companys_own() {
    let given = |raw: &[&str]| {
        let raw: Vec<_> = raw.iter().map(|&one| one.to_owned()).collect();
        email_domains(&raw)
    };
    assert_eq!(
        given(&["@Acme.test", "acme.test ", "beta.test"]).unwrap(),
        ["acme.test", "beta.test"]
    );
    for wrong in ["gmail.com", "", "a b.test", "x@acme.test", "acme"] {
        assert!(given(&[wrong]).is_err(), "{wrong}");
    }
    let many: Vec<_> = (0..11).map(|n| format!("a{n}.test")).collect();
    assert!(email_domains(&many).is_err());
}
