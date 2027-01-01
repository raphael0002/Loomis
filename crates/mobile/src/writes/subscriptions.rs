//! Writing down what a project pays for again and again, and that a renewal was paid.
use client::Model;
use domain::{
    Action, Cadence, Currency, ExpenseId, ProjectId, SubscriptionId, parse_spend,
    subscription_days, subscription_name, subscription_note, subscription_provider, typed_url,
};
use protocol::{Assignee, Op, Set, SubscriptionFields, SubscriptionPatch, SubscriptionRow};
use uuid::Uuid;

use super::{GONE, UNEXPECTED, money::permit};
use crate::{
    message::{Call, SubscriptionDraft},
    screens::View,
};

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    // Whoever may not see money changes none, whatever else they may do.
    let currency = || view.currency().ok_or(super::NOT_ALLOWED);
    let own = |id: SubscriptionId| {
        let row = model.subscription(id).ok_or(GONE)?;
        currency()?;
        permit(view, row.project, Action::ManageCosts)?;
        Ok::<_, String>(row)
    };
    let change = |id, patch| Ok(vec![Op::UpdateSubscription { id, patch }]);
    match call {
        Call::SaveSubscription { project, id, draft } => {
            permit(view, project, Action::ManageCosts)?;
            let was = id.map(own).transpose()?;
            if was.is_some_and(|row| row.project != project || row.archived) {
                return Err(GONE.into());
            }
            save(project, was, &draft, currency()?)
        }
        Call::TurnSubscription { id, state } => {
            let row = own(id)?;
            if row.archived {
                return Err(GONE.into());
            }
            if row.state == state {
                return Ok(Vec::new());
            }
            let patch = SubscriptionPatch {
                state: Some(state),
                ..SubscriptionPatch::default()
            };
            change(id, patch)
        }
        Call::ArchiveSubscription { id, archived } => {
            if own(id)?.archived == archived {
                return Ok(Vec::new());
            }
            let patch = SubscriptionPatch {
                archived: Some(archived),
                ..SubscriptionPatch::default()
            };
            change(id, patch)
        }
        Call::RenewSubscription { id, due } => {
            let row = own(id)?;
            // A second press, or one on a page that had not heard of the first.
            if row.renewed.is_some_and(|renewed| due <= renewed) {
                return Ok(Vec::new());
            }
            if due != row.next {
                return Err("That renewal is no longer the next one.".into());
            }
            if !model.renewable(id) {
                return Err(format!(
                    "It has to be active and priced in {}. Edit it first.",
                    currency()?
                ));
            }
            Ok(vec![Op::RenewSubscription {
                id,
                due,
                expense: ExpenseId::from_uuid(Uuid::now_v7()),
                day: view.today,
                undo: false,
            }])
        }
        _ => Err(UNEXPECTED.into()),
    }
}

/// A new one, or only what differs from `was`.
fn save(
    project: ProjectId,
    was: Option<&SubscriptionRow>,
    draft: &SubscriptionDraft,
    currency: Currency,
) -> Result<Vec<Op>, String> {
    let fields = read(was, draft, currency)?;
    let Some(row) = was else {
        return Ok(vec![Op::AddSubscription {
            id: SubscriptionId::from_uuid(Uuid::now_v7()),
            project,
            fields,
        }]);
    };
    // A price typed again in a new currency is a new price.
    let priced = (row.amount_minor, row.currency.as_str());
    let priced = priced != (fields.amount_minor, currency.to_string().as_str());
    let patch = SubscriptionPatch {
        name: (row.name != fields.name).then_some(fields.name),
        provider: (row.provider != fields.provider).then_some(fields.provider),
        kind: (row.kind != fields.kind).then_some(fields.kind),
        amount_minor: priced.then_some(fields.amount_minor),
        cadence: (row.cadence != fields.cadence).then_some(fields.cadence),
        started: (row.started != fields.started).then(|| Set::from_option(fields.started)),
        next: (row.next != fields.next).then_some(fields.next),
        auto: (row.auto != fields.auto).then_some(fields.auto),
        url: (row.url != fields.url).then_some(fields.url),
        note: (row.note != fields.note).then_some(fields.note),
        person: (row.person != fields.person)
            .then(|| fields.person.map_or(Assignee::Nobody, Assignee::User)),
        ..SubscriptionPatch::default()
    };
    if patch == SubscriptionPatch::default() {
        return Ok(Vec::new());
    }
    Ok(vec![Op::UpdateSubscription { id: row.id, patch }])
}

fn read(
    was: Option<&SubscriptionRow>,
    draft: &SubscriptionDraft,
    currency: Currency,
) -> Result<SubscriptionFields, String> {
    let (name, provider, note) = (draft.name.trim(), draft.provider.trim(), draft.note.trim());
    if name.is_empty() {
        return Err("Say what it is, like example.com.".into());
    }
    let name = subscription_name(name).map_err(|_| "Use 80 letters or fewer for the name.")?;
    let provider =
        subscription_provider(provider).map_err(|_| "Use 80 letters or fewer for who is paid.")?;
    let note = subscription_note(note).map_err(|_| "Use 200 letters or fewer for the note.")?;
    let amount =
        parse_spend(&draft.amount, currency).map_err(|_| "Type what it costs, like 12.99.")?;
    let cadence = Cadence {
        every: draft.every,
        unit: draft.unit,
    };
    let cadence = (cadence.checked()).map_err(|_| "Type a number from 1 to 120 for how often.")?;
    let url = typed_url(&draft.url).map_err(|_| "Type a web address, like https://example.com.")?;
    let (started, next) = (draft.started, draft.next);
    let stays = was.is_some_and(|row| (row.started, row.next) == (started, next));
    if !stays {
        let days = [started, Some(next)].into_iter().flatten();
        if days.into_iter().any(|day| day.checked().is_err()) {
            return Err("Pick the day it renews next.".into());
        }
        subscription_days(started, next)
            .map_err(|_| "It renews on the day it started or later.")?;
    }
    Ok(SubscriptionFields {
        name: name.to_owned(),
        provider: provider.to_owned(),
        kind: draft.kind,
        amount_minor: amount.minor(),
        cadence,
        started,
        next,
        auto: draft.auto,
        url,
        note: note.to_owned(),
        person: draft.person,
    })
}
