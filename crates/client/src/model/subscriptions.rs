//! What a project pays for again and again, as the UI reads and changes it. Like all money, only
//! finance members have these rows.
use domain::{
    Day, ProjectId, Renewed, SubscriptionCost, SubscriptionId, SubscriptionKind, SubscriptionState,
    renew, renewal_payable, subscription_costs, unrenew,
};
use protocol::{Assignee, Op, RenewalNoticeRow, Set, SubscriptionPatch, SubscriptionRow};

use super::{Model, Rows};

impl Model {
    /// A project's live subscriptions, the next to renew first.
    pub fn subscriptions(&self, project: ProjectId) -> Vec<&SubscriptionRow> {
        self.paid(project, false)
    }

    /// The ones someone archived, in the same order.
    pub fn archived_subscriptions(&self, project: ProjectId) -> Vec<&SubscriptionRow> {
        self.paid(project, true)
    }

    fn paid(&self, project: ProjectId, archived: bool) -> Vec<&SubscriptionRow> {
        let mut paid: Vec<&SubscriptionRow> = (self.shown.subscriptions.values())
            .filter(|paid| paid.project == project && paid.archived == archived)
            .collect();
        paid.sort_by_key(|paid| (paid.next, paid.id));
        paid
    }

    pub fn subscription(&self, id: SubscriptionId) -> Option<&SubscriptionRow> {
        self.shown.subscriptions.get(&id)
    }

    /// What `project`'s active ones cost, for each currency.
    pub fn subscription_costs(&self, project: ProjectId) -> Vec<SubscriptionCost> {
        costs(self.subscriptions(project))
    }

    /// The same for each kind of them that costs something, the dearest first.
    pub fn subscription_kinds(
        &self,
        project: ProjectId,
    ) -> Vec<(SubscriptionKind, SubscriptionCost)> {
        let paid = self.subscriptions(project);
        let mut kinds: Vec<_> = (SubscriptionKind::ALL.into_iter())
            .flat_map(|kind| {
                let paid = paid.iter().copied().filter(|paid| paid.kind == kind);
                costs(paid).into_iter().map(move |cost| (kind, cost))
            })
            .collect();
        kinds.sort_by_key(|(_, cost)| std::cmp::Reverse(cost.month.minor()));
        kinds
    }

    /// The day `project`'s next renewal is on, late ones too.
    pub fn next_renewal(&self, project: ProjectId) -> Option<Day> {
        let paid = self.subscriptions(project).into_iter();
        paid.filter(|paid| paid.state == SubscriptionState::Active)
            .map(|paid| paid.next)
            .min()
    }

    /// Whether a renewal of `id` can be recorded: it is paid in the workspace's currency.
    pub fn renewable(&self, id: SubscriptionId) -> bool {
        self.subscription(id)
            .is_some_and(|paid| payable(&self.shown, paid))
    }

    /// This user's reminders of renewals in open projects, in no order.
    pub fn renewal_notices(&self) -> impl Iterator<Item = (&RenewalNoticeRow, &SubscriptionRow)> {
        (self.shown.renewal_notices.values()).filter_map(|notice| {
            let paid = self.subscription(notice.subscription)?;
            self.is_open(notice.project).then_some((notice, paid))
        })
    }

    /// The write that puts back what `op` changes; of a changed subscription only those fields.
    pub(super) fn subscription_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::AddSubscription { id, .. } => Some(Op::UpdateSubscription {
                id: *id,
                patch: SubscriptionPatch {
                    archived: Some(true),
                    ..SubscriptionPatch::default()
                },
            }),
            Op::UpdateSubscription { id, patch } => {
                let was = self.subscription(*id)?;
                // A price in a currency the workspace left cannot be put back.
                let priced = patch.amount_minor.is_some()
                    && self.shown.currency.as_deref() == Some(was.currency.as_str());
                let dated = patch.next.is_some() || patch.started.is_some();
                let patch = SubscriptionPatch {
                    name: patch.name.as_ref().map(|_| was.name.clone()),
                    provider: patch.provider.as_ref().map(|_| was.provider.clone()),
                    kind: patch.kind.map(|_| was.kind),
                    amount_minor: priced.then_some(was.amount_minor),
                    currency: priced.then(|| was.currency.clone()),
                    cadence: patch.cadence.map(|_| was.cadence),
                    started: patch.started.map(|_| Set::from_option(was.started)),
                    next: patch.next.map(|_| was.next),
                    anchor: dated.then_some(was.anchor),
                    auto: patch.auto.map(|_| was.auto),
                    url: patch.url.as_ref().map(|_| was.url.clone()),
                    note: patch.note.as_ref().map(|_| was.note.clone()),
                    person: (patch.person)
                        .map(|_| was.person.map_or(Assignee::Nobody, Assignee::User)),
                    state: patch.state.map(|_| was.state),
                    archived: patch.archived.map(|_| was.archived),
                };
                (patch != SubscriptionPatch::default())
                    .then_some(Op::UpdateSubscription { id: *id, patch })
            }
            Op::RenewSubscription {
                id,
                due,
                expense,
                day,
                undo: false,
            } => Some(Op::RenewSubscription {
                id: *id,
                due: *due,
                expense: *expense,
                day: *day,
                undo: true,
            }),
            _ => None,
        }
    }
}

fn payable(rows: &Rows, paid: &SubscriptionRow) -> bool {
    (rows.currency.as_deref())
        .is_some_and(|now| renewal_payable(paid.state, paid.archived, &paid.currency, now))
}

/// The optimistic effect of a write. The expense a renewal makes comes with the server's answer.
pub(super) fn apply_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::AddSubscription {
            id,
            project,
            fields,
        } => {
            if let Some(currency) = rows.currency.clone() {
                (rows.subscriptions.entry(*id))
                    .or_insert_with(|| fields.clone().into_row(*id, *project, currency));
            }
        }
        Op::UpdateSubscription { id, patch } => {
            let currency = rows.currency.as_deref();
            if let Some((paid, currency)) = rows.subscriptions.get_mut(id).zip(currency) {
                patch.clone().apply(paid, currency);
            }
        }
        Op::RenewSubscription { id, due, undo, .. } => {
            let Some(paid) = rows.subscriptions.get(id) else {
                return;
            };
            let (now, rhythm) = ((paid.renewed, paid.next), (paid.cadence, paid.anchor));
            let then = if *undo {
                unrenew(*due, now, rhythm)
            } else {
                renew(*due, now, payable(rows, paid), rhythm)
            };
            if let (Ok(Renewed::Until(next)), Some(paid)) = (then, rows.subscriptions.get_mut(id)) {
                paid.next = next;
                paid.renewed = (!undo).then_some(*due);
            }
        }
        _ => {}
    }
}

fn costs<'a>(paid: impl IntoIterator<Item = &'a SubscriptionRow>) -> Vec<SubscriptionCost> {
    subscription_costs(paid.into_iter().filter_map(|paid| {
        let amount = domain::Money::new(paid.amount_minor, paid.currency.parse().ok()?);
        Some((paid.state, amount, paid.cadence))
    }))
}

#[cfg(test)]
mod tests;
