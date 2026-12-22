//! Pieces the Sprints and Backlog pages draw alike: the team, the figures under the title, the
//! search field and the parts of a task's row (`Sprints.dc.html`, `Backlog.dc.html`).
use domain::{Day, IssueId, MembershipStatus, Priority, ProjectId, UserId};
use gpui_kit::{
    App, BoxShadow, Div, Entity, Focusable as _, FontWeight, Rgba, Role, SharedString, Stateful,
    Window,
    component::input::{Input, InputState},
    div,
    prelude::*,
    transparent_black,
};

use super::{
    super::{
        Workspace,
        conversation::initials,
        panel::{Property, priority_label},
        planning::{date_text, points_text},
        project_header::avatar_slots,
    },
    lines::Line,
};
use crate::{
    components::priority::bar_colours,
    icons::Icon,
    scale::{design, px},
    spots,
    theme::{self, Palette},
    ui::{self, tokens},
};

/// Row heights on both pages.
pub(in crate::views) const ROW: f32 = 44.;
/// How many faces the team pill shows before "+N".
const FACES: usize = 4;

/// Someone tasks can be given to.
#[derive(Clone, PartialEq, Eq)]
pub(in crate::views) struct Person {
    pub(in crate::views) user: UserId,
    pub(in crate::views) name: String,
    pub(in crate::views) slot: Option<usize>,
}

impl Person {
    pub(in crate::views) fn first_name(&self) -> String {
        self.name
            .split_whitespace()
            .next()
            .unwrap_or(&self.name)
            .to_owned()
    }
}

impl Workspace {
    /// The width of the page beside the sidebar, for what the design hides or stacks when narrow.
    pub(in crate::views) fn page_width(&self, window: &Window) -> f32 {
        design(window.viewport_size().width) - if self.prefs.hidden() { 68. } else { self.width }
    }

    /// The project's people in join order.
    fn project_team(&self, project: ProjectId) -> Vec<Person> {
        let model = self.engine.model();
        let slots = avatar_slots(&model);
        let mut team: Vec<Person> = model
            .members()
            .filter(|m| {
                m.status == MembershipStatus::Active
                    && model.project_role(project, m.user).is_some()
            })
            .map(|m| Person {
                user: m.user,
                name: m.name.clone(),
                slot: slots.get(&m.user).copied(),
            })
            .collect();
        team.sort_unstable_by_key(|person| person.user);
        team
    }
}

/// The first four faces, 3 px over each other, then "+3" (`Sprints.dc.html`, header).
pub(in crate::views) fn team(
    this: &Workspace,
    project: ProjectId,
    id: &'static str,
    p: &Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let team = this.project_team(project);
    let count = team.len();
    let faces = team.iter().take(FACES).enumerate().map(|(at, person)| {
        initials(&person.name, person.slot, 24., 9.1, p)
            .when(at > 0, |face| face.ml(px(-3.)))
            .shadow(vec![
                BoxShadow::new(px(0.), px(0.), page.seg.into()).spread_radius(px(2.)),
            ])
    });
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(if count == 1 {
            "1 person".to_owned()
        } else {
            format!("{count} people")
        })
        .h(px(34.))
        .pl(px(5.))
        .pr(px(9.))
        .rounded_full()
        .bg(page.seg)
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex().children(faces))
        .when(count > FACES, |pill| {
            pill.child(
                div()
                    .text_size(px(12.5))
                    .text_color(page.tx3)
                    .child(format!("+{}", count - FACES)),
            )
        })
}

/// The page's name, 24 px semibold on a 30 px line.
pub(in crate::views) fn title(
    id: &'static str,
    text: String,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Heading)
        .aria_label(SharedString::from(text.clone()))
        .text_size(px(24.))
        .line_height(px(30.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(text)
}

/// One figure of the strip under the title.
pub(in crate::views) struct Figure {
    pub(in crate::views) name: SharedString,
    pub(in crate::views) meta: String,
    pub(in crate::views) meta_ink: Rgba,
    pub(in crate::views) value: String,
    /// The meter's parts, each a share of the whole.
    pub(in crate::views) parts: Vec<(f32, Rgba)>,
    pub(in crate::views) mark: Option<f32>,
}

/// The figures side by side.
pub(in crate::views) fn figures(
    id: &'static str,
    label: &'static str,
    figures: impl IntoIterator<Item = Figure>,
    p: &Palette,
) -> Stateful<Div> {
    let tx = tokens::page(p.mode).tx;
    ui::strip(id, p)
        .role(Role::Group)
        .aria_label(label)
        .children(figures.into_iter().map(|figure| {
            let mark = figure.mark.map(|at| (at, tx));
            let track = ui::meter_marked(&figure.parts, mark.as_slice(), p);
            let detail = (figure.meta, figure.meta_ink);
            ui::stat(figure.name, figure.value, detail, track, p)
        }))
}

/// `border: 1px solid b1; border-radius: 14px; background: card`.
pub(in crate::views) fn card(page: &tokens::PageColors) -> Div {
    div()
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
}

/// A card's name over what it says of itself, and room for its control at the right.
pub(in crate::views) fn card_head(
    title: &str,
    sub: Option<Stateful<Div>>,
    page: &tokens::PageColors,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(12.))
        .gap_y(px(8.))
        .min_h(px(30.))
        .child(
            div()
                .flex_1()
                .min_w(px(140.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .id(SharedString::from(format!("heading-{title}")))
                        .role(Role::Heading)
                        .aria_label(SharedString::from(title.to_owned()))
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(title.to_owned()),
                )
                .children(sub),
        )
}

/// The muted line under a card's name.
pub(in crate::views) fn sub(
    id: &'static str,
    text: impl Into<SharedString>,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text.clone())
        .font_features(theme::tabular())
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(text)
}

/// The soft ring round a field while it is typed in (`.sf:focus-within`).
pub(in crate::views) fn typing_ring(page: &tokens::PageColors) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), page.acc.opacity(0.15).into()).spread_radius(px(3.))]
}

/// `width` at most and 150 at least, the glyph then the field.
pub(in crate::views) fn search_field(
    (id, label): (&'static str, &'static str),
    (search, width): (&Entity<InputState>, f32),
    window: &Window,
    page: &tokens::PageColors,
    cx: &App,
) -> Div {
    let typing = search.focus_handle(cx).is_focused(window);
    div()
        .debug_selector(move || id.to_owned())
        .flex_shrink(1.)
        .w(px(width))
        .min_w(px(150.))
        .h(px(36.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(if typing { page.acc } else { page.b2 })
        .when(typing, |field| field.shadow(typing_ring(page)))
        .bg(page.card)
        .child(ui::icon(Icon::Search, 15., page.mu))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(search)
                    .aria_label(label)
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.)),
            ),
        )
}

/// "Nothing here", and what to try.
pub(in crate::views) fn nothing(
    head: &'static str,
    text: &'static str,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(head)
        .role(Role::Label)
        .aria_label(format!("{head}. {text}"))
        .py(px(44.))
        .px(px(20.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(head),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(page.mu)
                .text_center()
                .child(text),
        )
}

/// A person's initials, or a dashed "?" for nobody.
pub(in crate::views) fn face(who: Option<&Person>, size: f32, text: f32, p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    who.map_or_else(
        || {
            div()
                .flex_none()
                .size(px(size))
                .rounded_full()
                .border(px(1.5))
                .border_dashed()
                .border_color(page.b4)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(text))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.mu2)
                .child("?")
        },
        |person| initials(&person.name, person.slot, size, text, p),
    )
}

/// A task's line: 44 px under a hairline, a ring inside it while the keyboard is on it.
pub(in crate::views) fn row(
    id: SharedString,
    (role, label): (Role, String),
    line: &Line,
    (pad, picked): (f32, bool),
) -> Stateful<Div> {
    let page = tokens::page(line.p.mode);
    div()
        .id(id)
        .group("task-row")
        .role(role)
        .aria_label(label)
        .track_focus(line.focus)
        .relative()
        .w_full()
        .h(px(ROW))
        .px(px(pad))
        .flex()
        .items_center()
        .gap(px(10.))
        .border_t_1()
        .border_color(page.line)
        .cursor_pointer()
        .when(picked, |row| row.bg(page.row_sel))
        .hover(move |row| row.bg(page.row_hov_card))
        .focus_visible(move |row| {
            row.shadow(vec![
                BoxShadow::new(px(0.), px(0.), tokens::FOCUS_RING.into())
                    .spread_radius(px(2.))
                    .inset(),
            ])
        })
        .child(spots::spot(Some(line.focus)))
}

/// Shows while the pointer or the keyboard is on the row.
pub(in crate::views) fn on_hover<E: Styled + InteractiveElement>(part: E, focused: bool) -> E {
    if focused {
        part
    } else {
        part.opacity(0.)
            .group_hover("task-row", |part| part.opacity(1.))
    }
}

/// The grip, seen under the pointer.
pub(in crate::views) fn grip(focused: bool, page: &tokens::PageColors) -> Div {
    on_hover(
        div()
            .flex_none()
            .w(px(14.))
            .mr(px(-6.))
            .child(ui::icon(Icon::Grip, 14., page.mu2)),
        focused,
    )
}

/// A task's key, 62 px wide.
pub(in crate::views) fn key(text: &str, page: &tokens::PageColors) -> Div {
    super::mono(text.to_owned(), 12.)
        .flex_none()
        .w(px(62.))
        .text_color(page.mu)
}

/// A task's title and "Tracking" while your timer runs on it.
pub(in crate::views) fn task_title(
    title: &str,
    (done, tracking): (bool, bool),
    page: &tokens::PageColors,
) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if done { page.mu } else { page.tx })
                .child(title.to_owned()),
        )
        .when(tracking, |cell| {
            cell.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.))
                    .text_color(page.ok_fg)
                    .child(div().size(px(7.)).rounded_full().bg(tokens::MARK_DONE))
                    .child("Tracking"),
            )
        })
}

/// The task's first label, outlined, without its colour.
pub(in crate::views) fn chip(label: &str, page: &tokens::PageColors) -> Div {
    div()
        .flex_none()
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .border_1()
        .border_color(page.b2)
        .text_size(px(11.5))
        .text_color(page.tx3)
        .child(label.to_owned())
}

/// A part of a row that opens the picker for one property of the row's task. The keyboard has a
/// key for each, so it is no Tab stop.
fn property(
    (name, key): (&'static str, &str),
    label: String,
    (id, property): (IssueId, Property),
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let selector = format!("{name}-{key}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_picker_on(vec![id], property, window, cx);
        }))
        .child(spots::spot(None))
}

/// The three bars, 4, 7 and 11 px tall; all faint without a priority.
pub(in crate::views) fn priority(
    task: (IssueId, &str),
    priority: Priority,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let bars = bar_colours(priority, p.mode).unwrap_or([page.b4; 3]);
    property(
        ("row-priority", task.1),
        match priority {
            Priority::None => "No priority. Change priority".to_owned(),
            set => format!("{} priority. Change priority", priority_label(set)),
        },
        (task.0, Property::Priority),
        cx,
    )
    .size(px(26.))
    .rounded(px(7.))
    .flex()
    .items_center()
    .justify_center()
    .hover(move |part| part.bg(page.hov))
    .child(
        div().h(px(11.)).flex().items_end().gap(px(1.5)).children(
            bars.into_iter()
                .zip([4., 7., 11.])
                .map(|(ink, height)| div().w(px(3.)).h(px(height)).rounded(px(1.)).bg(ink)),
        ),
    )
}

/// The status as a pill in a 104 px column.
pub(in crate::views) fn status(
    task: (IssueId, &str),
    name: &str,
    (fill, ink): (Rgba, Rgba),
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    property(
        ("row-status", task.1),
        format!("{name}. Change status"),
        (task.0, Property::Status),
        cx,
    )
    .w(px(104.))
    .flex()
    .child(
        div()
            .min_w_0()
            .h(px(24.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .bg(fill)
            .text_color(ink)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(div().flex_none().size(px(6.)).rounded_full().bg(ink))
            .child(div().min_w_0().truncate().child(name.to_owned())),
    )
}

/// What a due date says, its ink and whether it stands out: "Overdue", "Today", "Tomorrow",
/// "Dec 18" or "No date" (`dueL`).
fn due_look(
    due: Option<Day>,
    done: bool,
    today: Day,
    page: &tokens::PageColors,
) -> (String, Rgba, bool) {
    let Some(due) = due else {
        return ("No date".to_owned(), page.mu, false);
    };
    if done {
        return (date_text(due, today), page.mu, false);
    }
    match due.days() - today.days() {
        left if left < 0 => ("Overdue".to_owned(), page.bad_fg, true),
        0 => ("Today".to_owned(), page.warn_fg, true),
        1 => ("Tomorrow".to_owned(), page.tx3, false),
        _ => (date_text(due, today), page.tx3, false),
    }
}

/// When the task is due, at the right of an 86 px column.
pub(in crate::views) fn due(
    task: (IssueId, &str),
    (due, done, today): (Option<Day>, bool, Day),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (text, ink, strong) = due_look(due, done, today, page);
    let says = if due.is_some() {
        format!("Due {text}")
    } else {
        "No due date".to_owned()
    };
    let hov = page.hov;
    property(
        ("row-due", task.1),
        format!("{says}. Change due date"),
        (task.0, Property::Due),
        cx,
    )
    .w(px(86.))
    .h(px(26.))
    .px(px(6.))
    .rounded(px(7.))
    .flex()
    .items_center()
    .justify_end()
    .hover(move |part| part.bg(hov))
    .font_features(theme::tabular())
    .text_size(px(12.5))
    .when(strong, |part| part.font_weight(FontWeight::MEDIUM))
    .text_color(ink)
    .whitespace_nowrap()
    .child(text)
}

/// The estimate in an outlined box, a dash without one.
pub(in crate::views) fn estimate(
    task: (IssueId, &str),
    points: Option<u16>,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hov = page.hov;
    property(
        ("row-estimate", task.1),
        points.map_or_else(
            || "No estimate. Change estimate".to_owned(),
            |points| format!("{}. Change estimate", points_text(points)),
        ),
        (task.0, Property::Estimate),
        cx,
    )
    .min_w(px(28.))
    .h(px(22.))
    .px(px(6.))
    .rounded(px(7.))
    .border_1()
    .border_color(page.b2)
    .bg(transparent_black())
    .hover(move |part| part.bg(hov))
    .flex()
    .items_center()
    .justify_center()
    .font_features(theme::tabular())
    .text_size(px(12.))
    .text_color(if points.is_some() { page.tx2 } else { page.mu })
    .child(points.map_or_else(|| "\u{2013}".to_owned(), |points| points.to_string()))
}

/// Who has the task.
pub(in crate::views) fn assignee(
    task: (IssueId, &str),
    who: Option<&Person>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let name = who.map_or("Unassigned", |person| person.name.as_str());
    property(
        ("row-assignee", task.1),
        format!("{name}. Change assignee"),
        (task.0, Property::Assignee),
        cx,
    )
    .rounded_full()
    .child(face(who, 24., 9.5, p))
}
