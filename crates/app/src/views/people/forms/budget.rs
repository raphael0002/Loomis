//! A project's hours and money budgets, and how it bills: one Save, one Undo.
use domain::{Action, Money, ProjectId, duration_text, parse_hours, parse_spend};
use gpui_kit::{AnyElement, FocusHandle, SharedString, Window, div, prelude::*};
use protocol::{Billing, BudgetKind, Op};

use super::{
    super::super::{
        Workspace,
        budget::hours_text,
        confirm::{self, Question},
    },
    Form, Frame, Kind, Name, Wrong, field, fields, frame, hint, label, pair, typed_amount, unit,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme,
    ui::tokens::PageColors,
};

/// How a project can bill: its name, its test selector and what it means.
const BILLINGS: [(Billing, &str, &str, &str); 3] = [
    (
        Billing::NonBillable,
        "Not billed",
        "form-not-billed",
        "Nobody pays for the hours: work for yourselves.",
    ),
    (
        Billing::TimeMaterials,
        "Time and materials",
        "form-time-materials",
        "The client pays for every billable hour, at each person’s billed rate.",
    ),
    (
        Billing::FixedFee,
        "Fixed fee",
        "form-fixed-fee",
        "The client pays one price, whatever the hours.",
    ),
];

/// What the keyboard starts on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::views) enum Start {
    Hours,
    Money,
    Billing,
}

pub(super) struct Budget {
    project: ProjectId,
    /// How it bills; `None` for someone who may not see or change that.
    billing: Option<Billing>,
    tabs: [FocusHandle; 3],
}

impl Budget {
    /// Whether this user may still have it open: money goes with finance access.
    pub(super) fn may(&self, this: &Workspace) -> bool {
        this.may_on(self.project, Action::ManageBudget)
            && (self.billing.is_none() || this.may_on(self.project, Action::ManageCosts))
    }
}

impl Workspace {
    /// The budget of `project`, the keyboard at `at` when this user has that.
    pub(in crate::views) fn open_budget_form(
        &mut self,
        project: ProjectId,
        at: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_on(project, Action::ManageBudget) {
            let why = "Only admins and project leads who see budgets set them.";
            return self.show_toast(why, cx);
        }
        let bills = self.may_on(project, Action::ManageCosts);
        let (billing, hours, amount, fee) = {
            let model = self.engine.model();
            let currency = model.currency();
            let row = model.billing(project);
            let text = |minor: Option<i64>| {
                let money = minor.zip(currency);
                money.map_or_else(String::new, |(minor, currency)| {
                    typed_amount(Money::new(minor, currency))
                })
            };
            let hours = model.budget(project, BudgetKind::Hours);
            let money = model.budget(project, BudgetKind::Money);
            (
                bills.then(|| row.map_or(Billing::NonBillable, |row| row.billing)),
                hours.map_or_else(String::new, |budget| hours_text(budget.amount)),
                text(money.map(|budget| budget.amount)),
                text(row.and_then(|row| row.fee_minor)),
            )
        };
        let finance = self.engine.model().finance();
        let mut names = vec![Name::Hours];
        names.extend(finance.then_some(Name::Money));
        names.extend(bills.then_some(Name::Fee));
        let tabs: [FocusHandle; 3] = std::array::from_fn(|_| cx.focus_handle().tab_stop(true));
        let chosen = BILLINGS.iter().zip(&tabs);
        let chosen = chosen.filter(|((kind, ..), _)| Some(*kind) == billing);
        let chosen = chosen.map(|(_, focus)| focus.clone()).next();
        let kind = Kind::Budget(Budget {
            project,
            billing,
            tabs,
        });
        let mut form = Form::new(kind, &names, window, cx);
        form.fill(Name::Hours, hours, window, cx);
        form.fill(Name::Money, amount, window, cx);
        form.fill(Name::Fee, fee, window, cx);
        let first = if at == Start::Money && finance {
            Name::Money
        } else {
            Name::Hours
        };
        self.show_form(form, first, window, cx);
        if let Some(focus) = chosen.filter(|_| at == Start::Billing) {
            focus.focus(window, cx);
        }
    }

    fn pick_billing(&mut self, to: Billing, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else {
            return;
        };
        let Kind::Budget(budget) = &mut form.kind else {
            return;
        };
        if budget.billing != Some(to) {
            budget.billing = Some(to);
            form.changed = true;
            if to == Billing::FixedFee {
                form.focus(Name::Fee, window, cx);
            }
        }
        cx.notify();
    }

    /// Sends what changed as one step. True when the form is done.
    pub(super) fn save_budget(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, Wrong> {
        let Some(form) = &self.form else {
            return Ok(true);
        };
        let Kind::Budget(budget) = &form.kind else {
            return Ok(true);
        };
        let (project, billing) = (budget.project, budget.billing);
        let text = |name| form.text(name, cx);
        let (hours, money, fee) = (text(Name::Hours), text(Name::Money), text(Name::Fee));
        let mut wrong = Wrong::new();
        let mut ops = Vec::new();
        let name = {
            let model = self.engine.model();
            let currency = model.currency();
            let spend = |text: &str| {
                let money = currency.and_then(|currency| parse_spend(text, currency).ok());
                money.map(Money::minor)
            };
            let typed = |text: &str, read: &dyn Fn(&str) -> Option<i64>| {
                if text.is_empty() {
                    Ok(None)
                } else {
                    read(text).map(Some).ok_or(())
                }
            };
            let mut set = |kind, amount: Option<i64>| {
                if amount != model.budget(project, kind).map(|budget| budget.amount) {
                    ops.push(Op::SetBudget {
                        project,
                        kind,
                        amount,
                    });
                }
            };
            // What was left alone stays as others have made it since.
            match typed(&hours, &|text| parse_hours(text).ok().map(i64::from)) {
                Ok(_) if !form.typed(Name::Hours, cx) => {}
                Ok(amount) => set(BudgetKind::Hours, amount),
                Err(()) => wrong.push((
                    Name::Hours,
                    "Type hours like 40 or 37h 30m, or leave it empty.",
                )),
            }
            match typed(&money, &spend) {
                Ok(amount) if form.typed(Name::Money, cx) => set(BudgetKind::Money, amount),
                Ok(_) => {}
                Err(()) => wrong.push((
                    Name::Money,
                    "Type an amount over 0, like 5,000, or leave it empty.",
                )),
            }
            let rebilled = form.changed || form.typed(Name::Fee, cx);
            let billing = billing.filter(|billing| rebilled && *billing != Billing::Unknown);
            if let Some(billing) = billing {
                let fee_minor = (billing == Billing::FixedFee)
                    .then(|| spend(&fee))
                    .flatten();
                if billing == Billing::FixedFee && fee_minor.is_none() {
                    wrong.push((Name::Fee, "Type the fee, like 12,000."));
                }
                let row = model.billing(project);
                let was = row.map_or((Billing::NonBillable, None), |row| {
                    (row.billing, row.fee_minor)
                });
                if was != (billing, fee_minor) {
                    ops.push(Op::SetBilling {
                        project,
                        billing,
                        fee_minor,
                    });
                }
            }
            let row = model.project(project);
            row.map_or_else(String::new, |row| row.name.clone())
        };
        if !wrong.is_empty() {
            return Err(wrong);
        }
        if ops.is_empty() {
            return Ok(true);
        }
        let clears = |op: &Op| matches!(op, Op::SetBudget { amount: None, .. });
        if ops.iter().any(clears) {
            Self::ask_to_clear(ops, name, window, cx);
            return Ok(false);
        }
        Ok(self.send_budget(ops, &name, cx))
    }

    fn ask_to_clear(ops: Vec<Op>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Remove a budget of {name}?"),
            text: "A field is empty, so nothing is measured against that budget any more."
                .to_owned(),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            // The form leaves with the right to it.
            let may = |form: &Form| matches!(&form.kind, Kind::Budget(open) if open.may(this));
            if !this.form.as_ref().is_some_and(may) {
                return;
            }
            if this.send_budget(ops, &name, cx) {
                this.close_form(window, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    fn send_budget(&mut self, ops: Vec<Op>, name: &str, cx: &mut Context<Self>) -> bool {
        let step = self.edit(ops, cx);
        let sent = step.is_some();
        if let Some(step) = step {
            self.show_undo(format!("Budget of {name} saved."), step, cx);
        }
        sent
    }
}

pub(super) fn render(
    this: &Workspace,
    (form, budget): (&Form, &Budget),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (name, currency, logged, spent) = {
        let model = this.engine.model();
        let currency = model.currency();
        let cost = model.project_cost(budget.project);
        let spent = currency
            .map(|currency| Money::new(cost.map_or(0, |cost| cost.cost_minor), currency).exact());
        let minutes = model.logged_minutes(budget.project);
        (
            model
                .project(budget.project)
                .map_or_else(String::new, |project| project.name.clone()),
            currency,
            duration_text(u32::try_from(minutes).unwrap_or(u32::MAX)),
            spent.unwrap_or_default(),
        )
    };
    let mut budgets = Vec::new();
    let so_far = SharedString::from(format!("{logged} logged so far."));
    budgets.push(field(
        form,
        Name::Hours,
        None,
        Some(so_far),
        page,
        window,
        cx,
    ));
    if form.fields.iter().any(|field| field.name == Name::Money) {
        let so_far = SharedString::from(format!("{spent} spent so far."));
        let money = field(
            form,
            Name::Money,
            unit(currency),
            Some(so_far),
            page,
            window,
            cx,
        );
        budgets.push(money);
    }
    let mode = theme::palette(cx).mode;
    let bills = budget.billing.map(|chosen| {
        let tabs = BILLINGS.iter().zip(&budget.tabs);
        let tabs = tabs.map(|(&(billing, name, id, _), focus)| {
            segmented::tab(id.into(), name, billing == chosen, focus, Size::Large, mode)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_billing(billing, window, cx);
                }))
                .child(name)
        });
        let track = segmented::track("form-billing", "How it bills", Size::Large, mode)
            .children(tabs.collect::<Vec<_>>());
        let line = BILLINGS.iter().find(|(billing, ..)| *billing == chosen);
        let line = line.map_or("It bills in a way this version doesn’t know.", |row| {
            row.3
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(label("How it bills"))
            .child(div().flex().child(track))
            .child(hint(line, page.mu))
    });
    let fee = (budget.billing == Some(Billing::FixedFee))
        .then(|| field(form, Name::Fee, unit(currency), None, page, window, cx));
    let body = fields(page)
        .child(pair(budgets))
        .children(bills)
        .children(fee.map(|fee| pair([fee])));
    let about = Frame {
        id: "budget-form",
        title: format!("Budget of {name}"),
        line: "Leave a budget empty to have none.".to_owned(),
        save: "Save budget",
    };
    frame(form, about, body, None, page, window, cx)
}
