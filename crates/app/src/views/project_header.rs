//! The top of a project's issues, as in the reference: where it sits, its name and people, its
//! figures (progress, schedule, hours and, for finance members, money), then Board · List and
//! New issue. Figures come from `domain` and the same model reads as Time & budget.
use crate::components::segmented::{self, Size};
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    Day, Health, Money, ProjectId, REVIEW_STATE as REVIEW, StatusCategory, UserId, health,
    leaf_progress, nearest_percent, plan_at, progress_percent, progress_step, shown_health,
};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful,
    component::{button::Button, menu::DropdownMenu as _, tooltip::Tooltip},
    div,
    prelude::*,
};

use super::{
    CreateIssue, Layout, OpenPeople, Workspace,
    budget::{Card, MoneyFigures},
    planning::{date_text, today},
    project_menu::project_menu,
};
use crate::{icons::Icon, spots, theme::Palette, ui, ui::tokens};

/// Avatars shown before "+N".
const FACES: usize = 4;

pub(super) fn render(
    this: &mut Workspace,
    project: ProjectId,
    name: SharedString,
    bar: impl IntoElement,
    wide: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let invite = this.sidebar.keyed(&SharedString::from("invite"), cx);
    frame()
        .child(title(this, project, name, &invite, p))
        .child(figures(this, project, p))
        .child(toolbar(this, bar, wide, p, cx))
}

/// The top of a page of tasks: the title, the figures and the toolbar go in it.
pub(super) fn frame() -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(18.))
        .px(px(28.))
        .pt(px(22.))
        .pb(px(18.))
}

/// Where the page sits, its name with what is `beside` it, and what is at the row's `end`.
pub(super) fn heading(
    above: SharedString,
    name: SharedString,
    beside: Vec<AnyElement>,
    end: Vec<AnyElement>,
    page: &tokens::PageColors,
) -> Div {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(above)
                        .child(ui::icon(Icon::Chevron, 12., page.mu))
                        .child(div().text_color(page.tx2).child(name.clone())),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .id("project-title")
                                .role(Role::Heading)
                                .aria_label(name.clone())
                                .relative()
                                .min_w_0()
                                .truncate()
                                .text_size(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name)
                                // The commands' popups open under it.
                                .child(spots::name("project-name")),
                        )
                        .children(beside),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .children(end),
        )
}

/// The outlined button at the end of the title's row; the caller adds its icon and words.
pub(super) fn end_button(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: &Palette,
) -> Button {
    let page = tokens::page(p.mode);
    ui::outlined(id, label, focus, p)
        .h(px(34.))
        .rounded(px(10.))
        .bg(page.card)
        .border_color(page.b2)
        .shadow(ui::resting(p))
        .px(px(12.))
        .gap(px(7.))
}

/// Workspace › project, the name and its health, the people and Invite.
fn title(
    this: &Workspace,
    project: ProjectId,
    name: SharedString,
    invite: &FocusHandle,
    p: &Palette,
) -> Div {
    let page = tokens::page(p.mode);
    let model = this.engine.model();
    let health = project_health(&model, project);
    drop(model);
    let stack = people_stack(this, project, p);
    let menu = this.may_manage(project).then(|| {
        let focus = this.focus.clone();
        ui::icon_button_sized("project-menu", "Project menu", Icon::ChevronDown, 14., p)
            .size(px(24.))
            .debug_selector(|| "project-menu".to_owned())
            .dropdown_menu(move |menu, _, _| project_menu(menu, focus.clone()))
    });
    let invite = end_button("invite", "Invite people", invite, p)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPeople), cx))
        .child(ui::icon(Icon::UserPlus, 15., p.text))
        .child(ui::words("Invite"));
    let beside = menu.map(IntoElement::into_any_element).into_iter();
    let health = health.map(|health| health_pill(health, p).into_any_element());
    heading(
        this.title.clone(),
        name,
        beside.chain(health).collect(),
        vec![stack.into_any_element(), invite.into_any_element()],
        &page,
    )
}

/// The project's people, first four by join time, then "+N".
fn people_stack(this: &Workspace, project: ProjectId, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let model = this.engine.model();
    let slots = avatar_slots(&model);
    let mut people: Vec<_> = model
        .members()
        .filter(|m| {
            m.status == domain::MembershipStatus::Active
                && model.project_role(project, m.user).is_some()
        })
        .map(|m| (m.user, m.name.clone()))
        .collect();
    people.sort_unstable();
    let lead = (model.project(project).and_then(|row| row.lead))
        .and_then(|user| model.member(user))
        .map(|member| member.name.clone());
    drop(model);
    let count = people.len();
    let mut label = if count == 1 {
        "1 person".to_owned()
    } else {
        format!("{count} people")
    };
    if let Some(lead) = lead {
        label = format!("{label}, led by {lead}");
    }
    let tip = SharedString::from(label.clone());
    let faces = people
        .iter()
        .take(FACES)
        .enumerate()
        .map(|(at, (user, person))| {
            let (fill, ink) = tokens::avatar(slots.get(user).copied().unwrap_or(0), p.mode);
            div()
                .when(at > 0, |face| face.ml(px(-7.)))
                .rounded_full()
                .border_2()
                .border_color(page.seg)
                .child(
                    ui::avatar(person, 22., false, p)
                        .bg(fill)
                        .text_color(ink)
                        .text_size(px(10.)),
                )
        });
    div()
        .id("project-people")
        .role(Role::Label)
        .aria_label(label)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .h(px(34.))
        .pl(px(4.))
        .pr(px(8.))
        .rounded_full()
        .bg(page.seg)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().flex().children(faces))
        .when(count > FACES, |stack| {
            stack.child(
                div()
                    .text_size(px(12.5))
                    .text_color(page.tx3)
                    .child(format!("+{}", count - FACES)),
            )
        })
}

/// Each member's avatar colours by join time: `UUIDv7` ids sort in the order people joined
/// (UX-06 D10).
pub(super) fn avatar_slots(model: &client::Model) -> HashMap<UserId, usize> {
    let mut users: Vec<UserId> = model.members().map(|m| m.user).collect();
    users.sort_unstable();
    users
        .into_iter()
        .enumerate()
        .map(|(at, user)| (user, at))
        .collect()
}

/// The health someone set, else schedule against leaf work done (UX-06 D8); `None` with neither,
/// as without both dates or open work.
pub(super) fn project_health(model: &client::Model, project: ProjectId) -> Option<Health> {
    let row = model.project(project)?;
    let category: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
    let issues: Vec<_> = model
        .issues()
        .filter(|i| i.project == project && !i.archived && !i.triage)
        .filter_map(|i| Some((i.id, i.parent, *category.get(&i.state)?)))
        .collect();
    let (done, leaves) = leaf_progress(&issues);
    let worked_out = health(row.start, row.target, today(), done, leaves);
    shown_health(row.health, worked_out)
}

/// A health in words.
pub(super) fn health_text(health: Health) -> &'static str {
    match health {
        Health::OnTrack => "On track",
        Health::AtRisk => "At risk",
        Health::OffTrack => "Off track",
    }
}

/// "On track", "At risk" or "Off track" beside the project's name.
pub(super) fn health_pill(health: Health, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let text = health_text(health);
    let (bg, fg, dot) = match health {
        Health::OnTrack => (page.ok_bg, page.ok_fg, tokens::MARK_DONE),
        Health::AtRisk => (page.warn_bg, page.warn_fg, tokens::MARK_DOING),
        Health::OffTrack => (page.bad_bg, page.bad_fg, tokens::MARK_LATE),
    };
    div()
        .id("project-health")
        .role(Role::Label)
        .aria_label(format!("Health: {text}"))
        .flex_none()
        .h(px(24.))
        .px(px(9.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().size(px(6.)).rounded_full().bg(dot))
        .child(text)
}

/// Progress, schedule, then money for finance members (budget and forecast) or the hours
/// budget for everyone else (`Main.dc.html:59-81`).
fn figures(this: &Workspace, project: ProjectId, p: &Palette) -> Stateful<Div> {
    let model = this.engine.model();
    let states: HashMap<_, _> = model.states().map(|s| (s.id, s)).collect();
    // Top-level tasks: sub-issues count inside their parent (UX-06 D12).
    let (mut done, mut total, mut review, mut doing) = (0_u32, 0_u32, 0_u32, 0_u32);
    for issue in model
        .issues()
        .filter(|i| i.project == project && !i.archived && !i.triage && i.parent.is_none())
    {
        if let Some(state) = states.get(&issue.state) {
            let (d, t) = progress_step(state.category);
            done += d;
            total += t;
            if state.category == StatusCategory::InProgress {
                // The design's "In review" column is a state of that name.
                if state.name == REVIEW {
                    review += 1;
                } else {
                    doing += 1;
                }
            }
        }
    }
    let dates = model
        .project(project)
        .map_or((None, None), |row| (row.start, row.target));
    let milestones: Vec<Day> = model
        .milestones(project)
        .into_iter()
        .filter_map(|m| m.target)
        .collect();
    drop(model);
    let whole = i64::from(total);
    let progress = ui::figure(
        "Progress",
        format!("{}%", progress_percent(done, total)),
        Some(format!("{done} of {total} done")),
        ui::meter(
            &[
                (ui::share(done.into(), whole), tokens::MARK_DONE),
                (ui::share(review.into(), whole), tokens::MARK_REVIEW),
                (ui::share(doing.into(), whole), tokens::MARK_DOING),
            ],
            p,
        ),
        p,
    );
    let elapsed = elapsed(dates);
    let strip =
        ui::strip("figures", p)
            .child(progress)
            .child(schedule(dates, elapsed, &milestones, p));
    match this.money_figures(project) {
        Some(money) => strip
            .child(budget(&money, elapsed, p))
            .child(forecast(&money, p)),
        None => strip.child(hours(&this.budget_cards(project).0, p)),
    }
}

/// The share of the project's dates gone today, when it has both.
fn elapsed((start, target): (Option<Day>, Option<Day>)) -> Option<f32> {
    let (start, target) = (start?, target?);
    Some(ui::share(plan_at(1000, start, target, today()), 1000))
}

fn schedule(
    (start, target): (Option<Day>, Option<Day>),
    elapsed: Option<f32>,
    milestones: &[Day],
    p: &Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let Some(target) = target else {
        let (value, detail) = match start {
            Some(start) => (
                "No target",
                Some(format!("starts {}", date_text(start, today()))),
            ),
            None => ("No dates", None),
        };
        return ui::figure("Schedule", value.to_owned(), detail, ui::meter(&[], p), p);
    };
    let left = target.days() - today().days();
    let value = match left {
        0 => "Due today".to_owned(),
        1 => "1 day left".to_owned(),
        -1 => "1 day late".to_owned(),
        n if n < 0 => format!("{} days late", -n),
        n => format!("{n} days left"),
    };
    // A target without a start still counts down; only the bar needs both ends.
    let (Some(start), Some(elapsed)) = (start, elapsed) else {
        return ui::figure(
            "Schedule",
            value,
            Some(format!("due {}", date_text(target, today()))),
            ui::meter(&[], p),
            p,
        );
    };
    let span = i64::from(target.days()) - i64::from(start.days());
    let ticks: Vec<(f32, Rgba)> = milestones
        .iter()
        .filter(|day| (start..=target).contains(day))
        .map(|day| {
            let gone = i64::from(day.days()) - i64::from(start.days());
            (ui::share(gone, span), tokens::MARK_REVIEW)
        })
        .collect();
    ui::figure(
        "Schedule",
        value,
        Some(format!("{} – {}", end_text(start), end_text(target))),
        ui::meter_marked(
            &[(elapsed, if left < 0 { p.bad } else { page.mu2 })],
            &ticks,
            p,
        ),
        p,
    )
}

/// One end of the schedule: no year within half a year of today ("Oct 30 – Jan 8" in the
/// design), the year further off.
fn end_text(day: Day) -> String {
    let today = today();
    let near = (i64::from(day.days()) - i64::from(today.days())).abs() <= 183;
    date_text(day, if near { day } else { today })
}

/// Spent against the money budget, with a tick where the plan says spending should be today.
fn budget(money: &MoneyFigures, elapsed: Option<f32>, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let Some(limit) = money.budget else {
        return ui::figure(
            "Budget",
            money.spent.short(),
            Some("No budget".to_owned()),
            ui::meter(&[], p),
            p,
        );
    };
    let used = ui::share(money.spent.minor(), limit.minor());
    let fill = if used > 1. {
        p.bad
    } else {
        tokens::MARK_REVIEW
    };
    let plan: Vec<(f32, Rgba)> = elapsed.map(|at| (at, page.tx)).into_iter().collect();
    ui::figure(
        "Budget",
        money.spent.short(),
        Some(format!(
            "{}% of {}",
            nearest_percent(money.spent.minor(), limit.minor()),
            limit.short()
        )),
        ui::meter_marked(&[(used, fill)], &plan, p),
        p,
    )
}

/// The cost the project ends at, and what that leaves of the budget.
fn forecast(money: &MoneyFigures, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let Some(end) = money.forecast else {
        return ui::figure(
            "Forecast",
            "No forecast".to_owned(),
            None,
            ui::meter(&[], p),
            p,
        );
    };
    let Some(limit) = money.budget else {
        return ui::figure("Forecast", end.short(), None, ui::meter(&[], p), p);
    };
    let spare = Money::new(limit.minor().saturating_sub(end.minor()), limit.currency());
    let (detail, tint, fill) = if spare.minor() >= 0 {
        (format!("{} to spare", spare.short()), page.ok_fg, page.b4)
    } else {
        let over = Money::new(spare.minor().saturating_neg(), limit.currency());
        (format!("{} over", over.short()), page.bad_fg, p.bad)
    };
    ui::figure_in(
        "Forecast",
        end.short(),
        Some(detail),
        tint,
        ui::meter(&[(ui::share(end.minor(), limit.minor()), fill)], p),
        p,
    )
}

/// The hours budget, for members who do not see money.
fn hours(card: &Card, p: &Palette) -> Stateful<Div> {
    let fill = if card.percent > 100 {
        p.bad
    } else {
        tokens::MARK_REVIEW
    };
    let parts = if card.set {
        vec![(ui::share(card.percent.into(), 100), fill)]
    } else {
        Vec::new()
    };
    ui::figure(
        "Hours",
        card.used.clone(),
        Some(card.line.clone()),
        ui::meter(&parts, p),
        p,
    )
}

/// Board, List and Timeline, then the view bar (search and Filter) and New task
/// (`Main.dc.html:84-106`).
fn toolbar(
    this: &Workspace,
    bar: impl IntoElement,
    wide: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let tab = |layout: Layout, focus: &FocusHandle| {
        layout_tab(layout, this.layout == layout, focus, p)
            .on_click(cx.listener(move |this, _, window, cx| this.set_layout(layout, window, cx)))
    };
    // Timeline is a page of its own: the tab opens it.
    let timeline = segmented::tab(
        "layout-Timeline".into(),
        "Timeline",
        false,
        &this.layout_tabs[2],
        Size::Large,
        p.mode,
    )
    .min_w(px(92.))
    .on_click(cx.listener(|this, _, window, cx| this.open_timeline(window, cx)))
    .child("Timeline");
    let tabs = segmented::track("layout", "Layout", Size::Large, p.mode)
        .child(tab(Layout::Board, &this.layout_tabs[1]))
        .child(tab(Layout::List, &this.layout_tabs[0]))
        .child(timeline);
    let new_issue = this.list.can_create().then(|| {
        new_task("new-issue", &this.list.new_issue, p)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
    });
    let row = div().flex().items_center().gap(px(10.)).child(tabs);
    tool_rows(row, bar, new_issue, wide)
}

/// The Board or List tab.
pub(super) fn layout_tab(
    layout: Layout,
    on: bool,
    focus: &FocusHandle,
    p: &Palette,
) -> Stateful<Div> {
    let name = match layout {
        Layout::Board => "Board",
        Layout::List => "List",
    };
    let id = SharedString::from(format!("layout-{name}"));
    segmented::tab(id, name, on, focus, Size::Large, p.mode)
        .min_w(px(92.))
        .aria_keyshortcuts("Control+B")
        .child(name)
}

/// The toolbar's main action.
pub(super) fn new_task(id: &'static str, focus: &FocusHandle, p: &Palette) -> Button {
    ui::primary(id, "New task", focus, p)
        .child(ui::icon(Icon::Plus, 14., p.on_primary))
        .child(ui::words("New task"))
}

/// The tabs' `row` with the view bar and New task after them, or the view bar under them.
pub(super) fn tool_rows(
    row: Div,
    bar: impl IntoElement,
    new_issue: Option<Button>,
    wide: bool,
) -> Div {
    if wide {
        return row
            .child(div().flex_1().min_w_0().child(bar))
            .children(new_issue);
    }
    // Too narrow for one row: tabs and New task, then the view bar under them.
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(row.child(div().flex_1()).children(new_issue))
        .child(bar)
}
