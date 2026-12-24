//! Time & budget (Ctrl+Shift+B) for the open project: hours logged against an hours budget for
//! everyone in it; cost, a money budget and rates for finance members only. H and M set the
//! budgets, R adds a rate, Enter changes the focused one, Shift+Delete removes it, Shift+C changes the currency.
//! Who may do what comes from `domain`; costs are worked out by the server.
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    Action, Billing as DomainBilling, Currency, Expense, ExpenseId, IssueWork, MembershipStatus,
    Money, ProfitInput, ProjectId, RateId, RateInput, StatusCategory, Target, UserId, Visibility,
    burn, can, duration_text, forecast, parse_expense, parse_hours, parse_money, parse_rate,
    parse_rate_on, profitability, progress_percent, progress_step,
};
use gpui_kit::{
    AnyElement, FocusHandle, FontWeight, Role, SharedString, Window, div, prelude::*, relative,
};
use protocol::{Billing, BudgetKind, Op, RateRow};
use uuid::Uuid;

use super::{
    AddExpense, AddRate, ChangeCurrency, ExportProfit, OpenBudget, RemoveExpense, RemoveRate,
    SetBilling, SetHoursBudget, SetMoneyBudget, ToggleExpenseBillable, Workspace,
    panel::Aim,
    picker::{Picker, Typed, Value},
    planning::{date_text, plain, today},
    sidebar::control,
};
use crate::{export, theme, ui};

pub(super) struct Budget {
    /// The screen itself, focused while no row can be, so its keys still work.
    pub(super) focus: FocusHandle,
    rows: HashMap<RateId, FocusHandle>,
    expenses: HashMap<ExpenseId, FocusHandle>,
}

/// One budget as the screen shows it.
pub(super) struct Card {
    /// "Hours" or "Money", for the reader.
    name: &'static str,
    pub(super) used: String,
    /// "31% of 40h", or "No hours budget."
    pub(super) line: String,
    pub(super) set: bool,
    pub(super) percent: u32,
    crossed: Option<u8>,
}

/// What the project header shows of a project's money.
pub(super) struct MoneyFigures {
    pub(super) spent: Money,
    pub(super) budget: Option<Money>,
    pub(super) forecast: Option<Money>,
}

/// A project's money to date and where it is heading, as the screen shows it.
pub(super) struct ProfitCard {
    revenue: String,
    cost: String,
    profit: String,
    margin: String,
    /// The forecast cost and revenue, at completion.
    pub(super) forecast: String,
    pub(super) progress: String,
    note: Option<String>,
}

/// Everything the screen reads from the model, taken in one go.
struct Screen {
    project: ProjectId,
    key: String,
    hours: Card,
    /// Finance members only: the money budget and the time no rate covers.
    money: Option<(Card, Option<String>)>,
    rates: Vec<(RateId, String)>,
    /// Finance members only: expenses, how the project bills and its profit.
    expenses: Vec<(ExpenseId, String)>,
    billing: Option<String>,
    profit: Option<ProfitCard>,
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenBudget, window, cx| this.open_budget(window, cx)))
        .on_action(cx.listener(|this, _: &SetHoursBudget, window, cx| {
            this.open_budget_picker(BudgetKind::Hours, window, cx);
        }))
        .on_action(cx.listener(|this, _: &SetMoneyBudget, window, cx| {
            this.open_budget_picker(BudgetKind::Money, window, cx);
        }))
        .on_action(cx.listener(|this, _: &AddRate, window, cx| this.open_rate_for(window, cx)))
        .on_action(cx.listener(|this, _: &RemoveRate, window, cx| this.remove_rate(window, cx)))
        .on_action(cx.listener(|this, _: &ChangeCurrency, window, cx| {
            this.open_currency(window, cx);
        }))
        .on_action(cx.listener(|this, _: &AddExpense, window, cx| this.open_expense(window, cx)))
        .on_action(cx.listener(|this, _: &RemoveExpense, window, cx| {
            this.remove_expense(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleExpenseBillable, window, cx| {
            this.toggle_billable(window, cx);
        }))
        .on_action(cx.listener(|this, _: &SetBilling, window, cx| this.open_billing(window, cx)))
        .on_action(cx.listener(|this, _: &ExportProfit, _, cx| this.export_profit(cx)))
}

/// A currency with `E` decimals, to read and preview amounts as the workspace currency will.
/// Picker offers are plain functions, so the exponent rides in the type.
fn sample<const E: u32>() -> Option<Currency> {
    match E {
        0 => "JPY",
        3 => "KWD",
        _ => "USD",
    }
    .parse()
    .ok()
}

/// `money` without its code.
fn amount_text(money: Money) -> String {
    let text = money.to_string();
    text.rsplit_once(' ')
        .map_or(text.clone(), |(amount, _)| amount.to_owned())
}

fn offer_hours(query: &str) -> Option<String> {
    let minutes = parse_hours(query).ok()?;
    Some(format!("Set the budget to {}", duration_text(minutes)))
}

fn offer_money<const E: u32>(query: &str) -> Option<String> {
    let money = parse_money(query, sample::<E>()?).ok()?;
    Some(format!("Set the budget to {}", amount_text(money)))
}

fn offer_fee<const E: u32>(query: &str) -> Option<String> {
    let money = parse_money(query, sample::<E>()?).ok()?;
    Some(format!("Set the fee to {}", amount_text(money)))
}

fn offer_rate<const E: u32>(query: &str) -> Option<String> {
    let rate = parse_rate(query, sample::<E>()?, today()).ok()?;
    Some(rate_offer(&rate))
}

fn rate_offer(rate: &RateInput) -> String {
    let scope = if rate.here {
        "this project only"
    } else {
        "every project"
    };
    let from = date_text(rate.from, today());
    let amount = amount_text(rate.per_hour);
    format!("{amount} an hour from {from}, {scope}")
}

/// `text` as `rate`'s new amount: it keeps its start day and scope unless the text names others.
fn changed_rate(rate: &RateRow, text: &str) -> Option<RateInput> {
    let currency = rate.currency.parse().ok()?;
    let mut input = parse_rate_on(text, currency, today(), rate.from).ok()?;
    input.here |= rate.project.is_some();
    Some(input)
}

/// A picker offer for typed text.
type Offer = fn(&str) -> Option<String>;

/// The money and rate offers for `currency`'s decimals.
fn offers(currency: Option<Currency>) -> (Offer, Offer) {
    match currency.map(Currency::exponent) {
        Some(0) => (offer_money::<0>, offer_rate::<0>),
        Some(3) => (offer_money::<3>, offer_rate::<3>),
        _ => (offer_money::<2>, offer_rate::<2>),
    }
}

/// The fee offer for `currency`'s decimals.
fn fee_offer(currency: Option<Currency>) -> Offer {
    match currency.map(Currency::exponent) {
        Some(0) => offer_fee::<0>,
        Some(3) => offer_fee::<3>,
        _ => offer_fee::<2>,
    }
}

fn offer_currency(query: &str) -> Option<String> {
    let code: Currency = query.trim().to_ascii_uppercase().parse().ok()?;
    Some(format!("Use {code}"))
}

pub(super) fn hours_text(minutes: i64) -> String {
    duration_text(u32::try_from(minutes.max(0)).unwrap_or(u32::MAX))
}

/// What a budget is spent to, as a sentence and a bar.
fn card_of(
    name: &'static str,
    used: i64,
    budget: Option<(i64, &[u8])>,
    text: &dyn Fn(i64) -> String,
) -> Card {
    let Some((amount, thresholds)) = budget else {
        return Card {
            name,
            used: text(used),
            line: format!("No {} budget.", name.to_ascii_lowercase()),
            set: false,
            percent: 0,
            crossed: None,
        };
    };
    let state = burn(used, amount, thresholds);
    let line = if state.percent > 100 {
        format!("Over budget: {}% of {}", state.percent, text(amount))
    } else {
        format!("{}% of {}", state.percent, text(amount))
    };
    Card {
        name,
        used: text(used),
        line,
        set: true,
        percent: state.percent,
        crossed: state.crossed,
    }
}

impl Workspace {
    pub(super) fn open_budget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        self.close_people(window, cx);
        self.close_work(window, cx);
        self.close_inbox(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.budget.is_none() {
            self.close_picker(window, cx);
            self.budget = Some(Budget {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                expenses: HashMap::new(),
            });
        }
        if let Some(budget) = &self.budget {
            budget.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// True if the screen was open; the issues come back.
    pub(super) fn close_budget(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.budget.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// Whether this user may set `project`'s budgets.
    fn may_budget(&self, project: ProjectId) -> bool {
        let model = self.engine.model();
        let (Some(actor), Some(row)) = (model.actor(Some(project)), model.project(project)) else {
            return false;
        };
        let target = Target {
            visibility: row.visibility,
            assignee: None,
        };
        can(&actor, Action::ManageBudget, &target)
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

    fn open_budget_picker(
        &mut self,
        kind: BudgetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.may_budget(project) {
            return self.show_toast(
                "Only admins and project leads with finance access set budgets.",
                cx,
            );
        }
        let (title, current) = {
            let model = self.engine.model();
            let key = model
                .project(project)
                .map_or_else(String::new, |p| p.key.clone());
            let title = if kind == BudgetKind::Money {
                let code = model.currency().map_or_else(String::new, |c| c.to_string());
                format!("Money budget for {key} ({code})")
            } else {
                format!("Hours budget for {key}")
            };
            (title, model.budget(project, kind).is_some())
        };
        let choices = if current {
            vec![plain("Remove the budget", Value::ClearBudget)]
        } else {
            Vec::new()
        };
        let typed = if kind == BudgetKind::Money {
            Typed {
                offer: std::rc::Rc::new(offers(self.engine.model().currency()).0),
                hint: "Type an amount such as 5000 or 12,500.50.",
            }
        } else {
            Typed {
                offer: std::rc::Rc::new(offer_hours),
                hint: "Type hours such as 40, 37.5 or 40h 30m.",
            }
        };
        self.open_budget(window, cx);
        self.show_picker(Aim::Budget(project, kind), window, cx, |window, cx| {
            Picker::new(title, choices, None, window, cx).typed(typed)
        });
    }

    /// Sets or (with `None`) removes `project`'s budget of `kind`, with Undo.
    pub(super) fn set_budget(
        &mut self,
        project: ProjectId,
        kind: BudgetKind,
        amount: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let text = match (amount, kind, self.engine.model().currency()) {
            (None, BudgetKind::Money, _) => "Removed the money budget.".to_owned(),
            (None, ..) => "Removed the hours budget.".to_owned(),
            (Some(minor), BudgetKind::Money, Some(currency)) => {
                format!("Money budget set to {}.", Money::new(minor, currency))
            }
            (Some(minutes), ..) => format!("Hours budget set to {}.", hours_text(minutes)),
        };
        let op = Op::SetBudget {
            project,
            kind,
            amount,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(text, step, cx);
        }
    }

    pub(super) fn typed_budget(
        &mut self,
        project: ProjectId,
        kind: BudgetKind,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let amount = if kind == BudgetKind::Money {
            self.engine
                .model()
                .currency()
                .and_then(|currency| parse_money(text, currency).ok())
                .map(Money::minor)
        } else {
            parse_hours(text).ok().map(i64::from)
        };
        match amount.filter(|a| *a > 0) {
            Some(amount) => self.set_budget(project, kind, Some(amount), cx),
            None => self.show_toast("That is not an amount. Type one such as 40 or 5000.", cx),
        }
    }

    fn open_rate_for(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.may_rates() {
            return self.show_toast("Only admins with finance access set rates.", cx);
        }
        let choices = {
            let model = self.engine.model();
            let mut people: Vec<_> = model
                .members()
                .filter(|m| m.status == MembershipStatus::Active)
                .map(|m| (m.name.clone(), m.user))
                .collect();
            people.sort();
            people
                .into_iter()
                .map(|(name, user)| plain(name, Value::Assignee(Some(user))))
                .collect()
        };
        self.open_budget(window, cx);
        self.show_picker(Aim::RateFor(project), window, cx, |window, cx| {
            Picker::new("Add a rate for", choices, None, window, cx)
        });
    }

    /// The amount picker for `user`'s rate, once they are chosen.
    pub(super) fn open_rate(
        &mut self,
        project: ProjectId,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = {
            let model = self.engine.model();
            let name = model
                .member(user)
                .map_or_else(String::new, |m| m.name.clone());
            let code = model.currency().map_or_else(String::new, |c| c.to_string());
            format!("Rate for {name} ({code} an hour)")
        };
        let offer = offers(self.engine.model().currency()).1;
        self.show_picker(Aim::Rate(project, user), window, cx, |window, cx| {
            Picker::new(title, Vec::new(), None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(offer),
                hint: "Type a cost an hour such as 75, then from and a date, then here for this \
                       project only.",
            })
        });
    }

    pub(super) fn typed_rate(
        &mut self,
        project: ProjectId,
        user: UserId,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let (input, name) = {
            let model = self.engine.model();
            let input = model
                .currency()
                .and_then(|currency| parse_rate(text, currency, today()).ok());
            let name = model
                .member(user)
                .map_or_else(String::new, |m| m.name.clone());
            (input, name)
        };
        let Some(input) = input else {
            return self.show_toast(
                "That is not a rate. Type one such as 75 or 75 from 2026-01-01.",
                cx,
            );
        };
        let op = Op::SetRate {
            id: RateId::from_uuid(Uuid::now_v7()),
            user,
            project: input.here.then_some(project),
            cost_minor: input.per_hour.minor(),
            bill_minor: None,
            from: input.from,
        };
        let text = format!(
            "{name} costs {} an hour from {}.",
            input.per_hour,
            date_text(input.from, today())
        );
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(text, step, cx);
        }
    }

    /// The rate `id` and whose it is.
    fn rate(&self, id: RateId) -> Option<(RateRow, String)> {
        let model = self.engine.model();
        let rate = model.rates().into_iter().find(|r| r.id == id)?.clone();
        let name = model.member(rate.user)?.name.clone();
        Some((rate, name))
    }

    /// Enter or a click on a rate: a new amount for it.
    fn change_rate(&mut self, id: RateId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_rates() {
            return self.show_toast("Only admins with finance access set rates.", cx);
        }
        let Some((rate, name)) = self.rate(id) else {
            return;
        };
        let title = format!("Change the rate for {name} ({} an hour)", rate.currency);
        self.show_picker(Aim::ChangeRate(id), window, cx, |window, cx| {
            Picker::new(title, Vec::new(), None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(move |query: &str| {
                    changed_rate(&rate, query).map(|input| rate_offer(&input))
                }),
                hint: "Type the new cost an hour such as 80, then from and a date to move its start.",
            })
        });
    }

    /// The new amount typed for rate `id`: it takes the old one's place, or for "here" on a rate
    /// for every project stands beside it.
    pub(super) fn typed_rate_change(&mut self, id: RateId, text: &str, cx: &mut Context<Self>) {
        let Some((rate, name)) = self.rate(id) else {
            return self.show_toast("That rate was removed.", cx);
        };
        let Some(input) = changed_rate(&rate, text) else {
            return self.show_toast(
                "That is not a rate. Type one such as 80 or 80 from 2026-01-01.",
                cx,
            );
        };
        let project = rate.project.or(self.selected.filter(|_| input.here));
        let cost = input.per_hour.minor();
        if (cost, input.from, project) == (rate.cost_minor, rate.from, rate.project) {
            return;
        }
        let from = date_text(input.from, today());
        let taken =
            self.engine.model().rates().into_iter().any(|r| {
                r.id != id && (r.user, r.project, r.from) == (rate.user, project, input.from)
            });
        if taken {
            let text = format!("{name} already has a rate from {from}. Change that one.");
            return self.show_toast(text, cx);
        }
        let new = RateId::from_uuid(Uuid::now_v7());
        let mut ops = vec![Op::SetRate {
            id: new,
            user: rate.user,
            project,
            cost_minor: cost,
            bill_minor: rate.bill_minor,
            from: input.from,
        }];
        // A cost for this project only leaves the one for every project in place.
        if project == rate.project {
            ops.insert(0, Op::ArchiveRate { id, archived: true });
            // The new row takes the old one's place, focus included.
            if let Some(budget) = &mut self.budget
                && let Some(focus) = budget.rows.remove(&id)
            {
                budget.rows.insert(new, focus);
            }
        }
        let text = format!("{name} now costs {} an hour from {from}.", input.per_hour);
        if let Some(step) = self.edit(ops, cx) {
            self.show_undo(text, step, cx);
        }
    }

    fn focused_rate(&self, window: &Window) -> Option<RateId> {
        self.budget
            .as_ref()?
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(id, _)| *id)
    }

    /// J/K and the arrows between rates.
    pub(super) fn step_rate(&mut self, rows: isize, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<RateId> = self.budget_shown().map_or_else(Vec::new, |shown| {
            shown.rates.into_iter().map(|(id, _)| id).collect()
        });
        let at = self
            .focused_rate(window)
            .and_then(|id| ids.iter().position(|r| *r == id));
        let next = match at {
            Some(at) => at
                .saturating_add_signed(rows)
                .min(ids.len().saturating_sub(1)),
            None => 0,
        };
        if let (Some(id), Some(budget)) = (ids.get(next), &mut self.budget) {
            budget
                .rows
                .entry(*id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .focus(window, cx);
        }
    }

    fn remove_rate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.focused_rate(window) else {
            return;
        };
        if !self.may_rates() {
            return self.show_toast("Only admins with finance access remove rates.", cx);
        }
        let name = self.rate(id).map_or_else(String::new, |(_, name)| name);
        let op = Op::ArchiveRate { id, archived: true };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Removed a rate for {name}."), step, cx);
        }
        if let Some(budget) = &self.budget {
            budget.focus.focus(window, cx);
        }
    }

    /// Whether this user may log expenses and set billing: as for budgets.
    fn may_spend(&self, project: ProjectId) -> bool {
        self.may_budget(project)
    }

    fn open_expense(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.may_spend(project) {
            return self.show_toast(
                "Only admins and project leads with finance access log expenses.",
                cx,
            );
        }
        let currency = self.engine.model().currency();
        let code = currency.map_or_else(String::new, |c| c.to_string());
        self.open_budget(window, cx);
        self.show_picker(Aim::Expense(project), window, cx, |window, cx| {
            Picker::new(
                format!("New expense ({code})"),
                Vec::new(),
                None,
                window,
                cx,
            )
            .typed(Typed {
                offer: std::rc::Rc::new(move |query: &str| {
                    let input = parse_expense(query, currency?).ok()?;
                    Some(format!("Log {} for {}", input.amount, input.category))
                }),
                hint: "Type an amount, a category and a note: 125.50 Software Adobe licence.",
            })
        });
    }

    /// Logs a typed expense, with Undo.
    pub(super) fn typed_expense(&mut self, project: ProjectId, text: &str, cx: &mut Context<Self>) {
        let Some(currency) = self.engine.model().currency() else {
            return;
        };
        let Ok(input) = parse_expense(text, currency) else {
            return self.show_toast(
                "That is not an expense. Type 125.50 Software Adobe licence.",
                cx,
            );
        };
        let op = Op::AddExpense {
            id: ExpenseId::from_uuid(Uuid::now_v7()),
            project,
            day: today(),
            amount_minor: input.amount.minor(),
            category: input.category.clone(),
            note: input.note.clone(),
            billable: false,
        };
        let text = format!("Logged {} for {}.", input.amount, input.category);
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(text, step, cx);
        }
    }

    fn focused_expense(&self, window: &Window) -> Option<ExpenseId> {
        self.budget
            .as_ref()?
            .expenses
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(id, _)| *id)
    }

    fn remove_expense(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.focused_expense(window) else {
            return;
        };
        let Some(expense) = self.engine.model().expense(id).cloned() else {
            return;
        };
        if !self.may_spend(expense.project) {
            return self.show_toast(
                "Only admins and project leads with finance access remove expenses.",
                cx,
            );
        }
        let op = Op::UpdateExpense {
            id,
            amount_minor: None,
            category: None,
            note: None,
            billable: None,
            archived: Some(true),
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo("Removed an expense.", step, cx);
        }
        if let Some(budget) = &self.budget {
            budget.focus.focus(window, cx);
        }
    }

    fn toggle_billable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.focused_expense(window) else {
            return;
        };
        let Some(expense) = self.engine.model().expense(id).cloned() else {
            return;
        };
        if !self.may_spend(expense.project) {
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

    fn open_billing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.may_spend(project) {
            return self.show_toast(
                "Only admins and project leads with finance access set billing.",
                cx,
            );
        }
        let current = self
            .engine
            .model()
            .billing(project)
            .map_or(Billing::NonBillable, |b| b.billing);
        let choices = vec![
            plain("Not billed", Value::Billing(Billing::NonBillable)),
            plain("Time & materials", Value::Billing(Billing::TimeMaterials)),
            plain("Fixed fee", Value::Billing(Billing::FixedFee)),
        ];
        self.open_budget(window, cx);
        self.show_picker(Aim::Billing(project), window, cx, |window, cx| {
            Picker::new(
                "How the project bills",
                choices,
                Some(Value::Billing(current)),
                window,
                cx,
            )
        });
    }

    /// Picking a billing type: a fixed fee asks for its amount first.
    pub(super) fn billing_chosen(
        &mut self,
        project: ProjectId,
        billing: Billing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if billing != Billing::FixedFee {
            return self.set_billing(project, billing, None, cx);
        }
        let currency = self.engine.model().currency();
        let code = currency.map_or_else(String::new, |c| c.to_string());
        let offer = fee_offer(currency);
        self.show_picker(Aim::Fee(project), window, cx, |window, cx| {
            Picker::new(
                format!("The fixed fee ({code})"),
                Vec::new(),
                None,
                window,
                cx,
            )
            .typed(Typed {
                offer: std::rc::Rc::new(offer),
                hint: "Type the fee, such as 12000 or 12,000.50.",
            })
        });
    }

    /// Sets the fee typed for a fixed-fee project.
    pub(super) fn typed_fee(&mut self, project: ProjectId, text: &str, cx: &mut Context<Self>) {
        let Some(currency) = self.engine.model().currency() else {
            return;
        };
        match parse_money(text, currency) {
            Ok(fee) => self.set_billing(project, Billing::FixedFee, Some(fee.minor()), cx),
            Err(_) => self.show_toast("That is not an amount. Type one such as 12000.", cx),
        }
    }

    fn set_billing(
        &mut self,
        project: ProjectId,
        billing: Billing,
        fee_minor: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let name = match billing {
            Billing::NonBillable => "Not billed".to_owned(),
            Billing::TimeMaterials => "Time & materials".to_owned(),
            Billing::FixedFee => match (fee_minor, self.engine.model().currency()) {
                (Some(fee), Some(currency)) => {
                    format!("Fixed fee of {}", Money::new(fee, currency))
                }
                _ => "Fixed fee".to_owned(),
            },
            Billing::Unknown => return,
        };
        let op = Op::SetBilling {
            project,
            billing,
            fee_minor,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Billing is now {name}."), step, cx);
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

    fn open_currency(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn typed_currency(&mut self, text: &str, cx: &mut Context<Self>) {
        let code = text.trim().to_ascii_uppercase();
        if code.parse::<Currency>().is_err() {
            return self.show_toast("Type a three-letter currency code such as EUR.", cx);
        }
        if self.engine.model().currency_in_use() {
            return self.show_toast(
                "The currency changes only while no rate or money budget uses it. Remove those \
                 first.",
                cx,
            );
        }
        let toast = format!("Amounts are now in {code}.");
        if self.send(vec![Op::SetCurrency { code }], cx) {
            self.show_toast(toast, cx);
        }
    }

    /// The hours card and, for finance members, the money card with the unrated time.
    fn cards(&self, project: ProjectId) -> (Card, Option<(Card, Option<String>)>) {
        let model = self.engine.model();
        let logged = i64::try_from(model.logged_minutes(project)).unwrap_or(i64::MAX);
        let mut hours = card_of(
            "Hours",
            logged,
            model
                .budget(project, BudgetKind::Hours)
                .map(|b| (b.amount, b.thresholds.as_slice())),
            &hours_text,
        );
        if !model.budgets() {
            // There may be one that this member may not see.
            "Everyone's time.".clone_into(&mut hours.line);
        }
        let money = model
            .currency()
            .filter(|_| model.finance())
            .map(|currency| {
                let cost = model.project_cost(project);
                let unrated = cost
                    .filter(|c| c.unrated_minutes > 0)
                    .map(|c| format!("{} without a rate", duration_text(c.unrated_minutes)));
                let burned = card_of(
                    "Money",
                    cost.map_or(0, |c| c.cost_minor),
                    model
                        .budget(project, BudgetKind::Money)
                        .map(|b| (b.amount, b.thresholds.as_slice())),
                    &|minor| Money::new(minor, currency).to_string(),
                );
                (burned, unrated)
            });
        (hours, money)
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

    /// The project header's figures: hours, and money for finance members only.
    // ponytail: two issue scans a frame with the header's progress; cache by sync version if it shows.
    pub(super) fn budget_cards(&self, project: ProjectId) -> (Card, Option<Card>) {
        let (hours, money) = self.cards(project);
        (hours, money.map(|(card, _)| card))
    }

    fn budget_shown(&self) -> Option<Screen> {
        let project = self.selected?;
        let key = self.engine.model().project(project)?.key.clone();
        let (hours, money) = self.cards(project);
        let model = self.engine.model();
        let finance = money.is_some();
        let rates = if finance {
            model
                .rates()
                .into_iter()
                .filter(|r| r.project.is_none_or(|p| p == project))
                .map(|r| (r.id, rate_label(&model, r, &key)))
                .collect()
        } else {
            Vec::new()
        };
        let currency = model.currency();
        let expenses = if finance {
            model
                .expenses(project)
                .into_iter()
                .map(|expense| (expense.id, expense_label(expense, currency)))
                .collect()
        } else {
            Vec::new()
        };
        let billing = finance.then(|| billing_text(&model, project));
        let profit = self.profit_card(project);
        Some(Screen {
            project,
            key,
            hours,
            money,
            rates,
            expenses,
            billing,
            profit,
        })
    }

    /// The open project's profit and forecast for the screen, or `None` without finance access
    /// or a priced project.
    pub(super) fn profit_card(&self, project: ProjectId) -> Option<ProfitCard> {
        let model = self.engine.model();
        let currency = model.currency().filter(|_| model.finance())?;
        let row = model.project_profit(project)?;
        let (profit, done) = self.project_profit(project, currency)?;
        let (_, progress) = self.issue_work(project);
        Some(ProfitCard {
            revenue: profit.revenue.to_string(),
            cost: profit.total_cost().to_string(),
            profit: profit.profit().to_string(),
            margin: profit
                .margin_percent()
                .map_or_else(|| "–".to_owned(), |m| format!("{m}%")),
            forecast: format!("cost {} · revenue {}", done.cost, done.revenue),
            progress: format!("at {progress}% done"),
            note: (row.unrated_minutes > 0).then(|| {
                format!(
                    "{} of billable time without a bill rate",
                    duration_text(row.unrated_minutes)
                )
            }),
        })
    }
}

/// One expense as a row: its day, category, note, billable mark and amount.
fn expense_label(expense: &protocol::ExpenseRow, currency: Option<Currency>) -> String {
    let amount = currency.map_or_else(
        || expense.amount_minor.to_string(),
        |currency| Money::new(expense.amount_minor, currency).to_string(),
    );
    let mut label = format!(
        "{} · {} · {amount}",
        date_text(expense.day, today()),
        expense.category
    );
    if !expense.note.is_empty() {
        label.push_str(" · ");
        label.push_str(&expense.note);
    }
    if expense.billable {
        label.push_str(" · billable");
    }
    label
}

/// How the project bills, as a line.
fn billing_text(model: &client::Model, project: ProjectId) -> String {
    let Some(row) = model.billing(project) else {
        return "Not billed".to_owned();
    };
    match row.billing {
        Billing::NonBillable => "Not billed".to_owned(),
        Billing::TimeMaterials => "Time & materials".to_owned(),
        Billing::FixedFee => match (row.fee_minor, row.currency.parse::<Currency>().ok()) {
            (Some(fee), Some(currency)) => format!("Fixed fee of {}", Money::new(fee, currency)),
            _ => "Fixed fee".to_owned(),
        },
        Billing::Unknown => "Billed another way".to_owned(),
    }
}

fn rate_label(model: &client::Model, rate: &RateRow, key: &str) -> String {
    let name = model
        .member(rate.user)
        .map_or("Someone", |m| m.name.as_str());
    let amount = rate.currency.parse().map_or_else(
        |_| String::new(),
        |c| Money::new(rate.cost_minor, c).to_string(),
    );
    let scope = if rate.project.is_some() {
        format!("{key} only")
    } else {
        "every project".to_owned()
    };
    format!(
        "{name}, {amount} an hour from {}, {scope}",
        date_text(rate.from, today())
    )
}

pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.budget.as_ref()?;
    let p = theme::palette(cx);
    let shown = this.budget_shown()?;
    let may_budget = this.may_budget(shown.project);
    let may_rates = this.may_rates();
    let budget = this.budget.as_mut()?;
    budget
        .rows
        .retain(|id, _| shown.rates.iter().any(|(rate, _)| rate == id));
    budget
        .expenses
        .retain(|id, _| shown.expenses.iter().any(|(expense, _)| expense == id));
    let screen_focus = budget.focus.clone();
    let expenses = expense_rows(budget, &shown.expenses, &p, cx);
    let rates = rate_rows(budget, &shown.rates, may_rates, &p, cx);
    // Every action of the screen as a button; each keeps its key, named in the tooltip.
    let mut buttons = Vec::new();
    if may_budget {
        buttons.push(ui::action_button(
            "set-hours",
            "Hours budget",
            "H",
            SetHoursBudget,
        ));
    }
    if may_budget && shown.money.is_some() {
        buttons.push(ui::action_button(
            "set-money",
            "Money budget",
            "M",
            SetMoneyBudget,
        ));
    }
    // Finance users may bill and log costs from the start, before any profit is known.
    if shown.money.is_some() {
        buttons.push(ui::action_button("set-billing", "Billing", "B", SetBilling));
        buttons.push(ui::action_button(
            "export-profit",
            "Export",
            "Shift+X",
            ExportProfit,
        ));
    }
    let mut cards = vec![card(&shown.hours, None, may_budget.then_some("H"), &p)];
    let finance = shown.money.is_some();
    if let Some((money, unrated)) = &shown.money {
        cards.push(card(
            money,
            unrated.as_deref(),
            may_budget.then_some("M"),
            &p,
        ));
    }
    Some(
        div()
            .id("budget")
            .key_context("Budget")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("Time and budget")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .bg(p.surface)
            .child(header(&shown.key, buttons, &p))
            .child(div().flex().gap_3().children(cards))
            .children(shown.profit.as_ref().map(|card| profit_card(card, &p)))
            .children(shown.billing.as_deref().map(|text| billing_row(text, &p)))
            .when(finance, |screen| screen.child(expense_list(expenses, &p)))
            .when(finance, |screen| {
                screen.child(rate_list(rates, may_rates, &p))
            })
            .into_any_element(),
    )
}

/// One focusable row per expense, keeping each row's focus handle.
fn expense_rows(
    budget: &mut Budget,
    shown: &[(ExpenseId, String)],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    shown
        .iter()
        .map(|(id, label)| {
            let focus = budget
                .expenses
                .entry(*id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            control(
                SharedString::from(format!("expense-{id}")),
                Role::ListItem,
                label.clone(),
                &focus,
                p,
            )
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .child(div().truncate().child(label.clone()))
            .child(div().flex_1())
            .child(ui::row_action_button(
                SharedString::from(format!("expense-billable-{id}")),
                "expense-billable",
                "Billable",
                &focus,
                ToggleExpenseBillable,
            ))
            .child(ui::row_action_button(
                SharedString::from(format!("expense-remove-{id}")),
                "expense-remove",
                "Remove",
                &focus,
                RemoveExpense,
            ))
            .into_any_element()
        })
        .collect()
}

/// One focusable row per rate, keeping each row's focus handle.
fn rate_rows(
    budget: &mut Budget,
    shown: &[(RateId, String)],
    may_rates: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    shown
        .iter()
        .map(|(id, label)| {
            let focus = budget
                .rows
                .entry(*id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            control(
                SharedString::from(format!("rate-{id}")),
                Role::ListItem,
                label.clone(),
                &focus,
                p,
            )
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .child(div().truncate().child(label.clone()))
            .child(div().flex_1())
            .when(may_rates, |row| {
                let id = *id;
                row.on_click(cx.listener(move |this, _, window, cx| {
                    this.change_rate(id, window, cx);
                }))
                .child(ui::row_action_button(
                    SharedString::from(format!("rate-remove-{id}")),
                    "rate-remove",
                    "Remove",
                    &focus,
                    RemoveRate,
                ))
            })
            .into_any_element()
        })
        .collect()
}

fn header(key: &str, buttons: Vec<ui::Button>, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id("budget-title")
                .role(Role::Heading)
                .aria_label("Time and budget")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Time & budget"),
        )
        .child(div().text_color(p.text_muted).child(key.to_owned()))
        .child(div().flex_1())
        .children(buttons)
}

/// Revenue, cost, profit and the forecast at completion.
fn profit_card(card: &ProfitCard, p: &theme::Palette) -> AnyElement {
    let mut label = format!(
        "Profitability: revenue {}. Cost {}. Profit {}, margin {}. Forecast at completion: {}, {}.",
        card.revenue, card.cost, card.profit, card.margin, card.forecast, card.progress
    );
    if let Some(note) = &card.note {
        label.push(' ');
        label.push_str(note);
        label.push('.');
    }
    div()
        .id("profit")
        .role(Role::Group)
        .aria_label(label)
        .p_3()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_color(p.text_muted).child("Profitability"))
        .child(
            div()
                .flex()
                .gap_6()
                .child(stat("Revenue", &card.revenue, p))
                .child(stat("Cost", &card.cost, p))
                .child(stat("Profit", &card.profit, p))
                .child(stat("Margin", &card.margin, p)),
        )
        .child(div().text_color(p.text_muted).child(format!(
            "Forecast at completion: {} · {}",
            card.forecast, card.progress
        )))
        .children(
            card.note
                .as_ref()
                .map(|note| div().text_color(p.text_muted).child(note.clone())),
        )
        .into_any_element()
}

fn stat(name: &str, value: &str, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(name.to_owned()),
        )
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .child(value.to_owned()),
        )
}

/// How the project bills.
fn billing_row(text: &str, p: &theme::Palette) -> impl IntoElement {
    div()
        .id("billing")
        .role(Role::Label)
        .aria_label(format!("Billing: {text}"))
        .flex()
        .items_center()
        .gap_2()
        .child(div().text_color(p.text_muted).child("Billing"))
        .child(div().child(text.to_owned()))
}

fn expense_list(expenses: Vec<AnyElement>, p: &theme::Palette) -> impl IntoElement {
    let empty = expenses.is_empty();
    div()
        .id("expenses")
        .role(Role::List)
        .aria_label("Expenses")
        .flex_none()
        .max_h(px(180.))
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(list_head(
            "Expenses",
            Some(ui::action_button(
                "add-expense",
                "Add expense",
                "E",
                AddExpense,
            )),
            None,
            p,
        ))
        .children(expenses)
        .when(empty, |list| {
            list.child(
                div()
                    .id("expenses-empty")
                    .role(Role::Label)
                    .aria_label("No expenses yet.")
                    .px_2()
                    .text_color(p.text_muted)
                    .child("No expenses yet."),
            )
        })
}

fn rate_list(rates: Vec<AnyElement>, may_rates: bool, p: &theme::Palette) -> impl IntoElement {
    let empty = rates.is_empty();
    div()
        .id("rates")
        .role(Role::List)
        .aria_label("Rates")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(list_head(
            "Rates",
            may_rates.then(|| ui::action_button("add-rate", "Add rate", "R", AddRate)),
            may_rates.then(|| {
                ui::action_button("change-currency", "Currency", "Shift+C", ChangeCurrency)
            }),
            p,
        ))
        .children(rates)
        .when(empty, |list| {
            let text = if may_rates {
                "No rates yet. Add what each person costs an hour."
            } else {
                "No rates yet. Admins with finance access add them."
            };
            list.child(
                div()
                    .id("rates-empty")
                    .role(Role::Label)
                    .aria_label(text)
                    .px_2()
                    .text_color(p.text_muted)
                    .child(text),
            )
        })
}

/// One budget: what is used so far, the budget line and its bar, coloured by the threshold met.
fn card(
    burned: &Card,
    note: Option<&str>,
    key: Option<&'static str>,
    p: &theme::Palette,
) -> AnyElement {
    let colour = match burned.crossed {
        Some(t) if t >= 100 => p.danger,
        Some(t) if t >= 80 => p.status(domain::StatusCategory::InProgress),
        _ => p.accent,
    };
    let fill = f32::from(u16::try_from(burned.percent.min(100)).unwrap_or(100)) / 100.;
    let line = match (burned.set, key) {
        (false, Some(_)) => format!("{} Set one above.", burned.line),
        _ => burned.line.clone(),
    };
    let used = format!("{} so far", burned.used);
    let mut label = format!("{}: {used}. {line}", burned.name);
    if let Some(note) = note {
        label = format!("{label} {note}.");
    }
    div()
        .id(SharedString::from(format!("budget-{}", burned.name)))
        .role(Role::Group)
        .aria_label(label)
        .flex_1()
        .min_w_0()
        .p_3()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_color(p.text_muted).child(burned.name))
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .child(used),
        )
        .children(note.map(|note| div().text_color(p.text_muted).child(note.to_owned())))
        .child(
            div()
                .h(px(6.))
                .rounded(px(3.))
                .bg(p.raised)
                .child(div().h_full().w(relative(fill)).rounded(px(3.)).bg(colour)),
        )
        .child(div().text_color(p.text_muted).child(line))
        .into_any_element()
}

/// A list's name, with its Add button on the right when there is one.
fn list_head(
    name: &'static str,
    add: Option<ui::Button>,
    more: Option<ui::Button>,
    p: &theme::Palette,
) -> impl IntoElement {
    div()
        .pb_1()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().text_color(p.text_muted).child(name))
        .children(more)
        .children(add)
}
