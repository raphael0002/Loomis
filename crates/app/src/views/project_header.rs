//! The top of a project's issues, as in the reference: where it sits, its name and people, its
//! figures (progress, schedule, hours and, for finance members, money), then Board · List and
//! New issue. Figures come from `domain` and the same model reads as Time & budget.
use std::collections::HashMap;

use domain::{Day, ProjectId, StatusCategory, plan_at, progress_percent, progress_step};
use gpui_kit::{
    Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, div, prelude::*, px,
    relative, transparent_black,
};

use super::{
    CreateIssue, Layout, OpenPeople, Workspace,
    budget::Card,
    planning::{date_text, today},
};
use crate::{
    icons::Icon,
    theme::{self, Palette},
    ui,
};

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
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(18.))
        .px(px(28.))
        .pt(px(20.))
        .pb(px(16.))
        .child(title(this, project, name, &invite, p))
        .child(figures(this, project, p))
        .child(toolbar(this, bar, wide, p, cx))
}

/// Workspace › project, the name, the people and Invite.
fn title(
    this: &Workspace,
    project: ProjectId,
    name: SharedString,
    invite: &FocusHandle,
    p: &Palette,
) -> Div {
    let model = this.engine.model();
    let people: Vec<String> = model
        .members()
        .filter(|m| {
            m.status == domain::MembershipStatus::Active
                && model.project_role(project, m.user).is_some()
        })
        .map(|m| m.name.clone())
        .collect();
    drop(model);
    let count = people.len();
    let faces = people.iter().take(FACES).enumerate().map(|(at, person)| {
        div()
            .when(at > 0, |face| face.ml(px(-6.)))
            .rounded_full()
            .border_2()
            .border_color(p.well)
            .child(ui::avatar(person, 22., false, p))
    });
    let stack = div()
        .id("project-people")
        .role(Role::Label)
        .aria_label(if count == 1 {
            "1 person".to_owned()
        } else {
            format!("{count} people")
        })
        .h(px(34.))
        .pl(px(4.))
        .pr(px(10.))
        .rounded_full()
        .bg(p.well)
        .border_1()
        .border_color(p.card_border)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().flex().children(faces))
        .when(count > FACES, |stack| {
            stack.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(format!("+{}", count - FACES)),
            )
        });
    let invite = outlined("invite", "Invite people", invite, p)
        .px(px(12.))
        .gap(px(7.))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPeople), cx))
        .child(ui::icon(Icon::UserPlus, 15., p.text_muted))
        .child("Invite");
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
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .text_color(p.text_muted)
                        .child(this.title.clone())
                        .child(ui::icon(Icon::Chevron, 12., p.text_faint))
                        .child(div().text_color(p.text).child(name.clone())),
                )
                .child(
                    div()
                        .id("project-title")
                        .role(Role::Heading)
                        .aria_label(name.clone())
                        .truncate()
                        .text_size(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(stack)
                .child(invite),
        )
}

/// A 36 px outlined button.
fn outlined(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: &Palette,
) -> Stateful<Div> {
    let (over, ring) = (p.hover, p.accent_text);
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .track_focus(focus)
        .flex_none()
        .h(px(36.))
        .rounded(px(9.))
        .border_1()
        .border_color(p.border_strong)
        .bg(p.control)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |style| style.bg(over))
        .focus_visible(move |style| style.border_color(ring))
}

/// A thin track with coloured parts and, optionally, a marker (today on the schedule).
fn bar(parts: &[(f32, Rgba)], marker: Option<(f32, Rgba)>, p: &Palette) -> Div {
    div()
        .relative()
        .h(px(4.))
        .rounded(px(2.))
        .bg(p.border_strong)
        .flex()
        .children(
            parts
                .iter()
                .filter(|(share, _)| *share > 0.)
                .map(|(share, color)| div().h_full().w(relative(share.min(1.))).bg(*color)),
        )
        .when_some(marker, |bar, (at, color)| {
            bar.child(
                div()
                    .absolute()
                    .top(px(-3.))
                    .left(relative(at.clamp(0., 1.)))
                    .w(px(2.))
                    .h(px(10.))
                    .rounded(px(1.))
                    .bg(color),
            )
        })
}

/// One figure: its name and detail, the value, and its bar.
fn figure(
    name: &'static str,
    value: String,
    detail: Option<String>,
    track: Div,
    p: &Palette,
) -> Stateful<Div> {
    let label = match &detail {
        Some(detail) => format!("{name}, {value}, {detail}"),
        None => format!("{name}, {value}"),
    };
    div()
        .id(name)
        .role(Role::Group)
        .aria_label(label)
        .flex_1()
        .min_w(px(190.))
        .ml(px(-1.))
        .mt(px(-1.))
        .border_l_1()
        .border_t_1()
        .border_color(p.card_border)
        .flex()
        .flex_col()
        .gap(px(10.))
        .px(px(16.))
        .py(px(14.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child(div().flex_none().child(name))
                .children(detail.map(|detail| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::MONO)
                        .text_size(px(11.5))
                        .text_color(p.text_faint)
                        .child(detail)
                })),
        )
        .child(
            div()
                .truncate()
                .text_size(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .child(value),
        )
        .child(track)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "issue counts and permille are far below f32's exact range"
)]
fn share(part: i64, whole: i64) -> f32 {
    if whole <= 0 {
        0.
    } else {
        part as f32 / whole as f32
    }
}

/// Progress, schedule, hours and, for finance members, money.
fn figures(this: &Workspace, project: ProjectId, p: &Palette) -> Stateful<Div> {
    let model = this.engine.model();
    let category: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
    let (mut done, mut total, mut doing) = (0_u32, 0_u32, 0_u32);
    for issue in model
        .issues()
        .filter(|issue| issue.project == project && !issue.archived)
    {
        if let Some(&c) = category.get(&issue.state) {
            let (d, t) = progress_step(c);
            done += d;
            total += t;
            doing += u32::from(c == StatusCategory::InProgress && t > 0);
        }
    }
    let dates = model
        .project(project)
        .map_or((None, None), |row| (row.start, row.target));
    drop(model);
    let progress = figure(
        "Progress",
        format!("{}%", progress_percent(done, total)),
        Some(format!("{done} of {total} done")),
        bar(
            &[
                (
                    share(done.into(), total.into()),
                    p.status(StatusCategory::Done),
                ),
                (
                    share(doing.into(), total.into()),
                    p.status(StatusCategory::InProgress),
                ),
            ],
            None,
            p,
        ),
        p,
    );
    let (hours, money) = this.budget_cards(project);
    let hours = budget_figure("Hours", &hours, p);
    let money = money.map(|card| budget_figure("Budget", &card, p));
    div()
        .id("figures")
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        // Clipping hides the figures' outer hairlines under this border, also when they wrap.
        .overflow_hidden()
        .bg(p.card)
        .flex()
        .flex_wrap()
        .child(progress)
        .child(schedule(dates, p))
        .child(hours)
        .children(money)
}

fn schedule((start, target): (Option<Day>, Option<Day>), p: &Palette) -> Stateful<Div> {
    let Some(target) = target else {
        return figure(
            "Schedule",
            "No dates".to_owned(),
            None,
            bar(&[], None, p),
            p,
        );
    };
    let day = today();
    let left = target.days() - day.days();
    let value = match left {
        0 => "Due today".to_owned(),
        1 => "1 day left".to_owned(),
        -1 => "1 day late".to_owned(),
        n if n < 0 => format!("{} days late", -n),
        n => format!("{n} days left"),
    };
    // A target without a start still counts down; only the bar needs both ends.
    let Some(start) = start else {
        return figure(
            "Schedule",
            value,
            Some(format!("due {}", date_text(target, day))),
            bar(&[], None, p),
            p,
        );
    };
    let elapsed = share(plan_at(1000, start, target, day), 1000);
    figure(
        "Schedule",
        value,
        Some(format!(
            "{} – {}",
            date_text(start, day),
            date_text(target, day)
        )),
        bar(
            &[(elapsed, p.text_faint)],
            Some((elapsed, if left < 0 { p.bad } else { p.accent })),
            p,
        ),
        p,
    )
}

fn budget_figure(name: &'static str, card: &Card, p: &Palette) -> Stateful<Div> {
    let fill = if card.percent > 100 { p.bad } else { p.accent };
    let parts = if card.set {
        vec![(share(card.percent.into(), 100), fill)]
    } else {
        Vec::new()
    };
    figure(
        name,
        card.used.clone(),
        Some(card.line.clone()),
        bar(&parts, None, p),
        p,
    )
}

/// Board · List, the view's filters and arrangement, and New issue.
fn toolbar(
    this: &Workspace,
    bar: impl IntoElement,
    wide: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let tab = |layout: Layout, name: &'static str, focus: &FocusHandle| {
        let selected = this.layout == layout;
        let (ring, over) = (p.accent_text, p.text);
        div()
            .id(SharedString::from(format!("layout-{name}")))
            .debug_selector(move || format!("layout-{name}"))
            .role(Role::Tab)
            .aria_label(name)
            .aria_selected(selected)
            .aria_keyshortcuts("Control+B")
            .track_focus(focus)
            .h(px(30.))
            .px(px(22.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .map(|tab| {
                if selected {
                    tab.bg(p.segment).text_color(p.text).shadow_xs()
                } else {
                    tab.text_color(p.text_muted)
                        .hover(move |style| style.text_color(over))
                }
            })
            .focus_visible(move |style| style.border_color(ring))
            .on_click(cx.listener(move |this, _, window, cx| this.set_layout(layout, window, cx)))
            .child(name)
    };
    let tabs = div()
        .id("layout")
        .role(Role::TabList)
        .aria_label("Layout")
        .p(px(3.))
        .rounded(px(10.))
        .bg(p.well)
        .border_1()
        .border_color(p.card_border)
        .flex()
        .gap(px(2.))
        .child(tab(Layout::Board, "Board", &this.layout_tabs[1]))
        .child(tab(Layout::List, "List", &this.layout_tabs[0]));
    let ring = p.accent_text;
    let new_issue = this.list.can_create().then(|| {
        div()
            .id("new-issue")
            .debug_selector(|| "new-issue".to_owned())
            .role(Role::Button)
            .aria_label("New issue")
            .aria_keyshortcuts("C")
            .track_focus(&this.list.new_issue)
            .h(px(36.))
            .px(px(14.))
            .rounded(px(9.))
            .border_1()
            .border_color(transparent_black())
            .bg(p.primary)
            .text_color(p.on_primary)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .hover(|style| style.opacity(0.88))
            .focus_visible(move |style| style.border_color(ring))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
            .child(ui::icon(Icon::Plus, 14., p.on_primary))
            .child("New issue")
    });
    let row = div().flex().items_center().gap(px(10.)).child(tabs);
    if wide {
        return row
            .child(div().flex_1().min_w_0().child(bar))
            .children(new_issue);
    }
    // Too narrow for one row: tabs and New issue, then the view bar under them.
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(row.child(div().flex_1()).children(new_issue))
        .child(bar)
}
