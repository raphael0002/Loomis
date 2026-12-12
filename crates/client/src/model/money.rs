//! Hours, budgets, rates and costs as the UI reads them. Money rows exist only for finance
//! members; the server never sends them to anyone else.
use domain::{Currency, ProjectId, WorkspaceRole};
use protocol::{BudgetKind, BudgetRow, Op, ProjectCostRow, RateRow};

use super::{Model, Rows};

impl Model {
    /// Whether this user sees rates, costs and money budgets.
    pub fn finance(&self) -> bool {
        self.member(self.me)
            .is_some_and(|me| me.finance && me.role != WorkspaceRole::Guest)
    }

    /// The workspace currency; finance members only.
    pub fn currency(&self) -> Option<Currency> {
        self.shown.currency.as_deref()?.parse().ok()
    }

    /// Minutes logged on `project` by everyone, from the issue totals.
    /// ponytail: scans every issue, about 20 µs at 10k; keep per-project totals if it shows.
    pub fn logged_minutes(&self, project: ProjectId) -> u64 {
        self.shown
            .issues
            .values()
            .filter(|issue| issue.project == project)
            .map(|issue| u64::from(issue.logged_minutes))
            .sum()
    }

    /// `project`'s live budget of `kind`.
    pub fn budget(&self, project: ProjectId, kind: BudgetKind) -> Option<&BudgetRow> {
        self.shown
            .budgets
            .get(&(project, kind))
            .filter(|budget| !budget.archived)
    }

    pub fn project_cost(&self, project: ProjectId) -> Option<&ProjectCostRow> {
        self.shown.costs.get(&project)
    }

    /// Live rates, by member, then project (defaults first), then start day.
    pub fn rates(&self) -> Vec<&RateRow> {
        let mut rates: Vec<&RateRow> = self.shown.rates.values().filter(|r| !r.archived).collect();
        rates.sort_by_key(|r| (r.user, r.project, r.from));
        rates
    }

    /// Whether a live rate or money budget holds the currency in place, as the server checks.
    pub fn currency_in_use(&self) -> bool {
        self.shown.rates.values().any(|r| !r.archived)
            || self
                .shown
                .budgets
                .values()
                .any(|b| b.kind == BudgetKind::Money && !b.archived)
    }

    /// The write that puts back what a money `op` changes.
    pub(super) fn money_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::SetRate { id, .. } => Some(Op::ArchiveRate {
                id: *id,
                archived: true,
            }),
            Op::ArchiveRate { id, .. } => Some(Op::ArchiveRate {
                id: *id,
                archived: self.shown.rates.get(id)?.archived,
            }),
            Op::SetBudget { project, kind, .. } => Some(Op::SetBudget {
                project: *project,
                kind: *kind,
                amount: self.budget(*project, *kind).map(|b| b.amount),
            }),
            Op::SetFinanceAccess { user, .. } => Some(Op::SetFinanceAccess {
                user: *user,
                on: self.member(*user)?.finance,
            }),
            Op::SetCurrency { .. } => Some(Op::SetCurrency {
                code: self.shown.currency.clone()?,
            }),
            _ => None,
        }
    }

    /// Money rows held at all, shown or confirmed.
    #[cfg(test)]
    pub(crate) fn money_rows(&self) -> usize {
        let money = |rows: &Rows| {
            rows.rates.len()
                + rows.costs.len()
                + usize::from(rows.currency.is_some())
                + rows
                    .budgets
                    .values()
                    .filter(|b| b.kind != BudgetKind::Hours)
                    .count()
        };
        money(&self.shown) + money(&self.confirmed)
    }
}

/// The optimistic effect of a money write. Amounts take the workspace currency, as the server
/// does; the cost stays as the server last worked it out.
pub(super) fn apply_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::SetRate {
            id,
            user,
            project,
            cost_minor,
            bill_minor,
            from,
        } => {
            // Without the currency the row would be wrong; the server's answer brings it.
            let Some(currency) = rows.currency.clone() else {
                return;
            };
            rows.rates.entry(*id).or_insert_with(|| RateRow {
                id: *id,
                user: *user,
                project: *project,
                cost_minor: *cost_minor,
                bill_minor: *bill_minor,
                currency,
                from: *from,
                archived: false,
            });
        }
        Op::ArchiveRate { id, archived } => {
            if let Some(rate) = rows.rates.get_mut(id) {
                rate.archived = *archived;
            }
        }
        Op::SetBudget {
            project,
            kind,
            amount: Some(amount),
        } => {
            let currency = (*kind == BudgetKind::Money)
                .then(|| rows.currency.clone())
                .flatten();
            rows.budgets.insert(
                (*project, *kind),
                BudgetRow {
                    project: *project,
                    kind: *kind,
                    amount: *amount,
                    currency,
                    thresholds: vec![50, 80, 100],
                    archived: false,
                },
            );
        }
        Op::SetBudget {
            project,
            kind,
            amount: None,
        } => {
            if let Some(budget) = rows.budgets.get_mut(&(*project, *kind)) {
                budget.archived = true;
            }
        }
        Op::SetFinanceAccess { user, on } => {
            if let Some(member) = rows.members.get_mut(user) {
                member.finance = *on;
            }
        }
        Op::SetCurrency { code } => rows.currency = Some(code.clone()),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
