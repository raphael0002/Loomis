//! The New task modal (`Main.dc.html:301-318`): where the task goes, its title, the status it
//! starts in and who it is for. Enter in the title or Ctrl+Enter anywhere creates, as Create task
//! does; Esc, Close and Cancel put it away.
use crate::scale::px;
use domain::{UserId, WorkflowStateId};
use gpui_kit::{
    BoxShadow, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Role, SharedString,
    Stateful, Subscription, Toggled, Window, actions,
    component::{
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
};

use super::{Dismiss, FocusNext, FocusPrevious};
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
    pub(super) slot: usize,
}

pub(super) struct NewIssue {
    project: SharedString,
    title: Entity<InputState>,
    statuses: Vec<Status>,
    state: usize,
    people: Vec<Person>,
    assignee: Option<UserId>,
    /// Whether the title holds only spaces: Create task fades.
    blank: bool,
    close: FocusHandle,
    /// One per status chip, then one per person.
    chips: Vec<FocusHandle>,
    cancel: FocusHandle,
    create: FocusHandle,
    error: Option<&'static str>,
    _events: Subscription,
}

impl EventEmitter<Submitted> for NewIssue {}

impl NewIssue {
    /// `statuses` are in board order, the task starting in the one at `start`; it goes to `me`
    /// when they are among `people`.
    pub(super) fn new(
        project: SharedString,
        (title, statuses, start): (&str, Vec<Status>, usize),
        people: Vec<Person>,
        me: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Task title")
                .default_value(title.to_owned())
        });
        let events = cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.blank = input.read(cx).value().trim().is_empty();
                    this.error = None;
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        input.update(cx, |input, cx| input.focus(window, cx));
        let stop = |cx: &mut Context<Self>| cx.focus_handle().tab_stop(true);
        let chips = (0..statuses.len() + people.len())
            .map(|_| stop(cx))
            .collect();
        Self {
            project,
            title: input,
            state: start.min(statuses.len().saturating_sub(1)),
            statuses,
            assignee: people.iter().any(|p| p.user == me).then_some(me),
            people,
            blank: title.trim().is_empty(),
            close: stop(cx),
            chips,
            cancel: stop(cx),
            create: stop(cx),
            error: None,
            _events: events,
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
        cx.emit(Submitted {
            title,
            state,
            assignee: self.assignee,
        });
    }

    /// Tab stays inside the modal, in the order it is drawn.
    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let mut stops = vec![self.close.clone(), self.title.focus_handle(cx)];
        stops.extend(self.chips.iter().cloned());
        stops.extend([self.cancel.clone(), self.create.clone()]);
        let at = stops
            .iter()
            .position(|stop| stop.contains_focused(window, cx))
            .unwrap_or(1);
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
            let (fill, ink) = tokens::avatar(person.slot, p.mode);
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
            .child(
                ui::avatar(&person.name, 22., false, p)
                    .bg(fill)
                    .text_color(ink)
                    .text_size(px(9.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(first)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.assignee = (!on).then_some(user);
                cx.notify();
            }))
        });
        div().flex().flex_wrap().gap(px(6.)).children(chips)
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
        .cursor_pointer()
        .focus_visible(|style| style.border_color(tokens::FOCUS_RING))
}

impl Render for NewIssue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let body = div()
            .pt(px(10.))
            .px(px(18.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title)
            .when_some(self.error, |body, error| {
                body.child(ui::field_error("issue-error", error, &p))
            })
            .child(self.status_chips(&p, cx))
            .child(self.people_chips(&p, cx));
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
                        if this.blank {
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
