use domain::{ChannelKind, MembershipStatus, RoleKind, WorkspaceRole, Writers, can_post};
use protocol::{ChannelMemberRow, ChannelRow, MemberRow, Mutation};
use uuid::Uuid;

use super::*;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const KIM: UserId = UserId::from_uuid(Uuid::from_u128(2));
const BOSS: UserId = UserId::from_uuid(Uuid::from_u128(3));
const ROOM: ChannelId = ChannelId::from_uuid(Uuid::from_u128(10));
const OTHER_ROOM: ChannelId = ChannelId::from_uuid(Uuid::from_u128(11));

fn member(user: UserId, role: WorkspaceRole) -> Row {
    Row::Member(MemberRow {
        user,
        name: "Someone".into(),
        role,
        status: MembershipStatus::Active,
        email: format!("{user}@example.com"),
        invited: false,
        finance: false,
        role_id: None,
        lead: None,
        title: String::new(),
        starts: None,
        ends: None,
        week_minutes: 2400,
        picture: None,
    })
}

fn stands(user: UserId, manager: bool) -> Row {
    Row::ChannelMember(ChannelMemberRow {
        channel: ROOM,
        user,
        removed: false,
        writes: false,
        manager,
    })
}

fn model(my_role: WorkspaceRole) -> Model {
    let rows = vec![
        member(ME, my_role),
        member(KIM, WorkspaceRole::Member),
        member(BOSS, WorkspaceRole::Owner),
        Row::Channel(ChannelRow {
            id: ROOM,
            kind: ChannelKind::Public,
            name: "standup".into(),
            topic: String::new(),
            creator: Some(BOSS),
            created_ms: 0,
            archived: false,
            writers: Writers::Everyone,
            voice: true,
            call_places: None,
        }),
        stands(ME, false),
        stands(KIM, false),
    ];
    Model::new(ME, rows, 1)
}

fn change(model: &mut Model, row: Row) {
    let sync_id = model.cursor() + 1;
    let changes = [protocol::Change { sync_id, row }];
    model.apply(&changes, sync_id);
}

/// Sends `op`, and gives back what takes it back.
fn send(model: &mut Model, op: Op) -> Option<Op> {
    let back = model.inverse(&op);
    model.push(Mutation {
        id: Uuid::now_v7(),
        op,
    });
    back
}

fn out(user: UserId, until_ms: Option<i64>) -> Row {
    Row::TimeOut(TimeOutRow {
        user,
        until_ms,
        by: BOSS,
        reason: "Too loud".into(),
    })
}

fn may_write(model: &Model) -> bool {
    let actor = model.actor(None).unwrap();
    can_post(&actor, model.room(ROOM).unwrap())
}

#[test]
fn a_time_out_stops_writing_until_it_ends_by_itself() {
    let mut model = model(WorkspaceRole::Member);
    assert!(may_write(&model) && model.time_out(ME).is_none());
    change(&mut model, out(ME, Some(crate::now_ms() + 60_000)));
    assert!(!may_write(&model));
    assert_eq!(model.time_out(ME).unwrap().reason, "Too loud");
    // Its end passes: no other row comes, and none is needed.
    change(&mut model, out(ME, Some(crate::now_ms() + 30)));
    std::thread::sleep(std::time::Duration::from_millis(40));
    assert!(may_write(&model) && model.time_out(ME).is_none());
    assert_eq!(model.time_outs().len(), 0);
    change(&mut model, out(ME, Some(crate::now_ms() + 60_000)));
    change(&mut model, out(ME, None));
    assert!(may_write(&model), "lifted early");
}

#[test]
fn what_i_may_do_follows_my_role_my_channels_and_their_rank() {
    let mut mine = model(WorkspaceRole::Member);
    assert_eq!(mine.powers(Some(ROOM), KIM), Powers::default());
    change(&mut mine, stands(ME, true));
    let manager = mine.powers(Some(ROOM), KIM);
    assert!(manager.call && manager.ban && manager.remove && !manager.time_out);
    assert_eq!(mine.channel_managers(ROOM), [ME]);
    assert_eq!(mine.powers(Some(ROOM), BOSS), Powers::default());
    assert_eq!(mine.powers(None, KIM), Powers::default());

    let admin = model(WorkspaceRole::Admin);
    let may = admin.powers(None, KIM);
    assert!(may.time_out && may.suspend && may.ban_workspace && !may.call);
    let may = admin.powers(Some(ROOM), KIM);
    assert!(may.call && may.ban);
    assert_eq!(admin.powers(Some(ROOM), ME), Powers::default());
    let nobody = UserId::from_uuid(Uuid::from_u128(99));
    assert_eq!(admin.powers(Some(ROOM), nobody), Powers::default());
    assert_eq!(RoleKind::of(WorkspaceRole::Admin), RoleKind::Admin);
}

#[test]
fn a_ban_shows_at_once_and_undo_takes_it_back() {
    let mut model = model(WorkspaceRole::Admin);
    let ban = Op::BanFromChannel {
        channel: ROOM,
        user: KIM,
        on: true,
        reason: " Spam ".into(),
    };
    let back = send(&mut model, ban.clone()).unwrap();
    assert_eq!(model.channel_bans(ROOM)[0].reason, "Spam");
    assert_eq!(model.channel_bans(ROOM)[0].name, "standup");
    assert!(!model.channel_members(ROOM).contains(&KIM));
    assert!(model.is_banned(ROOM, KIM) && !model.is_banned(ROOM, BOSS));
    assert!(
        !model.channel_readers(ROOM).contains(&KIM),
        "an open channel too"
    );
    let again = send(&mut model, back).unwrap();
    assert_eq!(model.channel_bans(ROOM).len(), 0);
    assert!(!model.is_banned(ROOM, KIM));
    assert!(matches!(again, Op::BanFromChannel { on: true, reason, .. } if reason == "Spam"));

    // Refused, everything is as it was.
    let id = Uuid::now_v7();
    model.push(Mutation { id, op: ban });
    assert_eq!(model.channel_bans(ROOM).len(), 1);
    assert!(model.reject(id));
    assert_eq!(model.channel_bans(ROOM).len(), 0);
}

#[test]
fn a_workspace_ban_suspends_and_keeps_the_email_out() {
    let mut model = model(WorkspaceRole::Admin);
    let email = model.member(KIM).unwrap().email.clone();
    let until = Some(crate::now_ms() + 60_000);
    let ban = Op::BanFromWorkspace {
        user: KIM,
        on: true,
        until_ms: until,
        reason: String::new(),
    };
    let back = send(&mut model, ban).unwrap();
    assert_eq!(
        model.member(KIM).unwrap().status,
        MembershipStatus::Archived
    );
    assert_eq!(model.workspace_bans()[0].until_ms, until);
    assert!(
        model
            .banned_email(&format!(" {} ", email.to_uppercase()))
            .is_some()
    );
    let again = send(&mut model, back).unwrap();
    assert_eq!(model.member(KIM).unwrap().status, MembershipStatus::Active);
    assert!(model.banned_email(&email).is_none());
    assert!(matches!(again, Op::BanFromWorkspace { on: true, until_ms, .. } if until_ms == until));
}

#[test]
fn time_outs_managers_and_places_go_back_to_what_they_were() {
    let mut model = model(WorkspaceRole::Admin);
    let until = crate::now_ms() + 60_000;
    change(&mut model, out(KIM, Some(until)));
    let lift = Op::TimeOut {
        user: KIM,
        until_ms: None,
        reason: String::new(),
    };
    let back = send(&mut model, lift).unwrap();
    assert!(model.time_out(KIM).is_none());
    assert_eq!(
        back,
        Op::TimeOut {
            user: KIM,
            until_ms: Some(until),
            reason: "Too loud".into()
        }
    );
    send(&mut model, back);
    assert_eq!(model.time_outs().len(), 1);

    let named = Op::SetChannelManager {
        channel: ROOM,
        user: KIM,
        on: true,
    };
    let back = send(&mut model, named).unwrap();
    assert_eq!(model.channel_managers(ROOM), [KIM]);
    send(&mut model, back);
    assert_eq!(model.channel_managers(ROOM), []);

    let few = Op::SetCallPlaces {
        channel: ROOM,
        most: Some(4),
    };
    let back = send(&mut model, few).unwrap();
    assert_eq!(model.channel(ROOM).unwrap().call_places, Some(4));
    send(&mut model, back);
    assert_eq!(model.channel(ROOM).unwrap().call_places, None);
}

fn call(user: UserId, channel: ChannelId, muted_by: Option<UserId>) -> InCall {
    InCall {
        user,
        channel,
        since_ms: 5,
        muted: false,
        sound_off: false,
        muted_by,
        sound_off_by: None,
        shows: domain::Shows::default(),
    }
}

#[test]
fn calls_show_how_each_person_is_and_end_with_the_last_one() {
    let mut model = model(WorkspaceRole::Member);
    model.see_voice(KIM, Some(ROOM));
    model.see_in_call(call(KIM, ROOM, Some(BOSS)));
    model.see_call(CallNow {
        channel: ROOM,
        began_ms: Some(5),
        about: "Release".into(),
    });
    assert_eq!(model.in_call(KIM).unwrap().muted_by, Some(BOSS));
    assert_eq!(model.call(ROOM).unwrap().about, "Release");
    // Said again after a reconnect, it takes nothing away.
    model.see_voice(KIM, Some(ROOM));
    assert!(model.in_call(KIM).is_some());
    model.see_voice(KIM, None);
    model.see_call(CallNow {
        channel: ROOM,
        began_ms: None,
        about: String::new(),
    });
    assert!(model.in_call(KIM).is_none() && model.call(ROOM).is_none());
}

#[test]
fn being_moved_is_settled_by_joining_or_leaving() {
    let mut model = model(WorkspaceRole::Member);
    let moved = Moved {
        from: ROOM,
        to: OTHER_ROOM,
        by: BOSS,
    };
    for settled in [Some(OTHER_ROOM), None] {
        model.see_voice(ME, Some(ROOM));
        model.see_moved(moved);
        model.see_voice(ME, Some(ROOM));
        model.see_voice(KIM, None);
        assert_eq!(model.moved(), Some(moved));
        model.see_voice(ME, settled);
        assert_eq!(model.moved(), None);
    }
    model.see_voice(ME, Some(ROOM));
    model.see_moved(moved);
    model.forget_presence(0);
    assert_eq!(model.moved(), None, "offline, nothing is known of it");
}
