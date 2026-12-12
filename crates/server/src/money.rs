//! Money rows as stored, and project cost worked out from time entries and rates.
use std::collections::HashMap;

use domain::{Currency, Day, ProjectId, RateId, UserId, labor_cost};
use protocol::{BudgetKind, BudgetRow, CurrencyRow, ProjectCostRow, RateRow, Row};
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

/// What live time entries cost at the rates in force on their days, in `currency`: for
/// `projects`, or every project when `None`. Two queries whatever the number of projects.
/// ponytail: recomputes whole projects, scanning every rate per entry; go incremental and index
/// rates by user past ~50k entries.
pub(crate) async fn project_costs(
    tx: &mut Tx,
    projects: Option<&[ProjectId]>,
    currency: Currency,
) -> Result<Vec<ProjectCostRow>, DbError> {
    let only: Option<Vec<Uuid>> = projects.map(|p| p.iter().map(|p| p.as_uuid()).collect());
    // Same user, day and project share one rate, so summing first prices the same.
    let entries = sqlx::query!(
        r#"SELECT project_id, user_id, work_date - DATE '1970-01-01' AS "day!",
               sum(minutes)::bigint AS "minutes!"
           FROM time_entries
           WHERE archived_at IS NULL AND minutes > 0
               AND ($1::uuid[] IS NULL OR project_id = ANY($1))
           GROUP BY project_id, user_id, work_date"#,
        only.as_deref()
    )
    .fetch_all(&mut **tx)
    .await?;
    let rates = cost_rates(tx, currency).await?;
    let mut work: HashMap<ProjectId, Vec<domain::Work>> = HashMap::new();
    for e in entries {
        work.entry(ProjectId::from_uuid(e.project_id))
            .or_default()
            .push(domain::Work {
                user: UserId::from_uuid(e.user_id),
                day: Day::from_days(e.day),
                minutes: u32::try_from(e.minutes).unwrap_or(u32::MAX),
            });
    }
    let projects = match projects {
        Some(projects) => projects.to_vec(),
        None => sqlx::query_scalar!("SELECT id FROM projects WHERE archived_at IS NULL")
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(ProjectId::from_uuid)
            .collect(),
    };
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

/// Live cost rates in `currency`.
pub(crate) async fn cost_rates(
    tx: &mut Tx,
    currency: Currency,
) -> Result<Vec<domain::Rate>, DbError> {
    Ok(sqlx::query!(
        r#"SELECT user_id, project_id, cost_rate, effective_from - DATE '1970-01-01' AS "from!"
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
        from: Day::from_days(r.from),
    })
    .collect())
}

/// Budgets, and for `finance` members rates, project costs and the currency too.
pub(crate) async fn rows(tx: &mut Tx, finance: bool) -> Result<Vec<Row>, DbError> {
    let mut rows: Vec<Row> = sqlx::query_as!(
        BudgetRecord,
        r#"SELECT project_id, kind, amount, currency::text AS currency, thresholds,
               false AS "archived!"
           FROM budgets WHERE archived_at IS NULL AND ($1 OR kind = 'hours')"#,
        finance
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|b| b.try_into().map(Row::Budget))
    .collect::<Result<_, _>>()?;
    if !finance {
        return Ok(rows);
    }
    let currency = currency(tx).await?;
    rows.push(Row::Currency(CurrencyRow {
        code: currency.to_string(),
    }));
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
    Ok(rows)
}
