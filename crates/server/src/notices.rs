//! What people are told: the notices a write makes, and the email about those nobody read.
//!
//! An email goes out `MAIL_AFTER_MINUTES` after a notice, only while it is unread and its person
//! is not active on a device. Everything unread goes into that one email. What they may see and
//! what they want email about is looked up when it is written, not when the notice was made.
use std::collections::{BTreeMap, HashSet};

use domain::{
    Action, Actor, CommentId, Day, IssueId, MAIL_AFTER_MINUTES, MAIL_SHOWS_MAX, MailGroup,
    NotificationId, ProjectId, UserId, Visibility, WorkspaceId, can, can_approve_week, excerpt,
    hearers, week_hearers,
};
use protocol::{EmailChoices, NotificationRow, WeekNoticeKind, WeekNoticeRow};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    db::{self, DbError, NotificationRecord, Tx},
    mail::{self, Card, Letter},
    view::View,
};

/// Direct messages older than this are left to the app, as after a long stop of the server.
const MESSAGE_DAYS: i32 = 1;

/// A notice about a task.
pub(crate) struct Notice<'a> {
    pub(crate) user: UserId,
    pub(crate) kind: &'a str,
    pub(crate) issue: IssueId,
    pub(crate) project: ProjectId,
    pub(crate) comment: Option<CommentId>,
    /// `None` for an integration.
    pub(crate) actor: Option<UserId>,
}

/// Puts a notice in someone's Inbox; `None` when the same comment told them already. While they
/// have not read that a task moved, moving it again renews that notice, for one more email.
pub(crate) async fn add(
    tx: &mut Tx,
    workspace: WorkspaceId,
    notice: &Notice<'_>,
) -> Result<Option<NotificationRow>, DbError> {
    if notice.kind == "moved" {
        let renewed = sqlx::query_as!(
            NotificationRecord,
            r#"UPDATE notifications SET actor_id = $3, created_at = now(),
                   mail_at = coalesce(mail_at, now() + make_interval(mins => $5))
               WHERE id = (SELECT id FROM notifications
                           WHERE user_id = $1 AND issue_id = $2 AND kind = 'moved'
                             AND read_at IS NULL
                           ORDER BY created_at DESC LIMIT 1)
               RETURNING id, user_id, kind, issue_id AS "issue_id!", $4::uuid AS "project_id!",
                   comment_id, actor_id,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   read_at IS NOT NULL AS "read!""#,
            notice.user.as_uuid(),
            notice.issue.as_uuid(),
            notice.actor.map(UserId::as_uuid),
            notice.project.as_uuid(),
            MAIL_AFTER_MINUTES
        )
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(record) = renewed {
            mail_later(tx, workspace).await?;
            return Ok(Some(record.into()));
        }
    }
    let made = sqlx::query_as!(
        NotificationRecord,
        r#"INSERT INTO notifications (id, workspace_id, user_id, kind, issue_id, comment_id,
               actor_id, mail_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(mins => $9))
           ON CONFLICT DO NOTHING
           RETURNING id, user_id, kind, issue_id AS "issue_id!", $8::uuid AS "project_id!",
               comment_id, actor_id,
               (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
               read_at IS NOT NULL AS "read!""#,
        Uuid::now_v7(),
        workspace.as_uuid(),
        notice.user.as_uuid(),
        notice.kind,
        notice.issue.as_uuid(),
        notice.comment.map(CommentId::as_uuid),
        notice.actor.map(UserId::as_uuid),
        notice.project.as_uuid(),
        MAIL_AFTER_MINUTES
    )
    .fetch_optional(&mut **tx)
    .await?;
    if made.is_some() {
        mail_later(tx, workspace).await?;
    }
    Ok(made.map(NotificationRow::from))
}

/// Looks at what is unread once a notice made now is due. A direct message that did not ring for
/// someone, as they muted it or chose, is not emailed to them later either.
pub(crate) async fn mail_later(tx: &mut Tx, workspace: WorkspaceId) -> Result<(), DbError> {
    sqlx::query!(
        "UPDATE channel_members cm SET mailed_up_to = c.message_counter FROM channels c \
         WHERE c.id = cm.channel_id AND c.kind = 'direct' AND c.workspace_id = $1 \
           AND (cm.notify <> 'all' OR cm.muted_until > now()) \
           AND cm.mailed_up_to < c.message_counter",
        workspace.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) \
         VALUES ($1, $2, 'notices', now() + make_interval(mins => $3)) \
         ON CONFLICT (workspace_id, kind) DO UPDATE \
             SET run_at = least(jobs.run_at, EXCLUDED.run_at)",
        Uuid::now_v7(),
        workspace.as_uuid(),
        MAIL_AFTER_MINUTES
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Whether `user` is active here and may see a project of `visibility`.
pub(crate) async fn may_see(
    tx: &mut Tx,
    user: UserId,
    project: ProjectId,
    visibility: Visibility,
) -> Result<bool, DbError> {
    let Some((person, _)) = db::actor(tx, user).await? else {
        return Ok(false);
    };
    let role = sqlx::query_scalar!(
        "SELECT role FROM project_members WHERE project_id = $1 AND user_id = $2",
        project.as_uuid(),
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let person = Actor {
        project_role: role.as_deref().map(db::project_role).transpose()?,
        ..person
    };
    let resource = crate::mutate::visibility_only(visibility);
    Ok(can(&person, Action::ViewProject, &resource))
}

/// Whose task it is: its assignee and creator, and with `commenters` whoever wrote on it. Not
/// `actor`, nor those `told` already, nor who may not see it any more.
pub(crate) async fn owners(
    tx: &mut Tx,
    issue: IssueId,
    commenters: bool,
    actor: Option<UserId>,
    told: &[UserId],
) -> Result<Vec<UserId>, DbError> {
    let found = sqlx::query!(
        r#"SELECT i.project_id, p.visibility, i.assignee_id, i.creator_id,
               ARRAY(SELECT DISTINCT c.author_id FROM comments c
                     WHERE $2 AND c.issue_id = i.id AND c.archived_at IS NULL) AS "authors!"
           FROM issues i JOIN projects p ON p.id = i.project_id WHERE i.id = $1"#,
        issue.as_uuid(),
        commenters
    )
    .fetch_one(&mut **tx)
    .await?;
    let project = ProjectId::from_uuid(found.project_id);
    let visibility = db::visibility(&found.visibility)?;
    let people = (found.assignee_id.into_iter())
        .chain([found.creator_id])
        .chain(found.authors)
        .map(UserId::from_uuid);
    let mut owners = Vec::new();
    for user in hearers(people, actor, told) {
        if may_see(tx, user, project, visibility).await? {
            owners.push(user);
        }
    }
    Ok(owners)
}

/// Who hears that `owner` handed in a week.
pub(crate) async fn deciders(tx: &mut Tx, owner: UserId) -> Result<Vec<UserId>, DbError> {
    let lead = sqlx::query_scalar!(
        "SELECT lead_id FROM memberships WHERE user_id = $1",
        owner.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?
    .map(UserId::from_uuid);
    let members = sqlx::query_scalar!("SELECT user_id FROM memberships WHERE status = 'active'")
        .fetch_all(&mut **tx)
        .await?;
    // ponytail: one read per member, only when a week is handed in; join the roles if companies
    // here reach thousands.
    let mut deciders = Vec::new();
    for user in members.into_iter().map(UserId::from_uuid) {
        let Some((person, _)) = db::actor(tx, user).await? else {
            continue;
        };
        if can_approve_week(&person, owner, lead == Some(user)) {
            deciders.push(user);
        }
    }
    Ok(week_hearers(lead, deciders))
}

/// Puts a notice about `owner`'s week in someone's Inbox.
pub(crate) async fn add_week(
    tx: &mut Tx,
    workspace: WorkspaceId,
    user: UserId,
    kind: &str,
    (owner, week_start): (UserId, Day),
    actor: UserId,
) -> Result<Vec<WeekNoticeRow>, DbError> {
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO notifications (id, workspace_id, user_id, kind, week_user, week_start, \
             actor_id, mail_at) \
         VALUES ($1, $2, $3, $4, $5, DATE '1970-01-01' + $6::integer, $7, \
             now() + make_interval(mins => $8))",
        id,
        workspace.as_uuid(),
        user.as_uuid(),
        kind,
        owner.as_uuid(),
        week_start.days(),
        actor.as_uuid(),
        MAIL_AFTER_MINUTES
    )
    .execute(&mut **tx)
    .await?;
    mail_later(tx, workspace).await?;
    week_rows(tx, user, Some(&[id])).await
}

/// `user`'s notices about weeks, the newest first, or `only` some of them.
pub(crate) async fn week_rows(
    tx: &mut Tx,
    user: UserId,
    only: Option<&[Uuid]>,
) -> Result<Vec<WeekNoticeRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT id, kind, week_user AS "owner!", actor_id AS "actor_id!",
               week_start - DATE '1970-01-01' AS "week_start!", read_at IS NOT NULL AS "read!",
               (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!"
           FROM notifications
           WHERE user_id = $1 AND week_user IS NOT NULL AND ($2::uuid[] IS NULL OR id = ANY($2))
           ORDER BY created_at DESC LIMIT $3"#,
        user.as_uuid(),
        only,
        i64::try_from(domain::INBOX_MAX).unwrap_or(i64::MAX)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|notice| WeekNoticeRow {
        id: NotificationId::from_uuid(notice.id),
        user,
        kind: match notice.kind.as_str() {
            "week_submitted" => WeekNoticeKind::Submitted,
            "week_approved" => WeekNoticeKind::Approved,
            "week_rejected" => WeekNoticeKind::Rejected,
            _ => WeekNoticeKind::Unknown,
        },
        owner: UserId::from_uuid(notice.owner),
        week_start: Day::from_days(notice.week_start),
        actor: UserId::from_uuid(notice.actor_id),
        created_ms: notice.created_ms,
        read: notice.read,
    });
    Ok(rows.collect())
}

/// What `user` wants email about: everything until they say otherwise.
pub(crate) async fn choices(tx: &mut Tx, user: UserId) -> Result<EmailChoices, DbError> {
    let found = sqlx::query_as!(
        EmailChoices,
        "SELECT tasks, chat, github, timesheets FROM email_choices WHERE user_id = $1",
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(found.unwrap_or(EmailChoices {
        tasks: true,
        chat: true,
        github: true,
        timesheets: true,
    }))
}

pub(crate) async fn choose(
    tx: &mut Tx,
    workspace: WorkspaceId,
    user: UserId,
    choices: EmailChoices,
) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO email_choices (workspace_id, user_id, tasks, chat, github, timesheets) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (workspace_id, user_id) DO UPDATE \
             SET tasks = EXCLUDED.tasks, chat = EXCLUDED.chat, github = EXCLUDED.github, \
                 timesheets = EXCLUDED.timesheets",
        workspace.as_uuid(),
        user.as_uuid(),
        choices.tasks,
        choices.chat,
        choices.github,
        choices.timesheets
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Whose choices an email's link changes, and the workspace's name; `None` for an unknown link.
pub(crate) async fn linked(tx: &mut Tx, link: Uuid) -> Result<Option<(UserId, String)>, DbError> {
    let user = sqlx::query_scalar!("SELECT user_id FROM email_choices WHERE link = $1", link)
        .fetch_optional(&mut **tx)
        .await?;
    match user {
        Some(user) => Ok(Some((
            UserId::from_uuid(user),
            db::workspace_row(tx).await?.name,
        ))),
        None => Ok(None),
    }
}

/// What one email could tell its person.
struct Item {
    group: MailGroup,
    due: bool,
    line: String,
    title: String,
    text: String,
    link: String,
    /// The channel it is from, for whoever left it.
    channel: Option<domain::ChannelId>,
    project: Option<ProjectId>,
    /// The project whose money it is about.
    money: Option<ProjectId>,
    /// Whose week waits for a decision.
    decides: Option<UserId>,
}

/// Emails what people of `workspace` have not read in time, then sets when to look again: soon
/// while something still waits, as for someone in `unrung`, who is active now or not to be disturbed.
/// Without it, who is active is not known yet and nothing goes out.
pub(crate) async fn mail(
    pool: &PgPool,
    workspace: WorkspaceId,
    unrung: Option<&HashSet<UserId>>,
) -> Result<(), DbError> {
    let mut tx = db::begin_write(pool, workspace).await?;
    let mut waiting: BTreeMap<UserId, Vec<Item>> = BTreeMap::new();
    unread_notices(&mut tx, workspace, &mut waiting).await?;
    unread_messages(&mut tx, workspace, &mut waiting).await?;
    let (mut left, mut held) = (false, Vec::new());
    for (user, items) in waiting {
        let away = unrung.is_some_and(|unrung| !unrung.contains(&user));
        if away
            && items.iter().any(|item| item.due)
            && write_to(&mut tx, workspace, user, items).await?
        {
            settle(&mut tx, user).await?;
        } else {
            left = true;
            held.push(user.as_uuid());
        }
    }
    // Read before it was due, or about something archived since: nothing left to tell.
    sqlx::query!(
        "UPDATE notifications SET mail_at = NULL \
         WHERE mail_at <= now() AND (read_at IS NOT NULL OR user_id <> ALL($1))",
        &held
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE jobs SET run_at = now() + CASE WHEN $2 THEN interval '1 minute' \
                                               ELSE interval '1 day' END \
         WHERE workspace_id = $1 AND kind = 'notices'",
        workspace.as_uuid(),
        left
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Notices no email told of yet and nobody read. One about a message is read with its channel,
/// unless it is in a thread, and nobody is told about one they muted; a week that was decided or
/// taken back needs no decision, and what was renewed or stopped no reminder.
async fn unread_notices(
    tx: &mut Tx,
    workspace: WorkspaceId,
    waiting: &mut BTreeMap<UserId, Vec<Item>>,
) -> Result<(), DbError> {
    let found = sqlx::query!(
        r#"SELECT n.user_id, n.kind, n.mail_at <= now() AS "due!", a.name AS "actor?",
               i.project_id AS "project_id?", p.key AS "key?", i.number AS "number?",
               i.title AS "title?", s.name AS "state?", c.body_md AS "comment?",
               m.channel_id AS "channel_id?", m.body AS "message?", ch.name AS "channel?",
               n.week_user, to_char(n.week_start, 'FMMon FMDD, YYYY') AS "week?",
               sb.project_id AS "pays_id?", sb.name AS "paid?", sp.name AS "pays?",
               to_char(n.renews_on, 'FMMon FMDD, YYYY') AS "renews?"
           FROM notifications n
           LEFT JOIN users a ON a.id = n.actor_id
           LEFT JOIN issues i ON i.id = n.issue_id
           LEFT JOIN projects p ON p.id = i.project_id
           LEFT JOIN workflow_states s ON s.id = i.state_id
           LEFT JOIN comments c ON c.id = n.comment_id
           LEFT JOIN messages m ON m.id = n.message_id
           LEFT JOIN channels ch ON ch.id = m.channel_id
           LEFT JOIN channel_members cm ON cm.channel_id = m.channel_id AND cm.user_id = n.user_id
           LEFT JOIN week_approvals wa ON wa.user_id = n.week_user AND wa.week_start = n.week_start
           LEFT JOIN subscriptions sb ON sb.id = n.subscription_id
           LEFT JOIN projects sp ON sp.id = sb.project_id
           WHERE n.mail_at IS NOT NULL AND n.read_at IS NULL
             AND sb.archived_at IS NULL AND sp.archived_at IS NULL
             AND (sb.id IS NULL OR (sb.state = 'active' AND sb.next_on = n.renews_on))
             AND c.archived_at IS NULL AND m.deleted_at IS NULL AND i.archived_at IS NULL
             AND p.archived_at IS NULL
             AND (m.id IS NULL OR m.thread_id IS NOT NULL
                  OR coalesce(greatest(cm.read_up_to, cm.seen_up_to), 0) < m.number)
             AND coalesce(cm.muted_until <= now(), true)
             AND (n.kind <> 'week_submitted' OR wa.status = 'submitted')
           ORDER BY n.created_at"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for notice in found {
        let by = notice.actor.as_deref().unwrap_or("GitHub");
        let task = (notice.key.as_deref().zip(notice.number))
            .map_or_else(String::new, |(key, number)| format!("{key}-{number}"));
        let state = notice.state.as_deref().unwrap_or_default();
        let place = (notice.channel.as_deref())
            .filter(|name| !name.is_empty())
            .map_or_else(
                || "in a direct message".to_owned(),
                |name| format!("in #{name}"),
            );
        let in_chat = notice.channel_id.is_some();
        let (group, text) = match notice.kind.as_str() {
            "mention" if in_chat => (MailGroup::Chat, format!("{by} mentioned you {place}")),
            "reply" => (MailGroup::Chat, format!("{by} replied to you {place}")),
            "shout" => (MailGroup::Chat, format!("{by} wrote to everyone {place}")),
            "mention" => (MailGroup::Tasks, format!("{by} mentioned you in {task}")),
            "assigned" => (MailGroup::Tasks, format!("{by} assigned you {task}")),
            "comment" => (MailGroup::Tasks, format!("{by} commented on {task}")),
            "moved" => (MailGroup::Tasks, format!("{by} moved {task} to {state}")),
            "pull_opened" => (MailGroup::GitHub, format!("Pull request opened for {task}")),
            "pull_merged" => (MailGroup::GitHub, format!("Pull request merged for {task}")),
            "pull_closed" => (MailGroup::GitHub, format!("Pull request closed for {task}")),
            "week_submitted" => (MailGroup::Timesheets, format!("{by} handed in a week")),
            "week_approved" => (MailGroup::Timesheets, format!("{by} approved your week")),
            "week_rejected" => (MailGroup::Timesheets, format!("{by} sent back your week")),
            "renewal" => {
                let (paid, day) = notice.paid.zip(notice.renews).unwrap_or_default();
                (MailGroup::Tasks, format!("{paid} renews on {day}"))
            }
            _ => continue,
        };
        let week = (notice.week).map_or_else(String::new, |day| format!("Week of {day}"));
        let decides = notice
            .week_user
            .filter(|_| notice.kind == "week_submitted")
            .map(UserId::from_uuid);
        let link = match group {
            MailGroup::Chat => mail::open_link(workspace, "chat"),
            MailGroup::Timesheets if decides.is_some() => mail::open_link(workspace, "approvals"),
            MailGroup::Timesheets => mail::open_link(workspace, "timesheet"),
            _ if notice.pays_id.is_some() => mail::open_link(workspace, "inbox"),
            MailGroup::Tasks | MailGroup::GitHub => mail::open_link(workspace, &task),
        };
        let said = notice.comment.or(notice.message).unwrap_or_default();
        let user = UserId::from_uuid(notice.user_id);
        waiting.entry(user).or_default().push(Item {
            group,
            due: notice.due,
            line: text,
            title: notice.title.or(notice.pays).unwrap_or(week),
            text: excerpt(&said),
            link,
            channel: notice.channel_id.map(domain::ChannelId::from_uuid),
            project: notice.project_id.map(ProjectId::from_uuid),
            money: notice.pays_id.map(ProjectId::from_uuid),
            decides,
        });
    }
    Ok(())
}

/// Direct messages no email told of yet and their person has not read, not even if they marked
/// them unread. Those that mention or answer them have a notice.
async fn unread_messages(
    tx: &mut Tx,
    workspace: WorkspaceId,
    waiting: &mut BTreeMap<UserId, Vec<Item>>,
) -> Result<(), DbError> {
    let found = sqlx::query!(
        r#"SELECT cm.user_id, cm.notify, m.channel_id, m.body, a.name AS author,
               coalesce(cm.muted_until > now(), false) AS "muted!",
               m.created_at <= now() - make_interval(mins => $1) AS "due!"
           FROM channels c
           JOIN channel_members cm ON cm.channel_id = c.id
           JOIN messages m ON m.channel_id = c.id
           JOIN users a ON a.id = m.author_id
           WHERE c.kind = 'direct' AND m.author_id <> cm.user_id AND m.thread_id IS NULL
             AND m.number > greatest(cm.read_up_to, cm.seen_up_to, cm.mailed_up_to)
             AND m.deleted_at IS NULL AND m.event IS NULL
             AND m.created_at > now() - make_interval(days => $2)
             AND NOT EXISTS (SELECT 1 FROM notifications n
                             WHERE n.message_id = m.id AND n.user_id = cm.user_id)
           ORDER BY m.created_at"#,
        MAIL_AFTER_MINUTES,
        MESSAGE_DAYS
    )
    .fetch_all(&mut **tx)
    .await?;
    for message in found {
        if !crate::chat::hears(&message.notify, message.muted)?.rings(false) {
            continue;
        }
        let user = UserId::from_uuid(message.user_id);
        waiting.entry(user).or_default().push(Item {
            group: MailGroup::Chat,
            due: message.due,
            line: format!("{} sent you a message", message.author),
            title: String::new(),
            text: excerpt(&message.body),
            link: mail::open_link(workspace, "chat"),
            channel: Some(domain::ChannelId::from_uuid(message.channel_id)),
            project: None,
            money: None,
            decides: None,
        });
    }
    Ok(())
}

/// Queues the email to `user` about what they may still see and want to hear of, if anything;
/// false while none of that is due yet.
async fn write_to(
    tx: &mut Tx,
    workspace: WorkspaceId,
    user: UserId,
    items: Vec<Item>,
) -> Result<bool, DbError> {
    let Some(view) = View::load(tx, user, None).await? else {
        return Ok(true);
    };
    // Made with the first email, so each one can carry its link.
    let choices = sqlx::query!(
        "INSERT INTO email_choices (workspace_id, user_id) VALUES ($1, $2) \
         ON CONFLICT (workspace_id, user_id) DO UPDATE SET user_id = EXCLUDED.user_id \
         RETURNING link, tasks, chat, github, timesheets",
        workspace.as_uuid(),
        user.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    let wanted: Vec<Item> = (items.into_iter())
        .filter(|item| match item.group {
            MailGroup::Tasks => choices.tasks,
            MailGroup::Chat => choices.chat,
            MailGroup::GitHub => choices.github,
            MailGroup::Timesheets => choices.timesheets,
        })
        .filter(|item| item.channel.is_none_or(|id| view.sees_channel(id)))
        .filter(|item| item.project.is_none_or(|id| view.sees_project(id)))
        .filter(|item| item.money.is_none_or(|id| view.sees_money(id)))
        .filter(|item| item.decides.is_none_or(|owner| view.decides_week(owner)))
        .collect();
    if !wanted.iter().any(|item| item.due) {
        return Ok(wanted.is_empty());
    }
    let to = sqlx::query_scalar!("SELECT email FROM users WHERE id = $1", user.as_uuid())
        .fetch_one(&mut **tx)
        .await?;
    let place = db::workspace_row(tx).await?.name;
    let off = mail::off_link(workspace, choices.link);
    let message = letter(&wanted, (workspace, &place), &off);
    mail::queue(tx, workspace, &to, message, Some(&off)).await?;
    Ok(true)
}

/// One email about all of `items`, which are not empty.
fn letter(items: &[Item], place: (WorkspaceId, &str), off: &str) -> (String, String, String) {
    let workspace = place.1;
    let inbox = mail::open_link(place.0, "inbox");
    let (subject, button) = match items {
        [only] => (
            match only.title.as_str() {
                "" => only.line.clone(),
                title => format!("{}: {title}", only.line),
            },
            Some(("Open in Loomis", only.link.as_str())),
        ),
        _ => (
            format!("{} updates in {workspace}", items.len()),
            Some(("Open your notifications", inbox.as_str())),
        ),
    };
    let more = items.len().saturating_sub(MAIL_SHOWS_MAX);
    let cards = (items.iter().take(MAIL_SHOWS_MAX))
        .map(|item| Card {
            line: &item.line,
            title: &item.title,
            text: &item.text,
            link: &item.link,
        })
        .collect();
    let after = match more {
        0 => String::new(),
        1 => "And 1 more in your notifications.".to_owned(),
        more => format!("And {more} more in your notifications."),
    };
    let heading = match items {
        [_] => "You have an update".to_owned(),
        _ => format!("You have {} updates", items.len()),
    };
    mail::letter(&Letter {
        subject,
        heading,
        intro: format!("Unread for you in {workspace}."),
        cards,
        after,
        button,
        reason: format!("You get this because you are a member of {workspace} on Loomis."),
        off: Some(off),
    })
}

/// `user` was told: what waited for them no longer does.
async fn settle(tx: &mut Tx, user: UserId) -> Result<(), DbError> {
    sqlx::query!(
        "UPDATE notifications SET mail_at = NULL WHERE user_id = $1 AND mail_at IS NOT NULL",
        user.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE channel_members cm SET mailed_up_to = c.message_counter FROM channels c \
         WHERE c.id = cm.channel_id AND c.kind = 'direct' AND cm.user_id = $1 \
           AND cm.mailed_up_to < c.message_counter",
        user.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
