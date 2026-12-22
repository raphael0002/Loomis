//! Picking tasks on the Sprints and Backlog pages, and changing the picked ones or the focused
//! one: the property keys, the timer, the tick boxes and the bar over the page's foot.
use domain::{Action, IssueId, TimeEntryId};
use gpui_kit::{
    Div, FontWeight, Role, SharedString, Stateful, Toggled, Window,
    component::button::ButtonVariants as _, div, prelude::*,
};
use protocol::Op;
use uuid::Uuid;

use super::{
    super::{
        PickAssignee, PickCycle, PickDue, PickEstimate, PickPriority, PickStatus, ToggleChosen,
        ToggleTimer, Workspace,
        list::tick_box,
        panel::Property,
        planning::{issue_key, today},
    },
    Tab,
    lines::Walk,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::Palette,
    ui::{self, tokens},
};

/// A page's actions on its focused row or its picked ones. Anything they do not take goes on to
/// the window's own.
pub(in crate::views) fn keys(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &PickStatus, window, cx| {
        this.pick_for_page(Property::Status, window, cx);
    }))
    .on_action(cx.listener(|this, _: &PickPriority, window, cx| {
        this.pick_for_page(Property::Priority, window, cx);
    }))
    .on_action(cx.listener(|this, _: &PickAssignee, window, cx| {
        this.pick_for_page(Property::Assignee, window, cx);
    }))
    .on_action(cx.listener(|this, _: &PickDue, window, cx| {
        this.pick_for_page(Property::Due, window, cx);
    }))
    .on_action(cx.listener(|this, _: &PickEstimate, window, cx| {
        this.pick_for_page(Property::Estimate, window, cx);
    }))
    .on_action(cx.listener(|this, _: &PickCycle, window, cx| {
        this.pick_for_page(Property::Cycle, window, cx);
    }))
    .on_action(cx.listener(
        |this, _: &ToggleTimer, window, cx| match this.page_row(window) {
            Some(id) => this.toggle_row_timer(id, cx),
            None => cx.propagate(),
        },
    ))
    .on_action(cx.listener(
        |this, _: &ToggleChosen, window, cx| match this.page_row(window) {
            Some(id) => this.toggle_page_pick(id, cx),
            None => cx.propagate(),
        },
    ))
}

impl Workspace {
    /// The rows of the sprint page that is open.
    fn page_walk(&mut self) -> Option<&mut Walk> {
        match (&mut self.sprints, &mut self.backlog) {
            (Some(screen), _) => Some(&mut screen.walk),
            (None, Some(screen)) => Some(&mut screen.walk),
            (None, None) => None,
        }
    }

    /// Whether rows of the open sprint page are picked.
    pub(in crate::views) fn picking(&self) -> bool {
        let sprints = self.sprints.as_ref().map(|screen| &screen.walk);
        sprints
            .or(self.backlog.as_ref().map(|screen| &screen.walk))
            .is_some_and(|walk| !walk.picked.is_empty())
    }

    /// The page's focused task.
    fn page_row(&mut self, window: &Window) -> Option<IssueId> {
        self.page_walk()?.current(window)
    }

    /// Opens the picker for `property` on the picked tasks, else on the focused one.
    fn pick_for_page(&mut self, property: Property, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self
            .page_walk()
            .map_or_else(Vec::new, |walk| walk.picked.clone());
        let ids: Vec<IssueId> = if picked.is_empty() {
            self.page_row(window).into_iter().collect()
        } else {
            picked
        };
        if ids.is_empty() {
            return cx.propagate();
        }
        self.open_picker_on(ids, property, window, cx);
    }

    /// Stops your timer when it runs on `issue`, else starts it there.
    pub(in crate::views) fn toggle_row_timer(&mut self, issue: IssueId, cx: &mut Context<Self>) {
        let (key, running) = {
            let model = self.engine.model();
            let key = model.issue(issue).map(|row| issue_key(&model, row));
            (key, model.running_timer().map(|entry| entry.issue))
        };
        if running == Some(issue) {
            self.stop_running_timer(cx);
            return;
        }
        if !self.may(issue, Action::EditIssue) {
            return self.show_toast("You can view this issue but not log time on it.", cx);
        }
        let op = Op::StartTimer {
            id: TimeEntryId::from_uuid(Uuid::now_v7()),
            issue,
            day: today(),
        };
        if let Some(key) = key
            && self.can_write(cx)
            && self.mutate(op, cx)
        {
            self.show_toast(format!("Timer started on {key}."), cx);
            self.timer_changed(cx);
        }
    }

    fn toggle_page_pick(&mut self, id: IssueId, cx: &mut Context<Self>) {
        // Upcoming's rows have no box to tick.
        if self.sprints.as_ref().is_some_and(|s| s.tab != Tab::Active) {
            return;
        }
        let Some(walk) = self.page_walk() else {
            return;
        };
        match walk.picked.iter().position(|picked| *picked == id) {
            Some(at) => {
                walk.picked.remove(at);
            }
            None => walk.picked.push(id),
        }
        cx.notify();
    }

    /// True if tasks were picked; none are now, and the keyboard is back on the page.
    pub(in crate::views) fn clear_page_picks(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let picked = self
            .page_walk()
            .is_some_and(|walk| !std::mem::take(&mut walk.picked).is_empty());
        if picked {
            let sprints = self.sprints.as_ref().map(|screen| &screen.focus);
            let backlog = self.backlog.as_ref().map(|screen| &screen.focus);
            if let Some(page) = sprints.or(backlog) {
                page.clone().focus(window, cx);
            }
            cx.notify();
        }
        picked
    }
}

/// A bare 28 px square button.
pub(in crate::views) fn glyph(
    id: SharedString,
    label: String,
    icon: Icon,
    page: &tokens::PageColors,
) -> ui::Button {
    let selector = id.to_string();
    ui::Button::new(id)
        .debug_selector(move || selector.clone())
        .ghost()
        .accessibility_label(label.clone())
        .tooltip(label)
        .flex_none()
        .size(px(28.))
        .px_0()
        .rounded(px(8.))
        .child(ui::icon(icon, 14., page.mu))
}

/// The row's 17 px box, faint until the pointer or the keyboard is on the row or it is ticked.
pub(in crate::views) fn check(
    (id, key): (IssueId, &str),
    picked: bool,
    focused: bool,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let selector = format!("row-check-{key}");
    tick_box(Toggled::from(picked), page)
        .size(px(17.))
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::CheckBox)
        .aria_label(format!("Select {key}"))
        .aria_toggled(Toggled::from(picked))
        .cursor_pointer()
        .when(!picked && !focused, |check| {
            check
                .opacity(0.55)
                .group_hover("task-row", |check| check.opacity(1.))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_page_pick(id, cx);
        }))
}

/// "2 selected" and what can be done to them, floating over the page's foot.
pub(in crate::views) fn bulk_bar(
    this: &mut Workspace,
    listed: &[IssueId],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let walk = this.page_walk()?;
    // A task that left the page leaves the picks with it.
    walk.picked.retain(|id| listed.contains(id));
    let count = walk.picked.len();
    if count == 0 {
        return None;
    }
    let page = tokens::page(p.mode);
    let text = format!("{count} selected");
    let action = |id: &'static str, name: &'static str, icon: Icon, property: Property| {
        let button = ui::Button::new(id)
            .debug_selector(move || id.to_owned())
            .ghost()
            .accessibility_label(name)
            .flex_none()
            .h(px(32.))
            .px(px(10.))
            .gap(px(6.))
            .rounded(px(9.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.tx)
            .child(ui::icon(icon, 14., page.tx))
            .child(ui::words(name))
            .on_click(cx.listener(move |this, event, window, cx| {
                spots::click(event);
                this.pick_for_page(property, window, cx);
            }));
        div().flex_none().child(button).child(spots::spot(None))
    };
    let actions = vec![
        action("bulk-status", "Status", Icon::Ring, Property::Status),
        action("bulk-priority", "Priority", Icon::Bars, Property::Priority),
        action("bulk-assign", "Assign", Icon::User, Property::Assignee),
        action("bulk-due", "Due date", Icon::Calendar, Property::Due),
        action("bulk-sprint", "Sprint", Icon::Bolt, Property::Cycle),
    ];
    let bar = div()
        .id("bulk")
        .role(Role::Toolbar)
        .aria_label("Selected tasks")
        .occlude()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .py(px(6.))
        .pr(px(6.))
        .pl(px(14.))
        .rounded(px(14.))
        .bg(page.card)
        .border_1()
        .border_color(page.b2)
        .shadow(ui::lifted(p))
        .child(
            div()
                .id("picked")
                .role(Role::Status)
                .aria_label(text.clone())
                .pr(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .whitespace_nowrap()
                .child(text),
        )
        .children(actions)
        .child(
            glyph(
                "bulk-clear".into(),
                "Clear selection, Esc".to_owned(),
                Icon::X,
                &page,
            )
            .size(px(32.))
            .on_click(cx.listener(|this, _, window, cx| {
                this.clear_page_picks(window, cx);
            })),
        );
    Some(
        div()
            .absolute()
            .bottom(px(24.))
            .left(px(16.))
            .right(px(16.))
            .flex()
            .justify_center()
            .child(motion::pop_in("bulk-in", bar)),
    )
}
