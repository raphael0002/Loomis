//! The timeline: moving tasks and milestones with whatever is linked after them, links, locked
//! dates and the company calendar. `domain::Schedule` holds the rules. A write holds the workspace
//! lock, so two people linking at once cannot close a loop between them.
use std::collections::HashSet;

use domain::{
    Action, Calendar, Day, IssueId, Link, MilestoneId, PlanItem, Planned, ProjectId, Schedule,
    Span, can, can_run_workspace, check_work_week, day_off_name, unfinished,
};
use protocol::{IssuePatch, LinkState, MilestoneRow, Op, PlanDates, RejectCode, Row, Set};

use super::{MutationError, Write, reject, visibility_only};
use crate::db::{self, MilestoneRecord};

/// Most dates one Undo puts back.
const RESTORE_MAX: usize = 5_000;

impl Write {
    pub(super) async fn schedule_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::Reschedule {
                item,
                to,
                skip_days_off,
            } => self.reschedule(item, to, skip_days_off).await,
            Op::LinkTasks {
                link,
                skip_days_off,
            } => self.link_tasks(link, skip_days_off).await,
            Op::UnlinkTasks { before, after } => self.unlink_tasks(before, after).await,
            Op::RestorePlan { dates, link } => self.restore_plan(&dates, link).await,
            Op::LockDates { item, locked } => self.lock_dates(item, locked).await,
            Op::SetWorkWeek { week, day_minutes } => self.set_work_week(week, day_minutes).await,
            Op::SetDayOff { day, name } => self.set_day_off(day, name.as_deref()).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn reschedule(
        &mut self,
        item: PlanItem,
        to: Span,
        skip_days_off: bool,
    ) -> Result<(), MutationError> {
        let to = to.checked().map_err(|_| reject(RejectCode::Invalid))?;
        let project = self.plannable(item).await?;
        let schedule = self.schedule(project, skip_days_off).await?;
        self.save_spans(schedule.reschedule(item, to)).await
    }

    async fn link_tasks(
        &mut self,
        link: Link<PlanItem>,
        skip_days_off: bool,
    ) -> Result<(), MutationError> {
        let link = link.checked().map_err(|_| reject(RejectCode::Invalid))?;
        let project = self.plannable(link.before).await?;
        if self.plannable(link.after).await? != project {
            return Err(reject(RejectCode::Invalid));
        }
        let moved = self
            .schedule(project, skip_days_off)
            .await?
            .with_link(link)
            .ok_or(reject(RejectCode::Conflict))?;
        let state = LinkState {
            link,
            removed: false,
        };
        self.save_link(project, state).await?;
        self.save_spans(moved).await
    }

    async fn unlink_tasks(
        &mut self,
        before: PlanItem,
        after: PlanItem,
    ) -> Result<(), MutationError> {
        let project = self.plannable(before).await?;
        let link = self
            .schedule(project, true)
            .await?
            .links
            .into_iter()
            .find(|link| (link.before, link.after) == (before, after))
            .ok_or(reject(RejectCode::NotFound))?;
        let state = LinkState {
            link,
            removed: true,
        };
        self.save_link(project, state).await
    }

    async fn restore_plan(
        &mut self,
        dates: &[PlanDates],
        link: Option<LinkState>,
    ) -> Result<(), MutationError> {
        let first = dates
            .first()
            .map(|dates| dates.item)
            .or(link.map(|state| state.link.before))
            .ok_or(reject(RejectCode::Invalid))?;
        let mut seen = HashSet::new();
        if dates.len() > RESTORE_MAX || !dates.iter().all(|dates| seen.insert(dates.item)) {
            return Err(reject(RejectCode::Invalid));
        }
        let project = self.plannable(first).await?;
        if let Some(state) = link {
            let link = state
                .link
                .checked()
                .map_err(|_| reject(RejectCode::Invalid))?;
            if self.plannable(link.before).await? != project
                || self.plannable(link.after).await? != project
            {
                return Err(reject(RejectCode::Invalid));
            }
            if !state.removed
                && self
                    .schedule(project, true)
                    .await?
                    .loops(link.before, link.after)
            {
                return Err(reject(RejectCode::Conflict));
            }
            self.save_link(project, state).await?;
        }
        for dates in dates {
            if self.plannable(dates.item).await? != project {
                return Err(reject(RejectCode::Invalid));
            }
            self.save_dates(dates.item, dates.start, dates.due).await?;
        }
        Ok(())
    }

    /// The open project of `item`, whose timeline the actor must be allowed to plan.
    async fn plannable(&mut self, item: PlanItem) -> Result<ProjectId, MutationError> {
        let project = match item {
            PlanItem::Issue(id) => {
                sqlx::query_scalar!(
                    "SELECT project_id FROM issues WHERE id = $1 AND archived_at IS NULL",
                    id.as_uuid()
                )
                .fetch_optional(&mut *self.tx)
                .await?
            }
            PlanItem::Milestone(id) => {
                sqlx::query_scalar!(
                    "SELECT project_id FROM milestones WHERE id = $1 AND archived_at IS NULL",
                    id.as_uuid()
                )
                .fetch_optional(&mut *self.tx)
                .await?
            }
        };
        let project = ProjectId::from_uuid(project.ok_or(reject(RejectCode::NotFound))?);
        let (actor, visibility) = self.in_project(project).await?;
        if can(&actor, Action::PlanTimeline, &visibility_only(visibility)) {
            Ok(project)
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    /// The project's plan as stored: its dated tasks and milestones, and every live link.
    pub(super) async fn schedule(
        &mut self,
        project: ProjectId,
        skip_days_off: bool,
    ) -> Result<Schedule<PlanItem>, MutationError> {
        let mut tasks = self.dated_issues(project).await?;
        tasks.extend(self.dated_milestones(project).await?);
        let links = db::plan_links(&mut self.tx, Some(project))
            .await?
            .into_iter()
            .filter(|(_, state)| !state.removed)
            .map(|(_, state)| state.link)
            .collect();
        let moves = sqlx::query_scalar!(
            "SELECT linked_moves FROM projects WHERE id = $1",
            project.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(Schedule {
            tasks,
            links,
            calendar: if skip_days_off {
                db::calendar(&mut self.tx).await?.calendar()
            } else {
                Calendar::every_day()
            },
            moves: db::linked_moves(&moves)?,
        })
    }

    async fn dated_issues(
        &mut self,
        project: ProjectId,
    ) -> Result<Vec<Planned<PlanItem>>, MutationError> {
        let issues = sqlx::query!(
            r#"SELECT i.id, i.start_date - DATE '1970-01-01' AS start,
                   i.due_date - DATE '1970-01-01' AS due, i.dates_locked, s.category
               FROM issues i JOIN workflow_states s ON s.id = i.state_id
               WHERE i.project_id = $1 AND i.archived_at IS NULL AND NOT i.triage
                 AND (i.start_date IS NOT NULL OR i.due_date IS NOT NULL)
               ORDER BY i.number"#,
            project.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut tasks = Vec::with_capacity(issues.len());
        for issue in issues {
            let (start, due) = (
                issue.start.map(Day::from_days),
                issue.due.map(Day::from_days),
            );
            if let Some(span) = Span::planned(start, due) {
                tasks.push(Planned {
                    id: PlanItem::Issue(IssueId::from_uuid(issue.id)),
                    span,
                    milestone: false,
                    locked: issue.dates_locked,
                    done: !unfinished(db::category(&issue.category)?),
                });
            }
        }
        Ok(tasks)
    }

    async fn dated_milestones(
        &mut self,
        project: ProjectId,
    ) -> Result<Vec<Planned<PlanItem>>, MutationError> {
        let milestones = sqlx::query!(
            r#"SELECT id, target_date - DATE '1970-01-01' AS "target!", dates_locked
               FROM milestones
               WHERE project_id = $1 AND archived_at IS NULL AND target_date IS NOT NULL
                   AND kind = 'goal'
               ORDER BY sort_key"#,
            project.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(milestones
            .into_iter()
            .map(|milestone| {
                let day = Day::from_days(milestone.target);
                Planned {
                    id: PlanItem::Milestone(MilestoneId::from_uuid(milestone.id)),
                    span: Span {
                        start: day,
                        end: day,
                    },
                    milestone: true,
                    locked: milestone.dates_locked,
                    done: false,
                }
            })
            .collect())
    }

    async fn save_spans(&mut self, moved: Vec<(PlanItem, Span)>) -> Result<(), MutationError> {
        for (item, span) in moved {
            // Far enough along a chain, a pushed task can leave the years Loomis accepts.
            let span = span.checked().map_err(|_| reject(RejectCode::Invalid))?;
            let (start, due) = match item {
                PlanItem::Issue(id) => {
                    let issue = self.reload(id).await?;
                    span.dates(issue.start, issue.due)
                }
                PlanItem::Milestone(_) => (None, Some(span.end)),
            };
            self.save_dates(item, start, due).await?;
        }
        Ok(())
    }

    async fn save_dates(
        &mut self,
        item: PlanItem,
        start: Option<Day>,
        due: Option<Day>,
    ) -> Result<(), MutationError> {
        match item {
            PlanItem::Issue(id) => {
                let patch = IssuePatch {
                    start: Some(Set::from_option(start)),
                    due: Some(Set::from_option(due)),
                    ..IssuePatch::default()
                };
                self.update_issue(id, patch).await
            }
            PlanItem::Milestone(id) => self.save_target(id, due).await,
        }
    }

    /// Writes a milestone's day; the caller checked who asks.
    pub(super) async fn save_target(
        &mut self,
        id: MilestoneId,
        target: Option<Day>,
    ) -> Result<(), MutationError> {
        let target = target
            .map(Day::checked)
            .transpose()
            .map_err(|_| reject(RejectCode::Invalid))?;
        sqlx::query!(
            "UPDATE milestones SET target_date = DATE '1970-01-01' + $2::integer WHERE id = $1",
            id.as_uuid(),
            target.map(Day::days)
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_milestone(id).await
    }

    pub(super) async fn log_milestone(&mut self, id: MilestoneId) -> Result<(), MutationError> {
        let record = sqlx::query_as!(
            MilestoneRecord,
            r#"SELECT id, project_id, name, description,
                   target_date - DATE '1970-01-01' AS target, sort_key,
                   archived_at IS NOT NULL AS "archived!", dates_locked,
                   kind, released_on - DATE '1970-01-01' AS released
               FROM milestones WHERE id = $1"#,
            id.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = MilestoneRow::try_from(record)?;
        self.log(row.project, Row::Milestone(row), id.as_uuid(), "update")
            .await
    }

    /// Stores a checked link: new, changed or removed.
    async fn save_link(
        &mut self,
        project: ProjectId,
        state: LinkState,
    ) -> Result<(), MutationError> {
        let LinkState { link, removed } = state;
        let rule = db::link_rule_sql(link.rule);
        let (milestone, issue, milestone_first) = match (link.before, link.after) {
            (PlanItem::Milestone(milestone), PlanItem::Issue(issue)) => (milestone, issue, true),
            (PlanItem::Issue(issue), PlanItem::Milestone(milestone)) => (milestone, issue, false),
            // Milestones wait on work, not on each other.
            (PlanItem::Milestone(_), PlanItem::Milestone(_)) => {
                return Err(reject(RejectCode::Invalid));
            }
            (PlanItem::Issue(first), PlanItem::Issue(second)) => {
                sqlx::query!(
                    r#"INSERT INTO issue_dependencies (workspace_id, project_id, blocker_id,
                           blocked_id, rule, gap_days, removed_at)
                       VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $7 THEN now() END)
                       ON CONFLICT (blocker_id, blocked_id) DO UPDATE
                           SET rule = EXCLUDED.rule, gap_days = EXCLUDED.gap_days,
                               removed_at = EXCLUDED.removed_at"#,
                    self.workspace.as_uuid(),
                    project.as_uuid(),
                    first.as_uuid(),
                    second.as_uuid(),
                    rule,
                    link.gap,
                    removed
                )
                .execute(&mut *self.tx)
                .await?;
                let row = Row::plan_link(project, state);
                return self.log(project, row, second.as_uuid(), "update").await;
            }
        };
        sqlx::query!(
            r#"INSERT INTO milestone_links (workspace_id, project_id, milestone_id, issue_id,
                   milestone_first, rule, gap_days, removed_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7, CASE WHEN $8 THEN now() END)
               ON CONFLICT (milestone_id, issue_id) DO UPDATE
                   SET milestone_first = EXCLUDED.milestone_first, rule = EXCLUDED.rule,
                       gap_days = EXCLUDED.gap_days, removed_at = EXCLUDED.removed_at"#,
            self.workspace.as_uuid(),
            project.as_uuid(),
            milestone.as_uuid(),
            issue.as_uuid(),
            milestone_first,
            rule,
            link.gap,
            removed
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::plan_link(project, state);
        self.log(project, row, milestone.as_uuid(), "update").await
    }

    async fn lock_dates(&mut self, item: PlanItem, locked: bool) -> Result<(), MutationError> {
        let project = self.plannable(item).await?;
        match item {
            PlanItem::Issue(id) => {
                sqlx::query!(
                    "UPDATE issues SET dates_locked = $2 WHERE id = $1",
                    id.as_uuid(),
                    locked
                )
                .execute(&mut *self.tx)
                .await?;
                let row = Row::Issue(self.reload(id).await?);
                self.log(project, row, id.as_uuid(), "update").await
            }
            PlanItem::Milestone(id) => {
                sqlx::query!(
                    "UPDATE milestones SET dates_locked = $2 WHERE id = $1",
                    id.as_uuid(),
                    locked
                )
                .execute(&mut *self.tx)
                .await?;
                self.log_milestone(id).await
            }
        }
    }

    async fn set_work_week(
        &mut self,
        week: [bool; 7],
        day_minutes: u16,
    ) -> Result<(), MutationError> {
        if !can_run_workspace(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        check_work_week(week, day_minutes).map_err(|_| reject(RejectCode::Invalid))?;
        let minutes = i16::try_from(day_minutes).map_err(|_| reject(RejectCode::Invalid))?;
        sqlx::query!(
            "UPDATE workspaces SET work_week = $2, day_minutes = $3 WHERE id = $1",
            self.workspace.as_uuid(),
            &week[..],
            minutes
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_calendar().await
    }

    async fn set_day_off(&mut self, day: Day, name: Option<&str>) -> Result<(), MutationError> {
        if !can_run_workspace(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        let day = day.checked().map_err(|_| reject(RejectCode::Invalid))?;
        if let Some(name) = name {
            let name = day_off_name(name).map_err(|_| reject(RejectCode::Invalid))?;
            sqlx::query!(
                "INSERT INTO company_days_off (workspace_id, day, name) \
                 VALUES ($1, DATE '1970-01-01' + $2::integer, $3) \
                 ON CONFLICT (workspace_id, day) DO UPDATE SET name = EXCLUDED.name",
                self.workspace.as_uuid(),
                day.days(),
                name
            )
            .execute(&mut *self.tx)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM company_days_off WHERE day = DATE '1970-01-01' + $1::integer",
                day.days()
            )
            .execute(&mut *self.tx)
            .await?;
        }
        self.log_calendar().await
    }

    async fn log_calendar(&mut self) -> Result<(), MutationError> {
        let row = Row::Calendar(db::calendar(&mut self.tx).await?);
        self.log_in(None, row, self.workspace.as_uuid()).await
    }
}
