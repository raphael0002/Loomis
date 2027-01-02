//! Money rows as stored, and project cost worked out from time entries and rates.
use std::collections::HashMap;

use domain::{Currency, Day, ProjectId, RateId, UserId, billable_value, labor_cost};
use protocol::{
    Billing, BillingRow, BudgetKind, BudgetRow, CurrencyRow, ExpenseRow, ProjectCostRow,
    ProjectProfitRow, RateRow, Row,
};
use uuid::Uuid;

use crate::db::{DbError, Tx};

/// A `rates` row (`from` in days since 1970).
pub(crate) struct RateRecord {
    pub(crate) id: Uuid,
    pub(crate) user_id: Uuid,
    pub(crate) project_id: Option<Uuid>,
    pub(crate) cost_rate: i64,
    pub(crate) bill_rate: Option<i64>,
    pub(crate) currency: String,
    pub(crate) from: i32,
    pub(crate) archived: bool,
}

impl From<RateRecord> for RateRow {
    fn from(record: RateRecord) -> Self {
        Self {
            id: RateId::from_uuid(record.id),
            user: UserId::from_uuid(record.user_id),
            project: record.project_id.map(ProjectId::from_uuid),
            cost_minor: record.cost_rate,
            bill_minor: record.bill_rate,
            currency: record.currency,
            from: Day::from_days(record.from),
            archived: record.archived,
        }
    }
}

/// A `budgets` row.
pub(crate) struct BudgetRecord {
    pub(crate) project_id: Uuid,
    pub(crate) kind: String,
    pub(crate) amount: i64,
    pub(crate) currency: Option<String>,
    pub(crate) thresholds: Vec<i16>,
    pub(crate) archived: bool,
}

impl TryFrom<BudgetRecord> for BudgetRow {
    type Error = DbError;

    fn try_from(record: BudgetRecord) -> Result<Self, DbError> {
        Ok(Self {
            project: ProjectId::from_uuid(record.project_id),
            kind: match record.kind.as_str() {
                "hours" => BudgetKind::Hours,
                "money" => BudgetKind::Money,
                _ => return Err(DbError::Stored("budget kind")),
            },
            amount: record.amount,
            currency: record.currency,
            thresholds: record
                .thresholds
                .into_iter()
                .map(|t| u8::try_from(t).map_err(|_| DbError::Stored("threshold")))
                .collect::<Result<_, _>>()?,
            archived: record.archived,
        })
    }
}

/// An `expenses` row (`work_date` in days since 1970).
pub(crate) struct ExpenseRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) work_date: i32,
    pub(crate) amount: i64,
    pub(crate) currency: String,
    pub(crate) category: String,
    pub(crate) note: String,
    pub(crate) billable: bool,
    pub(crate) archived: bool,
}

impl From<ExpenseRecord> for ExpenseRow {
    fn from(record: ExpenseRecord) -> Self {
        Self {
            id: domain::ExpenseId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            day: Day::from_days(record.work_date),
            amount_minor: record.amount,
            currency: record.currency,
            category: record.category,
            note: record.note,
            billable: record.billable,
            archived: record.archived,
        }
    }
}

/// A `project_financials` row.
pub(crate) struct BillingRecord {
    pub(crate) project_id: Uuid,
    pub(crate) billing_type: String,
    pub(crate) fee_amount: Option<i64>,
    pub(crate) currency: String,
}

impl TryFrom<BillingRecord> for BillingRow {
    type Error = DbError;

    fn try_from(record: BillingRecord) -> Result<Self, DbError> {
        Ok(Self {
            project: ProjectId::from_uuid(record.project_id),
            billing: billing(&record.billing_type)?,
            fee_minor: record.fee_amount,
            currency: record.currency,
        })
    }
}

/// A stored billing type as the wire reads it.
pub(crate) fn billing(text: &str) -> Result<Billing, DbError> {
    match text {
        "non_billable" => Ok(Billing::NonBillable),
        "time_materials" => Ok(Billing::TimeMaterials),
        "fixed_fee" => Ok(Billing::FixedFee),
        _ => Err(DbError::Stored("billing type")),
    }
}

/// The transaction's workspace currency.
pub(crate) async fn currency(tx: &mut Tx) -> Result<Currency, DbError> {
    let code = sqlx::query_scalar!(
        // Row-level security leaves only the transaction's workspace.
        r#"SELECT currency::text AS "code!" FROM workspaces"#
    )
    .fetch_one(&mut **tx)
    .await?;
    code.parse().map_err(|_| DbError::Stored("currency"))
}

/// Live time entries grouped by project, as the money formulas read them: `projects`, or every
/// project when `None`.
async fn work_entries(
    tx: &mut Tx,
    projects: Option<&[ProjectId]>,
) -> Result<HashMap<ProjectId, Vec<domain::Work>>, DbError> {
    let only: Option<Vec<Uuid>> = projects.map(|p| p.iter().map(|p| p.as_uuid()).collect());
    // Same user, day and project share one rate, so summing first prices the same.
    let entries = sqlx::query!(
        r#"SELECT project_id, user_id, work_date - DATE '1970-01-01' AS "day!",
               sum(minutes)::bigint AS "minutes!",
               coalesce(sum(minutes) FILTER (WHERE billable), 0)::bigint AS "billable_minutes!"
           FROM time_entries
           WHERE archived_at IS NULL AND minutes > 0
               AND ($1::uuid[] IS NULL OR project_id = ANY($1))
           GROUP BY project_id, user_id, work_date"#,
        only.as_deref()
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut work: HashMap<ProjectId, Vec<domain::Work>> = HashMap::new();
    for e in entries {
        work.entry(ProjectId::from_uuid(e.project_id))
            .or_default()
            .push(domain::Work {
                user: UserId::from_uuid(e.user_id),
                day: Day::from_days(e.day),
                minutes: u32::try_from(e.minutes).unwrap_or(u32::MAX),
                billable_minutes: u32::try_from(e.billable_minutes).unwrap_or(u32::MAX),
            });
    }
    Ok(work)
}

/// The projects to price: the given ones, or every project. Archived ones too: restoring one
/// brings back its row alone.
async fn priced_projects(
    tx: &mut Tx,
    projects: Option<&[ProjectId]>,
) -> Result<Vec<ProjectId>, DbError> {
    match projects {
        Some(projects) => Ok(projects.to_vec()),
        None => Ok(sqlx::query_scalar!("SELECT id FROM projects")
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(ProjectId::from_uuid)
            .collect()),
    }
}

/// What live time entries cost at the rates in force on their days, in `currency`: for
/// `projects`, or every project when `None`.
/// ponytail: recomputes whole projects, scanning every rate per entry; go incremental and index
/// rates by user past ~50k entries.
pub(crate) async fn project_costs(
    tx: &mut Tx,
    projects: Option<&[ProjectId]>,
    currency: Currency,
) -> Result<Vec<ProjectCostRow>, DbError> {
    let work = work_entries(tx, projects).await?;
    let rates = cost_rates(tx, currency).await?;
    let projects = priced_projects(tx, projects).await?;
    Ok(projects
        .into_iter()
        .map(|project| {
            let entries = work.get(&project).map_or(&[][..], Vec::as_slice);
            let cost = labor_cost(currency, project, entries, &rates);
            ProjectCostRow {
                project,
                cost_minor: cost.total.minor(),
                currency: currency.to_string(),
                unrated_minutes: cost.unrated_minutes,
            }
        })
        .collect())
}

/// Revenue and cost per project: labour and billable time priced from entries and rates,
/// expenses summed. The app adds the fixed-fee revenue it can see the issues for.
pub(crate) async fn project_profits(
    tx: &mut Tx,
    projects: Option<&[ProjectId]>,
    currency: Currency,
) -> Result<Vec<ProjectProfitRow>, DbError> {
    let only: Option<Vec<Uuid>> = projects.map(|p| p.iter().map(|p| p.as_uuid()).collect());
    let work = work_entries(tx, projects).await?;
    let rates = cost_rates(tx, currency).await?;
    let expenses = sqlx::query!(
        r#"SELECT project_id, sum(amount)::bigint AS "total!",
               coalesce(sum(amount) FILTER (WHERE billable), 0)::bigint AS "billable!"
           FROM expenses
           WHERE archived_at IS NULL AND ($1::uuid[] IS NULL OR project_id = ANY($1))
           GROUP BY project_id"#,
        only.as_deref()
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut totals: HashMap<ProjectId, (i64, i64)> = HashMap::new();
    for e in expenses {
        totals.insert(ProjectId::from_uuid(e.project_id), (e.total, e.billable));
    }
    let projects = priced_projects(tx, projects).await?;
    Ok(projects
        .into_iter()
        .map(|project| {
            let entries = work.get(&project).map_or(&[][..], Vec::as_slice);
            let cost = labor_cost(currency, project, entries, &rates);
            let billed = billable_value(currency, project, entries, &rates);
            let (expenses, billable_expenses) = totals.get(&project).copied().unwrap_or((0, 0));
            ProjectProfitRow {
                project,
                currency: currency.to_string(),
                labor_cost_minor: cost.total.minor(),
                expenses_minor: expenses,
                billable_expenses_minor: billable_expenses,
                time_revenue_minor: billed.value.minor(),
                minutes: entries.iter().map(|e| i64::from(e.minutes)).sum(),
                billable_minutes: entries.iter().map(|e| i64::from(e.billable_minutes)).sum(),
                unrated_minutes: billed.unrated_minutes,
            }
        })
        .collect())
}

/// Live cost rates in `currency`.
pub(crate) async fn cost_rates(
    tx: &mut Tx,
    currency: Currency,
) -> Result<Vec<domain::Rate>, DbError> {
    Ok(sqlx::query!(
        r#"SELECT user_id, project_id, cost_rate, bill_rate,
               effective_from - DATE '1970-01-01' AS "from!"
           FROM rates WHERE archived_at IS NULL AND currency = $1"#,
        currency.as_str()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| domain::Rate {
        user: UserId::from_uuid(r.user_id),
        project: r.project_id.map(ProjectId::from_uuid),
        per_hour: r.cost_rate,
        bill: r.bill_rate,
        from: Day::from_days(r.from),
    })
    .collect())
}

/// The currency and budgets, and with `rates` the rates and project costs too.
pub(crate) async fn rows(tx: &mut Tx, rates: bool) -> Result<Vec<Row>, DbError> {
    let mut rows: Vec<Row> = sqlx::query_as!(
        BudgetRecord,
        r#"SELECT project_id, kind, amount, currency::text AS currency, thresholds,
               false AS "archived!"
           FROM budgets WHERE archived_at IS NULL"#
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|b| b.try_into().map(Row::Budget))
    .collect::<Result<_, _>>()?;
    let currency = currency(tx).await?;
    rows.push(Row::Currency(CurrencyRow {
        code: currency.to_string(),
    }));
    if !rates {
        return Ok(rows);
    }
    let rates = sqlx::query_as!(
        RateRecord,
        r#"SELECT id, user_id, project_id, cost_rate, bill_rate, currency::text AS "currency!",
               effective_from - DATE '1970-01-01' AS "from!", false AS "archived!"
           FROM rates WHERE archived_at IS NULL ORDER BY effective_from"#
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.extend(rates.into_iter().map(|r| Row::Rate(r.into())));
    let costs = project_costs(tx, None, currency).await?;
    rows.extend(costs.into_iter().map(Row::ProjectCost));
    let expenses = sqlx::query_as!(
        ExpenseRecord,
        r#"SELECT id, project_id, work_date - DATE '1970-01-01' AS "work_date!",
               amount, currency::text AS "currency!", category, note, billable,
               archived_at IS NOT NULL AS "archived!"
           FROM expenses ORDER BY work_date, created_at"#
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.extend(expenses.into_iter().map(|e| Row::Expense(e.into())));
    let subscriptions = crate::renewals::rows(tx, None).await?;
    rows.extend(subscriptions.into_iter().map(Row::Subscription));
    let billing = sqlx::query_as!(
        BillingRecord,
        r#"SELECT project_id, billing_type, fee_amount, currency::text AS "currency!"
           FROM project_financials"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for record in billing {
        rows.push(Row::Billing(record.try_into()?));
    }
    let profits = project_profits(tx, None, currency).await?;
    rows.extend(profits.into_iter().map(Row::ProjectProfit));
    Ok(rows)
}
