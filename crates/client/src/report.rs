//! What the reports of both apps are worked out from, and those reports as CSV.
use std::{collections::HashMap, fmt::Write as _};

use domain::{
    Billing as DomainBilling, Currency, Expense, Forecast, IssueWork, Money, Profit, ProfitInput,
    ProjectId, Rate, Spend, StatusCategory, forecast, grouped, profitability, progress_percent,
    progress_step,
};
use protocol::{Billing, BudgetKind};

use crate::Model;

/// One project's line in the report, amounts in minor units.
pub struct Line {
    pub project: String,
    pub minutes: i64,
    pub cost: i64,
    pub expenses: i64,
    pub revenue: i64,
    pub profit: i64,
    pub margin: Option<i32>,
    pub forecast_cost: i64,
    pub forecast_revenue: i64,
}

/// An amount as a spreadsheet reads it: "1250.50" for USD, "1250" for JPY, no grouping.
pub fn amount_text(minor: i64, currency: Currency) -> String {
    let exponent = currency.exponent();
    let scale = 10_u64.pow(exponent);
    let sign = if minor < 0 { "-" } else { "" };
    let magnitude = minor.unsigned_abs();
    if exponent == 0 {
        return format!("{sign}{magnitude}");
    }
    format!(
        "{sign}{}.{:0width$}",
        magnitude / scale,
        magnitude % scale,
        width = exponent as usize
    )
}

/// Hours as a decimal: 90 minutes is "1.50".
pub fn hours_text(minutes: i64) -> String {
    format!("{}.{:02}", minutes / 60, (minutes % 60) * 100 / 60)
}

/// One field, quoted when it holds a comma, quote or newline; inner quotes double.
fn field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// The report as CSV: a header naming the currency, then one row per project.
pub fn csv(lines: &[Line], currency: Currency) -> String {
    let mut out = format!(
        "project,hours,cost_{currency},expenses_{currency},revenue_{currency},\
         profit_{currency},margin_percent,forecast_cost_{currency},forecast_revenue_{currency}\r\n"
    );
    for line in lines {
        let amount = |minor: i64| amount_text(minor, currency);
        let margin = line.margin.map_or_else(String::new, |m| m.to_string());
        let row = [
            field(&line.project),
            hours_text(line.minutes),
            amount(line.cost),
            amount(line.expenses),
            amount(line.revenue),
            amount(line.profit),
            margin,
            amount(line.forecast_cost),
            amount(line.forecast_revenue),
        ];
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

/// The Insights measures as CSV: one row per week, by its first day, in tasks and days.
pub fn insights_csv(rows: &[[String; 4]]) -> String {
    let mut out = "week_of,tasks_finished,days_to_finish_median,tasks_in_progress\r\n".to_owned();
    for row in rows {
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Time per project as CSV: project, hours, and how much of its budget is used, if it has one.
pub fn time_csv(rows: &[(String, i64, Option<u32>)]) -> String {
    let mut out = "project,hours,budget_used_percent\r\n".to_owned();
    for (project, minutes, used) in rows {
        let used = used.map_or_else(String::new, |used| used.to_string());
        let _ = write!(
            out,
            "{},{},{used}\r\n",
            field(project),
            hours_text(*minutes)
        );
    }
    out
}

/// One line per priced project, by the workspace's currency; `None` for anyone who may not see
/// money.
pub fn profit_lines(model: &Model) -> Option<(Vec<Line>, Currency)> {
    let currency = model.currency().filter(|_| model.finance())?;
    let mut lines = Vec::new();
    for project in model.projects().filter(|p| !p.archived) {
        let Some(row) = model.project_profit(project.id) else {
            continue;
        };
        let (profit, done) = project_profit(model, project.id, currency)?;
        lines.push(Line {
            project: format!("{} {}", project.key, project.name),
            minutes: row.minutes,
            cost: row.labor_cost_minor,
            expenses: row.expenses_minor,
            revenue: profit.revenue.minor(),
            profit: profit.profit().minor(),
            margin: profit.margin_percent(),
            forecast_cost: done.cost.minor(),
            forecast_revenue: done.revenue.minor(),
        });
    }
    Some((lines, currency))
}

/// `project`'s profit and forecast, from the server's row and what the app knows.
pub fn project_profit(
    model: &Model,
    project: ProjectId,
    currency: Currency,
) -> Option<(Profit, Forecast)> {
    let row = model.project_profit(project)?;
    let billing_row = model.billing(project);
    let billing = match billing_row.map(|b| b.billing) {
        Some(Billing::TimeMaterials) => DomainBilling::TimeMaterials,
        Some(Billing::FixedFee) => DomainBilling::FixedFee,
        _ => DomainBilling::NonBillable,
    };
    let fee = billing_row
        .and_then(|b| b.fee_minor)
        .map(|minor| Money::new(minor, currency));
    let expenses: Vec<Expense> = model
        .expenses(project)
        .into_iter()
        .map(|expense| Expense {
            amount: Money::new(expense.amount_minor, currency),
            billable: expense.billable,
        })
        .collect();
    let (issues, progress) = issue_work(model, project);
    let input = ProfitInput {
        labor_cost: Money::new(row.labor_cost_minor, currency),
        time_revenue: Money::new(row.time_revenue_minor, currency),
        expenses: &expenses,
        issues: &issues,
        billing,
        fee,
    };
    let profit = profitability(currency, &input);
    let fixed_fee = (billing == DomainBilling::FixedFee)
        .then_some(fee)
        .flatten();
    Some((profit, forecast(&profit, progress, fixed_fee)))
}

/// Every issue of `project` for a fee spread, and how far it is done (a percent).
fn issue_work(model: &Model, project: ProjectId) -> (Vec<IssueWork>, u32) {
    let category: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
    let (mut done, mut total) = (0_u32, 0_u32);
    let mut issues = Vec::new();
    for issue in model
        .issues()
        .filter(|issue| issue.project == project && !issue.archived)
    {
        let Some(&category) = category.get(&issue.state) else {
            continue;
        };
        let (d, t) = progress_step(category);
        done += d;
        total += t;
        if category != StatusCategory::Canceled {
            issues.push(IssueWork {
                minutes: issue.logged_minutes,
                done: category == StatusCategory::Done,
            });
        }
    }
    (issues, u32::from(progress_percent(done, total)))
}

/// The live rates as `domain` reads them.
pub fn rates_of(model: &Model) -> Vec<Rate> {
    let rates = model.rates().into_iter();
    rates
        .map(|rate| Rate {
            user: rate.user,
            project: rate.project,
            per_hour: rate.cost_minor,
            bill: rate.bill_minor,
            from: rate.from,
        })
        .collect()
}

/// An amount as someone would type it: `1,250` or `75.50`.
pub fn typed_amount(money: Money) -> String {
    let text = money.to_string();
    let amount = text.split_once(' ').map_or(text.as_str(), |(at, _)| at);
    match amount.split_once('.') {
        // Whole units need no minor digits.
        Some((whole, minor)) if minor.bytes().all(|digit| digit == b'0') => whole.to_owned(),
        _ => amount.to_owned(),
    }
}

/// The categories expenses had before in any project, the most used first.
pub fn categories(model: &Model) -> Vec<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for project in model.projects() {
        for row in model.expenses(project.id) {
            match found.iter_mut().find(|(_, name)| *name == row.category) {
                Some((count, _)) => *count += 1,
                None => found.push((1, row.category.clone())),
            }
        }
    }
    found.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
    found.into_iter().map(|(_, name)| name).collect()
}

/// "409 h": whole hours, to the nearest (`Reports.dc.html:202`).
pub fn hours(minutes: i64) -> String {
    let whole = (minutes.max(0) + 30) / 60;
    format!("{} h", grouped(whole.unsigned_abs()))
}

/// `project`'s logged minutes, cost and budgets; money only with `currency`, which finance
/// members have.
pub fn spend(model: &Model, project: ProjectId, currency: Option<Currency>) -> Spend {
    let amount = |kind| model.budget(project, kind).map(|b| b.amount);
    Spend {
        minutes: i64::try_from(model.logged_minutes(project)).unwrap_or(i64::MAX),
        hours_budget: amount(BudgetKind::Hours),
        cost: currency
            .and(model.project_cost(project))
            .map_or(0, |c| c.cost_minor),
        money_budget: currency.and(amount(BudgetKind::Money)),
    }
}

#[cfg(test)]
mod tests;
