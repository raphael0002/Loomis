//! What a project pays for again and again, and the reminders of it.
use domain::{Action, MembershipStatus, Money, ProjectId, SubscriptionState, UserId, renewal};
use protocol::{RenewalNoticeRow, SubscriptionRow};

use super::{View, money::amount, project_ref};
use crate::message::{
    Amount, Cost, Due, InboxItem, InboxKind, KindCost, Paid, Person, RenewalRef, SubscriptionsData,
};

impl View<'_> {
    /// Whether this person sees what `project` pays for again and again.
    pub(super) fn opens_subscriptions(&self, project: ProjectId) -> bool {
        self.currency().is_some() && self.may(project, None, Action::ViewFinancials)
    }

    pub(super) fn subscriptions(&self, id: ProjectId) -> Option<SubscriptionsData> {
        let row = self.model.project(id);
        let row = row.filter(|_| self.opens_subscriptions(id))?;
        let live = self.model.subscriptions(id);
        let active = live
            .iter()
            .filter(|row| row.state == SubscriptionState::Active);
        let active = active.count();
        let archived = self.model.archived_subscriptions(id);
        let mut all: Vec<_> = (live.into_iter().chain(archived))
            .map(|row| self.paid(row))
            .collect();
        // Within a group they stay as the model lists them.
        all.sort_by_key(|paid| paid.due);
        let costs = self.model.subscription_costs(id).into_iter();
        let kinds = self.model.subscription_kinds(id);
        let kinds = |currency| {
            let of = kinds
                .iter()
                .filter(move |(_, cost)| cost.month.currency() == currency);
            of.map(|(kind, cost)| KindCost {
                kind: *kind,
                month: cost.month.minor(),
                shown: cost.month.short(),
            })
            .collect()
        };
        Some(SubscriptionsData {
            today: self.today,
            project: project_ref(row),
            currency: self.currency()?.to_string(),
            costs: costs
                .map(|cost| Cost {
                    month: cost.month.short(),
                    year: cost.year.short(),
                    kinds: kinds(cost.month.currency()),
                })
                .collect(),
            next: self.model.next_renewal(id),
            active,
            subscriptions: all,
            people: self.keepers(),
            can_change: self.may(id, None, Action::ManageCosts),
        })
    }

    /// Who can look after one, by name.
    fn keepers(&self) -> Vec<Person> {
        let members = (self.model.members())
            .filter(|member| member.status == MembershipStatus::Active)
            .map(|member| (member.name.to_lowercase(), member.user));
        let mut members: Vec<(String, UserId)> = members.collect();
        members.sort();
        let people = members.into_iter();
        people.filter_map(|(_, user)| self.person(user)).collect()
    }

    fn paid(&self, row: &SubscriptionRow) -> Paid {
        let currency = row.currency.parse().ok();
        let mut price = currency.map(|currency| amount(row.amount_minor, currency));
        if currency != self.currency() {
            // Its next price is in the workspace's currency, so this one is not offered.
            price = price.map(|price| Amount {
                typed: String::new(),
                ..price
            });
        }
        let month = currency.map(|currency| {
            let price = Money::new(row.amount_minor, currency);
            row.cadence.cost(price).month.exact()
        });
        Paid {
            id: row.id,
            name: row.name.clone(),
            provider: row.provider.clone(),
            kind: row.kind,
            // A currency this app does not know has no price to show.
            price: price.unwrap_or_else(|| Amount {
                shown: row.currency.clone(),
                typed: String::new(),
            }),
            month: month.unwrap_or_default(),
            rhythm: row.cadence.to_string(),
            every: row.cadence.every,
            unit: row.cadence.unit,
            started: row.started,
            next: row.next,
            auto: row.auto,
            state: row.state,
            due: if row.archived {
                Due::Archived
            } else {
                renewal(row.state, row.next, self.today).into()
            },
            renewable: self.model.renewable(row.id),
            url: row.url.clone(),
            note: row.note.clone(),
            person: row.person.and_then(|user| self.person(user)),
        }
    }

    /// A reminder as the Inbox lists it: never at what price.
    pub(super) fn about_renewal(
        &self,
        row: &RenewalNoticeRow,
        paid: &SubscriptionRow,
    ) -> Option<InboxItem> {
        Some(InboxItem {
            id: row.id,
            kind: InboxKind::Renewal,
            actor: None,
            task: None,
            message: None,
            week: None,
            renewal: Some(RenewalRef {
                subscription: paid.id,
                project: project_ref(self.model.project(row.project)?),
                name: paid.name.clone(),
                day: row.due,
            }),
            text: String::new(),
            created_ms: row.created_ms,
            read: row.read,
        })
    }
}
