//! Expenses and a project's billing. Every rule comes from `domain`; this checks them against
//! stored rows, writes, and keeps the project's profit row current.
use domain::{
    AMOUNT_MAX_MINOR, Action, Day, EXPENSE_CATEGORY_MAX, EXPENSE_NOTE_MAX, ExpenseId, ProjectId,
    Target, can,
};
use protocol::{Billing, BillingRow, ExpenseRow, Op, RejectCode, Row};

use super::{MutationError, Write, reject};
use crate::{
    db::DbError,
    money::{self, BillingRecord, ExpenseRecord},
};

impl Write {
    pub(super) async fn expense_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::AddExpense {
                id,
                project,
                day,
                amount_minor,
                category,
                note,
                billable,
            } => {
                self.add_expense(id, project, day, amount_minor, &category, &note, billable)
                    .await
            }
            Op::UpdateExpense {
                id,
                amount_minor,
                category,
                note,
                billable,
                archived,
            } => {
                self.update_expense(id, amount_minor, category, note, billable, archived)
                    .await
            }
            Op::SetBilling {
                project,
                billing,
                fee_minor,
            } => self.set_billing(project, billing, fee_minor).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Whether the actor may change `project`'s money: a finance member who is an admin or the
    /// project's lead.
    pub(super) async fn may_spend(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee: None,
        };
        if can(&actor, Action::ManageCosts, &target) {
            Ok(())
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn add_expense(
        &mut self,
        id: ExpenseId,
        project: ProjectId,
        day: Day,
        amount_minor: i64,
        category: &str,
        note: &str,
        billable: bool,
    ) -> Result<(), MutationError> {
        self.may_spend(project).await?;
        day.checked().map_err(|_| reject(RejectCode::Invalid))?;
        let (category, note) = expense_text(category, note)?;
        if !(1..=AMOUNT_MAX_MINOR).contains(&amount_minor) {
            return Err(reject(RejectCode::Invalid));
        }
        let currency = money::currency(&mut self.tx).await?;
        let record = sqlx::query_as!(
            ExpenseRecord,
            r#"INSERT INTO expenses (id, workspace_id, project_id, work_date, amount, currency,
                                     category, note, billable, created_by)
               VALUES ($1, $2, $3, DATE '1970-01-01' + $4::integer, $5, $6, $7, $8, $9, $10)
               RETURNING id, project_id, work_date - DATE '1970-01-01' AS "work_date!",
                   amount, currency::text AS "currency!", category, note, billable,
                   false AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            day.days(),
            amount_minor,
            currency.as_str(),
            category,
            note,
            billable,
            self.actor.user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        self.expense_changed(record).await
    }

    pub(super) async fn update_expense(
        &mut self,
        id: ExpenseId,
        amount_minor: Option<i64>,
        category: Option<String>,
        note: Option<String>,
        billable: Option<bool>,
        archived: Option<bool>,
    ) -> Result<(), MutationError> {
        let found = sqlx::query!(
            "SELECT project_id FROM expenses WHERE id = $1",
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        self.may_spend(ProjectId::from_uuid(found.project_id))
            .await?;
        if amount_minor.is_some_and(|a| !(1..=AMOUNT_MAX_MINOR).contains(&a)) {
            return Err(reject(RejectCode::Invalid));
        }
        let category = category.map(|c| c.trim().to_owned());
        if category
            .as_deref()
            .is_some_and(|c| c.is_empty() || c.chars().count() > EXPENSE_CATEGORY_MAX)
        {
            return Err(reject(RejectCode::Invalid));
        }
        if note
            .as_deref()
            .is_some_and(|n| n.trim().chars().count() > EXPENSE_NOTE_MAX)
        {
            return Err(reject(RejectCode::Invalid));
        }
        let record = sqlx::query_as!(
            ExpenseRecord,
            r#"UPDATE expenses SET
                   amount = coalesce($2, amount),
                   category = coalesce($3, category),
                   note = coalesce($4, note),
                   billable = coalesce($5, billable),
                   archived_at = CASE WHEN $6::bool IS NULL THEN archived_at
                                      WHEN $6 THEN now() ELSE NULL END
               WHERE id = $1
               RETURNING id, project_id, work_date - DATE '1970-01-01' AS "work_date!",
                   amount, currency::text AS "currency!", category, note, billable,
                   archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            amount_minor,
            category,
            note.map(|n| n.trim().to_owned()),
            billable,
            archived
        )
        .fetch_one(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        self.expense_changed(record).await
    }

    /// Logs the expense, then the project's profit.
    async fn expense_changed(&mut self, record: ExpenseRecord) -> Result<(), MutationError> {
        let row = ExpenseRow::from(record);
        let project = row.project;
        let id = row.id;
        self.log(project, Row::Expense(row), id.as_uuid(), "update")
            .await?;
        self.profit_changed(project).await
    }

    /// Logs what `project` earns and costs now, for finance members.
    pub(super) async fn profit_changed(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let currency = money::currency(&mut self.tx).await?;
        for profit in money::project_profits(&mut self.tx, Some(&[project]), currency).await? {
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

    async fn set_billing(
        &mut self,
        project: ProjectId,
        billing: Billing,
        fee_minor: Option<i64>,
    ) -> Result<(), MutationError> {
        self.may_spend(project).await?;
        let (kind, fee) = match billing {
            Billing::NonBillable => ("non_billable", None),
            Billing::TimeMaterials => ("time_materials", None),
            Billing::FixedFee => {
                let fee = fee_minor.ok_or(reject(RejectCode::Invalid))?;
                if !(0..=AMOUNT_MAX_MINOR).contains(&fee) {
                    return Err(reject(RejectCode::Invalid));
                }
                ("fixed_fee", Some(fee))
            }
            Billing::Unknown => return Err(reject(RejectCode::Invalid)),
        };
        let currency = money::currency(&mut self.tx).await?;
        let record = sqlx::query_as!(
            BillingRecord,
            r#"INSERT INTO project_financials (project_id, workspace_id, billing_type,
                                               fee_amount, currency)
               VALUES ($1, $2, $3, $4, $5)
               ON CONFLICT (project_id) DO UPDATE
                   SET billing_type = EXCLUDED.billing_type, fee_amount = EXCLUDED.fee_amount,
                       currency = EXCLUDED.currency
               RETURNING project_id, billing_type, fee_amount, currency::text AS "currency!""#,
            project.as_uuid(),
            self.workspace.as_uuid(),
            kind,
            fee,
            currency.as_str()
        )
        .fetch_one(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        let row = BillingRow::try_from(record)?;
        self.log(project, Row::Billing(row), project.as_uuid(), "update")
            .await
    }
}

/// A trimmed category and note, or `Invalid`.
fn expense_text(category: &str, note: &str) -> Result<(String, String), MutationError> {
    let category = category.trim();
    let note = note.trim();
    if category.is_empty()
        || category.chars().count() > EXPENSE_CATEGORY_MAX
        || note.chars().count() > EXPENSE_NOTE_MAX
    {
        return Err(reject(RejectCode::Invalid));
    }
    Ok((category.to_owned(), note.to_owned()))
}
