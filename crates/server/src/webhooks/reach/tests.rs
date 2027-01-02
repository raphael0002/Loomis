use super::*;

#[test]
fn only_public_addresses_are_public() {
    for inside in [
        "127.0.0.1",
        "0.0.0.0",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "192.0.0.1",
        "192.0.2.1",
        "198.18.0.1",
        "203.0.113.1",
        "224.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::7f00:1",
        "64:ff9b::a9fe:a9fe",
        "fc00::1",
        "fd00:ec2::254",
        "fe80::1",
        "ff02::1",
        "2001::1",
        "2001:db8::1",
        "2002:7f00:1::",
        "3fff::1",
    ] {
        assert!(!is_public(inside.parse().unwrap()), "{inside}");
    }
    for outside in [
        "1.1.1.1",
        "100.63.0.1",
        "100.128.0.1",
        "172.32.0.1",
        "192.0.1.1",
        "198.20.0.1",
        "2606:4700::1111",
        "2001:4860:4860::8888",
        "::ffff:1.1.1.1",
    ] {
        assert!(is_public(outside.parse().unwrap()), "{outside}");
    }
}

#[test]
fn a_host_given_as_a_number_is_checked_however_it_is_written() {
    for inside in [
        "https://127.0.0.1/",
        "https://2130706433/",
        "https://0x7f.1/",
        "https://127.1:8443/x",
        "https://[::1]/",
        "https://[::ffff:169.254.169.254]/",
        "not an address",
    ] {
        assert!(!HookReach::Public.allows(inside), "{inside}");
        assert!(HookReach::Anywhere.allows(inside), "{inside}");
    }
    assert!(HookReach::Public.allows("https://hooks.slack.com/services/x"));
    assert!(HookReach::Public.allows("https://1.1.1.1/"));
}

#[tokio::test]
async fn a_name_that_leads_inside_is_not_connected_to() {
    let name = "localhost".parse::<Name>().unwrap();
    let Err(error) = PublicOnly.resolve(name).await else {
        panic!("localhost was looked up");
    };
    assert_eq!(error.to_string(), "not a public address");
}
