//! The top of a project's pages: its name, the page's name and people. Over its board and list also its
//! figures (progress, schedule, hours and, for finance members, money) and the view bar. Figures come from `domain` and the same model reads as Time & budget.
use crate::components::segmented::{self, Size};
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    Day, Health, Money, ProjectId, REVIEW_STATE as REVIEW, StatusCategory, UserId, health,
    leaf_progress, nearest_percent, plan_at, progress_percent, progress_step, shown_health,
};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, Window,
    component::{button::Button, menu::DropdownMenu as _},
    div,
    prelude::*,
};

use super::{
    CreateIssue, Layout, OpenPeople, Workspace,
    budget::{Card, MoneyFigures},
    planning::{date_text, today},
    project_menu::project_menu,
    team,
};
use crate::{icons::Icon, spots, theme::Palette, ui, ui::tokens};

pub(super) fn render(
    this: &mut Workspace,
    project: ProjectId,
    bar: impl IntoElement,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let new = this.list.can_create().then(|| {
        let fit = Fit::of(this.page_width(window), 890.);
        new_task("new-issue", &this.list.new_issue, fit, p)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
            .into_any_element()
    });
    let layouts = [Layout::Board, Layout::List].into_iter();
    let layouts = layouts.zip(&this.layout_tabs).map(|(layout, focus)| {
        layout_tab(layout, this.layout == layout, focus, p)
            .on_click(cx.listener(move |this, _, window, cx| this.set_layout(layout, window, cx)))
    });
    let layouts = segmented::track("layout", "Layout", Size::Large, p.mode).children(layouts);
    let row = div().flex().items_center().gap(px(10.)).child(layouts);
    let fit = Fit::of(this.page_width(window), 740.);
    frame()
        .child(top(this, project, ("project-people", new), window, p, cx))
        .child(figures(this, project, p))
        .child(tool_rows(row, bar, None, fit))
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
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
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
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.))
                        .child(name_of(name))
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

/// The top of every page of a project: its name with its menu and health, its people, Invite and
/// the page's own main button. A narrow page gives the names the room of the health and of Invite's
/// word, which the board's top still shows.
pub(super) fn top(
    this: &mut Workspace,
    project: ProjectId,
    (people, main): (&'static str, Option<AnyElement>),
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let (name, health) = {
        let model = this.engine.model();
        let name = model.project(project).map(|row| row.name.clone());
        (
            SharedString::from(name.unwrap_or_default()),
            project_health(&model, project),
        )
    };
    let tight = page_name(this).is_some() && this.page_width(window) < 980.;
    let health = health.filter(|_| !tight);
    let invite = this.sidebar.keyed(&SharedString::from("invite"), cx);
    let stack = team::stack(this, project, people, p, cx);
    let menu = this.may_manage(project).then(|| {
        let focus = this.focus.clone();
        ui::icon_button_sized("project-menu", "Project menu", Icon::ChevronDown, 14., p)
            .size(px(24.))
            .debug_selector(|| "project-menu".to_owned())
            .dropdown_menu(move |menu, _, _| project_menu(menu, focus.clone()))
    });
    let invite = end_button("invite", "Invite people", &invite, p)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPeople), cx))
        .child(ui::icon(Icon::UserPlus, 15., p.text))
        .when(!tight, |invite| invite.child(ui::words("Invite")));
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(10.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(name_of(name))
                .children(page_name(this).map(|name| {
                    let page = tokens::page(p.mode);
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(20.))
                        .line_height(px(30.))
                        .text_color(page.mu)
                        .child(ui::icon(Icon::Chevron, 14., page.mu))
                        .child(name)
                }))
                .children(menu)
                .children(health.map(|health| health_pill(health, p))),
        )
        .child(
            // As high as a main button, so what is under it stays in place on a page without one.
            div()
                .flex_none()
                .h(px(36.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(stack)
                .child(invite)
                .children(main),
        )
}

/// What stands beside the project's name on its pages that show no tasks.
fn page_name(this: &Workspace) -> Option<&'static str> {
    [
        (this.timeline.is_some(), "Timeline"),
        (this.backlog.is_some(), "Backlog"),
        (this.sprints.is_some(), "Sprints"),
        (this.milestones.is_some(), "Milestones & releases"),
        (this.docs.is_some(), "Documents"),
        (this.github.is_some(), "GitHub"),
    ]
    .into_iter()
    .find_map(|(open, name)| open.then_some(name))
}

/// The page's name; the commands' popups open under it.
fn name_of(name: SharedString) -> Stateful<Div> {
    div()
        .id("project-title")
        .role(Role::Heading)
        .aria_label(name.clone())
        .relative()
        .min_w_0()
        .truncate()
        .text_size(px(24.))
        .line_height(px(30.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(name)
        .child(spots::name("project-name"))
}

/// What each member's avatar shows: their colours by join time, as `UUIDv7` ids sort in the order
/// people joined (UX-06 D10), and their status.
pub(super) fn avatar_slots(model: &client::Model) -> HashMap<UserId, ui::Face> {
    let mut users: Vec<UserId> = model.members().map(|m| m.user).collect();
    users.sort_unstable();
    users
        .into_iter()
        .enumerate()
        .map(|(slot, user)| {
            let presence = model.presence(user);
            let picture = model.member(user).and_then(|member| member.picture);
            let face = ui::Face {
                slot,
                presence,
                picture,
            };
            (user, face)
        })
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
    let mut figures = vec![progress, schedule(dates, elapsed, &milestones, p)];
    match this.money_figures(project) {
        Some(money) => figures.extend([budget(&money, elapsed, p), forecast(&money, p)]),
        None => figures.push(hours(&this.hours_card(project), p)),
    }
    ui::two_by_two(ui::strip("figures", p), figures)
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

/// The Board or List tab of My tasks.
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
        .aria_keyshortcuts(crate::keys::aria("Control+B"))
        .child(name)
}

/// How the toolbar lies in the page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fit {
    Row,
    /// The tabs with New task, the view bar under them.
    Two,
    /// The tabs, then the view bar with New task as its icon.
    Tight,
}

impl Fit {
    /// In a page `width` wide, where the toolbar needs `row` to be one row.
    pub(super) fn of(width: f32, row: f32) -> Self {
        if width >= row {
            Self::Row
        } else if width >= 480. {
            Self::Two
        } else {
            Self::Tight
        }
    }
}

/// The toolbar's main action.
pub(super) fn new_task(id: &'static str, focus: &FocusHandle, fit: Fit, p: &Palette) -> Button {
    ui::primary(id, "New task", focus, p)
        .child(ui::icon(Icon::Plus, 14., p.on_primary))
        .when(fit != Fit::Tight, |new| new.child(ui::words("New task")))
}

/// The tabs' `row` with the view bar and New task after them, or the view bar under them.
pub(super) fn tool_rows(
    row: Div,
    bar: impl IntoElement,
    new_issue: Option<Button>,
    fit: Fit,
) -> Div {
    let bar = div().flex_1().min_w_0().child(bar);
    let two = div().flex().flex_col().gap(px(12.));
    match fit {
        Fit::Row => row.child(bar).children(new_issue),
        Fit::Two => two
            .child(div().flex().child(row.flex_1()).children(new_issue))
            .child(bar),
        Fit::Tight => two.child(row).child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(bar)
                .children(new_issue),
        ),
    }
}
