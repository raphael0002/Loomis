//! What an hour of someone costs and is billed at, from which day and where, over the rates they
//! had so far.
use std::cmp::Reverse;

use domain::{
    Currency, Day, MembershipStatus, Money, ProjectId, RateId, UserId, default_rate,
    parse_bill_rate, parse_cost_rate, parse_day, project_rate, rate_margin,
};
use gpui_kit::{
    AnyElement, App, Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
};
use protocol::{Op, RateRow};
use uuid::Uuid;

use super::{
    super::super::{
        Workspace,
        confirm::{self, Question},
        menu::{Mark, Text},
        planning::{date_text, today},
    },
    Choice, Form, Frame, Kind, Name, Pop, RATE_GONE, RATES_WHY, Wrong, choice, field, frame, hint,
    kit, label, pair, remove_button, typed_amount, unit,
};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens::PageColors},
};

pub(super) struct Rate {
    /// Whose it is; `None` until someone is chosen.
    user: Option<UserId>,
    /// The form asks who, too.
    asks: bool,
    /// One project, or every one.
    project: Option<ProjectId>,
    /// The rate just removed in words, and the step that brings it back. A toast would be under
    /// the form.
    removed: Option<(String, u64)>,
}

/// The live rates as `domain` reads them.
pub(in crate::views) fn rates_of(model: &client::Model) -> Vec<domain::Rate> {
    let rates = model.rates().into_iter();
    rates
        .map(|rate| domain::Rate {
            user: rate.user,
            project: rate.project,
            per_hour: rate.cost_minor,
            bill: rate.bill_minor,
            from: rate.from,
        })
        .collect()
}

/// The people who can have a rate, by name.
fn people(model: &client::Model) -> Vec<(UserId, String)> {
    let mut people: Vec<_> = model
        .members()
        .filter(|member| member.status == MembershipStatus::Active)
        .map(|member| (member.user, member.name.clone()))
        .collect();
    people.sort_by_cached_key(|(_, name)| name.to_lowercase());
    people
}

impl Workspace {
    /// A rate for `user`, or for someone the form asks for, on `project` or on every project.
    pub(in crate::views) fn open_rate_form(
        &mut self,
        user: Option<UserId>,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_rates() {
            return self.show_toast("Only admins with finance access set rates.", cx);
        }
        let kind = Kind::Rate(Rate {
            user,
            asks: user.is_none(),
            project,
            removed: None,
        });
        let names = [Name::Cost, Name::Bill, Name::From];
        let form = Form::new(kind, &names, window, cx);
        self.show_form(form, Name::Cost, window, cx);
        self.fill_rate(window, cx);
    }

    /// The form for the rate `id`, with that rate in its fields.
    pub(in crate::views) fn open_rate(
        &mut self,
        id: RateId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = {
            let model = self.engine.model();
            model
                .rates()
                .into_iter()
                .find(|rate| rate.id == id)
                .cloned()
        };
        if let Some(row) = row {
            self.open_rate_form(Some(row.user), row.project, window, cx);
            self.load_rate(&row, window, cx);
        }
    }

    fn rate_form(&mut self) -> Option<&mut Rate> {
        match &mut self.form.as_mut()?.kind {
            Kind::Rate(rate) => Some(rate),
            Kind::Budget(_) | Kind::Expense(_) => None,
        }
    }

    /// Starts from what counts today for the person and the place chosen, as of today.
    fn fill_rate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((user, project)) = self.rate_form().map(|rate| (rate.user, rate.project)) else {
            return;
        };
        let (cost, bill) = {
            let model = self.engine.model();
            let rates = rates_of(&model);
            let rate = user.and_then(|user| match project {
                Some(project) => project_rate(project, user, today(), &rates),
                None => default_rate(user, today(), &rates),
            });
            let text = |minor: Option<i64>| {
                let money = minor.zip(model.currency());
                money.map_or_else(String::new, |(minor, currency)| {
                    typed_amount(Money::new(minor, currency))
                })
            };
            (
                text(rate.map(|rate| rate.per_hour)),
                text(rate.and_then(|rate| rate.bill)),
            )
        };
        if let Some(form) = &mut self.form {
            form.fill(Name::Cost, cost, window, cx);
            form.fill(Name::Bill, bill, window, cx);
            form.fill(Name::From, today().to_string(), window, cx);
        }
    }

    /// Another person or place: the amounts follow, unless some were typed.
    fn rate_choice_made(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.form.as_ref().is_some_and(|form| form.typed_in(cx));
        if !typed {
            self.fill_rate(window, cx);
        }
        if let Some(rate) = self.rate_form() {
            // That was about another person or place.
            rate.removed = None;
        }
        if let Some(form) = &mut self.form {
            form.changed = true;
            form.focus(Name::Cost, window, cx);
        }
    }

    /// Puts an earlier rate in the fields, to change it.
    fn load_rate(&mut self, row: &RateRow, window: &mut Window, cx: &mut Context<Self>) {
        let currency = self.engine.model().currency();
        let (Some(currency), Some(form)) = (currency, &mut self.form) else {
            return;
        };
        let text = |minor| typed_amount(Money::new(minor, currency));
        if let Kind::Rate(rate) = &mut form.kind {
            rate.project = row.project;
        }
        form.fill(Name::Cost, text(row.cost_minor), window, cx);
        let bill = row.bill_minor.map_or_else(String::new, text);
        form.fill(Name::Bill, bill, window, cx);
        form.fill(Name::From, row.from.to_string(), window, cx);
        form.focus(Name::Cost, window, cx);
        cx.notify();
    }

    fn remove_form_rate(id: RateId, said: String, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: "Remove this rate?".to_owned(),
            text: RATE_GONE.to_owned(),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if !this.may_rates() {
                return this.show_toast(RATES_WHY, cx);
            }
            let op = Op::ArchiveRate { id, archived: true };
            let Some(step) = this.edit(vec![op], cx) else {
                return;
            };
            if let Some(rate) = this.rate_form() {
                rate.removed = Some((said, step));
            }
            if let Some(form) = &this.form {
                // The button that was pressed is gone.
                form.focus(Name::Cost, window, cx);
            }
            cx.notify();
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Sends the rate: one that starts on a day with one already takes its place, any other day
    /// adds one. True when the form is done.
    pub(super) fn save_rate(&mut self, cx: &mut Context<Self>) -> Result<bool, Wrong> {
        let Some(form) = &self.form else {
            return Ok(true);
        };
        let Kind::Rate(rate) = &form.kind else {
            return Ok(true);
        };
        let (user, project) = (rate.user, rate.project);
        let text = |name| form.text(name, cx);
        let (cost, bill, from) = (text(Name::Cost), text(Name::Bill), text(Name::From));
        let Some(currency) = self.engine.model().currency() else {
            return Ok(false);
        };
        let cost = parse_cost_rate(&cost, currency);
        let bill = parse_bill_rate(&bill, currency);
        let from = parse_day(&from, today()).and_then(Day::checked);
        let (Ok(cost), Ok(bill), Ok(from)) = (&cost, &bill, &from) else {
            let checks = [
                (
                    cost.is_err(),
                    Name::Cost,
                    "Type what an hour costs, like 60 or 75.50.",
                ),
                (
                    bill.is_err(),
                    Name::Bill,
                    "Type an amount over 0, or leave it empty.",
                ),
                (
                    from.is_err(),
                    Name::From,
                    "Type a day like 2026-12-31, or today.",
                ),
            ];
            let wrong = checks.into_iter().filter(|(wrong, ..)| *wrong);
            return Err(wrong.map(|(_, name, why)| (name, why)).collect());
        };
        let (cost, bill, from) = (*cost, *bill, *from);
        let Some(user) = user else {
            self.show_toast("Choose whose rate it is first.", cx);
            return Ok(false);
        };
        let (same, name) = {
            let model = self.engine.model();
            let mut rates = model.rates().into_iter();
            let same = rates.find(|r| (r.user, r.project, r.from) == (user, project, from));
            let name = model.member(user).map(|member| member.name.clone());
            (
                same.map(|r| (r.id, (r.cost_minor, r.bill_minor))),
                name.unwrap_or_default(),
            )
        };
        let amounts = (cost.minor(), bill.map(Money::minor));
        if same.is_some_and(|(_, was)| was == amounts) {
            return Ok(true);
        }
        let mut ops: Vec<Op> = Vec::new();
        ops.extend(same.map(|(id, _)| Op::ArchiveRate { id, archived: true }));
        ops.push(Op::SetRate {
            id: RateId::from_uuid(Uuid::now_v7()),
            user,
            project,
            cost_minor: amounts.0,
            bill_minor: amounts.1,
            from,
        });
        let Some(step) = self.edit(ops, cx) else {
            return Ok(false);
        };
        let billed = bill.map_or_else(String::new, |bill| format!(", billed at {}", bill.exact()));
        let from = date_text(from, today());
        let said = format!(
            "{name} costs {} an hour{billed}, from {from}.",
            cost.exact()
        );
        self.show_undo(said, step, cx);
        Ok(true)
    }
}

/// What is left of a billed hour as it is typed, or what is missing to say it.
fn margin(form: &Form, currency: Option<Currency>, page: &PageColors, cx: &App) -> Div {
    let amounts = currency.and_then(|currency| {
        let cost = parse_cost_rate(&form.text(Name::Cost, cx), currency).ok()?;
        let bill = parse_bill_rate(&form.text(Name::Bill, cx), currency).ok()??;
        // Both are at most `RATE_MAX_MINOR`.
        let left = bill.minor() - cost.minor();
        Some((rate_margin(cost.minor(), bill.minor())?, left, currency))
    });
    let (figure, text, ink, fill) = match amounts {
        Some((margin, left, currency)) if left < 0 => (
            format!("{margin}%"),
            format!(
                "Every billed hour loses {}.",
                Money::new(-left, currency).exact()
            ),
            page.bad_fg,
            page.bad_bg,
        ),
        Some((margin, left, currency)) => (
            format!("{margin}%"),
            format!(
                "Every billed hour leaves {}.",
                Money::new(left, currency).exact()
            ),
            page.ok_fg,
            page.ok_bg,
        ),
        None => (
            "–".to_owned(),
            "Add what an hour is billed at to see it.".to_owned(),
            page.tx3,
            page.hov,
        ),
    };
    let said = format!("Margin {figure}. {text}");
    div().child(
        div()
            .id("form-margin")
            .debug_selector(|| "form-margin".to_owned())
            .role(Role::Status)
            .aria_label(said)
            .px(px(12.))
            .py(px(9.))
            .rounded(px(10.))
            .bg(fill)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .text_size(px(13.))
            .text_color(ink)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Margin {figure}")),
            )
            .child(text),
    )
}

/// What saving does with the day typed: a rate starting then is replaced, any other day adds one.
fn effect(this: &Workspace, form: &Form, rate: &Rate, cx: &App) -> Option<SharedString> {
    let from = parse_day(&form.text(Name::From, cx), today()).ok()?;
    let user = rate.user?;
    let model = this.engine.model();
    let mine: Vec<Day> = model
        .rates()
        .into_iter()
        .filter(|r| r.user == user && r.project == rate.project)
        .map(|r| r.from)
        .collect();
    let said = date_text(from, today());
    let text = if mine.contains(&from) {
        format!("Replaces the rate that starts {said}.")
    } else if mine.iter().any(|day| *day < from) {
        format!("Time before {said} keeps the rate it had.")
    } else {
        format!("Counts for time from {said} on.")
    };
    Some(text.into())
}

/// One of the rates so far, with its Edit and Remove.
fn earlier(
    at: usize,
    row: RateRow,
    place: &str,
    exact: &dyn Fn(i64) -> String,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let from = date_text(row.from, today());
    let billed = row.bill_minor.map_or_else(
        || "not billed".to_owned(),
        |bill| format!("billed at {}", exact(bill)),
    );
    let amounts = format!("{} an hour, {billed}", exact(row.cost_minor));
    let removed = format!("{} an hour from {from}", exact(row.cost_minor));
    let (id, name) = (row.id, format!("{amounts}, {place}, from {from}"));
    let change = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.load_rate(&row, window, cx);
    };
    let remove = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        Workspace::remove_form_rate(id, removed.clone(), window, cx);
    };
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(div().text_size(px(13.)).child(amounts))
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(format!("{place}, from {from}")),
        );
    let edit = format!("form-rate-edit-{at}");
    let edit = kit::button(edit, format!("Edit {name}"), page, change, cx)
        .h(px(30.))
        .rounded(px(8.))
        .child("Edit");
    let bin = format!("form-rate-remove-{at}");
    let bin = remove_button(bin, format!("Remove {name}"), page, remove, cx)
        .size(px(30.))
        .px_0()
        .rounded(px(8.))
        .child(ui::icon(Icon::Bin, 15., page.bad_fg));
    div()
        .id(("form-rate", at))
        .role(Role::ListItem)
        .aria_label(name)
        .min_h(px(50.))
        .pl(px(12.))
        .pr(px(8.))
        .py(px(6.))
        .when(at > 0, |line| line.border_t_1().border_color(page.b1))
        .flex()
        .items_center()
        .gap(px(4.))
        .child(text)
        .child(edit)
        .child(bin)
}

/// What was just removed, with its Undo.
fn removed(said: &str, step: u64, page: &PageColors, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let said = format!("Removed {said}.");
    let undo = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.take_back(step, cx);
        if let Some(rate) = this.rate_form() {
            rate.removed = None;
        }
        if let Some(form) = &this.form {
            form.focus(Name::Cost, window, cx);
        }
        cx.notify();
    };
    div()
        .id("form-removed")
        .role(Role::Status)
        .aria_label(said.clone())
        .flex()
        .items_center()
        .gap(px(10.))
        .child(hint(said, page.tx3).flex_1().min_w_0())
        .child(
            kit::button("form-removed-undo", "Undo", page, undo, cx)
                .h(px(30.))
                .rounded(px(8.))
                .child("Undo"),
        )
}

/// Their rates so far, newest first, each to change or remove.
fn history(
    this: &Workspace,
    rate: &Rate,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let user = rate.user?;
    let (rows, currency) = {
        let model = this.engine.model();
        let mut rows: Vec<(RateRow, String)> = model
            .rates()
            .into_iter()
            .filter(|row| row.user == user)
            .map(|row| {
                let project = row.project.and_then(|id| model.project(id));
                let place = project.map_or_else(
                    || "Every project".to_owned(),
                    |project| format!("{} only", project.name),
                );
                (row.clone(), place)
            })
            .collect();
        rows.sort_by_key(|(row, _)| (row.project, Reverse(row.from)));
        (rows, model.currency())
    };
    if rows.is_empty() && rate.removed.is_none() {
        return None;
    }
    let exact =
        |minor| currency.map_or_else(String::new, |currency| Money::new(minor, currency).exact());
    let mut list = Vec::with_capacity(rows.len());
    for (at, (row, place)) in rows.into_iter().enumerate() {
        list.push(earlier(at, row, &place, &exact, page, cx));
    }
    let gone = rate.removed.as_ref();
    let gone = gone.map(|(said, step)| removed(said, *step, page, cx));
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(label("Rates so far"))
            .when(!list.is_empty(), |part| {
                part.child(
                    div()
                        .id("form-rates")
                        .role(Role::List)
                        .aria_label("Rates so far")
                        .rounded(px(12.))
                        .border_1()
                        .border_color(page.b1)
                        .children(list),
                )
            })
            .children(gone),
    )
}

pub(super) fn render(
    this: &Workspace,
    (form, rate): (&Form, &Rate),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (people_now, currency) = {
        let model = this.engine.model();
        (people(&model), model.currency())
    };
    let name = people_now
        .iter()
        .find(|(user, _)| Some(*user) == rate.user)
        .map(|(_, name)| name.clone());
    let who = rate.asks.then(|| {
        let items = people_now
            .iter()
            .map(|(user, name)| {
                let text = Text {
                    name: name.clone(),
                    ..Text::default()
                };
                (text, rate.user == Some(*user))
            })
            .collect();
        let who = Choice {
            pop: Pop::Person,
            id: "form-person",
            title: "Person",
            value: name.clone().unwrap_or_else(|| "Choose a person".to_owned()),
            items,
        };
        let pick = |this: &mut Workspace, at: usize, window: &mut Window, cx: &mut Context<_>| {
            let user = people(&this.engine.model()).get(at).map(|(user, _)| *user);
            if let Some(rate) = this.rate_form() {
                rate.user = user;
            }
            this.rate_choice_made(window, cx);
        };
        choice(form, who, pick, page, window, cx)
    });
    let projects = this.form_projects();
    let every = Text {
        name: "Every project".to_owned(),
        ..Text::default()
    };
    let rows = projects.iter().map(|(id, name, colour)| {
        let text = Text {
            name: name.clone(),
            mark: Mark::Dot(theme::hex(colour, page.mu)),
            ..Text::default()
        };
        (text, rate.project == Some(*id))
    });
    let place = projects.iter().find(|(id, ..)| Some(*id) == rate.project);
    let scope = Choice {
        pop: Pop::Scope,
        id: "form-scope",
        title: "Applies to",
        value: place.map_or_else(|| "Every project".to_owned(), |(_, name, _)| name.clone()),
        items: std::iter::once((every, rate.project.is_none()))
            .chain(rows)
            .collect(),
    };
    let pick = |this: &mut Workspace, at: usize, window: &mut Window, cx: &mut Context<_>| {
        let project = at
            .checked_sub(1)
            .and_then(|at| this.form_projects().get(at).map(|(id, ..)| *id));
        if let Some(rate) = this.rate_form() {
            rate.project = project;
        }
        this.rate_choice_made(window, cx);
    };
    let scope = choice(form, scope, pick, page, window, cx);
    let amounts = pair([
        field(form, Name::Cost, unit(currency), None, page, window, cx),
        field(form, Name::Bill, unit(currency), None, page, window, cx),
    ]);
    let when = field(form, Name::From, None, None, page, window, cx);
    let group = |gap: f32| div().flex().flex_col().gap(px(gap));
    let body = div()
        .children(who.map(|who| pair([who])))
        .child(
            group(10.)
                .child(amounts)
                .child(margin(form, currency, page, cx)),
        )
        .child(
            group(6.)
                .child(pair([when, scope]))
                .children(effect(this, form, rate, cx).map(|text| hint(text, page.mu))),
        )
        .children(history(this, rate, page, cx));
    let title = name
        .filter(|_| !rate.asks)
        .map_or_else(|| "Set a rate".to_owned(), |name| format!("{name}’s rate"));
    let about = Frame {
        id: "rate-form",
        title,
        line: "What an hour costs you, and what the client pays for it.".to_owned(),
        save: "Save rate",
    };
    frame(form, about, body, None, page, window, cx)
}
