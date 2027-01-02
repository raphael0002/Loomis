use super::Call;

/// Kotlin leaves out what has its usual value, so all of that needs one here too.
#[test]
fn a_call_may_leave_out_its_usual_values() {
    let id = "01a2b991-eeb6-7647-9460-f298e06a0af1";
    let calls = [
        r#"{"t":"InCall"}"#.to_owned(),
        format!(r#"{{"t":"InCall","channel":"{id}"}}"#),
        format!(r#"{{"t":"StopRing","channel":"{id}"}}"#),
        format!(r#"{{"t":"AnswerRing","channel":"{id}","accept":true}}"#),
        format!(r#"{{"t":"KeepOut","user":"{id}","what":{{"t":"Suspend"}}}}"#),
        r#"{"t":"CreateChannel","name":"a","private":false,"members":[]}"#.to_owned(),
        format!(r#"{{"t":"MuteChat","channel":"{id}"}}"#),
        format!(r#"{{"t":"Typing","channel":"{id}"}}"#),
        r#"{"t":"Email"}"#.to_owned(),
        r#"{"t":"SetSessionDays"}"#.to_owned(),
        r#"{"t":"SetDomains","text":"acme.com, b.org"}"#.to_owned(),
        r#"{"t":"AskSecondStep","on":true}"#.to_owned(),
        r#"{"t":"SignEverybodyOut"}"#.to_owned(),
        r#"{"t":"SecondStep"}"#.to_owned(),
        r#"{"t":"BeginSecondStep"}"#.to_owned(),
        r#"{"t":"PassSecondStep","code":"123456"}"#.to_owned(),
        r#"{"t":"EndSecondStep","code":"123456"}"#.to_owned(),
        r#"{"t":"SignInAgain"}"#.to_owned(),
        format!(r#"{{"t":"ResetSecondStep","user":"{id}"}}"#),
    ];
    for call in calls {
        assert!(serde_json::from_str::<Call>(&call).is_ok(), "{call}");
    }
}
