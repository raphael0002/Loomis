use super::*;

fn env(name: &str) -> Option<String> {
    match name {
        "LOOMIS_TOKEN" => Some("token".to_owned()),
        "LOOMIS_WORKSPACE" => Some("018f0b4a-7a3e-7c3a-9d9e-2f6c5f9a1b2c".to_owned()),
        _ => None,
    }
}

fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn the_command_line_reads_its_commands() {
    let issues = parse(&args("issues --json"), &env).unwrap();
    assert!(matches!(issues.command, Command::Issues { json: true }));
    let create = parse(
        &args("create --project 018f0b4a-7a3e-7c3a-9d9e-2f6c5f9a1b2c --title Login"),
        &env,
    )
    .unwrap();
    assert!(matches!(create.command, Command::Create { title, .. } if title == "Login"));
    let move_ = parse(
        &args("move --issue 018f0b4a-7a3e-7c3a-9d9e-2f6c5f9a1b2c --state 018f0b4a-7a3e-7c3a-9d9e-2f6c5f9a1b2c"),
        &env,
    )
    .unwrap();
    assert!(matches!(move_.command, Command::Move { .. }));
    assert_eq!(issues.server, "http://127.0.0.1:8080");
}

#[test]
fn a_missing_or_bad_argument_says_what() {
    assert!(
        parse(&args("create --title Login"), &env)
            .unwrap_err()
            .contains("--project")
    );
    assert!(
        parse(&args("create --project nope --title Login"), &env)
            .unwrap_err()
            .contains("project id")
    );
    assert!(
        parse(&args("issues"), &|_| None)
            .unwrap_err()
            .contains("LOOMIS_TOKEN")
    );
    assert!(
        parse(&args("dance"), &env)
            .unwrap_err()
            .contains("nothing to do")
    );
    assert!(
        parse(&args("issues --nope"), &env)
            .unwrap_err()
            .contains("unknown option")
    );
}

#[test]
fn what_others_wrote_cannot_steer_the_terminal() {
    assert_eq!(line(&["WEB-1", "Todo", "Größe 1"]), "WEB-1  Todo  Größe 1");
    let steering = line(&["WEB-1", "a\x1b]0;b\x07c\u{9b}2Jd\re\nWEB-2"]);
    assert!(!steering.contains(char::is_control), "{steering:?}");
}
