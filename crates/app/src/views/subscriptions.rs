//! Subscriptions (G then N): what the open project pays for again and again, when each renews and
//! what they come to. J and K walk them and Enter opens one. Only finance members see the page;
//! who may change it and what a renewal does comes from `domain`.
use domain::{Action, ExpenseId, ProjectId, SubscriptionId, SubscriptionKind, SubscriptionState};
use gpui_kit::{Div, FocusHandle, Pixels, Point, Stateful, Window, prelude::*};
use protocol::{Op, SubscriptionPatch, SubscriptionRow};
use uuid::Uuid;

use super::{
    AddSubscription, OpenSubscriptions, Workspace,
    planning::{date_text, today},
    sprints::{lines::Walk, menu::Menus},
};

mod page;

pub(super) use page::render;

/// Why somebody cannot change them.
pub(super) const WHY: &str =
    "Only admins and project leads with finance access change subscriptions.";

pub(super) struct Screen {
    /// The screen itself, focused while no row is, so its keys still work.
    pub(super) focus: FocusHandle,
    pub(super) walk: Walk<SubscriptionId>,
    pub(super) menus: Menus,
    /// Only this kind shows.
    kind: Option<SubscriptionKind>,
    order: Order,
    /// The archived ones show, too.
    archived: bool,
    stops: Stops,
    /// The one pressed with the right button, and where.
    aim: Option<(SubscriptionId, Point<Pixels>)>,
}

/// The page's own controls.
#[derive(Clone)]
struct Stops {
    add: FocusHandle,
    budget: FocusHandle,
    kind: FocusHandle,
    sort: FocusHandle,
    archived: FocusHandle,
}

/// How each group is sorted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Renewal,
    Name,
    Cost,
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenSubscriptions, window, cx| {
        this.open_subscriptions(window, cx);
    }))
    .on_action(cx.listener(|this, _: &AddSubscription, window, cx| {
        this.add_subscription(window, cx);
    }))
}

impl Workspace {
    pub(super) fn open_subscriptions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        if self.subscriptions.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let stop = || cx.focus_handle().tab_stop(true);
            let stops = Stops {
                add: stop(),
                budget: stop(),
                kind: stop(),
                sort: stop(),
                archived: stop(),
            };
            self.subscriptions = Some(Screen {
                focus: cx.focus_handle(),
                walk: Walk::new(),
                menus: Menus::default(),
                kind: None,
                order: Order::Renewal,
                archived: false,
                stops,
                aim: None,
            });
        }
        if let Some(screen) = &self.subscriptions {
            screen.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// The page of `project` with the keyboard on the row of `id`.
    pub(super) fn show_subscription(
        &mut self,
        project: ProjectId,
        id: SubscriptionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_project(project, window, cx);
        self.open_subscriptions(window, cx);
        if let Some(screen) = &mut self.subscriptions {
            screen.kind = None;
            screen.walk.focus(id, cx).focus(window, cx);
        }
    }

    /// True if the page was open; the issues come back.
    pub(super) fn close_subscriptions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.subscriptions.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// J and K.
    pub(super) fn step_subscriptions(
        &mut self,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let order = self.subscriptions_in_order();
        if let Some(screen) = &mut self.subscriptions {
            screen.walk.step(&order, by, window, cx);
        }
    }

    fn add_subscription(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.selected {
            self.open_subscriptions(window, cx);
            self.open_subscription_form(project, window, cx);
        } else {
            self.show_toast(self.no_project_yet(), cx);
        }
    }

    /// The live or archived one with `id`, if this person may change it; else why not.
    fn own_subscription(
        &mut self,
        id: SubscriptionId,
        cx: &mut Context<Self>,
    ) -> Option<SubscriptionRow> {
        let row = self.engine.model().subscription(id).cloned()?;
        if self.may_on(row.project, Action::ManageCosts) {
            return Some(row);
        }
        self.show_toast(WHY, cx);
        None
    }

    /// Pauses, resumes or cancels one.
    fn turn_subscription(
        &mut self,
        id: SubscriptionId,
        state: SubscriptionState,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.own_subscription(id, cx) else {
            return;
        };
        let patch = SubscriptionPatch {
            state: Some(state),
            ..SubscriptionPatch::default()
        };
        let said = match state {
            SubscriptionState::Active => format!("{} is active again.", row.name),
            SubscriptionState::Paused => format!("{} is paused.", row.name),
            SubscriptionState::Cancelled => format!("{} is cancelled.", row.name),
        };
        self.change_subscription(id, patch, said, cx);
    }

    /// Puts one away, or brings it back.
    fn archive_subscription(&mut self, id: SubscriptionId, away: bool, cx: &mut Context<Self>) {
        let Some(row) = self.own_subscription(id, cx) else {
            return;
        };
        let patch = SubscriptionPatch {
            archived: Some(away),
            ..SubscriptionPatch::default()
        };
        let did = if away { "Archived" } else { "Restored" };
        self.change_subscription(id, patch, format!("{did} {}.", row.name), cx);
    }

    fn change_subscription(
        &mut self,
        id: SubscriptionId,
        patch: SubscriptionPatch,
        said: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(step) = self.edit(vec![Op::UpdateSubscription { id, patch }], cx) {
            self.show_undo(said, step, cx);
        }
    }

    /// The renewal that is next was paid: it becomes an expense of today, and the date moves on.
    fn renew_subscription(&mut self, id: SubscriptionId, cx: &mut Context<Self>) {
        let Some(row) = self.own_subscription(id, cx) else {
            return;
        };
        if !self.engine.model().renewable(id) {
            let why = format!(
                "{} is priced in {}, which the workspace no longer uses. Edit its price first.",
                row.name, row.currency
            );
            return self.show_toast(why, cx);
        }
        let op = Op::RenewSubscription {
            id,
            due: row.next,
            expense: ExpenseId::from_uuid(Uuid::now_v7()),
            day: today(),
            undo: false,
        };
        let Some(step) = self.edit(vec![op], cx) else {
            return;
        };
        let next = self.engine.model().subscription(id).map(|row| row.next);
        let next = date_text(next.unwrap_or(row.next), today());
        let said = format!("{} is paid until {next} and in the expenses.", row.name);
        self.show_undo(said, step, cx);
    }
}
