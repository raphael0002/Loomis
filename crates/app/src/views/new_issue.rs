//! The New task modal (`Main.dc.html:301-318`): where the task goes, its title, the status it
//! starts in, who it is for, when it is due and the milestone and release it goes into. Enter in the title or Ctrl+Enter anywhere creates, as Create task
//! does; Esc, Close and Cancel put it away.
use crate::ui::Clickable as _;
use std::rc::Rc;

use crate::scale::px;
use domain::{Day, DomainError, MilestoneId, MilestoneKind, UserId, WorkflowStateId, parse_day};
use gpui_kit::{
    App, BoxShadow, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Role,
    SharedString, Stateful, Subscription, Toggled, Window, actions,
    component::{
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
};

use super::{
    Dismiss, FocusNext, FocusPrevious,
    picker::field::{DayEvent, DayField},
    planning::today,
};
use crate::{
    icons::Icon,
    theme::{self, StatusLook},
    ui::{self, tokens},
};

actions!(loomis, [SubmitIssue]);

/// The dialog's key context. `Input` keeps the workspace's single-key shortcuts quiet while it
/// is open, whichever control has the focus.
pub(super) const CONTEXT: &str = "NewIssue Input";

/// What the modal held when Create task was pressed.
pub(super) struct Submitted {
    pub(super) title: String,
    pub(super) state: WorkflowStateId,
    pub(super) assignee: Option<UserId>,
    pub(super) due: Option<Day>,
    pub(super) milestone: Option<MilestoneId>,
    pub(super) release: Option<MilestoneId>,
}

/// A status the task can start in, as its chip shows it.
pub(super) struct Status {
    pub(super) id: WorkflowStateId,
    pub(super) name: SharedString,
    pub(super) look: StatusLook,
}

/// A member the task can go to: their avatar colours go by join order (UX-06 D10).
pub(super) struct Person {
    pub(super) user: UserId,
    pub(super) name: SharedString,
    pub(super) slot: ui::Face,
}

/// A milestone or release the task can go into.
pub(super) struct Plan {
    pub(super) id: MilestoneId,
    pub(super) kind: MilestoneKind,
    pub(super) name: SharedString,
}

/// What the task can be given when it is made.
pub(super) struct Offer {
    /// In board order; the task starts in the one at `start`.
    pub(super) statuses: Vec<Status>,
    pub(super) start: usize,
    pub(super) people: Vec<Person>,
    /// Milestones, then releases.
    pub(super) plans: Vec<Plan>,
    /// Whether this person may say when it is due.
    pub(super) dates: bool,
}

pub(super) struct NewIssue {
    project: SharedString,
    title: Entity<InputState>,
    statuses: Vec<Status>,
    state: usize,
    people: Vec<Person>,
    assignee: Option<UserId>,
    plans: Vec<Plan>,
    milestone: Option<MilestoneId>,
    release: Option<MilestoneId>,
    /// The due date as text, and the field with its calendar around it.
    due: Entity<InputState>,
    dates: bool,
    day: Entity<DayField>,
    /// Whether the title holds only spaces: Create task fades.
    blank: bool,
    close: FocusHandle,
    /// One per status chip, then one per person, then one per milestone and release.
    chips: Vec<FocusHandle>,
    cancel: FocusHandle,
    create: FocusHandle,
    error: Option<&'static str>,
    late: Option<&'static str>,
    _events: [Subscription; 3],
}

impl EventEmitter<Submitted> for NewIssue {}

impl NewIssue {
    /// Whether closing it would lose a title.
    pub(super) const fn typed(&self) -> bool {
        !self.blank
    }

    /// The task goes to `me` when they are among the people offered.
    pub(super) fn new(
        project: SharedString,
        title: &str,
        offer: Offer,
        me: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Offer {
            statuses,
            start,
            people,
            plans,
            dates,
        } = offer;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Task title")
                .default_value(title.to_owned())
        });
        let due = cx.new(|cx| InputState::new(window, cx).placeholder("Due date"));
        let day = cx.new(|cx| {
            let label = ("new-issue-due", "Due date");
            DayField::new(label, due.clone(), Rc::new(|_| true), window, cx).clearable()
        });
        let typed = cx.subscribe_in(&due, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) && this.due(cx).is_ok() {
                this.late = None;
                cx.notify();
            }
        });
        let picked = cx.subscribe_in(&day, window, |this, _, event, window, cx| match event {
            DayEvent::Picked => {
                this.late = None;
                cx.notify();
            }
            DayEvent::Enter => this.submit(window, cx),
        });
        let events = cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.blank = input.read(cx).value().trim().is_empty();
                    if !this.blank {
                        this.error = None;
                    }
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        input.update(cx, |input, cx| input.focus(window, cx));
        let stop = |cx: &mut Context<Self>| cx.focus_handle().tab_stop(true);
        let chips = (0..statuses.len() + people.len() + plans.len())
            .map(|_| stop(cx))
            .collect();
        Self {
            project,
            title: input,
            state: start.min(statuses.len().saturating_sub(1)),
            statuses,
            assignee: people.iter().any(|p| p.user == me).then_some(me),
            people,
            plans,
            milestone: None,
            release: None,
            due,
            day,
            dates,
            blank: title.trim().is_empty(),
            close: stop(cx),
            chips,
            cancel: stop(cx),
            create: stop(cx),
            error: None,
            late: None,
            _events: [events, typed, picked],
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().trim().to_owned();
        let state = self.statuses.get(self.state).map(|status| status.id);
        let (Some(state), false) = (state, title.is_empty()) else {
            self.error = Some("Give the task a title.");
            self.title.update(cx, |title, cx| title.focus(window, cx));
            cx.notify();
            return;
        };
        let Ok(due) = self.due(cx) else {
            self.late = Some("Pick a day, or type one such as Dec 31.");
            self.day.update(cx, |day, cx| day.mark_wrong(true, cx));
            self.due.update(cx, |due, cx| due.focus(window, cx));
            return cx.notify();
        };
        cx.emit(Submitted {
            title,
            state,
            assignee: self.assignee,
            due,
            milestone: self.milestone,
            release: self.release,
        });
    }

    /// The day in the field, if there is one.
    fn due(&self, cx: &App) -> Result<Option<Day>, DomainError> {
        match self.due.read(cx).value().trim() {
            "" => Ok(None),
            due => parse_day(due, today()).map(Some),
        }
    }

    /// Tab stays inside the modal, in the order it is drawn.
    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let mut stops = vec![self.close.clone(), self.title.focus_handle(cx)];
        let first = self.statuses.len() + self.people.len();
        stops.extend(self.chips[..first].iter().cloned());
        let due = stops.len();
        if self.dates {
            stops.push(self.due.focus_handle(cx));
        }
        stops.extend(self.chips[first..].iter().cloned());
        stops.extend([self.cancel.clone(), self.create.clone()]);
        let away = if self.day.read(cx).is_open() { due } else { 1 };
        let at = stops
            .iter()
            .position(|stop| stop.contains_focused(window, cx))
            .unwrap_or(away);
        let count = stops.len().cast_signed();
        let next = (at.cast_signed() + step).rem_euclid(count).cast_unsigned();
        stops[next].focus(window, cx);
    }

    fn header(&self, p: &theme::Palette) -> Div {
        let page = tokens::page(p.mode);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(16.))
            .px(px(18.))
            .text_size(px(12.5))
            .text_color(page.mu)
            .child(self.project.clone())
            .child(ui::icon(Icon::Chevron, 12., page.mu))
            .child(div().text_color(page.tx2).child("New task"))
            .child(div().flex_1())
            .child(
                Button::new("new-issue-close")
                    .debug_selector(|| "new-issue-close".to_owned())
                    .ghost()
                    .accessibility_label("Close")
                    .track_focus(&self.close)
                    .flex_none()
                    .size(px(28.))
                    .px_0()
                    .rounded(px(8.))
                    .child(ui::icon(Icon::X, 15., page.mu))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Dismiss), cx)),
            )
    }

    /// The statuses as 8 px dots with their names, the chosen one ringed in `pri`.
    fn status_chips(&self, p: &theme::Palette, cx: &mut Context<Self>) -> Div {
        let chips = self.statuses.iter().enumerate().map(|(at, status)| {
            chip(
                ("start", at),
                format!("start-{}", status.name),
                format!("Start in {}", status.name),
                at == self.state,
                &self.chips[at],
                p,
            )
            .px(px(10.))
            .rounded(px(8.))
            .child(
                div()
                    .flex_none()
                    .size(px(8.))
                    .rounded_full()
                    .bg(status.look.colour(p)),
            )
            .child(status.name.clone())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state = at;
                cx.notify();
            }))
        });
        div().flex().flex_wrap().gap(px(6.)).children(chips)
    }

    /// The members as round chips with their avatar and first name. Picking the chosen one
    /// again leaves the task unassigned.
    fn people_chips(&self, p: &theme::Palette, cx: &mut Context<Self>) -> Div {
        let offset = self.statuses.len();
        let chips = self.people.iter().enumerate().map(|(at, person)| {
            let user = person.user;
            let on = self.assignee == Some(user);
            let first = person
                .name
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned();
            chip(
                ("assign", at),
                format!("assign-{first}"),
                format!("Assign to {}", person.name),
                on,
                &self.chips[offset + at],
                p,
            )
            .pl(px(4.))
            .pr(px(10.))
            .rounded_full()
            .child(ui::avatar(&person.name, Some(person.slot), 22., p))
            .child(first)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.assignee = (!on).then_some(user);
                cx.notify();
            }))
        });
        div().flex().flex_wrap().gap(px(6.)).children(chips)
    }

    /// The milestones or the releases as chips; picking the chosen one again takes it back. None
    /// while the project has none of that kind.
    fn plan_chips(
        &self,
        kind: MilestoneKind,
        p: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let page = tokens::page(p.mode);
        let (title, icon, chosen) = match kind {
            MilestoneKind::Goal => ("Milestone", Icon::Flag, self.milestone),
            MilestoneKind::Release => ("Release", Icon::Release, self.release),
        };
        let offset = self.statuses.len() + self.people.len();
        let plans = self.plans.iter().enumerate();
        let chips: Vec<_> = plans
            .filter(|(_, plan)| plan.kind == kind)
            .map(|(at, plan)| {
                let id = plan.id;
                let on = chosen == Some(id);
                chip(
                    ("plan", at),
                    format!("plan-{}", plan.name),
                    format!("{title} {}", plan.name),
                    on,
                    &self.chips[offset + at],
                    p,
                )
                .max_w(px(220.))
                .px(px(10.))
                .rounded(px(8.))
                .child(ui::icon(icon, 13., page.mu))
                .child(div().min_w_0().truncate().child(plan.name.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = (!on).then_some(id);
                    match kind {
                        MilestoneKind::Goal => this.milestone = next,
                        MilestoneKind::Release => this.release = next,
                    }
                    cx.notify();
                }))
            })
            .collect();
        (!chips.is_empty())
            .then(|| part(title, &page).child(div().flex().flex_wrap().gap(px(6.)).children(chips)))
    }

    fn footer(&self, p: &theme::Palette, cx: &mut Context<Self>) -> Div {
        let page = tokens::page(p.mode);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .py(px(12.))
            .px(px(18.))
            .border_t_1()
            .border_color(page.b1)
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child("Enter to create"),
            )
            .child(
                ui::sheet_button("cancel-issue", "Cancel", false, p)
                    .track_focus(&self.cancel)
                    .font_weight(FontWeight::NORMAL)
                    .child(ui::words("Cancel"))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Dismiss), cx)),
            )
            .child(
                ui::sheet_button("submit-issue", "Create task", true, p)
                    .track_focus(&self.create)
                    .px(px(14.))
                    .opacity(if self.blank { 0.4 } else { 1. })
                    .child(ui::words("Create task"))
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }
}

/// A named part of the modal; what it holds goes under its name.
fn part(title: &'static str, page: &tokens::PageColors) -> Div {
    div().flex().flex_col().gap(px(6.)).child(
        div()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.mu)
            .child(title),
    )
}

/// A 30 px chip that picks one option: `pri` edge and `seg` fill when chosen (`Main.dc.html:309`).
fn chip(
    id: (&'static str, usize),
    selector: String,
    label: String,
    on: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .aria_toggled(Toggled::from(on))
        .track_focus(focus)
        .h(px(30.))
        .flex()
        .items_center()
        .gap(px(6.))
        .border_1()
        .border_color(if on { page.pri } else { page.b2 })
        .bg(if on { page.seg } else { page.card })
        .text_size(px(12.5))
        .text_color(page.tx)
        .clickable()
        .focus_visible(|style| style.border_color(tokens::FOCUS_RING))
}

impl Render for NewIssue {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let title = Styled::h(
            Input::new(&self.title)
                .aria_label("Task title")
                .appearance(false),
            px(40.),
        )
        // The design's bare input: no padding of its own.
        .px_0()
        .text_size(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx);
        let late = self.late;
        let body = div()
            .id("new-issue-body")
            .max_h(window.viewport_size().height * 0.7)
            .overflow_y_scroll()
            .pt(px(10.))
            .px(px(18.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(title)
            .when_some(self.error, |body, error| {
                body.child(ui::field_error("issue-error", error, &p))
            })
            .child(part("Status", &page).child(self.status_chips(&p, cx)))
            .when(!self.people.is_empty(), |body| {
                body.child(part("Assignee", &page).child(self.people_chips(&p, cx)))
            })
            .when(self.dates, |body| {
                body.child(
                    part("Due date", &page)
                        .child(div().max_w(px(220.)).child(self.day.clone()))
                        .children(late.map(|late| ui::field_error("issue-late", late, &p))),
                )
            })
            .children(self.plan_chips(MilestoneKind::Goal, &p, cx))
            .children(self.plan_chips(MilestoneKind::Release, &p, cx));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .bg(page.modal_scrim)
            .occlude()
            .child(
                div()
                    .id("new-issue")
                    .role(Role::Dialog)
                    .aria_label("New task")
                    .key_context(CONTEXT)
                    .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                        this.cycle(1, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                        this.cycle(-1, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &SubmitIssue, window, cx| {
                        this.submit(window, cx);
                    }))
                    // A title already typed is not thrown away by a stray press.
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        if this.blank && !this.day.read(cx).is_open() {
                            window.dispatch_action(Box::new(Dismiss), cx);
                        }
                    }))
                    .w_full()
                    .max_w(px(480.))
                    .rounded(px(16.))
                    .bg(page.card)
                    .border_1()
                    .border_color(page.b1)
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
                    ])
                    .flex()
                    .flex_col()
                    .child(self.header(&p))
                    .child(body)
                    .child(self.footer(&p, cx)),
            )
    }
}
