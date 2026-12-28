//! The chosen task's details beside the conversation: what it is and its status, its properties,
//! which open the same pickers as the task's sheet, and parts that fold: its description,
//! sub-tasks, files, time, GitHub links and the people in the thread.
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use domain::{Action, IssueId, NotificationId, StatusCategory, UserId};
use gpui_kit::{
    AnimationExt, AnyElement, BoxShadow, Context, Div, Entity, FocusHandle, FontWeight,
    MouseDownEvent, Pixels, Rgba, Role, ScrollHandle, SharedString, SpringAnimation, Stateful,
    canvas,
    component::{
        input::InputState,
        scroll::{Scrollbar, ScrollbarMode},
    },
    div, fill, linear_color_stop, linear_gradient, point,
    prelude::*,
    transparent_black,
};

use super::Person;
use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::{self, StatusLook},
    ui::{self, tokens},
    views::{Workspace, files, github, planning::issue_key, scroll, status, team, time::Run},
};

mod head;
mod parts;
mod properties;

/// The panel's part of the page beside the conversation, and its least and greatest width.
const SHARE: f32 = 0.29;
const NARROW: f32 = 280.;
const WIDE: f32 = 340.;
/// The soft edge over what is still below.
const EDGE: f32 = 28.;

/// A part of the panel that folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::views) enum Part {
    More,
    Description,
    Subtasks,
    Files,
    Time,
    Links,
    People,
}

impl Part {
    const fn name(self) -> &'static str {
        match self {
            Self::More => "Planning",
            Self::Description => "Description",
            Self::Subtasks => "Sub-tasks",
            Self::Files => "Files",
            Self::Time => "Time logged",
            Self::Links => "GitHub",
            Self::People => "In this thread",
        }
    }
}

/// What the panel keeps between draws. All but its scroll and focus are the shown task's.
pub(in crate::views) struct State {
    scroll: ScrollHandle,
    body: FocusHandle,
    issue: Option<IssueId>,
    /// The parts shown at full length.
    whole: HashSet<Part>,
    /// The new sub-task's title, while one is being added.
    subtask: Option<Entity<InputState>>,
    /// The control last brought into view.
    followed: Rc<RefCell<Option<FocusHandle>>>,
}

impl State {
    pub(in crate::views) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            body: cx.focus_handle(),
            issue: None,
            whole: HashSet::new(),
            subtask: None,
            followed: Rc::default(),
        }
    }

    /// Another task starts at its top, with nothing opened up.
    fn show(&mut self, issue: IssueId) {
        if self.issue.replace(issue) != Some(issue) {
            self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
            self.whole.clear();
            self.subtask = None;
        }
    }
}

/// Someone who wrote in the thread, or has the task.
struct Speaker {
    user: UserId,
    who: Person,
    /// "Lead", "Member · Assignee"
    role: String,
    /// "Online", "Last seen 2h ago"; empty for a former member.
    status: String,
    /// When they last wrote.
    said: Option<i64>,
    /// A press opens the conversation with them.
    writes: bool,
}

struct Sub {
    id: IssueId,
    /// "WEB-3 Fix login"
    label: String,
    title: String,
    done: bool,
    may_edit: bool,
}

struct Time {
    logged: u32,
    /// The part of `logged` that is this person's.
    mine: u32,
    /// This person's timer on the task, and its clock.
    run: Run,
    seconds: u64,
}

/// What this person may do to the task.
struct May {
    edit: bool,
    /// Add sub-tasks.
    add: bool,
    /// Add files.
    attach: bool,
}

pub(in crate::views) struct Details {
    issue: IssueId,
    notification: NotificationId,
    read: bool,
    may: May,
    key: String,
    title: String,
    project: String,
    colour: Rgba,
    status: String,
    look: Option<StatusLook>,
    properties: properties::Values,
    description: String,
    subs: Vec<Sub>,
    /// Sub-tasks done, and how many count.
    counted: (u32, u32),
    files: Vec<files::Item>,
    time: Time,
    links: Vec<github::Line>,
    people: Vec<Speaker>,
}

impl Details {
    /// `None` while the issue is unknown here.
    pub(in crate::views) fn read(
        this: &Workspace,
        issue: IssueId,
        notification: NotificationId,
        talk: &super::Conversation,
    ) -> Option<Self> {
        // Each of these reads the model itself, so none runs while it is held below.
        let [edit, create, attach] = [Action::EditIssue, Action::CreateIssue, Action::Comment]
            .map(|action| this.may(issue, action));
        let (subs, counted) = subs_of(this, issue);
        let (people, files) = (people_of(this, issue)?, this.task_files(issue));
        let timer = this.timer_card();
        let run = if timer.issue == Some(issue) {
            timer.run
        } else {
            Run::Off
        };
        let model = this.engine.model();
        let row = model.issue(issue)?;
        let mine = model.time_entries(issue).into_iter();
        Some(Self {
            issue,
            notification,
            read: model.notification(notification).is_none_or(|row| row.read),
            may: May {
                edit,
                add: edit && create && !row.archived,
                attach,
            },
            key: talk.key.clone(),
            title: talk.title.clone(),
            project: talk.project.clone(),
            colour: talk.colour,
            status: talk.status.clone(),
            look: talk.look,
            properties: properties::Values::read(&model, row, talk),
            description: row.description_md.trim().to_owned(),
            subs,
            counted,
            files,
            time: Time {
                logged: row.logged_minutes,
                mine: mine.map(|entry| u32::from(entry.minutes)).sum(),
                run,
                seconds: timer.seconds,
            },
            links: github::section(&model, row),
            people,
        })
    }
}

/// `issue`'s sub-tasks, and how many of them are done and count, as its card counts them.
fn subs_of(this: &Workspace, issue: IssueId) -> (Vec<Sub>, (u32, u32)) {
    let mut counted = (0, 0);
    let mut subs: Vec<Sub> = {
        let model = this.engine.model();
        let categories: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let project = model.issue(issue).map(|row| row.project);
        let subs = model.sub_issues(issue).into_iter();
        subs.filter(|sub| Some(sub.project) == project && !sub.archived && !sub.triage)
            .map(|sub| {
                let category = categories.get(&sub.state).copied();
                let (done, counts) = category.map_or((0, 0), domain::progress_step);
                counted = (counted.0 + done, counted.1 + counts);
                Sub {
                    id: sub.id,
                    label: format!("{} {}", issue_key(&model, sub), sub.title),
                    title: sub.title.clone(),
                    done: category == Some(StatusCategory::Done),
                    may_edit: false,
                }
            })
            .collect()
    };
    for sub in &mut subs {
        sub.may_edit = this.may(sub.id, Action::EditIssue);
    }
    (subs, counted)
}

/// Who wrote in `issue`'s thread, in the order they first did, and whoever has the task.
fn people_of(this: &Workspace, issue: IssueId) -> Option<Vec<Speaker>> {
    let mut people: Vec<Speaker> = {
        let model = this.engine.model();
        let row = model.issue(issue)?;
        let mut said: Vec<(UserId, Option<i64>)> = Vec::new();
        for comment in model.comments(issue).into_iter().filter(|c| !c.archived) {
            match said.iter_mut().find(|(user, _)| *user == comment.author) {
                Some((_, last)) => *last = (*last).max(Some(comment.created_ms)),
                None => said.push((comment.author, Some(comment.created_ms))),
            }
        }
        if let Some(user) = row.assignee
            && !said.iter().any(|(who, _)| *who == user)
        {
            said.push((user, None));
        }
        let slots = super::avatar_slots(&model);
        let speaker = |(user, said)| {
            let role = model.project_role(row.project, user).map(team::role_name);
            let assignee = (row.assignee == Some(user)).then_some("Assignee");
            let roles: Vec<_> = role.into_iter().chain(assignee).collect();
            let known = model.member(user).is_some();
            let status = known.then(|| status::words(&model.status(user)));
            Speaker {
                user,
                who: super::person(&model, &slots, user),
                role: roles.join(" · "),
                status: status.unwrap_or_default(),
                said,
                writes: known && user != model.me(),
            }
        };
        said.into_iter().map(speaker).collect()
    };
    for speaker in &mut people {
        speaker.writes = speaker.writes && this.may_message(speaker.user);
    }
    Some(people)
}

/// The aside, easing in and out. `floating` lays it over the conversation, where a press beside
/// it closes it; otherwise it makes room for itself in a page `room` wide.
pub(in crate::views) fn aside(
    this: &mut Workspace,
    details: Option<Details>,
    (open, floating): (bool, bool),
    room: f32,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let page = tokens::page(p.mode);
    let width = if floating {
        WIDE.min(room)
    } else {
        (room * SHARE).clamp(NARROW, WIDE)
    };
    let panel = details.map(|details| {
        panel(this, details, width, p, cx).when(floating, |panel| {
            panel
                .occlude()
                .shadow(vec![
                    BoxShadow::new(px(-24.), px(0.), page.sheet_sh.into()).blur_radius(px(48.)),
                ])
                .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.press_beside_details(event.position, cx);
                }))
        })
    });
    let shown = if open { 1. } else { 0. };
    let spring = SpringAnimation::new(motion::EXPAND_SPRING)
        .to(shown)
        .from(shown)
        .with_epsilon(0.001);
    div()
        .flex_none()
        .h_full()
        .when(!floating, gpui_kit::Styled::overflow_hidden)
        .children(panel)
        .with_spring("inbox-aside-room", spring, move |room, t| {
            if floating {
                let off = px(width * (t - 1.));
                room.absolute().top_0().bottom_0().right(off)
            } else {
                room.w(px(width * t))
            }
        })
}

fn panel(
    this: &mut Workspace,
    details: Details,
    width: f32,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let issue = details.issue;
    let kept = this.inbox.as_mut().map(|inbox| {
        inbox.aside.show(issue);
        let state = &inbox.aside;
        let followed = Rc::clone(&state.followed);
        (state.scroll.clone(), state.body.clone(), followed)
    });
    let head = head::head(this, &details, p, cx);
    let everyday = properties::everyday(this, &details, p, cx);
    let more = properties::more(this, &details, p, cx);
    let parts = parts::all(this, details, p, cx);
    let panel = div()
        .id("inbox-aside")
        .debug_selector(|| "inbox-aside".to_owned())
        .role(Role::Complementary)
        .aria_label("Task details")
        .w(px(width))
        .h_full()
        .border_l_1()
        .border_color(page.b1)
        .bg(page.soft)
        .flex()
        .flex_col()
        .child(head);
    let panel = files::takes_files(panel, issue, &page, cx);
    let Some((scroll, body, followed)) = kept else {
        return panel;
    };
    let list = div()
        .id("inbox-aside-body")
        .size_full()
        .track_focus(&body)
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .pb(px(12.))
        .flex()
        .flex_col()
        .child(everyday)
        .child(more)
        .children(parts);
    let body = div()
        .flex_1()
        .min_h_0()
        .relative()
        .child(list)
        .child(edge(scroll.clone(), body, followed, page.soft))
        // It draws nothing while all of it fits.
        .child(Scrollbar::vertical(&scroll).mode(ScrollbarMode::Always));
    scroll::keys(panel.child(body), &scroll, cx)
}

/// What lies over the end of the scrolled part: a soft edge while more is below. It is laid out
/// after the rows, so it also brings the control the keyboard went to into view.
fn edge(
    scroll: ScrollHandle,
    body: FocusHandle,
    followed: Rc<RefCell<Option<FocusHandle>>>,
    colour: Rgba,
) -> impl IntoElement {
    let below = scroll.clone();
    canvas(
        move |_, window, cx| {
            let focused = window.focused(cx);
            if *followed.borrow() == focused {
                return;
            }
            let inside = body.contains_focused(window, cx) && window.last_input_was_keyboard();
            let at = focused.as_ref().filter(|_| inside).and_then(spots::held);
            *followed.borrow_mut() = focused;
            let Some(at) = at else {
                return;
            };
            let view = scroll.bounds();
            let up = (view.top() + px(8.) - at.top()).max(Pixels::ZERO);
            let down = (at.bottom() + px(EDGE) - view.bottom()).max(Pixels::ZERO);
            if up > Pixels::ZERO || down > Pixels::ZERO {
                let (now, most) = (scroll.offset(), scroll.max_offset().y);
                let y = (now.y + up - down).clamp(-most, Pixels::ZERO);
                scroll.set_offset(point(now.x, y));
                window.request_animation_frame();
            }
        },
        move |bounds, (), window, _| {
            if below.offset().y > px(1.) - below.max_offset().y {
                let fade = linear_gradient(
                    180.,
                    linear_color_stop(colour.opacity(0.), 0.),
                    linear_color_stop(colour, 1.),
                );
                window.paint_quad(fill(bounds, fade));
            }
        },
    )
    .absolute()
    .bottom_0()
    .left_0()
    .right_0()
    .h(px(EDGE))
}

/// Something to press: `hov` under the pointer, fainter while pressed, ringed for the keyboard.
/// A popup it opens stands under it.
fn pressable(
    id: impl Into<SharedString>,
    role: Role,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    hov: Rgba,
) -> Stateful<Div> {
    let id = id.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(role)
        .aria_label(label)
        .track_focus(focus)
        .relative()
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(move |row| row.bg(hov))
        .active(|row| row.opacity(tokens::PRESSED))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .child(spots::spot(Some(focus)))
}

/// One part under a hairline: its name, which folds it, a figure at its end, a button of its own
/// (`extra`), and what is in it.
fn part(
    this: &mut Workspace,
    which: Part,
    (figure, extra): (Option<String>, Option<AnyElement>),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
    body: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> AnyElement,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let name = which.name();
    let open = !this.details_folded.contains(&which);
    let id = SharedString::from(format!("inbox-part-{name}"));
    let focus = this.sidebar.keyed(&id, cx);
    let label = match &figure {
        Some(figure) => format!("{name}, {figure}"),
        None => name.to_owned(),
    };
    let figure = figure.map(|figure| {
        div()
            .flex_none()
            .font_features(theme::tabular())
            .text_size(px(12.))
            .text_color(page.mu)
            .child(figure)
    });
    let words = div()
        .min_w_0()
        .truncate()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(name);
    let turn = SharedString::from(format!("inbox-part-turn-{name}"));
    let title = pressable(id, Role::Button, label, &focus, page.seg)
        .aria_expanded(open)
        .flex_1()
        .min_w_0()
        .h(px(28.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(4.))
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.details_folded.remove(&which) {
                this.details_folded.insert(which);
            }
            cx.notify();
        }))
        .child(words)
        .child(motion::fold(turn, open, 12., page.mu))
        .child(div().flex_1())
        .children(figure);
    let head = div().flex().items_center().gap(px(2.)).child(title);
    let body = open.then(|| body(this, cx));
    div()
        .flex_none()
        .mx(px(8.))
        .py(px(8.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(head.children(extra))
        .children(body)
        .into_any_element()
}

/// A quiet button among the rows: "Show more", "Add sub-task".
fn quiet_button(
    this: &mut Workspace,
    id: &'static str,
    label: impl Into<SharedString>,
    glyph: Option<Icon>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let label = label.into();
    let focus = this.sidebar.keyed(&id.into(), cx);
    pressable(id, Role::Button, label.clone(), &focus, page.seg)
        .h(px(28.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(9.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .children(glyph.map(|glyph| ui::icon(glyph, 13., page.mu)))
        .child(label)
}

/// A thin bar. Its id keeps its parts' springs apart from the other bars'.
fn meter(id: &'static str, parts: &[(f32, Rgba)], p: &theme::Palette) -> Stateful<Div> {
    let bar = div().id(id).mx(px(8.)).my(px(4.));
    bar.child(ui::meter(parts, p))
}
