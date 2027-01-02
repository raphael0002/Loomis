//! Fills a local workspace with believable work, for trying the phone app by hand:
//! `SEED_SERVER=127.0.0.1:8787 DATABASE_URL=… cargo test -p mobile --test seed -- --ignored`.
#![allow(clippy::unwrap_used, reason = "a hand-run helper")]

#[path = "../../client/tests/common/mod.rs"]
mod common;

use common::{TempCache, engine, member, session, wait_for};
use domain::{
    CommentId, DEFAULT_STATES, Day, IssueId, IssueType, LabelId, Priority, ProjectId, SortKey,
    TimeEntryId, UserId, Visibility, WorkflowStateId, WorkspaceId,
};
use protocol::{Assignee, IssuePatch, Op, Set};
use uuid::Uuid;

fn id() -> Uuid {
    Uuid::now_v7()
}

/// Project, its key and colour, then tasks: title, status, priority, days until due, whose.
type Plan = (&'static str, &'static str, &'static str, &'static [Work]);
type Work = (&'static str, usize, Priority, Option<i32>, usize);

const PLANS: [Plan; 4] = [
    (
        "Website redesign",
        "WEB",
        "#5E6AD2",
        &[
            (
                "Fix the sign-in redirect on Safari",
                2,
                Priority::Urgent,
                Some(-2),
                0,
            ),
            ("Ship the new pricing page", 2, Priority::High, Some(0), 0),
            (
                "Write the launch announcement",
                1,
                Priority::Medium,
                Some(1),
                0,
            ),
            ("Compress hero images", 1, Priority::Low, Some(4), 1),
            (
                "Review the accessibility report",
                3,
                Priority::High,
                Some(0),
                2,
            ),
            (
                "Set up redirects from the old blog",
                1,
                Priority::Medium,
                Some(6),
                0,
            ),
            ("Dark mode for the docs", 0, Priority::Low, None, 0),
            (
                "Replace the carousel with three cards",
                4,
                Priority::Medium,
                Some(-5),
                0,
            ),
            (
                "Audit third-party scripts",
                4,
                Priority::Medium,
                Some(-7),
                1,
            ),
        ],
    ),
    (
        "Mobile app",
        "MOB",
        "#26B5CE",
        &[
            (
                "Swipe to finish feels too stiff",
                2,
                Priority::High,
                Some(0),
                0,
            ),
            (
                "Offline banner covers the first task",
                1,
                Priority::Medium,
                Some(2),
                0,
            ),
            (
                "Haptics when a card is dropped",
                1,
                Priority::Low,
                Some(9),
                2,
            ),
            (
                "Keep scroll position between tabs",
                4,
                Priority::High,
                Some(-3),
                0,
            ),
            ("Push notifications", 0, Priority::Medium, None, 1),
        ],
    ),
    (
        "Client portal",
        "CLP",
        "#F2994A",
        &[
            (
                "Invoice PDF drops the last line",
                2,
                Priority::Urgent,
                Some(-1),
                0,
            ),
            (
                "Let clients approve estimates",
                1,
                Priority::High,
                Some(5),
                2,
            ),
            ("Export hours as CSV", 4, Priority::Medium, Some(-4), 1),
        ],
    ),
    (
        "Operations",
        "OPS",
        "#4CB782",
        &[
            ("Rotate the backup keys", 1, Priority::High, Some(3), 0),
            (
                "Move staging to the new host",
                2,
                Priority::Medium,
                Some(7),
                1,
            ),
        ],
    ),
];

/// One task with a description, a conversation and three days of time.
fn describe(desk: &client::Engine, task: IssueId, today: Day) {
    let told = "Safari drops the `state` cookie after the redirect.\n\n**Steps**\n\n\
                1. Sign out\n2. Sign in with Google\n3. Watch it loop";
    let patch = IssuePatch {
        description_md: Some(told.into()),
        ..IssuePatch::default()
    };
    desk.mutate(Op::UpdateIssue { id: task, patch }).unwrap();
    for body in [
        "Can reproduce on iOS 26 too.",
        "Fix is up. Needs one more pair of eyes.",
    ] {
        let made = Op::CreateComment {
            id: CommentId::from_uuid(id()),
            issue: task,
            parent: None,
            body_md: body.into(),
        };
        desk.mutate(made).unwrap();
    }
    for (back, minutes) in [(0, 95), (1, 260), (2, 390)] {
        let made = Op::LogTime {
            id: TimeEntryId::from_uuid(id()),
            issue: task,
            day: today.plus(-back),
            minutes,
            note: "Pairing on the redirect".into(),
            billable: true,
            started_ms: None,
        };
        desk.mutate(made).unwrap();
    }
}

#[tokio::test]
#[ignore = "writes to a server run by hand"]
async fn fill() {
    let server = std::env::var("SEED_SERVER").unwrap().parse().unwrap();
    let pool = sqlx::PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let given = |name: &str| std::env::var(name).unwrap().parse::<Uuid>().unwrap();
    let workspace = WorkspaceId::from_uuid(given("SEED_WORKSPACE"));
    let owner = UserId::from_uuid(given("SEED_OWNER"));
    let people = [
        owner,
        member(&pool, workspace, "bo", "member").await,
        member(&pool, workspace, "chidi", "member").await,
    ];
    let (token, _) = session(&pool, owner).await;
    let cache = TempCache::new();
    let desk = engine(server, workspace, owner, &token, &cache);
    wait_for(&desk, "the workspace", |m| m.members().count() == 3).await;
    let today = Day::from_ms(client::now_ms());
    let mut first = None;
    for (name, key, color, works) in PLANS {
        let project = ProjectId::from_uuid(id());
        let states: Vec<_> = DEFAULT_STATES
            .iter()
            .map(|_| WorkflowStateId::from_uuid(id()))
            .collect();
        let made = Op::CreateProject {
            id: project,
            key: key.into(),
            name: name.into(),
            color: color.into(),
            visibility: Visibility::Public,
            states: states.clone(),
        };
        desk.mutate(made).unwrap();
        let labels: Vec<_> = [
            ("Bug", "#EB5757"),
            ("Design", "#BB87FC"),
            ("Content", "#26B5CE"),
        ]
        .map(|(name, color)| {
            let label = LabelId::from_uuid(id());
            let made = Op::CreateLabel {
                id: label,
                project,
                name: name.into(),
                color: color.into(),
            };
            desk.mutate(made).unwrap();
            label
        })
        .into();
        let mut last: Option<SortKey> = None;
        for (at, (title, state, priority, due, who)) in works.iter().enumerate() {
            let task = IssueId::from_uuid(id());
            first.get_or_insert(task);
            let sort_key = SortKey::between(last.as_ref(), None).unwrap();
            last = Some(sort_key.clone());
            let made = Op::CreateIssue {
                id: task,
                project,
                title: (*title).into(),
                description_md: String::new(),
                state: states[*state],
                issue_type: IssueType::Task,
                priority: *priority,
                assignee: None,
                sort_key,
            };
            desk.mutate(made).unwrap();
            let patch = IssuePatch {
                assignee: Some(Assignee::User(people[*who])),
                due: Some(Set::from_option(due.map(|days| today.plus(days)))),
                labels: Some(vec![labels[at % 3]]),
                ..IssuePatch::default()
            };
            desk.mutate(Op::UpdateIssue { id: task, patch }).unwrap();
        }
    }
    describe(&desk, first.unwrap(), today);
    wait_for(&desk, "everything saved", |m| m.waiting() == 0).await;
}

/// Key, title, project, status, days until due, days of work, whose, steps (done or not).
type Card = (
    &'static str,
    usize,
    usize,
    i32,
    i32,
    usize,
    &'static [(&'static str, bool)],
);

const PROJECTS: [(&str, &str, &str); 5] = [
    ("Website relaunch", "WEB", "#6366F1"),
    ("Mobile app", "MOB", "#0D9488"),
    ("Billing API", "API", "#EA580C"),
    ("Design system", "DS", "#DB2777"),
    ("Internal tools", "OPS", "#71717A"),
];

const CARDS: [Card; 20] = [
    (
        "Design the new pricing page",
        0,
        2,
        7,
        11,
        0,
        &[
            ("Plan comparison table", true),
            ("Monthly and yearly toggle", true),
            ("Mobile layout", false),
            ("Copy review with marketing", false),
        ],
    ),
    (
        "Sign-in with Google and Microsoft",
        0,
        3,
        3,
        15,
        1,
        &[
            ("PKCE flow in system browser", true),
            ("Store tokens safely", true),
            ("Keychain on macOS", true),
            ("Refresh token rotation", false),
        ],
    ),
    (
        "Offline sync for tasks",
        0,
        3,
        4,
        12,
        1,
        &[
            ("Local queue", true),
            ("Replay in order", true),
            ("Conflict rules", false),
        ],
    ),
    ("Marketing site navigation", 0, 4, -7, 6, 2, &[]),
    (
        "Board drag and drop",
        0,
        2,
        5,
        14,
        2,
        &[
            ("Lift and drop animation", true),
            ("Keyboard moves", true),
            ("Write one sort key per move", false),
        ],
    ),
    ("Project budget settings", 0, 3, 6, 11, 3, &[]),
    (
        "Timeline zoom levels",
        0,
        1,
        9,
        3,
        0,
        &[
            ("Week zoom", false),
            ("Month zoom", false),
            ("Quarter zoom", false),
        ],
    ),
    (
        "Accessibility pass on the board",
        0,
        1,
        11,
        5,
        2,
        &[("Focus order", false), ("Screen reader labels", false)],
    ),
    (
        "Budget alerts by email",
        0,
        2,
        8,
        8,
        3,
        &[
            ("80% alert", true),
            ("100% alert", false),
            ("Email template", false),
        ],
    ),
    ("Hide rates from non-finance roles", 0, 4, -2, 4, 1, &[]),
    ("Export timesheets to CSV", 0, 1, 25, 13, 3, &[]),
    (
        "Invoice PDF layout",
        2,
        2,
        0,
        5,
        0,
        &[
            ("Totals block", true),
            ("Tax lines", true),
            ("Payment terms", false),
        ],
    ),
    (
        "Webhook retries",
        2,
        1,
        12,
        4,
        0,
        &[("Retry schedule", false), ("Delivery log", false)],
    ),
    ("Invoice numbering", 2, 4, -7, 3, 0, &[]),
    (
        "Button and input tokens",
        3,
        3,
        -1,
        6,
        0,
        &[
            ("Focus tokens", true),
            ("Error tokens", true),
            ("Docs page", false),
        ],
    ),
    ("Colour tokens for dark mode", 3, 4, -3, 5, 0, &[]),
    ("Order screen for small phones", 1, 2, 6, 9, 1, &[]),
    ("Menu photos and layout", 1, 2, 4, 9, 2, &[]),
    ("Push notifications", 1, 4, -4, 10, 1, &[]),
    ("Workspace admin", 4, 2, 30, 40, 0, &[]),
];

/// The company of the phone design, for holding the app beside it:
/// `SEED_SERVER=… DATABASE_URL=… cargo test -p mobile --test seed -- --ignored acme`.
#[tokio::test]
#[ignore = "writes to a server run by hand"]
#[allow(clippy::too_many_lines, reason = "one script")]
async fn acme() {
    let me = std::env::var("SEED_NAME").unwrap();
    let server = std::env::var("SEED_SERVER").unwrap().parse().unwrap();
    let pool = sqlx::PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let (workspace, asha) = server::bootstrap(
        &pool,
        &format!("{me}@example.com"),
        &format!("acme-{me}"),
        "Acme Studio",
    )
    .await
    .unwrap();
    let mut people = vec![asha];
    for name in ["rohan", "mina", "dev", "nisha", "kiran"] {
        people.push(member(&pool, workspace, name, "member").await);
    }
    let names = [
        "Asha Gurung",
        "Rohan Shrestha",
        "Mina Tamang",
        "Dev Karki",
        "Nisha Thapa",
        "Kiran Basnet",
    ];
    let mut desks = Vec::new();
    let mut caches = Vec::new();
    for (user, name) in people.iter().zip(names) {
        sqlx::query("UPDATE users SET name = $2 WHERE id = $1")
            .bind(user.as_uuid())
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        let (token, _) = session(&pool, *user).await;
        let cache = TempCache::new();
        desks.push(engine(server, workspace, *user, &token, &cache));
        caches.push(cache);
    }
    for desk in &desks {
        wait_for(desk, "the workspace", |m| m.members().count() == 6).await;
    }
    let boss = &desks[0];
    let today = Day::from_ms(client::now_ms());
    let mut projects = Vec::new();
    for (name, key, color) in PROJECTS {
        let project = ProjectId::from_uuid(id());
        let states: Vec<_> = DEFAULT_STATES
            .iter()
            .map(|_| WorkflowStateId::from_uuid(id()))
            .collect();
        boss.mutate(Op::CreateProject {
            id: project,
            key: key.into(),
            name: name.into(),
            color: color.into(),
            visibility: Visibility::Public,
            states: states.clone(),
        })
        .unwrap();
        for user in &people[1..] {
            boss.mutate(Op::SetProjectRole {
                project,
                user: *user,
                role: Some(domain::ProjectRole::Member),
            })
            .unwrap();
        }
        projects.push((project, states));
    }
    let mut tasks = Vec::new();
    let mut last: Option<SortKey> = None;
    for (title, project, state, due, lasts, who, steps) in CARDS {
        let (project, states) = &projects[project];
        let mut make = |title: &str, state: usize| {
            let task = IssueId::from_uuid(id());
            let sort_key = SortKey::between(last.as_ref(), None).unwrap();
            last = Some(sort_key.clone());
            boss.mutate(Op::CreateIssue {
                id: task,
                project: *project,
                title: title.into(),
                description_md: String::new(),
                state: states[state],
                issue_type: IssueType::Task,
                priority: Priority::Medium,
                assignee: None,
                sort_key,
            })
            .unwrap();
            task
        };
        let task = make(title, state);
        let under: Vec<_> = steps
            .iter()
            .map(|(step, done)| make(step, if *done { 4 } else { 1 }))
            .collect();
        let patch = IssuePatch {
            assignee: Some(Assignee::User(people[who])),
            start: Some(Set::To(today.plus(due - lasts))),
            due: Some(Set::To(today.plus(due))),
            description_md: Some(
                "Three plans, monthly and yearly toggle, comparison table and mobile layout."
                    .into(),
            ),
            ..IssuePatch::default()
        };
        boss.mutate(Op::UpdateIssue { id: task, patch }).unwrap();
        for step in under {
            let patch = IssuePatch {
                parent: Some(Set::To(task)),
                ..IssuePatch::default()
            };
            boss.mutate(Op::UpdateIssue { id: step, patch }).unwrap();
        }
        tasks.push(task);
    }
    for (project, name, day) in [
        (0, "Beta release", 7),
        (0, "Public launch", 25),
        (1, "Store review", 26),
        (2, "v2 webhooks", 11),
    ] {
        let sort_key = SortKey::between(None, None).unwrap();
        boss.mutate(Op::CreateMilestone {
            id: domain::MilestoneId::from_uuid(id()),
            project: projects[project].0,
            name: name.into(),
            target: Some(today.plus(day)),
            sort_key,
            description: String::new(),
            kind: domain::MilestoneKind::Goal,
        })
        .unwrap();
    }
    for (project, health, budget) in [
        (0, domain::Health::OnTrack, 3_200_000),
        (1, domain::Health::AtRisk, 2_100_000),
        (2, domain::Health::OnTrack, 1_600_000),
        (3, domain::Health::OnTrack, 900_000),
    ] {
        let patch = protocol::ProjectPatch {
            health: Some(Set::To(health)),
            ..protocol::ProjectPatch::default()
        };
        boss.mutate(Op::UpdateProject {
            id: projects[project].0,
            patch,
        })
        .unwrap();
        boss.mutate(Op::SetBudget {
            project: projects[project].0,
            kind: protocol::BudgetKind::Money,
            amount: Some(budget),
        })
        .unwrap();
        boss.mutate(Op::SetProjectDates {
            project: projects[project].0,
            start: Some(today.plus(-60)),
            target: Some(today.plus(30)),
        })
        .unwrap();
    }
    for user in &people {
        boss.mutate(Op::SetRate {
            id: domain::RateId::from_uuid(id()),
            user: *user,
            project: None,
            cost_minor: 4_500,
            bill_minor: Some(9_000),
            from: today.plus(-90),
        })
        .unwrap();
    }
    wait_for(boss, "the work saved", |m| m.waiting() == 0).await;
    let monday = domain::week_start(today);
    for (who, desk) in desks.iter().enumerate() {
        wait_for(desk, &format!("the work of {who}"), |m| {
            m.issue(tasks[19]).is_some()
        })
        .await;
        let log = |task: usize, back: i32, minutes: u16| {
            desk.mutate(Op::LogTime {
                id: TimeEntryId::from_uuid(id()),
                issue: tasks[task],
                day: today.plus(-back),
                minutes,
                note: String::new(),
                billable: true,
                started_ms: None,
            })
            .unwrap();
        };
        if who == 0 {
            for (task, minutes, back) in [
                (0, 120, 0),
                (11, 90, 0),
                (19, 102, 0),
                (0, 150, 1),
                (11, 120, 1),
                (14, 100, 1),
                (6, 135, 2),
                (14, 120, 2),
                (0, 210, 3),
                (19, 60, 3),
            ] {
                log(task, back, minutes);
            }
            desk.mutate(Op::StartTimer {
                id: TimeEntryId::from_uuid(id()),
                issue: tasks[0],
                day: today,
            })
            .unwrap();
        } else {
            let mine = [1, 16, 4, 5, 8, 2][who];
            for back in 0..42 {
                let day = today.plus(-back);
                if day < domain::week_start(day).plus(5) {
                    log(
                        mine,
                        back,
                        420 - u16::try_from(back).unwrap() * 4 + u16::try_from(who).unwrap() * 11,
                    );
                }
            }
        }
        wait_for(desk, "the hours saved", |m| m.waiting() == 0).await;
        if (1..4).contains(&who) {
            desk.mutate(Op::SubmitWeek {
                week_start: monday,
                note: ["", "Full week", "Two evenings on the board", ""][who].into(),
            })
            .unwrap();
        }
    }
    talk(&desks, &people, tasks[1], &format!("@{me}")).await;
}

/// The chats of the design: two channels with unread words, a client's, and two between two.
async fn talk(desks: &[client::Engine], people: &[UserId], card: IssueId, me: &str) {
    use domain::{ChannelId, ChannelKind, MessageId};
    let boss = &desks[0];
    let mut channels = Vec::new();
    for (name, kind, members) in [
        ("general", ChannelKind::Public, 0..6),
        ("himal-foods", ChannelKind::Public, 0..6),
        ("leadership", ChannelKind::Private, 4..6),
        ("website-relaunch", ChannelKind::Public, 0..5),
    ] {
        let channel = ChannelId::from_uuid(id());
        let members = people[members]
            .iter()
            .copied()
            .filter(|user| *user != people[0])
            .collect();
        boss.mutate(Op::CreateChannel {
            id: channel,
            kind,
            name: name.into(),
            topic: String::new(),
            members,
            voice: false,
        })
        .unwrap();
        channels.push(channel);
    }
    wait_for(boss, "the channels saved", |m| m.waiting() == 0).await;
    let say = async |who: usize,
                     channel: usize,
                     text: &str,
                     card: Option<IssueId>,
                     thread: Option<MessageId>| {
        let desk = &desks[who];
        wait_for(desk, "the channel", |m| {
            m.channel(channels[channel]).is_some()
        })
        .await;
        let message = MessageId::from_uuid(id());
        let mentions = if text.contains('@') {
            vec![people[0]]
        } else {
            Vec::new()
        };
        let text = text.replace("@Asha", me);
        desk.mutate(Op::PostMessage {
            id: message,
            channel: channels[channel],
            thread,
            text,
            mentions,
            files: Vec::new(),
            card,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        })
        .unwrap();
        wait_for(desk, "the word saved", |m| m.waiting() == 0).await;
        message
    };
    let mut review = None;
    for (who, channel, text, carries, replies) in WORDS {
        let card = carries.then_some(card);
        let thread = review.filter(|_| replies);
        let message = say(who, channel, text, card, thread).await;
        review = review.or(card.map(|_| message));
    }
}

/// Who says what in which channel, whether it carries the task, and whether it replies to that.
const WORDS: [(usize, usize, &str, bool, bool); 10] = [
    (4, 0, "Office is closed Dec 25 and Jan 1.", false, false),
    (
        3,
        1,
        "The new home screen looks right to us. Could the order button be larger on small phones?",
        false,
        false,
    ),
    (
        5,
        2,
        "Two January deals depend on the beta going out on time.",
        false,
        false,
    ),
    (
        4,
        2,
        "Engineering has room for one more project from Jan 11.",
        false,
        false,
    ),
    (
        2,
        3,
        "Pricing page is ready to look at. The yearly toggle changes the price in place.",
        false,
        false,
    ),
    (
        1,
        3,
        "Sign-in is up for review. A stolen token stops working straight away.",
        true,
        false,
    ),
    (
        3,
        3,
        "Budget alerts now send at 80% and 100%.",
        false,
        false,
    ),
    (2, 3, "Looks good on my side.", false, true),
    (1, 3, "Thanks. Merging after Asha has seen it.", false, true),
    (
        1,
        3,
        "@Asha can you review it before Monday? It blocks the beta build.",
        false,
        false,
    ),
];
