//! Setting a project's budget and how it bills, writing down what it paid for, and what an hour of
//! someone costs.
use client::Model;
use domain::{
    Action, Currency, Day, EXPENSE_CATEGORY_MAX, EXPENSE_NOTE_MAX, ExpenseId, MembershipStatus,
    Money, ProjectId, RateId, UserId, parse_bill_rate, parse_cost_rate, parse_hours, parse_spend,
    spent_on,
};
use protocol::{Billing, BudgetKind, Op};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED};
use crate::{
    message::{Billed, Call},
    screens::View,
};

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    // Whoever may not see money changes none, whatever else they may do.
    let currency = || view.currency().ok_or(NOT_ALLOWED);
    match call {
        Call::SetBudget {
            project,
            hours,
            money,
            billed,
        } => {
            let mut ops = Vec::new();
            if hours.is_some() || money.is_some() {
                permit(view, project, Action::ManageBudget)?;
                let money = money.as_deref();
                let money = money.map(|text| Ok::<_, String>((text, currency()?)));
                ops = budgets(model, project, hours.as_deref(), money.transpose()?)?;
            }
            if let Some(billed) = billed {
                permit(view, project, Action::ManageCosts)?;
                ops.extend(bill(model, project, &billed, currency()?)?);
            }
            Ok(ops)
        }
        Call::SaveExpense {
            project,
            id,
            day,
            amount,
            category,
            note,
            billable,
        } => {
            permit(view, project, Action::ManageCosts)?;
            let typed = Typed {
                day,
                amount: &amount,
                category: category.trim(),
                note: note.trim(),
                billable,
            };
            expense(model, view, (project, id), &typed, currency()?)
        }
        Call::RemoveExpense { id } => {
            let row = model.expense(id).filter(|row| !row.archived);
            let row = row.ok_or(GONE)?;
            permit(view, row.project, Action::ManageCosts)?;
            Ok(vec![put_away(id)])
        }
        Call::SaveRate {
            user,
            project,
            cost,
            bill,
            from,
        } => {
            if !view.sets_rates() {
                return Err(NOT_ALLOWED.into());
            }
            rate(model, (user, project, from), (&cost, &bill), currency()?)
        }
        Call::RemoveRate { id } => {
            if !view.sets_rates() {
                return Err(NOT_ALLOWED.into());
            }
            if !model.rates().iter().any(|row| row.id == id) {
                return Err(GONE.into());
            }
            Ok(vec![Op::ArchiveRate { id, archived: true }])
        }
        _ => Err(UNEXPECTED.into()),
    }
}

pub(super) fn permit(view: &View, project: ProjectId, action: Action) -> Result<(), String> {
    if view.may(project, None, action) {
        Ok(())
    } else {
        Err(NOT_ALLOWED.into())
    }
}

/// The budgets that were typed, where they differ; an empty one is taken away.
fn budgets(
    model: &Model,
    project: ProjectId,
    hours: Option<&str>,
    money: Option<(&str, Currency)>,
) -> Result<Vec<Op>, String> {
    let mut typed = Vec::new();
    if let Some(text) = hours.map(str::trim) {
        let read = |text| parse_hours(text).map(i64::from);
        let amount = (!text.is_empty()).then(|| read(text)).transpose();
        let why = "Type hours like 40 or 37h 30m, or leave it empty.";
        typed.push((BudgetKind::Hours, amount.map_err(|_| why)?));
    }
    if let Some((text, currency)) = money {
        let text = text.trim();
        let read = |text| parse_spend(text, currency).map(Money::minor);
        let amount = (!text.is_empty()).then(|| read(text)).transpose();
        let why = "Type an amount over 0, like 5,000, or leave it empty.";
        typed.push((BudgetKind::Money, amount.map_err(|_| why)?));
    }
    let now = |kind| model.budget(project, kind).map(|budget| budget.amount);
    typed.retain(|(kind, amount)| *amount != now(*kind));
    let set = |(kind, amount)| Op::SetBudget {
        project,
        kind,
        amount,
    };
    Ok(typed.into_iter().map(set).collect())
}

fn bill(
    model: &Model,
    project: ProjectId,
    billed: &Billed,
    currency: Currency,
) -> Result<Option<Op>, String> {
    let billing = billed.billing;
    if billing == Billing::Unknown {
        return Err(UNEXPECTED.into());
    }
    let fee_minor = if billing == Billing::FixedFee {
        let fee = parse_spend(&billed.fee, currency).map_err(|_| "Type the fee, like 12,000.")?;
        Some(fee.minor())
    } else {
        None
    };
    let now = model.billing(project);
    let now = now.map_or((Billing::NonBillable, None), |row| {
        (row.billing, row.fee_minor)
    });
    Ok((now != (billing, fee_minor)).then_some(Op::SetBilling {
        project,
        billing,
        fee_minor,
    }))
}

/// An expense as someone typed it.
struct Typed<'a> {
    day: Day,
    amount: &'a str,
    category: &'a str,
    note: &'a str,
    billable: bool,
}

fn expense(
    model: &Model,
    view: &View,
    (project, id): (ProjectId, Option<ExpenseId>),
    typed: &Typed,
    currency: Currency,
) -> Result<Vec<Op>, String> {
    let was = match id {
        Some(id) => {
            let row = model.expense(id);
            let row = row.filter(|row| row.project == project && !row.archived);
            Some(row.ok_or(GONE)?)
        }
        None => None,
    };
    let amount = parse_spend(typed.amount, currency)
        .map_err(|_| "Type what it cost, like 125.50.")?
        .minor();
    let (category, note, day) = (typed.category, typed.note, typed.day);
    if category.is_empty() {
        return Err("Say what it was for, like Software.".into());
    }
    if category.chars().count() > EXPENSE_CATEGORY_MAX {
        return Err(format!(
            "Use {EXPENSE_CATEGORY_MAX} letters or fewer for what it was for."
        ));
    }
    if note.chars().count() > EXPENSE_NOTE_MAX {
        return Err(format!(
            "Use {EXPENSE_NOTE_MAX} letters or fewer for the note."
        ));
    }
    // The day it has may stay, though it was today for whoever wrote it further east.
    let stays = was.is_some_and(|row| row.day == day);
    if !stays && (day.checked().is_err() || !spent_on(day, view.today)) {
        return Err("Pick today or an earlier day.".into());
    }
    if let Some(row) = was.filter(|_| stays) {
        let changed = Op::UpdateExpense {
            id: row.id,
            amount_minor: (row.amount_minor != amount).then_some(amount),
            category: (row.category != category).then(|| category.to_owned()),
            note: (row.note != note).then(|| note.to_owned()),
            billable: (row.billable != typed.billable).then_some(typed.billable),
            archived: None,
        };
        let same = Op::UpdateExpense {
            id: row.id,
            amount_minor: None,
            category: None,
            note: None,
            billable: None,
            archived: None,
        };
        return Ok(Some(changed).filter(|op| *op != same).into_iter().collect());
    }
    // An expense keeps its day for good, so another day is another expense.
    let old = was.map(|row| put_away(row.id));
    let new = Op::AddExpense {
        id: ExpenseId::from_uuid(Uuid::now_v7()),
        project,
        day,
        amount_minor: amount,
        category: category.to_owned(),
        note: note.to_owned(),
        billable: typed.billable,
    };
    Ok(old.into_iter().chain([new]).collect())
}

fn put_away(id: ExpenseId) -> Op {
    Op::UpdateExpense {
        id,
        amount_minor: None,
        category: None,
        note: None,
        billable: None,
        archived: Some(true),
    }
}

/// One rate counts from a day on, so the one that starts that day already makes way.
fn rate(
    model: &Model,
    (user, project, from): (UserId, Option<ProjectId>, Day),
    (cost, bill): (&str, &str),
    currency: Currency,
) -> Result<Vec<Op>, String> {
    let member = model.member(user).ok_or(GONE)?;
    if member.status != MembershipStatus::Active {
        return Err(GONE.into());
    }
    if let Some(project) = project
        && model.project(project).is_none_or(|row| row.archived)
    {
        return Err(GONE.into());
    }
    let cost = parse_cost_rate(cost, currency)
        .map_err(|_| "Type what an hour costs, like 60 or 75.50.")?
        .minor();
    let bill = parse_bill_rate(bill, currency)
        .map_err(|_| "Type an amount over 0, or leave it empty.")?
        .map(Money::minor);
    let from = from.checked().map_err(|_| "Pick the day it starts.")?;
    let rates = model.rates();
    let same = rates
        .iter()
        .find(|row| (row.user, row.project, row.from) == (user, project, from));
    if same.is_some_and(|row| (row.cost_minor, row.bill_minor) == (cost, bill)) {
        return Ok(Vec::new());
    }
    let old = same.map(|row| Op::ArchiveRate {
        id: row.id,
        archived: true,
    });
    let new = Op::SetRate {
        id: RateId::from_uuid(Uuid::now_v7()),
        user,
        project,
        cost_minor: cost,
        bill_minor: bill,
        from,
    };
    Ok(old.into_iter().chain([new]).collect())
}
