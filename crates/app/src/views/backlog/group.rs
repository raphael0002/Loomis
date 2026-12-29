//! One group of the Backlog page, a sprint or what waits: its name, days, goal and size, what can
//! be done with it, its tasks, and the field that adds one at its end.
use crate::ui::Clickable as _;
use domain::{CycleId, CyclePhase, IssueId, over_capacity, rounded_percent};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Focusable as _, FontWeight, MouseButton, MouseDownEvent, Role,
    SharedString, Stateful, Window,
    component::{input::Input, tooltip::Tooltip},
    div,
    prelude::*,
};

use super::{Group, NEW_KINDS, Sprint, act::Place, by_person, point_count};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
    views::{
        Workspace,
        board::DraggedCard,
        sprints::{
            self, change, dates, kit,
            menu::{self, Look, Mark, Row},
            phase_pill,
            picks::glyph,
        },
    },
};

/// The menu a right click on a sprint's head opens.
const HEAD_MENU: &str = "backlog-head-menu";

/// How a group shows.
pub(super) struct Shown<'a> {
    pub(super) at: usize,
    pub(super) group: &'a Group,
    /// Its tasks that the tabs and the search let through, and their rows; none while folded.
    pub(super) rows: Option<(Vec<IssueId>, AnyElement)>,
    pub(super) capacity: Option<u32>,
    /// Whether the user may change its tasks, and whether they may change the sprint.
    pub(super) may: (bool, bool),
    /// A sprint runs: no other starts before it ends.
    pub(super) running: bool,
}

pub(super) fn render(
    this: &mut Workspace,
    shown: Shown,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let head = head(this, &shown, p, cx);
    let Shown { at, group, may, .. } = shown;
    let (id, name) = (group.id(), group.name());
    let open = shown.rows.is_some();
    let (ids, rows) = shown.rows.unzip();
    let ids = ids.unwrap_or_default();
    let label = if id.is_some() {
        format!("{name} items, {}", ids.len())
    } else {
        format!("Backlog, {}", super::count(ids.len()))
    };
    let list = rows.map(|rows| {
        div()
            .id(("backlog-list", at))
            .role(Role::List)
            .aria_label(label)
            .child(rows)
    });
    let none = (open && ids.is_empty()).then(|| nothing(group, &page));
    let add = (open && may.0).then(|| add_row(this, id, window, p, cx));
    let own: Vec<IssueId> = group.items.iter().map(|item| item.id).collect();
    let (ink, selector) = (page.acc, format!("group-{name}"));
    let card = kit::card(&page)
        .id(("backlog-group", at))
        .debug_selector(move || selector)
        .role(Role::Group)
        .aria_label(SharedString::from(name))
        .relative()
        .overflow_hidden()
        .child(head)
        .children(list)
        .children(none)
        .children(add)
        .children(ui::corners(14., page.b1, page.bg))
        .when(may.0, |card| {
            let theirs = own.clone();
            card.drag_over::<DraggedCard>(move |card, dragged, _, _| {
                if theirs.contains(&dragged.id) {
                    card
                } else {
                    card.border_color(ink)
                }
            })
            .on_drop::<DraggedCard>(cx.listener(
                move |this, card: &DraggedCard, _, cx| {
                    let to = Place {
                        sprint: id,
                        before: None,
                    };
                    // Let go beside the tasks of its own group, it stays where it was.
                    if !own.contains(&card.id) {
                        this.drop_items(card, to, cx);
                    }
                },
            ))
        });
    motion::rise_over(("backlog-group-in", at), card, 0, motion::RISE).into_any_element()
}

/// The fold, the name, the days and the goal; at the end the size and the sprint's buttons.
fn head(
    this: &mut Workspace,
    shown: &Shown,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (at, group) = (shown.at, shown.group);
    let id = group.id();
    let title = fold_title(this, shown, p, cx);
    let sprint = group.sprint.as_ref();
    let actions = sprint
        .filter(|_| shown.may.1)
        .map(|sprint| actions(this, sprint, shown.running, p, cx));
    let goal = sprint
        .filter(|sprint| !sprint.goal.is_empty())
        .map(|sprint| {
            let goal = SharedString::from(sprint.goal.clone());
            div()
                .id(("backlog-goal", at))
                .role(Role::Label)
                .aria_label(format!("Goal: {goal}"))
                .pl(px(26.))
                .pr(px(8.))
                .pb(px(2.))
                .truncate()
                .text_size(px(13.))
                .text_color(page.tx3)
                .child(goal)
        });
    let named = div()
        .flex_1()
        .min_w(px(300.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(title)
        .children(sprint.map(|sprint| phase_pill(sprint.phase, &page)))
        .children(sprint.map(|sprint| {
            div()
                .flex_none()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(dates(sprint.starts, sprint.ends))
        }));
    // The size and the buttons go under the name together, never the buttons alone.
    let line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(10.))
        .gap_y(px(6.))
        .child(named)
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(size(group, at, shown.capacity, p))
                .children(actions),
        );
    div()
        .id(("backlog-head", at))
        .p(px(9.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(line)
        .children(goal)
        .when_some(id.filter(|_| shown.may.1), |head, id| {
            head.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if let Some(screen) = &mut this.backlog {
                        screen.aim = Some((id, event.position));
                    }
                    this.open_page_menu(&HEAD_MENU.into(), window, cx);
                }),
            )
        })
}

/// The group's name and how many tasks it has: a press folds it away or opens it.
fn fold_title(
    this: &mut Workspace,
    shown: &Shown,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (at, group) = (shown.at, shown.group);
    let (id, name, open) = (group.id(), group.name(), shown.rows.is_some());
    let n = group.items.len();
    let fold = SharedString::from(format!("backlog-fold-{at}"));
    let focus = this.sidebar.keyed(&fold, cx);
    let (selector, hov) = (fold.to_string(), page.hov);
    div()
        .id(fold)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("{name}, {n}"))
        .aria_expanded(open)
        .track_focus(&focus)
        .min_w_0()
        .h(px(30.))
        .pl(px(6.))
        .pr(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .flex()
        .items_center()
        .gap(px(7.))
        .clickable()
        .hover(move |title| title.bg(hov))
        .focus_visible(|title| title.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.fold_backlog(id, cx)))
        .child(motion::fold(("backlog-chevron", at), open, 12., page.mu))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .font_features(theme::tabular())
                .text_size(px(13.))
                .text_color(page.mu)
                .child(n.to_string()),
        )
}

/// "21 of 24 pts" and a bar with a part for each person; of the running sprint, what is done.
fn size(group: &Group, at: usize, capacity: Option<u32>, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let all = group.points();
    let done: u32 = (group.items.iter().filter(|item| item.done))
        .filter_map(|item| item.points)
        .map(u32::from)
        .sum();
    let phase = group.sprint.as_ref().map(|sprint| sprint.phase);
    let over = capacity
        .filter(|_| phase == Some(CyclePhase::Upcoming))
        .and_then(|capacity| over_capacity(all, capacity));
    let (text, of, parts) = match (phase, capacity) {
        (None, _) => (point_count(all), 0, Vec::new()),
        (Some(CyclePhase::Current), _) => {
            let parts = vec![(done, tokens::MARK_DONE)];
            (format!("{done} of {all} pts done"), all, parts)
        }
        (Some(_), Some(capacity)) => {
            let text = format!("{all} of {capacity} pts");
            (text, capacity.max(all), by_person(&group.items, p))
        }
        (Some(_), None) => (format!("{all} pts"), 0, Vec::new()),
    };
    let label = match phase {
        Some(CyclePhase::Upcoming) => format!(
            "Planned, {text}{}, {}%",
            over.map_or_else(String::new, |over| format!(", {over} over")),
            rounded_percent(all, capacity.unwrap_or(all))
        ),
        _ => text.clone(),
    };
    let tip = match (phase, capacity, over) {
        (Some(CyclePhase::Upcoming), Some(capacity), Some(over)) => format!(
            "{} more than the {capacity} the team usually finishes",
            point_count(over)
        ),
        (Some(CyclePhase::Upcoming), Some(capacity), None) => {
            format!("The team usually finishes {}", point_count(capacity))
        }
        (Some(CyclePhase::Upcoming), None, _) => {
            "The usual speed shows once a sprint is complete".to_owned()
        }
        (Some(_), ..) => format!("{} left", point_count(all.saturating_sub(done))),
        (None, ..) => "Estimated work that waits".to_owned(),
    };
    let ink = if over.is_some() {
        page.bad_fg
    } else {
        page.tx2
    };
    div()
        .id(("backlog-size", at))
        .role(Role::Label)
        .aria_label(label)
        .flex_none()
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(9.))
        .font_features(theme::tabular())
        .text_size(px(12.5))
        .text_color(ink)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .when(of > 0, |size| {
            let share = |points: u32| ui::share(points.into(), of.into());
            let parts: Vec<_> = parts.iter().map(|(n, ink)| (share(*n), *ink)).collect();
            size.child(div().w(px(72.)).child(ui::meter(&parts, p)))
        })
        .child(text)
}

/// Start sprint or Complete sprint, and the menu with the rest.
fn actions(
    this: &mut Workspace,
    sprint: &Sprint,
    running: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let (id, name) = (sprint.id, sprint.name.clone());
    let ends = sprint.phase == CyclePhase::Current;
    let main = (ends || (sprint.next && !running)).then(|| {
        let (button, words, icon) = if ends {
            ("backlog-complete", "Complete sprint", Icon::Check)
        } else {
            ("backlog-start", "Start sprint", Icon::Play)
        };
        let focus = this.sidebar.keyed(&button.into(), cx);
        ui::outlined(button, words, &focus, p)
            .h(px(30.))
            .px(px(10.))
            .gap(px(6.))
            .border_color(page.b2)
            .text_size(px(13.))
            .on_click(cx.listener(move |this, _, window, cx| {
                if ends {
                    this.ask_to_complete(window, cx);
                } else {
                    this.ask_to_start(id, window, cx);
                }
            }))
            .child(ui::icon(icon, 13., page.tx))
            .child(ui::words(words))
    });
    let more = SharedString::from(format!("backlog-more-{name}"));
    let focus = this.sidebar.keyed(&more, cx);
    let look = Look {
        title: name.clone().into(),
        width: 260.,
        right: true,
        under: 30.,
    };
    let rows = |this: &Workspace| rows(this, id);
    let under = menu::under(this, &more, &look, rows, p, cx);
    let pressed = more.clone();
    let button = glyph(more, format!("More for {name}"), Icon::More, &page)
        .track_focus(&focus)
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_menu(&pressed, event, window, cx);
        }));
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .children(main)
        .child(div().relative().child(button).children(under))
}

/// What a sprint's menu offers: start or complete it, change it, remove it.
fn rows(this: &Workspace, id: CycleId) -> Vec<Row> {
    let Some(cycle) = this.engine.model().cycle(id).cloned() else {
        return Vec::new();
    };
    let running = this.running_sprint(cycle.project);
    let first = if running == Some(id) {
        let complete = Row::new("Complete sprint", |this, window, cx| {
            this.ask_to_complete(window, cx);
        });
        Some(complete.mark(Mark::Icon(Icon::Check)))
    } else if running.is_none() {
        let start = Row::new("Start sprint", move |this, window, cx| {
            this.ask_to_start(id, window, cx);
        });
        Some(start.mark(Mark::Icon(Icon::Play)))
    } else {
        None
    };
    let name = sprints::sprint_name(&cycle);
    let remove = Row::new("Remove sprint", move |_, window, cx| {
        Workspace::ask_to_remove_sprint(id, name.clone(), window, cx);
    });
    let mut rows: Vec<Row> = first.into_iter().collect();
    rows.extend(change::edit_rows(this, id));
    rows.push(remove.mark(Mark::Icon(Icon::Trash)).ruled().danger());
    rows
}

/// The menu of the head that was pressed with the right button.
pub(super) fn head_menu(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (id, at) = this.backlog.as_ref()?.aim?;
    let name = this.engine.model().cycle(id).map(sprints::sprint_name)?;
    let look = Look {
        title: name.into(),
        width: 260.,
        right: false,
        under: 0.,
    };
    let rows = |this: &Workspace| rows(this, id);
    menu::at(this, (HEAD_MENU, at), &look, None, rows, p, cx)
}

/// What an empty group is for.
fn nothing(group: &Group, page: &tokens::PageColors) -> Stateful<Div> {
    let text = match (&group.sprint, group.items.is_empty()) {
        (_, false) => "No task here matches.",
        (Some(_), true) => "Drag tasks here, or select some and press Move to.",
        (None, true) => "Nothing waits. Ideas and tasks for later go here.",
    };
    div()
        .id(("backlog-nothing", usize::from(group.sprint.is_some())))
        .role(Role::Label)
        .aria_label(text)
        .mx(px(9.))
        .mb(px(9.))
        .py(px(16.))
        .rounded(px(10.))
        .border_1()
        .border_dashed()
        .border_color(page.b2)
        .text_size(px(13.))
        .text_color(page.mu)
        .text_center()
        .child(text)
}

/// "Add a task", and once pressed the field for its title with the type it will have.
fn add_row(
    this: &mut Workspace,
    id: Option<CycleId>,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let place = id.map_or_else(
        || "backlog-add".to_owned(),
        |id| format!("backlog-add-{id}"),
    );
    let place = SharedString::from(place);
    let open = (this.backlog.as_ref()).and_then(|screen| screen.adding);
    let open = open.is_some_and(|place| place.sprint == id);
    let row = div()
        .id(place.clone())
        .h(px(40.))
        .pl(px(15.))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(9.))
        .border_t_1()
        .border_color(page.line)
        .child(ui::icon(Icon::Plus, 15., page.mu));
    if !open {
        let focus = this.sidebar.keyed(&place, cx);
        let selector = if id.is_some() {
            "sprint-add"
        } else {
            "backlog-add"
        };
        let hov = page.row_hov_card;
        return row
            .debug_selector(move || selector.to_owned())
            .role(Role::Button)
            .aria_label("Add a task")
            .track_focus(&focus)
            .clickable()
            .text_size(px(13.))
            .text_color(page.mu)
            .hover(move |row| row.bg(hov))
            .focus_visible(|row| row.bg(hov).border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, _, window, cx| this.add_item_to(id, window, cx)))
            .child("Add a task");
    }
    let Some(draft) = this.backlog.as_ref().map(|screen| screen.draft.clone()) else {
        return row;
    };
    let typing = draft.focus_handle(cx).is_focused(window);
    row.when(typing, |row| {
        row.border_color(page.acc).shadow(kit::typing_ring(&page))
    })
    .child(
        div()
            .debug_selector(|| "backlog-draft".to_owned())
            .flex_1()
            .min_w_0()
            .child(
                Input::new(&draft)
                    .aria_label("New task")
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.5)),
            ),
    )
    .child(kind_button(this, p, cx))
}

/// The type a new task will have, and the menu that changes it.
fn kind_button(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let Some(kind) = this.backlog.as_ref().map(|screen| screen.new_kind) else {
        return div();
    };
    let name = NEW_KINDS
        .iter()
        .find(|(each, _, _)| *each == kind)
        .map_or("Feature", |(_, name, _)| *name);
    let look = Look {
        title: "Type".into(),
        width: 170.,
        right: true,
        under: 28.,
    };
    let rows = |_: &Workspace| {
        let row = |(each, name, icon): &(domain::IssueType, &'static str, Icon)| {
            let each = *each;
            Row::new(*name, move |this, _, cx| {
                if let Some(screen) = &mut this.backlog {
                    screen.new_kind = each;
                    cx.notify();
                }
            })
            .mark(Mark::Icon(*icon))
            .on(each == kind)
        };
        NEW_KINDS.iter().map(row).collect()
    };
    let id = "backlog-new-kind";
    let focus = this.sidebar.keyed(&id.into(), cx);
    let menu = menu::under(this, id, &look, rows, p, cx);
    let button = ui::outlined(id, "Type of the new task", &focus, p)
        .h(px(28.))
        .px(px(9.))
        .rounded(px(8.))
        .border_color(page.b2)
        .gap(px(6.))
        .text_size(px(12.5))
        .font_weight(FontWeight::NORMAL)
        .text_color(page.tx2)
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_menu(&id.into(), event, window, cx);
        }))
        .child(ui::words(name))
        .child(ui::icon(Icon::ChevronDown, 11., page.tx2));
    div().relative().child(button).children(menu)
}
