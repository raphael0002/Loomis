//! What one connected member may read; every streamed row passes `View::shown`.
use std::collections::{HashMap, HashSet};

use domain::{
    Action, Actor, ChannelId, ChannelKind, Level, Permission, ProjectId, ProjectRole, Rights,
    RoleId, RoleKind, Room, Target, UserId, Visibility, allowed, can, can_approve_week, can_invite,
    can_moderate_channel, can_post, can_purge, can_read_channel, can_see_online, can_time_out,
    can_view_emails, can_view_members, reaches,
};
use protocol::{Change, Row, usual_week};
use uuid::Uuid;

use crate::{
    chat,
    db::{self, DbError, Tx},
};

/// Which parts of a project's Insights a member gets beyond the counts and hours.
#[derive(Clone, Copy)]
pub(crate) struct Shows {
    /// Costs: whoever sees rates and costs.
    pub(crate) money: bool,
    /// The hours and money budgets.
    pub(crate) budget: bool,
    /// Hours per member, as far as `sees_time_of` goes: those who manage the project.
    pub(crate) by_member: bool,
}

pub(crate) struct View {
    actor: Actor,
    role: RoleId,
    /// The people in this member's team.
    team: HashSet<UserId>,
    projects: HashMap<ProjectId, (Visibility, Option<ProjectRole>)>,
    /// The public channels and those they are in, a direct one with its other person.
    channels: HashMap<ChannelId, (Room, Option<UserId>)>,
    /// For a guest, the people in their channels: the only ones they may see online.
    company: HashSet<UserId>,
}

impl View {
    /// `None` when `user`, signed in as `session`, may not open the transaction's workspace.
    pub(crate) async fn load(
        tx: &mut Tx,
        user: UserId,
        session: Option<Uuid>,
    ) -> Result<Option<Self>, DbError> {
        let Some((actor, role)) = db::acting(tx, user, session).await? else {
            return Ok(None);
        };
        let team = sqlx::query_scalar!(
            "SELECT user_id FROM memberships WHERE lead_id = $1",
            user.as_uuid()
        )
        .fetch_all(&mut **tx)
        .await?
        .into_iter()
        .map(UserId::from_uuid)
        .collect();
        let rows = sqlx::query!(
            r#"SELECT p.id, p.visibility, pm.role AS "role?" FROM projects p
               LEFT JOIN project_members pm ON pm.project_id = p.id AND pm.user_id = $1"#,
            user.as_uuid()
        )
        .fetch_all(&mut **tx)
        .await?;
        let mut projects = HashMap::with_capacity(rows.len());
        for row in rows {
            let role = row.role.as_deref().map(db::project_role).transpose()?;
            projects.insert(
                ProjectId::from_uuid(row.id),
                (db::visibility(&row.visibility)?, role),
            );
        }
        let mut view = Self {
            actor,
            role,
            team,
            projects,
            channels: channels(tx, user).await?,
            company: HashSet::new(),
        };
        if view.actor.kind.guest() {
            let reach: Vec<Uuid> = view.channel_reach().iter().map(|c| c.as_uuid()).collect();
            let people = sqlx::query_scalar!(
                "SELECT DISTINCT user_id FROM channel_members WHERE channel_id = ANY($1)",
                &reach
            )
            .fetch_all(&mut **tx)
            .await?;
            view.company = people.into_iter().map(UserId::from_uuid).collect();
        }
        Ok(Some(view))
    }

    pub(crate) const fn user(&self) -> UserId {
        self.actor.user
    }

    /// `row` as this member may read it, or `None`: guests get colleagues' names and roles only, a
    /// message from elsewhere does not say where to who does not read there, and a secret
    /// poll names nobody else.
    pub(crate) fn shown(&self, mut row: Row) -> Option<Row> {
        if !self.sees(&row) {
            return None;
        }
        if let Row::Member(member) = &mut row
            && member.user != self.actor.user
            && !can_view_emails(&self.actor)
        {
            member.email.clear();
            (member.starts, member.ends) = (None, None);
            member.week_minutes = usual_week();
            (member.lead, member.finance, member.invited) = (None, false, false);
            member.title.clear();
        }
        if let Row::Message(message) = &mut row
            && let Some(shared) = &mut message.shared
            && !self.sees_channel(shared.channel)
        {
            shared.channel = ChannelId::from_uuid(Uuid::nil());
        }
        if let Row::Message(message) = &mut row
            && let Some(poll) = &mut message.poll
            && poll.secret
        {
            for option in &mut poll.options {
                option.users.retain(|user| *user == self.actor.user);
            }
        }
        Some(row)
    }

    fn sees(&self, row: &Row) -> bool {
        match row {
            Row::Member(_) => can_view_members(&self.actor),
            Row::Project(project) => self.sees_project(project.id),
            Row::State(state) => self.sees_project(state.project),
            Row::Issue(issue) => self.sees_project(issue.project),
            // A saved view is private to its owner, and only while they can see its project.
            Row::View(view) => view.owner == self.actor.user && self.sees_project(view.project),
            Row::ProjectMember(member) => self.sees_project(member.project),
            Row::Comment(comment) => self.sees_project(comment.project),
            Row::Reaction(reaction) => self.sees_project(reaction.project),
            Row::Label(label) => self.sees_project(label.project),
            Row::Milestone(milestone) => self.sees_project(milestone.project),
            Row::Attachment(attachment) => self.sees_project(attachment.project),
            Row::Purged(purged) => self.sees_project(purged.project),
            Row::FilePurged(file) => self.sees_project(file.project),
            Row::Folder(folder) => self.sees_project(folder.project),
            Row::FolderPurged(folder) => self.sees_project(folder.project),
            Row::Repo(repo) => self.sees_project(repo.project),
            Row::GitLink(link) => self.sees_project(link.project),
            Row::Cycle(cycle) => self.sees_project(cycle.project),
            Row::Template(template) => self.sees_project(template.project),
            Row::Recurring(recurring) => self.sees_project(recurring.project),
            Row::Dependency(dependency) => self.sees_project(dependency.project),
            Row::MilestoneLink(link) => self.sees_project(link.project),
            // A webhook URL is a secret: only those who manage the project get it.
            Row::Webhook(hook) => self.may(hook.project, Action::ManageProject),
            // Private to the person who logged it (finance views come with rates).
            Row::TimeEntry(entry) => {
                entry.user == self.actor.user
                    && self.sees_time_of(entry.user)
                    && self.sees_project(entry.project)
            }
            // Private to its person, and only while they can see the issue's project.
            Row::Notification(notification) => {
                notification.user == self.actor.user && self.sees_project(notification.project)
            }
            // Your own weeks, and those you decide.
            Row::WeekApproval(week) => week.user == self.actor.user || self.decides_week(week.user),
            // Money, and per project only where they see it.
            Row::Rate(rate) => self.rates() && rate.project.is_none_or(|p| self.sees_money(p)),
            Row::Budget(budget) => self.may(budget.project, Action::ViewBudget),
            Row::ProjectCost(cost) => self.sees_money(cost.project),
            Row::Expense(expense) => self.sees_money(expense.project),
            Row::Billing(billing) => self.sees_money(billing.project),
            Row::ProjectProfit(profit) => self.sees_money(profit.project),
            Row::Currency(_) => self.rates() || self.budgets(),
            Row::TimeZone(_) | Row::Calendar(_) | Row::Role(_) | Row::Workspace(_) => true,
            Row::Invitation(_) => can_invite(&self.actor),
            Row::Channel(channel) => self.sees_channel(channel.id),
            Row::ChannelMember(member) => self.sees_channel(member.channel),
            Row::Message(message) => self.sees_channel(message.channel),
            // Private to its person; in a direct channel the other one sees what was read, but not
            // that it was marked unread.
            Row::ChannelRead(read) => {
                let other = self
                    .channels
                    .get(&read.channel)
                    .and_then(|&(_, other)| other);
                (read.user == self.actor.user || (other == Some(read.user) && !read.back))
                    && self.sees_channel(read.channel)
            }
            Row::ChannelNotify(row) => self.owns_in(row.user, row.channel),
            Row::SavedMessage(saved) => self.owns_in(saved.user, saved.channel),
            Row::ChatNotice(notice) => self.owns_in(notice.user, notice.channel),
            Row::WeekNotice(notice) => notice.user == self.actor.user,
            Row::Subscription(paid) => self.sees_money(paid.project),
            Row::RenewalNotice(notice) => {
                notice.user == self.actor.user && self.sees_money(notice.project)
            }
            Row::RingsFrom(row) => row.user == self.actor.user,
            // Their own words, also when they left the channel since.
            Row::ScheduledMessage(row) => row.user == self.actor.user,
            Row::Reminder(row) => self.owns_in(row.user, row.channel),
            Row::ChannelLayout(row) => row.user == self.actor.user,
            // The person it is about, and whoever can end it.
            Row::TimeOut(out) => out.user == self.actor.user || can_time_out(&self.actor),
            Row::ChannelBan(ban) => ban.user == self.actor.user || self.moderates(ban.channel),
            Row::WorkspaceBan(_) => allowed(&self.actor, Permission::ManageMembers),
            Row::Unknown => false,
        }
    }

    fn owns_in(&self, user: UserId, channel: ChannelId) -> bool {
        user == self.actor.user && self.sees_channel(channel)
    }

    /// Whether this member approves `owner`'s weeks or sends them back.
    pub(crate) fn decides_week(&self, owner: UserId) -> bool {
        can_approve_week(&self.actor, owner, self.team.contains(&owner))
    }

    /// Whether this member reads `channel`, its people, messages and files.
    pub(crate) fn sees_channel(&self, channel: ChannelId) -> bool {
        self.channels
            .get(&channel)
            .is_some_and(|&(room, _)| can_read_channel(&self.actor, room))
    }

    /// Whether this member moderates `channel`, also while they are timed out themselves.
    fn moderates(&self, channel: ChannelId) -> bool {
        let actor = Actor {
            timed_out: false,
            ..self.actor
        };
        self.channels
            .get(&channel)
            .is_some_and(|&(room, _)| can_moderate_channel(&actor, room))
    }

    /// The channels whose bans this member gets.
    pub(crate) fn moderated(&self) -> HashSet<ChannelId> {
        let channels = self.channels.keys().copied();
        channels.filter(|&id| self.moderates(id)).collect()
    }

    pub(crate) fn posts_in(&self, channel: ChannelId) -> bool {
        self.channels
            .get(&channel)
            .is_some_and(|&(room, _)| can_post(&self.actor, room))
    }

    /// Whether `channel` is public: being in it or not changes nothing about reading it.
    pub(crate) fn public(&self, channel: ChannelId) -> bool {
        self.channels
            .get(&channel)
            .is_some_and(|&(room, _)| room.kind == ChannelKind::Public)
    }

    /// The channels this member reads.
    pub(crate) fn channel_reach(&self) -> HashSet<ChannelId> {
        let channels = self.channels.keys().copied();
        channels.filter(|&id| self.sees_channel(id)).collect()
    }

    pub(crate) fn sees_online(&self, user: UserId) -> bool {
        can_see_online(&self.actor, self.company.contains(&user))
    }

    /// Whether `changes` may alter what this member sees: a project, their own role, team,
    /// project roles or channels, or which sign-ins open the workspace.
    pub(crate) fn outdated_by(&self, changes: &[Change]) -> bool {
        changes.iter().any(|change| match &change.row {
            Row::Project(_) | Row::Workspace(_) => true,
            Row::Member(member) => {
                member.user == self.actor.user
                    || member.lead == Some(self.actor.user)
                    || self.team.contains(&member.user)
            }
            Row::Role(role) => role.id == self.role,
            Row::ProjectMember(member) => member.user == self.actor.user,
            // Any other channel comes with its member's own row.
            Row::Channel(channel) => {
                channel.kind == ChannelKind::Public && !self.channels.contains_key(&channel.id)
            }
            Row::ChannelMember(member) => {
                member.user == self.actor.user
                    || (self.actor.kind.guest() && self.sees_channel(member.channel))
            }
            Row::TimeOut(out) => out.user == self.actor.user,
            Row::ChannelBan(ban) => ban.user == self.actor.user,
            Row::State(_)
            | Row::Issue(_)
            | Row::View(_)
            | Row::Comment(_)
            | Row::Reaction(_)
            | Row::Notification(_)
            | Row::Label(_)
            | Row::Milestone(_)
            | Row::Attachment(_)
            | Row::Purged(_)
            | Row::FilePurged(_)
            | Row::Folder(_)
            | Row::FolderPurged(_)
            | Row::TimeEntry(_)
            | Row::Rate(_)
            | Row::Budget(_)
            | Row::ProjectCost(_)
            | Row::Expense(_)
            | Row::Subscription(_)
            | Row::RenewalNotice(_)
            | Row::Billing(_)
            | Row::ProjectProfit(_)
            | Row::Currency(_)
            | Row::Repo(_)
            | Row::GitLink(_)
            | Row::Cycle(_)
            | Row::TimeZone(_)
            | Row::WeekApproval(_)
            | Row::Template(_)
            | Row::Recurring(_)
            | Row::Dependency(_)
            | Row::MilestoneLink(_)
            | Row::Calendar(_)
            | Row::Webhook(_)
            | Row::Invitation(_)
            | Row::ChannelRead(_)
            | Row::ChannelNotify(_)
            | Row::Message(_)
            | Row::SavedMessage(_)
            | Row::ChatNotice(_)
            | Row::WeekNotice(_)
            | Row::RingsFrom(_)
            | Row::ScheduledMessage(_)
            | Row::Reminder(_)
            | Row::ChannelLayout(_)
            | Row::WorkspaceBan(_)
            | Row::Unknown => false,
        })
    }

    /// Whether `row`, written while this member was away, may have changed what they see. Whose
    /// team someone left is not in the row, so for a team's lead any member's row counts.
    pub(crate) fn changed_by(&self, row: &Row) -> bool {
        let leads = self.actor.rights.level(Permission::ApproveTime) == Level::Team;
        match row {
            Row::Member(member) => leads || member.user == self.actor.user,
            Row::Role(role) => role.id == self.role,
            Row::ProjectMember(member) => member.user == self.actor.user,
            // A public channel closes and opens with it, and a manager gets who is banned.
            Row::ChannelBan(ban) => ban.user == self.actor.user,
            Row::ChannelMember(member) => member.user == self.actor.user && member.manager,
            _ => false,
        }
    }

    /// The projects this member may read.
    pub(crate) fn reach(&self) -> HashSet<ProjectId> {
        self.projects
            .keys()
            .copied()
            .filter(|&project| self.sees_project(project))
            .collect()
    }

    pub(crate) fn sees_project(&self, project: ProjectId) -> bool {
        self.may(project, Action::ViewProject)
    }

    /// The projects this member manages, whose webhooks they get.
    pub(crate) fn managed(&self) -> HashSet<ProjectId> {
        self.projects
            .keys()
            .copied()
            .filter(|&project| self.may(project, Action::ManageProject))
            .collect()
    }

    /// What this member may do beyond their projects: a client whose copy was made with other
    /// access than this needs a new one.
    pub(crate) fn access(&self) -> (RoleKind, Rights, HashSet<UserId>) {
        (self.actor.kind, self.actor.rights, self.team.clone())
    }

    /// Whether this member sees rates and costs at all.
    pub(crate) fn rates(&self) -> bool {
        allowed(&self.actor, Permission::SeeRates)
    }

    /// Whether this member sees budgets at all.
    pub(crate) fn budgets(&self) -> bool {
        allowed(&self.actor, Permission::SeeBudgets)
    }

    /// Whether this member sees the time `user` logged.
    pub(crate) fn sees_time_of(&self, user: UserId) -> bool {
        reaches(
            &self.actor,
            Permission::SeeTime,
            user,
            self.team.contains(&user),
        )
    }

    /// Whether this member opens the page of what `user` worked on.
    pub(crate) fn sees_work_of(&self, user: UserId) -> bool {
        reaches(
            &self.actor,
            Permission::SeePeople,
            user,
            self.team.contains(&user),
        )
    }

    /// What `project`'s Insights show this member: `None` for nothing (guests only see issues
    /// given to them, so no project-wide figures).
    pub(crate) fn insights(&self, project: ProjectId) -> Option<Shows> {
        (!self.actor.kind.guest() && self.sees_project(project)).then(|| Shows {
            money: self.sees_money(project),
            budget: self.may(project, Action::ViewBudget),
            by_member: self.may(project, Action::ManageProject)
                && self.actor.rights.level(Permission::SeeTime) >= Level::Team,
        })
    }

    pub(crate) fn sees_money(&self, project: ProjectId) -> bool {
        self.may(project, Action::ViewFinancials)
    }

    /// Whether they may delete work for good.
    pub(crate) fn may_purge(&self) -> bool {
        can_purge(&self.actor)
    }

    pub(crate) fn may(&self, project: ProjectId, action: Action) -> bool {
        self.projects
            .get(&project)
            .is_some_and(|&(visibility, role)| {
                let actor = Actor {
                    project_role: role,
                    ..self.actor
                };
                let target = Target {
                    visibility,
                    assignee: None,
                };
                can(&actor, action, &target)
            })
    }
}

/// The public channels and those `user` is in.
async fn channels(
    tx: &mut Tx,
    user: UserId,
) -> Result<HashMap<ChannelId, (Room, Option<UserId>)>, DbError> {
    let found = sqlx::query!(
        r#"SELECT c.id, c.kind, c.writers, cm.user_id IS NOT NULL AS "member!",
               c.creator_id = $1 AS "made!", coalesce(cm.writes, false) AS "writes!",
               coalesce(cm.manager, false) AS "manager!",
               EXISTS (SELECT 1 FROM channel_bans b
                       WHERE b.channel_id = c.id AND b.user_id = $1) AS "banned!",
               CASE c.first_id WHEN $1 THEN c.second_id ELSE c.first_id END AS other
           FROM channels c
           LEFT JOIN channel_members cm ON cm.channel_id = c.id AND cm.user_id = $1
           WHERE cm.user_id IS NOT NULL OR c.kind = 'public'"#,
        user.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    let channels = found.into_iter().map(|channel| {
        let room = Room::new(chat::channel_kind(&channel.kind)?, channel.member)
            .written_by(
                chat::writers(&channel.writers)?,
                channel.writes || channel.made,
            )
            .managed(channel.manager || channel.made)
            .banned(channel.banned);
        let other = channel.other.map(UserId::from_uuid);
        Ok((ChannelId::from_uuid(channel.id), (room, other)))
    });
    channels.collect()
}
