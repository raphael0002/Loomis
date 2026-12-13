//! Time & budget (Ctrl+Shift+B) for the open project: hours logged against an hours budget for
//! everyone in it; cost, a money budget and rates for finance members only. H and M set the
//! budgets, R adds a rate, Shift+Delete removes the focused one, Shift+C changes the currency.
//! Who may do what comes from `domain`; costs are worked out by the server.
use std::collections::HashMap;

use domain::{
    Action, Currency, MembershipStatus, Money, ProjectId, RateId, Target, UserId, Visibility, burn,
    can, duration_text, parse_hours, parse_money, parse_rate,
};
use gpui_kit::{
    AnyElement, FocusHandle, FontWeight, Role, SharedString, Window, div, prelude::*, px, relative,
};
use protocol::{BudgetKind, Op, RateRow};
use uuid::Uuid;

use super::{
    AddRate, ChangeCurrency, OpenBudget, RemoveRate, SetHoursBudget, SetMoneyBudget, Workspace,
    panel::Aim,
    picker::{Picker, Typed, Value},
    planning::{date_text, plain, today},
    sidebar::control,
};
use crate::theme;

pub(super) struct Budget {
    /// The screen itself, focused while no row can be, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<RateId, FocusHandle>,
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

/// Everything the screen reads from the model, taken in one go.
struct Screen {
    project: ProjectId,
    key: String,
    hours: Card,
    /// Finance members only: the money budget and the time no rate covers.
    money: Option<(Card, Option<String>)>,
    rates: Vec<(RateId, String)>,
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

fn offer_rate<const E: u32>(query: &str) -> Option<String> {
    let rate = parse_rate(query, sample::<E>()?, today()).ok()?;
    let scope = if rate.here {
        "this project only"
    } else {
        "every project"
    };
    let from = date_text(rate.from, today());
    let amount = amount_text(rate.per_hour);
    Some(format!("{amount} an hour from {from}, {scope}"))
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
        self.close_inbox(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        if self.budget.is_none() {
            self.close_picker(window, cx);
            self.budget = Some(Budget {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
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
        let name = {
            let model = self.engine.model();
            model
                .rates()
                .into_iter()
                .find(|r| r.id == id)
                .and_then(|r| model.member(r.user).map(|m| m.name.clone()))
                .unwrap_or_default()
        };
        let op = Op::ArchiveRate { id, archived: true };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Removed a rate for {name}."), step, cx);
        }
        if let Some(budget) = &self.budget {
            budget.focus.focus(window, cx);
        }
    }

    fn open_currency(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_rates() {
            return self.show_toast("Only admins with finance access change the currency.", cx);
        }
        self.open_budget(window, cx);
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
        if self.edit(vec![Op::SetCurrency { code }], cx).is_some() {
            self.show_toast(toast, cx);
        }
    }

    /// The hours card and, for finance members, the money card with the unrated time.
    fn cards(&self, project: ProjectId) -> (Card, Option<(Card, Option<String>)>) {
        let model = self.engine.model();
        let logged = i64::try_from(model.logged_minutes(project)).unwrap_or(i64::MAX);
        let hours = card_of(
            "Hours",
            logged,
            model
                .budget(project, BudgetKind::Hours)
                .map(|b| (b.amount, b.thresholds.as_slice())),
            &hours_text,
        );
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
        let rates = if money.is_some() {
            model
                .rates()
                .into_iter()
                .filter(|r| r.project.is_none_or(|p| p == project))
                .map(|r| (r.id, rate_label(&model, r, &key)))
                .collect()
        } else {
            Vec::new()
        };
        Some(Screen {
            project,
            key,
            hours,
            money,
            rates,
        })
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
    let screen_focus = budget.focus.clone();
    let rates: Vec<AnyElement> = shown
        .rates
        .into_iter()
        .map(|(id, label)| {
            let focus = budget
                .rows
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            control(
                SharedString::from(format!("rate-{id}")),
                Role::ListItem,
                label.clone(),
                &focus,
                &p,
            )
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .child(div().truncate().child(label))
            .into_any_element()
        })
        .collect();
    let mut keys = Vec::new();
    if may_budget {
        keys.push("H hours budget");
    }
    if may_budget && shown.money.is_some() {
        keys.push("M money budget");
    }
    if may_rates {
        keys.extend(["R add a rate", "Shift+Delete remove", "Shift+C currency"]);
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
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(header(&shown.key, &keys.join(" · "), &p))
            .child(div().flex().gap_3().children(cards))
            .when(finance, |screen| {
                screen.child(rate_list(rates, may_rates, &p))
            })
            .into_any_element(),
    )
}

fn header(key: &str, keys: &str, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_baseline()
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
        .child(
            div()
                .text_color(p.text_faint)
                .text_size(px(12.))
                .child(keys.to_owned()),
        )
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
        .child(div().text_color(p.text_muted).pb_1().child("Rates"))
        .children(rates)
        .when(empty, |list| {
            let text = if may_rates {
                "No rates yet. Press R to add what someone costs an hour."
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
        (false, Some(key)) => format!("{} Press {key} to set one.", burned.line),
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
