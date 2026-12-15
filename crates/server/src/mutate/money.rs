//! Rates, budgets, finance access and the workspace currency. Every rule comes from `domain`;
//! this checks them against stored rows, writes, and keeps project costs current.
use domain::{
    AMOUNT_MAX_MINOR, Action, Currency, Day, ProjectId, RATE_MAX_MINOR, RateId, Target, UserId,
    Visibility, can, can_set_finance,
};
use protocol::{BudgetKind, BudgetRow, Change, CurrencyRow, Op, RateRow, RejectCode, Row};
use uuid::Uuid;

use super::{MutationError, Write, reject};
use crate::{
    db::{self, DbError},
    money::{self, BudgetRecord, RateRecord},
};

impl Write {
    pub(super) async fn money_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::SetRate {
                id,
                user,
                project,
                cost_minor,
                bill_minor,
                from,
            } => {
                self.set_rate(id, user, project, (cost_minor, bill_minor), from)
                    .await
            }
            Op::ArchiveRate { id, archived } => self.archive_rate(id, archived).await,
            Op::SetBudget {
                project,
                kind,
                amount,
            } => self.set_budget(project, kind, amount).await,
            Op::SetFinanceAccess { user, on } => self.set_finance_access(user, on).await,
            Op::SetCurrency { code } => self.set_currency(&code).await,
            Op::AddExpense { .. } | Op::UpdateExpense { .. } | Op::SetBilling { .. } => {
                self.expense_op(op).await
            }
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    fn may_manage_rates(&self) -> Result<(), MutationError> {
        // Rates and the currency are workspace-wide: no project role counts.
        let target = Target {
            visibility: Visibility::Private,
            assignee: None,
        };
        if can(&self.actor, Action::ManageRates, &target) {
            Ok(())
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    async fn set_rate(
        &mut self,
        id: RateId,
        user: UserId,
        project: Option<ProjectId>,
        (cost, bill): (i64, Option<i64>),
        from: Day,
    ) -> Result<(), MutationError> {
        self.may_manage_rates()?;
        from.checked().map_err(|_| reject(RejectCode::Invalid))?;
        let priced = |r: i64| (0..=RATE_MAX_MINOR).contains(&r);
        if !priced(cost) || bill.is_some_and(|b| !priced(b)) {
            return Err(reject(RejectCode::Invalid));
        }
        // A rate is for a member, and for a project of this workspace (RLS scopes both).
        self.workspace_role(user).await?;
        if let Some(project) = project {
            let found = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM projects WHERE id = $1) AS "found!""#,
                project.as_uuid()
            )
            .fetch_one(&mut *self.tx)
            .await?;
            if !found {
                return Err(reject(RejectCode::NotFound));
            }
        }
        let currency = money::currency(&mut self.tx).await?;
        let record = sqlx::query_as!(
            RateRecord,
            r#"INSERT INTO rates (id, workspace_id, user_id, project_id, cost_rate, bill_rate,
                                  currency, effective_from)
               VALUES ($1, $2, $3, $4, $5, $6, $7, DATE '1970-01-01' + $8::integer)
               RETURNING id, user_id, project_id, cost_rate, bill_rate,
                   currency::text AS "currency!", effective_from - DATE '1970-01-01' AS "from!",
                   false AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            user.as_uuid(),
            project.map(ProjectId::as_uuid),
            cost,
            bill,
            currency.as_str(),
            from.days()
        )
        .fetch_one(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        self.rate_changed(record).await
    }

    async fn archive_rate(&mut self, id: RateId, archived: bool) -> Result<(), MutationError> {
        self.may_manage_rates()?;
        let record = sqlx::query_as!(
            RateRecord,
            r#"UPDATE rates SET archived_at = CASE WHEN $2 THEN now() END WHERE id = $1
               RETURNING id, user_id, project_id, cost_rate, bill_rate,
                   currency::text AS "currency!", effective_from - DATE '1970-01-01' AS "from!",
                   archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            archived
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(DbError::from)?
        .ok_or(reject(RejectCode::NotFound))?;
        self.rate_changed(record).await
    }

    /// Logs the rate, then the cost of every project it can price.
    async fn rate_changed(&mut self, record: RateRecord) -> Result<(), MutationError> {
        let row = RateRow::from(record);
        let (user, project, id) = (row.user, row.project, row.id);
        self.log_in(project, Row::Rate(row), id.as_uuid()).await?;
        let projects = match project {
            Some(project) => vec![project],
            None => sqlx::query_scalar!(
                "SELECT DISTINCT project_id FROM time_entries \
                 WHERE user_id = $1 AND archived_at IS NULL",
                user.as_uuid()
            )
            .fetch_all(&mut *self.tx)
            .await?
            .into_iter()
            .map(ProjectId::from_uuid)
            .collect(),
        };
        self.costs_changed(&projects).await
    }

    /// Logs what `project` costs now, for finance members.
    pub(super) async fn cost_changed(&mut self, project: ProjectId) -> Result<(), MutationError> {
        self.costs_changed(&[project]).await
    }

    async fn costs_changed(&mut self, projects: &[ProjectId]) -> Result<(), MutationError> {
        if projects.is_empty() {
            return Ok(());
        }
        let currency = money::currency(&mut self.tx).await?;
        for cost in money::project_costs(&mut self.tx, Some(projects), currency).await? {
            let project = cost.project;
            self.log(project, Row::ProjectCost(cost), project.as_uuid(), "update")
                .await?;
        }
        for profit in money::project_profits(&mut self.tx, Some(projects), currency).await? {
            let project = profit.project;
            self.log(
                project,
                Row::ProjectProfit(profit),
                project.as_uuid(),
                "update",
            )
            .await?;
        }
        Ok(())
    }

    async fn set_budget(
        &mut self,
        project: ProjectId,
        kind: BudgetKind,
        amount: Option<i64>,
    ) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee: None,
        };
        if !can(&actor, Action::ManageBudget, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        let kind = match kind {
            BudgetKind::Hours => "hours",
            BudgetKind::Money => "money",
            BudgetKind::Unknown => return Err(reject(RejectCode::Invalid)),
        };
        let record = match amount {
            Some(amount) if !(1..=AMOUNT_MAX_MINOR).contains(&amount) => {
                return Err(reject(RejectCode::Invalid));
            }
            Some(amount) => {
                let currency = if kind == "money" {
                    Some(money::currency(&mut self.tx).await?.to_string())
                } else {
                    None
                };
                sqlx::query_as!(
                    BudgetRecord,
                    r#"INSERT INTO budgets (project_id, workspace_id, kind, amount, currency)
                       VALUES ($1, $2, $3, $4, $5)
                       ON CONFLICT (project_id, kind) DO UPDATE
                           SET amount = EXCLUDED.amount, currency = EXCLUDED.currency,
                               archived_at = NULL
                       RETURNING project_id, kind, amount, currency::text AS currency, thresholds,
                           false AS "archived!""#,
                    project.as_uuid(),
                    self.workspace.as_uuid(),
                    kind,
                    amount,
                    currency
                )
                .fetch_one(&mut *self.tx)
                .await
                .map_err(DbError::from)?
            }
            None => sqlx::query_as!(
                BudgetRecord,
                r#"UPDATE budgets SET archived_at = now()
                   WHERE project_id = $1 AND kind = $2 AND archived_at IS NULL
                   RETURNING project_id, kind, amount, currency::text AS currency, thresholds,
                       true AS "archived!""#,
                project.as_uuid(),
                kind
            )
            .fetch_optional(&mut *self.tx)
            .await?
            .ok_or(reject(RejectCode::NotFound))?,
        };
        let row = BudgetRow::try_from(record)?;
        self.log(project, Row::Budget(row), project.as_uuid(), "update")
            .await
    }

    async fn set_finance_access(&mut self, user: UserId, on: bool) -> Result<(), MutationError> {
        // Writers of a workspace run one at a time (`begin_write`) and read the actor after the
        // lock, so two admins taking each other's access cannot both succeed.
        let role = self.workspace_role(user).await?;
        if !can_set_finance(&self.actor, role, user, on) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "UPDATE memberships SET can_view_financials = $2 WHERE user_id = $1",
            user.as_uuid(),
            on
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_member(user, "update").await
    }

    async fn set_currency(&mut self, code: &str) -> Result<(), MutationError> {
        self.may_manage_rates()?;
        let currency: Currency = code.parse().map_err(|_| reject(RejectCode::Invalid))?;
        let in_use = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM rates WHERE archived_at IS NULL)
                   OR EXISTS (SELECT 1 FROM budgets WHERE kind = 'money' AND archived_at IS NULL)
                   AS "in_use!""#
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if in_use {
            return Err(reject(RejectCode::Conflict));
        }
        sqlx::query!(
            "UPDATE workspaces SET currency = $1 WHERE id = $2",
            currency.as_str(),
            self.workspace.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::Currency(CurrencyRow {
            code: currency.to_string(),
        });
        self.log_in(None, row, self.workspace.as_uuid()).await
    }

    /// Like `log`, for rows that may belong to no project.
    pub(super) async fn log_in(
        &mut self,
        project: Option<ProjectId>,
        row: Row,
        entity: Uuid,
    ) -> Result<(), MutationError> {
        let sync_id = db::log_change(
            &mut self.tx,
            self.workspace,
            project,
            Some(self.actor.user),
            &row,
            entity,
            "update",
        )
        .await?;
        self.changes.push(Change { sync_id, row });
        Ok(())
    }
}
