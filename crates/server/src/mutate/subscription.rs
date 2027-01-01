//! Subscriptions: what a project pays for again and again. The rules come from `domain`, and who
//! may write them is who may log the project's expenses.
use domain::{
    AMOUNT_MAX_MINOR, Day, DomainError, ExpenseId, ProjectId, Renewed, SUBSCRIPTION_CATEGORY,
    SubscriptionId, SubscriptionState, UserId, renew, renewal_payable, subscription_days,
    subscription_name, subscription_note, subscription_provider, subscription_url, unrenew,
};
use protocol::{Op, RejectCode, Row, SubscriptionFields, SubscriptionPatch, SubscriptionRow};

use super::{MutationError, Write, reject};
use crate::{
    audit::Kind,
    db::DbError,
    money,
    renewals::{self, kind_sql, state_sql, unit_sql},
};

impl Write {
    pub(super) async fn subscription_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::AddSubscription {
                id,
                project,
                fields,
            } => self.add_subscription(id, project, fields).await,
            Op::UpdateSubscription { id, patch } => self.update_subscription(id, patch).await,
            Op::RenewSubscription {
                id,
                due,
                expense,
                day,
                undo: false,
            } => self.renew_subscription(id, due, expense, day).await,
            Op::RenewSubscription {
                id, due, expense, ..
            } => self.unrenew_subscription(id, due, expense).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// The subscription as it is, for someone who may change it.
    async fn payable(&mut self, id: SubscriptionId) -> Result<SubscriptionRow, MutationError> {
        let row = renewals::rows(&mut self.tx, Some(id)).await?.pop();
        let row = row.ok_or(reject(RejectCode::NotFound))?;
        self.may_spend(row.project).await?;
        Ok(row)
    }

    async fn add_subscription(
        &mut self,
        id: SubscriptionId,
        project: ProjectId,
        fields: SubscriptionFields,
    ) -> Result<(), MutationError> {
        self.may_spend(project).await?;
        let currency = money::currency(&mut self.tx).await?;
        let row = fields.into_row(id, project, currency.to_string());
        let row = self.checked(row, None).await?;
        sqlx::query!(
            "INSERT INTO subscriptions (id, workspace_id, project_id, name, kind, amount, \
                 currency, every, unit, next_on, anchor, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 1, 'month', DATE '1970-01-01', 1, $8)",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            row.name,
            kind_sql(row.kind),
            row.amount_minor,
            row.currency,
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        renewals::look(&mut self.tx, self.workspace, false).await?;
        self.say_paid("Added", project).await?;
        self.save_subscription(row).await
    }

    async fn update_subscription(
        &mut self,
        id: SubscriptionId,
        patch: SubscriptionPatch,
    ) -> Result<(), MutationError> {
        if patch == SubscriptionPatch::default() {
            return Err(reject(RejectCode::Invalid));
        }
        let before = self.payable(id).await?;
        let currency = money::currency(&mut self.tx).await?;
        if patch.amount_minor.is_some() && !patch.meant_in(currency.as_str()) {
            return Err(reject(RejectCode::Invalid));
        }
        let mut row = before.clone();
        patch.apply(&mut row, currency.as_str());
        let row = self.checked(row, before.person).await?;
        let did = match (before.archived, row.archived) {
            (false, true) => "Archived",
            (true, false) => "Brought back",
            _ if before.state == row.state => "Changed",
            _ => match row.state {
                SubscriptionState::Active => "Resumed",
                SubscriptionState::Paused => "Paused",
                SubscriptionState::Cancelled => "Cancelled",
            },
        };
        self.say_paid(did, row.project).await?;
        self.save_subscription(row).await
    }

    /// The renewal of `due` was paid: an expense, and the next date. A second press, here or on
    /// another device, finds it done and writes nothing.
    async fn renew_subscription(
        &mut self,
        id: SubscriptionId,
        due: Day,
        expense: ExpenseId,
        day: Day,
    ) -> Result<(), MutationError> {
        let row = self.payable(id).await?;
        let currency = money::currency(&mut self.tx).await?;
        let payable = renewal_payable(row.state, row.archived, &row.currency, currency.as_str());
        let rhythm = (row.cadence, row.anchor);
        let next = match renew(due, (row.renewed, row.next), payable, rhythm).map_err(refused)? {
            Renewed::Until(next) => next,
            Renewed::Already => return self.already_paid(id).await,
        };
        self.add_expense(
            expense,
            row.project,
            day,
            row.amount_minor,
            SUBSCRIPTION_CATEGORY,
            &row.name,
            false,
        )
        .await?;
        self.say_paid("Renewed", row.project).await?;
        self.save_subscription(SubscriptionRow {
            next,
            renewed: Some(due),
            ..row
        })
        .await
    }

    /// Takes back `renew_subscription`, with the expense it wrote.
    async fn unrenew_subscription(
        &mut self,
        id: SubscriptionId,
        due: Day,
        expense: ExpenseId,
    ) -> Result<(), MutationError> {
        let row = self.payable(id).await?;
        let rhythm = (row.cadence, row.anchor);
        let next = match unrenew(due, (row.renewed, row.next), rhythm).map_err(refused)? {
            Renewed::Until(next) => next,
            Renewed::Already => return self.already_paid(id).await,
        };
        let wrote = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM expenses WHERE id = $1 AND project_id = $2
                              AND category = $3) AS "wrote!""#,
            expense.as_uuid(),
            row.project.as_uuid(),
            SUBSCRIPTION_CATEGORY
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if !wrote {
            return Err(reject(RejectCode::NotFound));
        }
        self.update_expense(expense, None, None, None, None, Some(true))
            .await?;
        self.say_paid("Took back the renewal of", row.project)
            .await?;
        self.save_subscription(SubscriptionRow {
            next,
            renewed: None,
            ..row
        })
        .await
    }

    /// Nothing to write: the answer names the change that made it so.
    async fn already_paid(&mut self, id: SubscriptionId) -> Result<(), MutationError> {
        let last = sqlx::query_scalar!(
            r#"SELECT COALESCE(max(sync_id), 0) AS "last!" FROM change_log
               WHERE entity = 'subscription' AND entity_id = $1"#,
            id.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        self.already = Some(last);
        Ok(())
    }

    /// `row` with its texts trimmed, if Loomis takes it. Someone newly responsible has to see the
    /// project.
    async fn checked(
        &mut self,
        row: SubscriptionRow,
        was: Option<UserId>,
    ) -> Result<SubscriptionRow, MutationError> {
        if let Some(person) = row.person.filter(|person| Some(*person) != was) {
            let (_, visibility) = self.in_project(row.project).await?;
            self.require_assignable(person, row.project, visibility)
                .await?;
        }
        let texts = |row: &SubscriptionRow| -> Result<[String; 4], DomainError> {
            subscription_days(row.started, row.next)?;
            row.cadence.checked()?;
            Ok([
                subscription_name(&row.name)?.to_owned(),
                subscription_provider(&row.provider)?.to_owned(),
                subscription_url(&row.url)?.to_owned(),
                subscription_note(&row.note)?.to_owned(),
            ])
        };
        let [name, provider, url, note] = texts(&row).map_err(refused)?;
        if !(1..=AMOUNT_MAX_MINOR).contains(&row.amount_minor) {
            return Err(reject(RejectCode::Invalid));
        }
        Ok(SubscriptionRow {
            name,
            provider,
            url,
            note,
            ..row
        })
    }

    /// Writes all of `row`, which is there, and logs it.
    async fn save_subscription(&mut self, row: SubscriptionRow) -> Result<(), MutationError> {
        sqlx::query!(
            "UPDATE subscriptions SET name = $2, provider = $3, kind = $4, amount = $5, \
                 currency = $6, every = $7, unit = $8, \
                 started_on = DATE '1970-01-01' + $9::integer, \
                 next_on = DATE '1970-01-01' + $10::integer, anchor = $11, \
                 renewed_on = DATE '1970-01-01' + $12::integer, auto = $13, state = $14, \
                 url = $15, note = $16, person_id = $17, \
                 archived_at = CASE WHEN $18 THEN COALESCE(archived_at, now()) END \
             WHERE id = $1",
            row.id.as_uuid(),
            row.name,
            row.provider,
            kind_sql(row.kind),
            row.amount_minor,
            row.currency,
            i16::try_from(row.cadence.every).map_err(|_| reject(RejectCode::Invalid))?,
            unit_sql(row.cadence.unit),
            row.started.map(Day::days),
            row.next.days(),
            i16::from(row.anchor),
            row.renewed.map(Day::days),
            row.auto,
            state_sql(row.state),
            row.url,
            row.note,
            row.person.map(UserId::as_uuid),
            row.archived
        )
        .execute(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        let (project, id) = (row.project, row.id.as_uuid());
        self.log(project, Row::Subscription(row), id, "update")
            .await
    }

    /// For the audit log, without what it is or costs: not everyone who reads that may see money.
    async fn say_paid(&mut self, did: &str, project: ProjectId) -> Result<(), MutationError> {
        let name = self.project_name(project).await?;
        let what = format!("{did} a subscription of the project {name}");
        self.audit(Kind::Work, &what).await
    }
}

/// Someone moved the date, or it is paused: the app shows what is true now. The rest was never
/// right.
const fn refused(error: DomainError) -> MutationError {
    match error {
        DomainError::NotToRenew => reject(RejectCode::Conflict),
        _ => reject(RejectCode::Invalid),
    }
}
