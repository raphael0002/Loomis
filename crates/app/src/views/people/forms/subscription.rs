//! What a project pays for again and again: its name and price, how often and when next, and who
//! looks after it.
use domain::{
    Action, Cadence, CadenceUnit, Day, Money, ProjectId, SubscriptionId, SubscriptionKind, UserId,
    parse_day, parse_spend, subscription_days, subscription_name, subscription_note,
    subscription_provider, typed_url,
};
use gpui_kit::{AnyElement, Div, SharedString, Window, div, prelude::*};
use protocol::{Assignee, Op, Set, SubscriptionFields, SubscriptionPatch, SubscriptionRow};
use uuid::Uuid;

use super::{
    super::super::{
        Workspace,
        menu::Text,
        planning::{field_date, today},
        subscriptions::WHY,
    },
    Choice, Form, Frame, Kind, Name, PICK_A_DAY, Pop, Wrong, choice, field, fields, frame, hint,
    kit, label, pair, typed_amount, unit,
};
use crate::{scale::px, ui::tokens::PageColors};

const UNITS: [(CadenceUnit, &str); 3] = [
    (CadenceUnit::Week, "Weeks"),
    (CadenceUnit::Month, "Months"),
    (CadenceUnit::Year, "Years"),
];

const FIELDS: [Name; 8] = [
    Name::Product,
    Name::Provider,
    Name::Amount,
    Name::Every,
    Name::Started,
    Name::Renews,
    Name::Site,
    Name::Account,
];

pub(super) struct Subscription {
    project: ProjectId,
    /// The one being changed.
    id: Option<SubscriptionId>,
    picks: Picks,
}

/// What is chosen, not typed.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Picks {
    kind: SubscriptionKind,
    unit: CadenceUnit,
    auto: bool,
    person: Option<UserId>,
}

impl Subscription {
    pub(super) fn may(&self, this: &Workspace) -> bool {
        this.may_on(self.project, Action::ManageCosts)
    }
}

/// Who can look after one: the workspace's people by name.
fn people(
    model: &client::Model,
    project: ProjectId,
    picked: Option<UserId>,
) -> Vec<(UserId, String)> {
    let readers = (model.project(project).into_iter()).flat_map(|project| model.readers(project));
    let mut people: Vec<_> = readers
        .map(|member| (member.user, member.name.clone()))
        .collect();
    // Whoever has it stays there to be seen, also after leaving the project.
    if let Some(user) = picked
        && !people.iter().any(|(reader, _)| *reader == user)
        && let Some(member) = model.member(user)
    {
        people.push((user, member.name.clone()));
    }
    people.sort_by_cached_key(|(_, name)| name.to_lowercase());
    people
}

impl Workspace {
    /// A new subscription of `project`.
    pub(in crate::views) fn open_subscription_form(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.subscription_form_for(project, None, window, cx);
    }

    /// The subscription `id`, to change.
    pub(in crate::views) fn open_subscription(
        &mut self,
        id: SubscriptionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = self.engine.model().subscription(id).cloned();
        match row {
            Some(row) if row.archived => self.show_toast("Restore it first to change it.", cx),
            Some(row) => self.subscription_form_for(row.project, Some(&row), window, cx),
            None => {}
        }
    }

    fn subscription_form_for(
        &mut self,
        project: ProjectId,
        row: Option<&SubscriptionRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_on(project, Action::ManageCosts) {
            return self.show_toast(WHY, cx);
        }
        let kind = Kind::Subscription(Subscription {
            project,
            id: row.map(|row| row.id),
            picks: row.map_or(
                Picks {
                    kind: SubscriptionKind::Domain,
                    unit: CadenceUnit::Year,
                    auto: true,
                    person: None,
                },
                picks_of,
            ),
        });
        let mut form = Form::new(kind, &FIELDS, window, cx);
        form.fill(Name::Every, "1".to_owned(), window, cx);
        if let Some(row) = row {
            // One from before the workspace changed its currency needs a new price.
            let currency = self.engine.model().currency();
            let price = currency.filter(|currency| currency.to_string() == row.currency);
            let price = price.map(|currency| typed_amount(Money::new(row.amount_minor, currency)));
            let filled = [
                (Name::Product, row.name.clone()),
                (Name::Provider, row.provider.clone()),
                (Name::Amount, price.unwrap_or_default()),
                (Name::Every, row.cadence.every.to_string()),
                (
                    Name::Started,
                    row.started.map_or_else(String::new, field_date),
                ),
                (Name::Renews, field_date(row.next)),
                (Name::Site, row.url.clone()),
                (Name::Account, row.note.clone()),
            ];
            for (name, text) in filled {
                form.fill(name, text, window, cx);
            }
        }
        self.show_form(form, Name::Product, window, cx);
    }

    /// Changes one of the open form's choices.
    fn pick_subscription(&mut self, change: impl FnOnce(&mut Picks), cx: &mut Context<Self>) {
        if let Some(form) = &mut self.form
            && let Kind::Subscription(subscription) = &mut form.kind
        {
            change(&mut subscription.picks);
            form.changed = true;
        }
        cx.notify();
    }

    /// Sends the subscription, or only what changed in it. True when the form is done.
    pub(super) fn save_subscription(&mut self, cx: &mut Context<Self>) -> Result<bool, Wrong> {
        let Some(form) = &self.form else {
            return Ok(true);
        };
        let Kind::Subscription(subscription) = &form.kind else {
            return Ok(true);
        };
        let Some(currency) = self.engine.model().currency() else {
            return Ok(false);
        };
        let (project, id) = (subscription.project, subscription.id);
        let fields = read(form, subscription.picks, currency, cx)?;
        let name = fields.name.clone();
        let was = id.and_then(|id| self.engine.model().subscription(id).cloned());
        let (op, did) = if let Some(row) = &was {
            let patch = changed(form, subscription.picks, row, fields, cx);
            if patch == SubscriptionPatch::default() {
                return Ok(true);
            }
            (Op::UpdateSubscription { id: row.id, patch }, "Saved")
        } else {
            let id = SubscriptionId::from_uuid(Uuid::now_v7());
            let add = Op::AddSubscription {
                id,
                project,
                fields,
            };
            (add, "Added")
        };
        let Some(step) = self.edit(vec![op], cx) else {
            return Ok(false);
        };
        self.show_undo(format!("{did} {name}."), step, cx);
        Ok(true)
    }
}

fn picks_of(row: &SubscriptionRow) -> Picks {
    Picks {
        kind: row.kind,
        unit: row.cadence.unit,
        auto: row.auto,
        person: row.person,
    }
}

/// What the form says, or what is wrong with it.
fn read(
    form: &Form,
    picks: Picks,
    currency: domain::Currency,
    cx: &gpui_kit::App,
) -> Result<SubscriptionFields, Wrong> {
    let text = |name| form.text(name, cx);
    let (name, provider, note) = (
        text(Name::Product),
        text(Name::Provider),
        text(Name::Account),
    );
    let amount = parse_spend(&text(Name::Amount), currency);
    let every = text(Name::Every).parse().unwrap_or(0);
    let unit = picks.unit;
    let cadence = Cadence { every, unit }.checked();
    let day = |text: &str| parse_day(text, today()).and_then(Day::checked);
    let started = Some(text(Name::Started)).filter(|text| !text.is_empty());
    let started = started.map(|text| day(&text)).transpose();
    let next = day(&text(Name::Renews));
    let url = typed_url(&text(Name::Site));
    let mut wrong = Wrong::new();
    if name.is_empty() {
        wrong.push((Name::Product, "Say what it is, like example.com."));
    } else if subscription_name(&name).is_err() {
        wrong.push((Name::Product, "Use 80 letters or fewer."));
    }
    if subscription_provider(&provider).is_err() {
        wrong.push((Name::Provider, "Use 80 letters or fewer."));
    }
    if amount.is_err() {
        wrong.push((Name::Amount, "Type what it costs, like 12.99."));
    }
    if cadence.is_err() {
        wrong.push((Name::Every, "Type a number from 1 to 120."));
    }
    if started.is_err() {
        wrong.push((Name::Started, PICK_A_DAY));
    }
    match (&started, &next) {
        (_, Err(_)) => wrong.push((Name::Renews, PICK_A_DAY)),
        (Ok(started), Ok(next)) if subscription_days(*started, *next).is_err() => {
            wrong.push((Name::Renews, "Pick the day it started or a later one."));
        }
        _ => {}
    }
    if url.is_err() {
        wrong.push((Name::Site, "Type a web address, like https://example.com."));
    }
    if subscription_note(&note).is_err() {
        wrong.push((Name::Account, "Use 200 letters or fewer."));
    }
    match (amount, cadence, started, next, url) {
        (Ok(amount), Ok(cadence), Ok(started), Ok(next), Ok(url)) if wrong.is_empty() => {
            Ok(SubscriptionFields {
                name,
                provider,
                kind: picks.kind,
                amount_minor: amount.minor(),
                cadence,
                started,
                next,
                auto: picks.auto,
                url,
                note,
                person: picks.person,
            })
        }
        _ => Err(wrong),
    }
}

/// Only what was changed in the form: what was left alone stays as others have made it since.
fn changed(
    form: &Form,
    picks: Picks,
    row: &SubscriptionRow,
    fields: SubscriptionFields,
    cx: &gpui_kit::App,
) -> SubscriptionPatch {
    let typed = |name| form.typed(name, cx);
    let was = picks_of(row);
    let cadence = typed(Name::Every) || picks.unit != was.unit;
    SubscriptionPatch {
        name: typed(Name::Product).then_some(fields.name),
        provider: typed(Name::Provider).then_some(fields.provider),
        kind: (picks.kind != was.kind).then_some(fields.kind),
        amount_minor: typed(Name::Amount).then_some(fields.amount_minor),
        cadence: cadence.then_some(fields.cadence),
        started: typed(Name::Started).then(|| Set::from_option(fields.started)),
        next: typed(Name::Renews).then_some(fields.next),
        auto: (picks.auto != was.auto).then_some(fields.auto),
        url: typed(Name::Site).then_some(fields.url),
        note: typed(Name::Account).then_some(fields.note),
        person: (picks.person != was.person)
            .then(|| fields.person.map_or(Assignee::Nobody, Assignee::User)),
        ..SubscriptionPatch::default()
    }
}

fn row_of(name: impl Into<String>, on: bool) -> (Text, bool) {
    let text = Text {
        name: name.into(),
        ..Text::default()
    };
    (text, on)
}

/// The kind, the unit of time and the person, each chosen from a list.
fn choices(
    this: &Workspace,
    form: &Form,
    (project, picks): (ProjectId, Picks),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> [Div; 3] {
    let kinds = SubscriptionKind::ALL.iter();
    let kind = Choice {
        pop: Pop::Kind,
        id: "form-kind",
        title: "Kind",
        value: picks.kind.label().to_owned(),
        items: kinds
            .map(|kind| row_of(kind.label(), *kind == picks.kind))
            .collect(),
    };
    let pick = |this: &mut Workspace, at: usize, _: &mut Window, cx: &mut Context<_>| {
        if let Some(kind) = SubscriptionKind::ALL.get(at) {
            this.pick_subscription(|picks| picks.kind = *kind, cx);
        }
    };
    let kind = choice(form, kind, pick, page, window, cx);
    let unit = UNITS.iter().find(|(unit, _)| *unit == picks.unit);
    let unit = Choice {
        pop: Pop::Unit,
        id: "form-unit",
        title: "Weeks, months or years",
        value: unit.map_or("Choose", |(_, name)| name).to_owned(),
        items: (UNITS.iter())
            .map(|(unit, name)| row_of(*name, *unit == picks.unit))
            .collect(),
    };
    let pick = |this: &mut Workspace, at: usize, _: &mut Window, cx: &mut Context<_>| {
        if let Some((unit, _)) = UNITS.get(at) {
            this.pick_subscription(|picks| picks.unit = *unit, cx);
        }
    };
    let unit = choice(form, unit, pick, page, window, cx);
    let everyone = people(&this.engine.model(), project, picks.person);
    let person = everyone
        .iter()
        .find(|(user, _)| Some(*user) == picks.person);
    let nobody = "Nobody in particular";
    let person = Choice {
        pop: Pop::Person,
        id: "form-person",
        title: "Looked after by",
        value: person.map_or_else(|| nobody.to_owned(), |(_, name)| name.clone()),
        items: std::iter::once(row_of(nobody, picks.person.is_none()))
            .chain(
                (everyone.iter())
                    .map(|(user, name)| row_of(name.clone(), Some(*user) == picks.person)),
            )
            .collect(),
    };
    let pick = move |this: &mut Workspace, at: usize, _: &mut Window, cx: &mut Context<_>| {
        let user = at.checked_sub(1).and_then(|at| {
            let people = people(&this.engine.model(), project, picks.person);
            people.get(at).map(|(user, _)| *user)
        });
        this.pick_subscription(|picks| picks.person = user, cx);
    };
    [kind, unit, choice(form, person, pick, page, window, cx)]
}

/// Whether it goes on without anybody paying by hand.
fn auto(on: bool, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let flip = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.pick_subscription(|picks| picks.auto = !picks.auto, cx);
    };
    let line = "The provider charges you without asking. Loomis reminds you either way.";
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(label("Renews by itself"))
                .child(hint(line, page.mu)),
        )
        .child(kit::switch(
            "form-auto",
            "Renews by itself",
            on,
            page,
            flip,
            cx,
        ))
}

pub(super) fn render(
    this: &Workspace,
    (form, subscription): (&Form, &Subscription),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (project, currency) = {
        let model = this.engine.model();
        let project = model.project(subscription.project);
        (
            project.map_or_else(String::new, |project| project.name.clone()),
            model.currency(),
        )
    };
    let picks = subscription.picks;
    let [kind, every, person] =
        choices(this, form, (subscription.project, picks), page, window, cx);
    let help = |text: &'static str| Some(SharedString::from(text));
    let switch = auto(picks.auto, page, cx);
    let one = |name, unit, help| field(form, name, unit, help, page, window, cx);
    let body = fields(page)
        .child(pair([one(Name::Product, None, None), kind]))
        .child(pair([
            one(Name::Amount, unit(currency), None),
            one(Name::Provider, None, None),
        ]))
        .child(pair([one(Name::Every, None, None), every]))
        .child(pair([
            one(Name::Renews, None, None),
            one(Name::Started, None, None),
        ]))
        .child(switch)
        .child(pair([person, one(Name::Site, None, None)]))
        .child(pair([one(
            Name::Account,
            None,
            help("Which account it is under. No passwords here."),
        )]));
    let (title, save) = if subscription.id.is_none() {
        ("Add a subscription", "Add subscription")
    } else {
        ("Edit subscription", "Save subscription")
    };
    let about = Frame {
        id: "subscription-form",
        title: title.to_owned(),
        line: format!("Something {project} pays for again and again."),
        save,
    };
    frame(form, about, body, None, page, window, cx)
}
