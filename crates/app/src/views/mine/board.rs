//! My tasks as a board: a column per group, its cards dragged between them
//! (`design/v3/source/MyTasks.dc.html:123-125`).
use domain::{IssueId, Priority};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, div,
    prelude::*, relative, transparent_black,
};

use super::{
    super::{Workspace, panel::priority_label, planning::today},
    Target,
    page::{add_here, group_name, takes_drops},
    task::{Subs, Task, bars, drag, due, is_space, subs_of, tasks_of},
    work::{Group, Key},
};
use crate::{scale::px, spots, theme, ui, ui::tokens};

/// How many cards a column shows before "Show more", and how many that adds: a column is not
/// scrolled by itself, so all of a long one would be drawn on every frame.
const CARDS: usize = 40;

/// One card: key and priority, title, then project and due date. Enter or a click opens it.
fn card(
    task: &Task,
    focus: &FocusHandle,
    faint: bool,
    chosen: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (id, today) = (task.id, today());
    let (edge, lifted) = (page.b4, ui::hovered(p));
    let level = match task.priority {
        Priority::None => priority_label(Priority::None).to_owned(),
        level => format!("{} priority", priority_label(level)),
    };
    let card = div()
        .id(SharedString::from(format!("mine-issue-{id}")))
        .role(Role::ListItem)
        .aria_label(task.label(today))
        .track_focus(focus)
        .flex()
        .flex_col()
        .gap(px(10.))
        .py(px(11.))
        .px(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(page.b2)
        .bg(if chosen { page.row_sel } else { page.card })
        .shadow(ui::resting(p))
        .hover(move |card| card.border_color(edge).shadow(lifted.clone()))
        .focus_visible(|card| card.border_color(tokens::FOCUS_RING))
        .when(faint, |card| card.opacity(0.4))
        .cursor_grab()
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if is_space(event) {
                this.toggle_task_done(id, cx);
            } else {
                this.open_line(Target::Issue(id), window, cx);
            }
        }));
    drag(card, task, false, cx)
        .child(spots::spot(Some(focus)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .text_size(px(11.5))
                        .text_color(page.mu)
                        .child(task.key.clone()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("card-priority-{id}")))
                        .role(Role::Image)
                        .aria_label(level)
                        .child(bars(task.priority, &page, p.mode)),
                ),
        )
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .line_height(relative(1.4))
                .text_color(if task.done { page.mu } else { page.tx })
                .child(task.title.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(page.tx3)
                .child(
                    div()
                        .flex_none()
                        .size(px(7.))
                        .rounded_full()
                        .bg(theme::hex(&task.colour, p.accent)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(task.project.clone()),
                )
                .child(
                    due(task, today, &page, cx)
                        .w_auto()
                        .h(px(24.))
                        .mr(px(-6.))
                        .text_size(px(12.)),
                ),
        )
}

/// A column's cards; one the keys have just moved to is scrolled into view.
fn stack(
    cards: Vec<AnyElement>,
    places: Vec<(IssueId, FocusHandle)>,
    cx: &Context<Workspace>,
) -> Div {
    let workspace = cx.entity();
    div()
        .on_children_prepainted(move |bounds, window, cx| {
            let on = places.iter().zip(&bounds);
            let Some(((id, _), place)) = on
                .into_iter()
                .find(|((_, focus), _)| focus.is_focused(window))
            else {
                return;
            };
            workspace.update(cx, |this, cx| {
                if let Some(screen) = &mut this.mine {
                    screen.reveal(*id, *place, window, cx);
                }
            });
        })
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(cards)
}

/// One column: its heading, its cards and, past the first ones, a way to more.
fn column(
    this: &mut Workspace,
    at: usize,
    group: &Group,
    subs: &Subs,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let (key, total) = (group.key, group.ids.len());
    let shown = this.cards_of(group);
    let rest = total.saturating_sub(shown);
    let tasks = tasks_of(this, group.ids.iter().copied().take(shown), subs);
    let mut cards: Vec<AnyElement> = Vec::with_capacity(tasks.len());
    let mut places = Vec::with_capacity(tasks.len());
    for task in &tasks {
        let screen = this.mine.as_mut()?;
        let focus = screen.row_focus(Target::Issue(task.id), cx);
        places.push((task.id, focus.clone()));
        let work = screen.work.as_ref()?;
        let (faint, chosen) = (
            work.dragged == Some(task.id),
            work.chosen.contains(&task.id),
        );
        cards.push(card(task, &focus, faint, chosen, p, cx).into_any_element());
    }
    let [mark, name, count] = group_name(group, p);
    let head = div()
        .h(px(36.))
        .pr(px(4.))
        .pl(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .child(mark)
        .child(name)
        .child(div().flex_1().child(count))
        .when(key != Key::Finished, |head| {
            head.child(add_here(at, group, 26., &page, cx))
        });
    let column = div()
        .id(("work-column", at))
        .debug_selector(move || format!("work-column-{at}"))
        .role(Role::List)
        .aria_label(format!("{}, {total}", group.name))
        .flex_1()
        .min_w(px(236.))
        .min_h(px(220.))
        .p(px(6.))
        .rounded(px(16.))
        .border_1()
        .border_color(page.b1)
        .bg(page.thead)
        .child(head)
        .child(stack(cards, places, cx))
        .when(rest > 0, |column| {
            let (hov, label) = (page.hov, format!("Show more, {rest} left"));
            column.child(
                div()
                    .id(("work-more", at))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .tab_index(0)
                    .mt(px(6.))
                    .h(px(32.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                    .hover(move |button| button.bg(hov))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(page.tx3)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(work) = this.work_mut() {
                            work.longer.insert(key, shown + CARDS);
                        }
                        cx.notify();
                    }))
                    .child(label),
            )
        });
    Some(takes_drops(column, group, 15., &page, cx))
}

/// The columns side by side, scrolling sideways when they do not fit.
pub(super) fn render(
    this: &mut Workspace,
    groups: &[Group],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let subs = subs_of(&this.engine.model());
    let mut columns = Vec::with_capacity(groups.len());
    for (at, group) in groups.iter().enumerate() {
        columns.push(column(this, at, group, &subs, p, cx)?);
    }
    let across = this.work()?.across.clone();
    Some(
        div()
            .id("work-board")
            .role(Role::Group)
            .aria_label("Board")
            .w_full()
            .overflow_x_scroll()
            .track_scroll(&across)
            .pb(px(4.))
            .flex()
            .gap(px(14.))
            .children(columns),
    )
}

impl Workspace {
    /// How many of `group`'s cards its column draws: always enough to reach the one the keys are
    /// on, wherever a change has moved it.
    pub(super) fn cards_of(&self, group: &Group) -> usize {
        let least = self
            .work()
            .and_then(|work| work.longer.get(&group.key).copied())
            .unwrap_or(CARDS);
        let here = self.mine.as_ref().and_then(|screen| screen.here);
        let at = group.ids.iter().position(|id| Some(*id) == here);
        at.map_or(least, |at| least.max(at + 1))
    }

    /// Makes a board column show as many cards as it takes to reach `target`, for J and K.
    pub(super) fn reveal_card(&mut self, target: Target, cx: &Context<Self>) {
        let Some(id) = target.issue() else {
            return;
        };
        let place = self
            .work_shown(cx)
            .into_iter()
            .flat_map(|shown| shown.groups)
            .find_map(|group| {
                let at = group.ids.iter().position(|each| *each == id)?;
                Some((group.key, at))
            });
        if let (Some((key, at)), Some(work)) = (place, self.work_mut())
            && work.board
        {
            let shown = work.longer.entry(key).or_insert(CARDS);
            *shown = (*shown).max(at + 1);
        }
    }
}
