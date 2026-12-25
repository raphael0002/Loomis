//! Time & budget (Ctrl+Shift+B) of the open project: hours against an hours budget for everyone in
//! it; cost, profit, expenses and rates for finance members only. H and M open the budget, B how it
//! bills, E an expense and R a rate; J and K walk the expenses and rates, and Enter opens one. Who
//! may do what comes from `domain`; costs are worked out by the server.
use std::collections::HashMap;

use domain::{
    Action, Billing as DomainBilling, Currency, Expense, ExpenseId, IssueWork, Money, ProfitInput,
    ProjectId, RateId, StatusCategory, Target, Visibility, burn, can, duration_text, forecast,
    profitability, progress_percent, progress_step,
};
use gpui_kit::{Div, FocusHandle, ScrollHandle, Stateful, Window, prelude::*};
use protocol::{Billing, BudgetKind, Op};

use super::{
    AddExpense, AddRate, ChangeCurrency, ExportProfit, OpenBudget, RemoveExpense, RemoveRate,
    SetBilling, SetHoursBudget, SetMoneyBudget, ToggleExpenseBillable, Workspace,
    confirm::{self, Question},
    panel::Aim,
    people::forms::{self, Start},
    picker::{Picker, Typed},
    planning::today,
};
use crate::{export, icons::Icon};

mod page;

pub(super) use page::{Gauge, render};

/// Why the currency stays.
const IN_USE: &str =
    "The currency changes only while no rate or money budget uses it. Remove those first.";

/// What the chart follows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    Hours,
    Cost,
}

/// A row that can be focused.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Row {
    Expense(ExpenseId),
    Rate(RateId),
}

/// The page's own controls.
#[derive(Clone)]
struct Stops {
    export: FocusHandle,
    edit: FocusHandle,
    billing: FocusHandle,
    start: FocusHandle,
    tabs: [FocusHandle; 2],
    expense: FocusHandle,
    more: FocusHandle,
    rates: FocusHandle,
}

pub(super) struct Budget {
    /// The screen itself, focused while no row is, so its keys still work.
    pub(super) focus: FocusHandle,
    scroll: ScrollHandle,
    stops: Stops,
    measure: Measure,
    /// Every expense shows, not only the latest.
    every: bool,
    rows: HashMap<Row, FocusHandle>,
    /// The rows as they were last drawn.
    order: Vec<Row>,
}

impl Budget {
    fn row(&mut self, row: Row, cx: &mut Context<Workspace>) -> FocusHandle {
        let new = || cx.focus_handle().tab_stop(true);
        self.rows.entry(row).or_insert_with(new).clone()
    }
}

/// The hours of a project as its header shows them.
pub(super) struct Card {
    pub(super) used: String,
    /// "31% of 40h", or "No hours budget."
    pub(super) line: String,
    pub(super) set: bool,
    pub(super) percent: u32,
}

/// What the project header shows of a project's money.
pub(super) struct MoneyFigures {
    pub(super) spent: Money,
    pub(super) budget: Option<Money>,
    pub(super) forecast: Option<Money>,
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenBudget, window, cx| this.open_budget(window, cx)))
        .on_action(cx.listener(|this, _: &SetHoursBudget, window, cx| {
            this.edit_budget(Start::Hours, window, cx);
        }))
        .on_action(cx.listener(|this, _: &SetMoneyBudget, window, cx| {
            this.edit_budget(Start::Money, window, cx);
        }))
        .on_action(cx.listener(|this, _: &SetBilling, window, cx| {
            this.edit_budget(Start::Billing, window, cx);
        }))
        .on_action(cx.listener(|this, _: &AddRate, window, cx| {
            this.open_rate_form(None, None, window, cx);
        }))
        .on_action(cx.listener(|this, _: &RemoveRate, window, cx| this.remove_rate(window, cx)))
        .on_action(cx.listener(|this, _: &ChangeCurrency, window, cx| {
            this.open_currency(window, cx);
        }))
        .on_action(cx.listener(|this, _: &AddExpense, window, cx| this.add_expense(window, cx)))
        .on_action(cx.listener(|this, _: &RemoveExpense, window, cx| {
            if let Some(Row::Expense(id)) = this.focused_budget_row(window) {
                this.remove_expense(id, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ToggleExpenseBillable, window, cx| {
            this.toggle_billable(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ExportProfit, _, cx| this.export_profit(cx)))
}

fn offer_currency(query: &str) -> Option<String> {
    let code: Currency = query.trim().to_ascii_uppercase().parse().ok()?;
    Some(format!("Use {code}"))
}

pub(super) fn hours_text(minutes: i64) -> String {
    duration_text(u32::try_from(minutes.max(0)).unwrap_or(u32::MAX))
}

impl Workspace {
    pub(super) fn open_budget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        if self.budget.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let stop = || cx.focus_handle().tab_stop(true);
            let stops = Stops {
                export: stop(),
                edit: stop(),
                billing: stop(),
                start: stop(),
                tabs: [stop(), stop()],
                expense: stop(),
                more: stop(),
                rates: stop(),
            };
            self.budget = Some(Budget {
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                stops,
                measure: Measure::Hours,
                every: false,
                rows: HashMap::new(),
                order: Vec::new(),
            });
        }
        self.focus_budget(window, cx);
        cx.notify();
    }

    /// The keyboard back on the page itself, as when the row that had it is gone.
    pub(super) fn focus_budget(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(budget) = &self.budget {
            budget.focus.focus(window, cx);
        }
    }

    /// True if the screen was open; the issues come back.
    pub(super) fn close_budget(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.budget.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// Whether this user may do `action` in `project`.
    pub(super) fn may_on(&self, project: ProjectId, action: Action) -> bool {
        let model = self.engine.model();
        let (Some(actor), Some(row)) = (model.actor(Some(project)), model.project(project)) else {
            return false;
        };
        let target = Target {
            visibility: row.visibility,
            assignee: None,
        };
        can(&actor, action, &target)
    }

    pub(super) fn may_rates(&self) -> bool {
        let target = Target {
            visibility: Visibility::Private,
            assignee: None,
        };
        self.engine
            .model()
            .actor(None)
            .is_some_and(|actor| can(&actor, Action::ManageRates, &target))
    }

    /// H, M, B and Edit budget.
    fn edit_budget(&mut self, at: Start, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.selected {
            self.open_budget(window, cx);
            self.open_budget_form(project, at, window, cx);
        }
    }

    fn add_expense(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.selected {
            self.open_budget(window, cx);
            self.open_expense_form(project, window, cx);
        }
    }

    fn focused_budget_row(&self, window: &Window) -> Option<Row> {
        let mut rows = self.budget.as_ref()?.rows.iter();
        rows.find(|(_, focus)| focus.is_focused(window))
            .map(|(row, _)| *row)
    }

    /// J/K and the arrows between expenses and rates.
    pub(super) fn step_budget(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focused_budget_row(window);
        let Some(budget) = &self.budget else {
            return;
        };
        let last = budget.order.len().saturating_sub(1);
        let at = focused.and_then(|row| budget.order.iter().position(|other| *other == row));
        let next = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        let row = budget.order.get(next).and_then(|row| budget.rows.get(row));
        if let Some(focus) = row {
            focus.focus(window, cx);
        }
    }

    fn remove_rate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Row::Rate(id)) = self.focused_budget_row(window) else {
            return;
        };
        if !self.may_rates() {
            return self.show_toast(forms::RATES_WHY, cx);
        }
        let name = {
            let model = self.engine.model();
            let user = model.rates().into_iter().find(|rate| rate.id == id);
            let member = user.and_then(|rate| model.member(rate.user));
            member.map_or_else(String::new, |member| member.name.clone())
        };
        let question = Question {
            title: format!("Remove this rate for {name}?"),
            text: forms::RATE_GONE.to_owned(),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let op = Op::ArchiveRate { id, archived: true };
            if !this.may_rates() {
                return this.show_toast(forms::RATES_WHY, cx);
            }
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(format!("Removed a rate for {name}."), step, cx);
            }
            this.focus_budget(window, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    fn toggle_billable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Row::Expense(id)) = self.focused_budget_row(window) else {
            return;
        };
        let Some(expense) = self.engine.model().expense(id).cloned() else {
            return;
        };
        if !self.may_on(expense.project, Action::ManageCosts) {
            return self.show_toast(
                "Only admins and project leads with finance access change expenses.",
                cx,
            );
        }
        let billable = !expense.billable;
        let op = Op::UpdateExpense {
            id,
            amount_minor: None,
            category: None,
            note: None,
            billable: Some(billable),
            archived: None,
        };
        let text = if billable {
            "The expense is now billable."
        } else {
            "The expense is no longer billable."
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(text, step, cx);
        }
    }

    /// Writes the profitability report as CSV and PDF, or says why not.
    fn export_profit(&mut self, cx: &mut Context<Self>) {
        let Some(lines) = self.report_lines() else {
            return self.show_toast("Nothing to export: no project is priced yet.", cx);
        };
        let Some(currency) = self.engine.model().currency() else {
            return;
        };
        let day = today();
        let csv = export::csv(&lines, currency);
        let pdf = export::pdf("Loomis profitability", day, &lines, currency);
        Self::save_export(
            &format!("loomis-profitability-{day}"),
            vec![("csv", csv.into_bytes()), ("pdf", pdf)],
            cx,
        );
    }

    /// One line per project for the export, or `None` when no project has money rows.
    fn report_lines(&self) -> Option<Vec<export::Line>> {
        let model = self.engine.model();
        let currency = model.currency().filter(|_| model.finance())?;
        let mut lines = Vec::new();
        for project in model.projects().filter(|p| !p.archived) {
            let Some(row) = model.project_profit(project.id) else {
                continue;
            };
            let (profit, done) = self.project_profit(project.id, currency)?;
            lines.push(export::Line {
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
        Some(lines)
    }

    /// The open project's profit and forecast, from the server's row and what the app knows.
    fn project_profit(
        &self,
        project: ProjectId,
        currency: Currency,
    ) -> Option<(domain::Profit, domain::Forecast)> {
        let model = self.engine.model();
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
        let (issues, progress) = self.issue_work(project);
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
    fn issue_work(&self, project: ProjectId) -> (Vec<IssueWork>, u32) {
        let model = self.engine.model();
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

    pub(super) fn open_currency(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_rates() {
            return self.show_toast("Only admins with finance access change the currency.", cx);
        }
        // Settings shows the currency too, and changes it there.
        if self.people.is_none() {
            self.open_budget(window, cx);
        }
        self.show_picker(Aim::Currency, window, cx, |window, cx| {
            Picker::new("Workspace currency", Vec::new(), None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(offer_currency),
                hint: "Type a code such as EUR or INR. It changes only while no rate or money \
                       budget uses the current one.",
            })
        });
    }

    pub(super) fn typed_currency(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let code = text.trim().to_ascii_uppercase();
        if code.parse::<Currency>().is_err() {
            return self.show_toast("Type a three-letter currency code such as EUR.", cx);
        }
        if self.engine.model().currency_in_use() {
            return self.show_toast(IN_USE, cx);
        }
        let question = Question {
            title: format!("Change the currency to {code}?"),
            text: "Every amount in the workspace is shown in it from now on. Amounts are not converted.".to_owned(),
            verb: "Change",
            icon: Icon::Dollar,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if !this.may_rates() {
                return this.show_toast("Only admins with finance access change the currency.", cx);
            }
            if this.engine.model().currency_in_use() {
                return this.show_toast(IN_USE, cx);
            }
            let toast = format!("Amounts are now in {code}.");
            if this.send(vec![Op::SetCurrency { code }], cx) {
                this.show_toast(toast, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// The project header's hours.
    pub(super) fn hours_card(&self, project: ProjectId) -> Card {
        let model = self.engine.model();
        let logged = i64::try_from(model.logged_minutes(project)).unwrap_or(i64::MAX);
        let used = hours_text(logged);
        let Some(budget) = model.budget(project, BudgetKind::Hours) else {
            // There may be one that this member may not see.
            let line = if model.budgets() {
                "No hours budget."
            } else {
                "Everyone's time."
            };
            return Card {
                used,
                line: line.to_owned(),
                set: false,
                percent: 0,
            };
        };
        let percent = burn(logged, budget.amount, &budget.thresholds).percent;
        let of = format!("{percent}% of {}", hours_text(budget.amount));
        Card {
            used,
            line: if percent > 100 {
                format!("Over budget: {of}")
            } else {
                of
            },
            set: true,
            percent,
        }
    }

    /// The header's money for finance members: spent, the money budget, and the cost the
    /// project ends at if it goes on as it has (`None` without a priced project).
    pub(super) fn money_figures(&self, project: ProjectId) -> Option<MoneyFigures> {
        let model = self.engine.model();
        let currency = model.currency().filter(|_| model.finance())?;
        let spent = Money::new(
            model.project_cost(project).map_or(0, |c| c.cost_minor),
            currency,
        );
        let budget = model
            .budget(project, BudgetKind::Money)
            .map(|b| Money::new(b.amount, currency));
        let priced = model.project_profit(project).is_some();
        drop(model);
        let forecast = priced
            .then(|| self.project_profit(project, currency))
            .flatten()
            .map(|(_, at_end)| at_end.cost);
        Some(MoneyFigures {
            spent,
            budget,
            forecast,
        })
    }
}
