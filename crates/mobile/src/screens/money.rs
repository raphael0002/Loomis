//! A project's budget with what it paid for, and what an hour of everyone costs.
use client::{
    Insights, InsightsOf,
    report::{categories, project_profit, rates_of, typed_amount},
};
use domain::{
    Action, Currency, MembershipStatus, Money, ProjectId, Target, UserId, Visibility, burn,
    burn_rate, can, default_rate, duration_text, expense_total, lasts_until, project_rate,
    rate_margin,
};
use protocol::{Billing, BudgetKind, ProjectRow, RateRow};

use super::{View, project_ref};
use crate::message::{
    Amount, BudgetData, Earner, Ending, Expense, Finance, Gain, Gauge, HourRate, Lasts, Outlook,
    Person, Rated, RatesData, Strain,
};

pub(super) fn hours_text(minutes: i64) -> String {
    duration_text(u32::try_from(minutes.max(0)).unwrap_or(u32::MAX))
}

/// Logged minutes to say, unless there are none.
fn some_time(minutes: u32) -> Option<String> {
    (minutes > 0).then(|| duration_text(minutes))
}

pub(super) fn lasts(lasts: domain::Lasts) -> Lasts {
    match lasts {
        domain::Lasts::UsedUp => Lasts::UsedUp,
        domain::Lasts::Until(day) => Lasts::Until { day },
        domain::Lasts::Open => Lasts::Open,
    }
}

pub(super) fn amount(minor: i64, currency: Currency) -> Amount {
    let money = Money::new(minor, currency);
    Amount {
        shown: money.exact(),
        typed: typed_amount(money),
    }
}

impl View<'_> {
    /// The workspace's currency, for people who may see money.
    pub(crate) fn currency(&self) -> Option<Currency> {
        self.model.currency().filter(|_| self.model.finance())
    }

    /// Whether this person says what an hour of everyone costs.
    pub(crate) fn sets_rates(&self) -> bool {
        let target = Target {
            visibility: Visibility::Private,
            assignee: None,
        };
        let me = self.model.actor(None);
        self.currency().is_some() && me.is_some_and(|me| can(&me, Action::ManageRates, &target))
    }

    /// Whether `project`'s budget opens for this person: all of it with finance access, and its
    /// hours for whoever may set them.
    pub(super) fn opens_budget(&self, project: ProjectId) -> bool {
        self.currency().is_some() || self.may(project, None, Action::ManageBudget)
    }

    pub(super) fn budget(&self, id: ProjectId) -> Option<BudgetData> {
        let row = self.model.project(id).filter(|_| self.opens_budget(id))?;
        let currency = self.currency();
        Some(BudgetData {
            today: self.today,
            project: project_ref(row),
            hours: self.gauge(row, None),
            can_budget: self.may(id, None, Action::ManageBudget),
            finance: currency.map(|currency| self.finance(row, currency)),
        })
    }

    fn finance(&self, row: &ProjectRow, currency: Currency) -> Finance {
        let id = row.id;
        let cost = self.model.project_cost(id);
        let bills = self.model.billing(id);
        let earned = project_profit(self.model, id, currency);
        let money = self.gauge(row, Some(currency));
        let budget = self.model.budget(id, BudgetKind::Money);
        let short = |minor| Money::new(minor, currency).short();
        let ending = earned.as_ref().map(|(_, end)| {
            let left = budget.map(|budget| budget.amount.saturating_sub(end.cost.minor()));
            Ending {
                cost: end.cost.short(),
                left: left.map(|left| short(left.saturating_abs())),
                over: left.is_some_and(|left| left < 0),
            }
        });
        let gain = earned.map(|(profit, _)| Gain {
            profit: profit.profit().short(),
            loss: profit.profit().minor() < 0,
            margin: profit.margin_percent(),
            revenue: profit.revenue.short(),
            cost: profit.total_cost().short(),
        });
        let expenses = self.model.expenses(id);
        let paid = expenses
            .iter()
            .map(|row| Money::new(row.amount_minor, currency));
        let profit = self.model.project_profit(id);
        Finance {
            currency: currency.to_string(),
            money,
            unrated: cost.and_then(|cost| some_time(cost.unrated_minutes)),
            ending,
            gain,
            billing: Some(bills.map_or(Billing::NonBillable, |row| row.billing))
                .filter(|billing| *billing != Billing::Unknown),
            fee: bills
                .and_then(|row| row.fee_minor)
                .map(|fee| amount(fee, currency)),
            unbilled: profit
                .filter(|_| bills.is_some_and(|row| row.billing == Billing::TimeMaterials))
                .and_then(|row| some_time(row.unrated_minutes)),
            spent: expense_total(paid, currency).exact(),
            expenses: expenses
                .into_iter()
                .map(|row| Expense {
                    id: row.id,
                    day: row.day,
                    amount: amount(row.amount_minor, currency),
                    category: row.category.clone(),
                    note: row.note.clone(),
                    billable: row.billable,
                })
                .collect(),
            categories: categories(self.model),
            rates: self.rated(id, currency),
            can_spend: self.may(id, None, Action::ManageCosts),
            can_rate: self.sets_rates(),
        }
    }

    /// `row`'s hours, or its money in `currency`, against its budget.
    fn gauge(&self, row: &ProjectRow, currency: Option<Currency>) -> Gauge {
        let kind = currency.map_or(BudgetKind::Hours, |_| BudgetKind::Money);
        let budget = self.model.budget(row.id, kind);
        let used = match currency {
            Some(_) => {
                let cost = self.model.project_cost(row.id);
                cost.map_or(0, |cost| cost.cost_minor)
            }
            None => i64::try_from(self.model.logged_minutes(row.id)).unwrap_or(i64::MAX),
        };
        let text = |amount| match currency {
            Some(currency) => Money::new(amount, currency).short(),
            None => hours_text(amount),
        };
        let state = budget.map(|budget| burn(used, budget.amount, &budget.thresholds));
        let strain = match (budget, state) {
            (Some(budget), _) if used > budget.amount => Strain::Over,
            (_, Some(state)) if state.crossed.is_some() => Strain::Near,
            _ => Strain::Fine,
        };
        let outlook = budget.and_then(|budget| {
            let Insights::Ready(report) = self.model.insights(InsightsOf::Project(row.id)) else {
                return None;
            };
            let daily = match currency {
                Some(_) => &report.money.as_ref()?.cost.daily,
                None => &report.hours.daily,
            };
            let pace = burn_rate(daily, report.today);
            let ends = lasts_until(budget.amount, used, pace, report.today);
            Some(Outlook {
                pace: text(pace),
                lasts: lasts(ends),
                before: match ends {
                    domain::Lasts::Until(day) => row.target.filter(|target| day < *target),
                    domain::Lasts::UsedUp | domain::Lasts::Open => None,
                },
            })
        });
        Gauge {
            used: text(used),
            budget: budget.map(|budget| match currency {
                Some(currency) => amount(budget.amount, currency),
                None => Amount {
                    shown: hours_text(budget.amount),
                    typed: hours_text(budget.amount),
                },
            }),
            percent: state.map_or(0, |state| state.percent),
            strain,
            outlook,
        }
    }

    /// Everyone with a rate that counts in `project` today or with time in it, by name.
    fn rated(&self, project: ProjectId, currency: Currency) -> Vec<Rated> {
        let rates = rates_of(self.model);
        let logged = match self.model.insights(InsightsOf::Project(project)) {
            Insights::Ready(report) => report.by_member.as_deref().unwrap_or_default(),
            Insights::Loading | Insights::Hidden => &[],
        };
        let mut people: Vec<_> = self
            .model
            .members()
            .filter_map(|member| {
                let rate = project_rate(project, member.user, self.today, &rates);
                let worked = logged.iter().any(|(user, _)| *user == member.user);
                // Those who left count only while their time does.
                let here = member.status == MembershipStatus::Active && rate.is_some();
                if !here && !worked {
                    return None;
                }
                Some(Rated {
                    person: self.person(member.user)?,
                    rate: rate.and_then(|rate| self.rate_from(rate, currency)),
                })
            })
            .collect();
        by_name(&mut people, |rated| &rated.person);
        people
    }

    /// The live rate that `rate` was read from.
    fn rate_from(&self, rate: &domain::Rate, currency: Currency) -> Option<HourRate> {
        let mut rows = self.model.rates().into_iter();
        let row = rows
            .find(|row| (row.user, row.project, row.from) == (rate.user, rate.project, rate.from));
        self.hour_rate(row?, currency)
    }

    /// `None` for a rate in a project that this person does not see.
    fn hour_rate(&self, row: &RateRow, currency: Currency) -> Option<HourRate> {
        let project = match row.project {
            Some(id) => Some(project_ref(self.model.project(id)?)),
            None => None,
        };
        Some(HourRate {
            id: row.id,
            project,
            cost: amount(row.cost_minor, currency),
            bill: row.bill_minor.map(|bill| amount(bill, currency)),
            margin: row
                .bill_minor
                .and_then(|bill| rate_margin(row.cost_minor, bill)),
            from: row.from,
        })
    }

    pub(super) fn hour_rates(&self) -> Option<RatesData> {
        let currency = self.currency().filter(|_| self.sets_rates())?;
        let rates = rates_of(self.model);
        let mut people: Vec<_> = self
            .model
            .members()
            .filter(|member| member.status == MembershipStatus::Active)
            .filter_map(|member| {
                let now = default_rate(member.user, self.today, &rates);
                Some(Earner {
                    person: self.person(member.user)?,
                    now: now.and_then(|rate| self.rate_from(rate, currency)),
                    rates: self.rates_so_far(member.user, currency),
                })
            })
            .collect();
        by_name(&mut people, |earner| &earner.person);
        Some(RatesData {
            today: self.today,
            currency: currency.to_string(),
            people,
            projects: self.live().into_iter().map(project_ref).collect(),
        })
    }

    fn rates_so_far(&self, user: UserId, currency: Currency) -> Vec<HourRate> {
        let rows = self.model.rates().into_iter();
        let mut rates: Vec<_> = rows
            .filter(|row| row.user == user)
            .filter_map(|row| self.hour_rate(row, currency))
            .collect();
        rates.sort_by(|a, b| {
            let place = |rate: &HourRate| rate.project.as_ref().map(|one| one.name.to_lowercase());
            place(a).cmp(&place(b)).then_with(|| b.from.cmp(&a.from))
        });
        rates
    }
}

fn by_name<T>(people: &mut [T], person: impl Fn(&T) -> &Person) {
    people.sort_by_cached_key(|one| person(one).name.to_lowercase());
}
