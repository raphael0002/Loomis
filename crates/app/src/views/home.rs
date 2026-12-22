//! The Dashboard's pieces for Home (`design/v3/source/Dashboard.dc.html`): the header, the
//! "This week" strip, My focus, Hours by day, Projects and Activity. `mine.rs` owns the screen and its rows.
use crate::scale::px;
use domain::{
    BulkMove, FocusRange, HomeCounts, IssueId, Standing, StatusCategory, WEEK_TARGET_MINUTES,
    WeekHours, duration_text, logged_text, progress_percent,
};
use gpui_kit::{
    AnimationExt, AnyElement, ClickEvent, Div, FocusHandle, FontWeight, HighlightStyle,
    KeyboardButton, KeyboardClickEvent, Rgba, Role, SharedString, Stateful, StyledText, Toggled,
    Window, div, prelude::*, relative, transparent_black,
};

use super::{
    CreateIssue, OpenReports, OpenTimeline, Workspace,
    inbox::Recent,
    list,
    mine::{Line, Target},
    picker::Value,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion, theme, ui,
    ui::tokens,
};

/// Budget used across projects, as the strip's third cell shows it.
pub(super) struct BudgetUsed {
    /// "$45,510", or hours when the money stays hidden.
    pub(super) spent: String,
    pub(super) percent: u32,
    /// "$78,000".
    pub(super) of: String,
    pub(super) share: f32,
}

/// What the strip counts.
pub(super) struct Week {
    pub(super) hours: WeekHours,
    pub(super) counts: HomeCounts,
    /// Projects my open issues sit in.
    pub(super) projects: usize,
    pub(super) budget: Option<BudgetUsed>,
}

/// "Good afternoon, Asha": the first name only (`Dashboard.dc.html:41`).
pub(super) fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or_default()
}

/// The date, the greeting, Timeline and New task, bottom-aligned (`Dashboard.dc.html:38-45`).
pub(super) fn header(
    hello: String,
    date: String,
    timeline: &FocusHandle,
    new_task: &FocusHandle,
    p: &theme::Palette,
) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_size(px(13.)).text_color(page.mu).child(date))
                .child(
                    div()
                        .id("mine-title")
                        .role(Role::Heading)
                        .aria_label(hello.clone())
                        .text_size(px(26.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(hello),
                ),
        )
        .child(
            ui::outlined("home-timeline", "Timeline", timeline, p)
                .rounded(px(10.))
                .bg(page.card)
                .border_color(page.b2)
                .px(px(12.))
                .gap(px(7.))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenTimeline), cx))
                .child(ui::icon(Icon::Timeline, 15., page.tx))
                .child("Timeline"),
        )
        .child(
            ui::primary("home-new-issue", "New task", new_task, p)
                .gap(px(7.))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
                .child(ui::icon(Icon::Plus, 14., page.onpri))
                .child("New task"),
        )
}

/// One cell: its name with a mono note beside it, the value, then a meter or a footnote
/// (`Dashboard.dc.html:48-62`).
struct Cell {
    name: &'static str,
    value: String,
    side: String,
    tint: Rgba,
    meter: Option<(f32, Rgba)>,
    note: Option<String>,
}

fn cell(cell: Cell, last: bool, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let mut label = vec![cell.name.to_owned(), cell.value.clone(), cell.side.clone()];
    label.extend(cell.note.clone());
    div()
        .id(cell.name)
        .role(Role::Group)
        .aria_label(label.join(", "))
        .flex_1()
        .min_w(px(200.))
        .px(px(18.))
        .py(px(14.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .when(!last, |cell| cell.border_r_1().border_color(page.b1))
        .child(
            div()
                .flex()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(div().flex_1().child(cell.name))
                .child(
                    div()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .text_size(px(12.))
                        .text_color(cell.tint)
                        .child(cell.side),
                ),
        )
        .child(
            div()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(22.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(cell.value),
        )
        .children(cell.meter.map(|part| ui::meter(&[part], p)))
        .children(
            cell.note
                .map(|note| div().text_size(px(12.)).text_color(page.mu).child(note)),
        )
}

/// Hours, open tasks and, when a budget is set, budget used (`Dashboard.dc.html:47-69`).
pub(super) fn strip(week: Week, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let projects = match week.projects {
        1 => "Across 1 project".to_owned(),
        n => format!("Across {n} projects"),
    };
    let mut cells = vec![
        Cell {
            name: "Hours this week",
            value: duration_text(week.hours.total),
            side: format!("of {}", duration_text(WEEK_TARGET_MINUTES)),
            tint: page.mu,
            meter: Some((
                ui::share(week.hours.total.into(), WEEK_TARGET_MINUTES.into()),
                page.acc,
            )),
            note: None,
        },
        Cell {
            name: "My open tasks",
            value: week.counts.open.to_string(),
            side: format!("{} due soon", week.counts.soon),
            tint: page.warn_fg,
            meter: None,
            note: Some(projects),
        },
    ];
    cells.extend(week.budget.map(|budget| Cell {
        name: "Budget used",
        value: budget.spent,
        side: format!("{}% of {}", budget.percent, budget.of),
        tint: page.mu,
        meter: Some((budget.share, page.tx2)),
        note: None,
    }));
    let last = cells.len() - 1;
    ui::strip("home-week", p)
        .role(Role::Group)
        .aria_label("This week")
        // Clipped boxes may shrink to nothing in the scrolling column; this one keeps its height.
        .flex_none()
        .children(
            cells
                .into_iter()
                .enumerate()
                .map(|(at, c)| cell(c, at == last, p)),
        )
}

/// The My focus tabs, in order: the range, its name and its selector's end.
pub(super) const RANGES: [(FocusRange, &str, &str); 3] = [
    (FocusRange::Today, "Today", "today"),
    (FocusRange::Week, "This week", "week"),
    (FocusRange::Overdue, "Overdue", "overdue"),
];

/// My focus: its title and Range tabs, then the rows or what to say when there are none
/// (`Dashboard.dc.html:72-91`).
pub(super) fn focus_card(
    rows: Vec<AnyElement>,
    empty: Option<&'static str>,
    range: FocusRange,
    counts: [usize; 3],
    tabs: &[FocusHandle; 3],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let track = segmented::track("focus-range", "Range", Size::Mini, p.mode).children(
        RANGES
            .iter()
            .zip(counts)
            .zip(tabs)
            .map(|(((at, name, end), count), focus)| {
                let at = *at;
                segmented::tab(
                    SharedString::from(format!("focus-tab-{end}")),
                    format!("{name}, {count}"),
                    at == range,
                    focus,
                    Size::Mini,
                    p.mode,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_focus_range(at, cx)))
                .child(*name)
                .child(
                    div()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .text_size(px(11.))
                        .opacity(0.7)
                        .child(count.to_string()),
                )
            }),
    );
    div()
        .id("home-focus")
        .role(Role::Group)
        .aria_label("My focus")
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .pt(px(14.))
                .px(px(16.))
                .pb(px(12.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("My focus"),
                )
                .child(track),
        )
        .child(
            div()
                .id("focus-list")
                .role(Role::List)
                .aria_label("My focus")
                .px(px(6.))
                .pb(px(8.))
                .flex()
                .flex_col()
                .children(rows)
                .children(empty.map(|text| {
                    div()
                        .id("mine-empty")
                        .role(Role::Label)
                        .aria_label(text)
                        .py(px(28.))
                        .px(px(10.))
                        .flex()
                        .justify_center()
                        .text_color(page.mu)
                        .child(text)
                })),
        )
}

/// The round done box: green with a tick once closed (`Dashboard.dc.html:81`).
fn done_box(
    id: IssueId,
    key: &str,
    title: &str,
    done: bool,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let selector = format!("focus-check-{key}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::CheckBox)
        .aria_label(format!("Mark {title} done"))
        .aria_toggled(Toggled::from(done))
        .flex_none()
        .size(px(18.))
        .rounded_full()
        .border(px(1.5))
        .border_color(if done { page.check_on } else { page.b4 })
        .when(done, |check| check.bg(page.check_on))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(done, |check| {
            check.child(ui::icon(Icon::Tick, 10., tokens::WHITE))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_focus_done(id, cx);
        }))
}

/// One focus row: the done box, key, title, project and due (`Dashboard.dc.html:80-88`). Enter
/// or a click opens the issue; Space or the box closes it or puts it back.
pub(super) fn focus_row(
    line: Line,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let target = line.target;
    let Target::Issue(id) = target else {
        return div().into_any_element();
    };
    let label = line.label();
    let key = line.key.clone().unwrap_or_default();
    let done = line.done;
    let (due_colour, due_weight) = if done {
        (page.mu, FontWeight::NORMAL)
    } else if line.overdue {
        (page.bad_fg, FontWeight::MEDIUM)
    } else if line.due_today {
        (page.warn_fg, FontWeight::MEDIUM)
    } else {
        (page.mu, FontWeight::NORMAL)
    };
    let check = done_box(id, &key, &line.text, done, &page, cx);
    div()
        .id(SharedString::from(format!("mine-issue-{id}")))
        .role(Role::ListItem)
        .aria_label(label)
        .track_focus(focus)
        .h(px(48.))
        .px(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(12.))
        .cursor_pointer()
        .hover(move |row| row.bg(page.row_hov_card))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(
            cx.listener(move |this, event: &ClickEvent, window, cx| match event {
                ClickEvent::Keyboard(KeyboardClickEvent {
                    button: KeyboardButton::Space,
                    ..
                }) => this.toggle_focus_done(id, cx),
                _ => this.open_line(target, window, cx),
            }),
        )
        .child(check)
        .child(
            div()
                .w(px(62.))
                .flex_none()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(11.5))
                .text_color(page.mu)
                .child(key),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .text_color(if done { page.mu } else { page.tx })
                .when(done, Styled::line_through)
                .child(line.text),
        )
        .children(line.project.map(|project| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(
                    div()
                        .size(px(7.))
                        .rounded_full()
                        .bg(theme::hex(&line.colour, p.accent)),
                )
                .child(project)
        }))
        .child(
            div()
                .w(px(76.))
                .flex_none()
                .flex()
                .justify_end()
                .text_size(px(12.))
                .text_color(due_colour)
                .font_weight(due_weight)
                .child(line.detail),
        )
        .into_any_element()
}

impl Workspace {
    fn set_focus_range(&mut self, range: FocusRange, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.mine {
            screen.range = range;
        }
        cx.notify();
    }

    /// The focus box: an open issue moves to its project's first done status and stays listed;
    /// one closed here goes back to the status it had before. Both come with Undo.
    fn toggle_focus_done(&mut self, id: IssueId, cx: &mut Context<Self>) {
        let Some(prior) = self
            .mine
            .as_ref()
            .map(|screen| screen.ticked.get(&id).copied())
        else {
            return;
        };
        let (key, now, to, done) = {
            let model = self.engine.model();
            let Some(issue) = model.issue(id) else {
                return;
            };
            let Some(project) = model.project(issue.project) else {
                return;
            };
            let done = model.states().any(|state| {
                state.id == issue.state
                    && matches!(
                        state.category,
                        StatusCategory::Done | StatusCategory::Canceled
                    )
            });
            let to = if done {
                prior
            } else {
                list::move_target(&model, issue.project, BulkMove::Done)
            };
            let key = format!("{}-{}", project.key, issue.number);
            (key, issue.state, to, done)
        };
        let Some(to) = to else {
            // Closed elsewhere, so there is no status of ours to go back to.
            if !done {
                self.show_toast("This project has no done status.", cx);
            }
            return;
        };
        let Some(op) = self.pick_op(id, Value::State(to)) else {
            return;
        };
        let Some(step) = self.edit(vec![op], cx) else {
            return;
        };
        // Kept after a reopen, so Undo of either step leaves the row where it was.
        if let (false, Some(screen)) = (done, &mut self.mine) {
            screen.ticked.insert(id, now);
        }
        let did = if done { "reopened" } else { "marked done" };
        self.show_undo(format!("{key} {did}."), step, cx);
    }
}

const DAYS: [(&str, &str); 7] = [
    ("Mon", "Monday"),
    ("Tue", "Tuesday"),
    ("Wed", "Wednesday"),
    ("Thu", "Thursday"),
    ("Fri", "Friday"),
    ("Sat", "Saturday"),
    ("Sun", "Sunday"),
];
/// An 8 h bar, and where the dashed 8h line sits; longer days outgrow it (`Dashboard.dc.html:96`).
const EIGHT_HOURS: f32 = 140.;
/// The plot under the bars: day labels hang 20 px below them (`Dashboard.dc.html:95`).
const PLOT: f32 = 180.;
const BELOW: f32 = 22.;

/// A day's bar height: 140 px per 8 h, to the nearest pixel.
fn bar_height(minutes: u32) -> f32 {
    (ui::share(minutes.into(), 480) * EIGHT_HOURS).round()
}

/// Hours by day: a bar per day of this week, today's in the accent, a tip over the hovered or
/// focused day, and the billable share below (`Dashboard.dc.html:93-106`).
pub(super) fn hours_card(
    week: &WeekHours,
    hovered: Option<usize>,
    days: &[FocusHandle; 7],
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let tip = hovered.or_else(|| days.iter().position(|day| day.is_focused(window)));
    let bars: Vec<Stateful<Div>> = (0..7)
        .map(|at| {
            let shown = Day {
                at,
                minutes: week.days[at],
                today: at == week.today,
                tipped: tip == Some(at),
            };
            day_column(&shown, &days[at], &page, cx)
        })
        .collect();
    let billable = logged_text(week.billable);
    let percent = progress_percent(week.billable, week.total);
    div()
        .id("hours-by-day")
        .role(Role::Group)
        .aria_label("Hours by day")
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .pt(px(14.))
        .px(px(16.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .items_baseline()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Hours by day"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child("8h line"),
                ),
        )
        .child(
            div()
                .relative()
                .h(px(PLOT))
                .pb(px(BELOW))
                .flex()
                .items_end()
                .gap(px(12.))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        // CSS draws a 0 px span's 1 px top border at 162-163. GPUI's quad shader reads a
                        // 1 px box's only pixel row as its bottom half, so the box is 2 px, 1 lower.
                        .bottom(px(BELOW + EIGHT_HOURS - 1.))
                        .h(px(2.))
                        .border_t_1()
                        .border_dashed()
                        .border_color(page.b4),
                )
                .children(bars),
        )
        .child(
            div()
                .id("billable")
                .role(Role::Label)
                .aria_label(format!("Billable, {billable}, {percent}%"))
                .pt(px(10.))
                .border_t_1()
                .border_color(page.b1)
                .flex()
                .justify_between()
                .text_size(px(12.5))
                .child(div().text_color(page.mu).child("Billable"))
                .child(
                    div()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .text_color(page.tx)
                        .child(format!("{billable} · {percent}%")),
                ),
        )
}

/// One day of the chart as drawn.
struct Day {
    at: usize,
    minutes: u32,
    today: bool,
    tipped: bool,
}

/// A day's column: a focusable picture read as "Monday: 6h 30m", its bar, its tip and its label below.
fn day_column(
    day: &Day,
    focus: &FocusHandle,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let Day {
        at,
        minutes,
        today,
        tipped,
    } = *day;
    let (short, long) = DAYS[at];
    let height = bar_height(minutes);
    let grow_delay = 100 + 60 * u16::try_from(at).unwrap_or(0);
    let colour = if today {
        page.acc
    } else if tipped {
        page.tx3
    } else {
        page.bar
    };
    let val = if minutes == 0 {
        "No time".to_owned()
    } else {
        logged_text(minutes)
    };
    let said = if minutes == 0 {
        format!("{long}: no time logged")
    } else {
        format!("{long}: {val}")
    };
    let selector = format!("hours-day-{at}");
    div()
        .id(("hours-day", at))
        .debug_selector(move || selector.clone())
        // The design's `button` has no action, so it reads as a picture that takes focus.
        .role(Role::Image)
        .aria_label(said)
        .track_focus(focus)
        .relative()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .justify_end()
        .items_center()
        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
            if let Some(screen) = &mut this.mine {
                screen.hover_day = if *inside {
                    Some(at)
                } else {
                    screen.hover_day.filter(|day| *day != at)
                };
            }
            cx.notify();
        }))
        .when(tipped, |column| {
            column.child(
                div()
                    .id("hours-tip")
                    .role(Role::Tooltip)
                    .aria_label(val.clone())
                    .absolute()
                    .bottom(px(height + 30.))
                    .py(px(3.))
                    .px(px(7.))
                    .rounded(px(6.))
                    .bg(page.pri)
                    .text_color(page.onpri)
                    .font_family(theme::MONO)
                    .font_features(theme::tabular())
                    .text_size(px(11.))
                    .whitespace_nowrap()
                    .child(val),
            )
        })
        .child(
            div()
                .w_full()
                .max_w(px(34.))
                .rounded_t(px(6.))
                .rounded_b(px(3.))
                .bg(colour)
                .with_animation(
                    ("hours-bar-fill", at),
                    // `.gy`: 700 ms, the first day 100 ms in, each next one 60 ms later.
                    gpui_kit::Animation::new(std::time::Duration::from_millis(u64::from(grow_delay) + 700))
                        .with_easing(motion::delayed(grow_delay, 700)),
                    move |bar, t| bar.h(px(height * t)),
                ),
        )
        .child(
            div()
                .absolute()
                .bottom(px(-20.))
                .text_size(px(11.5))
                .text_color(if today { page.tx } else { page.mu })
                .font_weight(if today {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .child(short),
        )
}

/// The table's fixed columns. Budget is the design's 190; Status and Next stand in for the
/// browser's auto layout at 1440 (`Dashboard.dc.html:111-113`).
const STATUS_W: f32 = 120.;
const BUDGET_W: f32 = 190.;
const NEXT_W: f32 = 220.;

/// The pill's words (`Dashboard.dc.html:200`).
pub(super) fn standing_text(standing: Standing) -> &'static str {
    match standing {
        Standing::OnTrack => "On track",
        Standing::AtRisk => "At risk",
        Standing::OffTrack => "Off track",
        Standing::OverBudget => "Over budget",
    }
}

/// Projects: a table of every live project, with a way to Reports (`Dashboard.dc.html:110-125`).
pub(super) fn projects_card(
    rows: Vec<AnyElement>,
    reports: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let head = |text: &'static str| {
        div()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.mu)
            .child(text)
    };
    div()
        .id("home-projects")
        .role(Role::Group)
        .aria_label("Projects")
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .child(
            div()
                .flex()
                .items_center()
                .pt(px(14.))
                .px(px(16.))
                .pb(px(8.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Projects"),
                )
                .child(
                    link("home-view-reports", "View reports", reports, &page).on_click(
                        cx.listener(|_, _, window, cx| {
                            window.dispatch_action(Box::new(OpenReports), cx);
                        }),
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .py(px(6.))
                .child(head("Project").flex_1().px(px(16.)))
                .child(head("Status").w(px(STATUS_W)).flex_none())
                .child(head("Budget").w(px(BUDGET_W)).flex_none().px(px(1.)))
                .child(
                    head("Next")
                        .w(px(NEXT_W))
                        .flex_none()
                        .pr(px(16.))
                        .flex()
                        .justify_end(),
                ),
        )
        .child(
            div()
                .id("home-project-rows")
                .role(Role::List)
                .aria_label("Projects")
                .children(rows),
        )
}

/// The Budget cell: a 5 px track filled up to 100% and the percent beside it.
fn budget_cell(budget: Option<u32>, fill: Rgba, page: &tokens::PageColors) -> Div {
    div()
        .w(px(BUDGET_W))
        .flex_none()
        .px(px(1.))
        .flex()
        .items_center()
        .gap(px(10.))
        .children(budget.map(|percent| {
            div()
                .flex_1()
                .h(px(5.))
                .rounded(px(3.))
                .bg(page.track)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded(px(3.))
                        .bg(fill)
                        .w(relative(ui::share(percent.min(100).into(), 100))),
                )
        }))
        .child(
            div()
                .w(px(40.))
                .flex_none()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(12.))
                .text_color(page.tx3)
                .child(budget.map_or_else(String::new, |percent| format!("{percent}%"))),
        )
}

/// One project row: name, pill, budget used and next milestone. Enter or a click opens it.
pub(super) fn project_row(
    line: Line,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let target = line.target;
    let label = line.label();
    let (fill_pill, text_pill, fill) = match line.standing {
        Some(Standing::AtRisk) => (page.warn_bg, page.warn_fg, tokens::MARK_DOING),
        Some(Standing::OffTrack | Standing::OverBudget) => {
            (page.bad_bg, page.bad_fg, tokens::MARK_LATE)
        }
        Some(Standing::OnTrack) | None => (page.ok_bg, page.ok_fg, page.tx2),
    };
    let row = div()
        .id(SharedString::from(format!("mine-{label}")))
        .role(Role::ListItem)
        .aria_label(label)
        .track_focus(focus)
        // 45 px under the 1 px rule above: the design's 46 px row. The clear frame turns into
        // the focus ring.
        .h(px(45.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .text_size(px(13.))
        .cursor_pointer()
        .hover(move |row| row.bg(page.row_hov_card))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| this.open_line(target, window, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(9.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .rounded_full()
                        .bg(theme::hex(&line.colour, p.accent)),
                )
                .child(div().min_w_0().truncate().child(line.text)),
        )
        .child(
            div()
                .w(px(STATUS_W))
                .flex_none()
                .flex()
                .children(line.standing.map(|standing| {
                    div()
                        .h(px(22.))
                        .px(px(8.))
                        .rounded_full()
                        .bg(fill_pill)
                        .text_color(text_pill)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .flex_none()
                        .child(standing_text(standing))
                })),
        )
        .child(budget_cell(line.budget, fill, &page))
        .child(
            div()
                .w(px(NEXT_W))
                .flex_none()
                .pr(px(16.))
                .flex()
                .justify_end()
                .text_size(px(12.5))
                .text_color(page.tx3)
                .child(div().min_w_0().truncate().child(line.detail)),
        );
    div()
        .border_t_1()
        .border_color(page.b1)
        .child(row)
        .into_any_element()
}

/// A row of the page's three 16-apart tracks: `wide` spans two, `narrow` takes the third
/// (`Dashboard.dc.html:71, 109`).
pub(super) fn row(wide: impl IntoElement, narrow: impl IntoElement) -> Div {
    div()
        .grid()
        .grid_cols(3)
        .gap(px(16.))
        .items_start()
        .child(div().col_span(2).min_w_0().child(wide))
        .child(narrow)
}

/// How many notifications Activity lists (`Dashboard.dc.html:167`).
pub(super) const RECENT: usize = 4;

/// Activity: the newest notifications, each opening in the Inbox, and a way there
/// (`Dashboard.dc.html:127-138`).
pub(super) fn activity_card(
    rows: Vec<AnyElement>,
    inbox: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let empty = rows.is_empty();
    div()
        .id("home-activity")
        .role(Role::Group)
        .aria_label("Recent activity")
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .child(
            div()
                .flex()
                .items_center()
                .pt(px(14.))
                .px(px(16.))
                .pb(px(8.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Activity"),
                )
                .child(
                    link("home-open-inbox", "Open inbox", inbox, &page)
                        .on_click(cx.listener(|this, _, window, cx| this.open_inbox(window, cx))),
                ),
        )
        .child(
            div()
                .id("home-activity-rows")
                .role(Role::List)
                .aria_label("Activity")
                .px(px(6.))
                .pb(px(8.))
                .flex()
                .flex_col()
                .children(rows)
                .when(empty, |list| {
                    list.child(
                        div()
                            .id("home-activity-empty")
                            .role(Role::Label)
                            .aria_label("No activity yet.")
                            .py(px(28.))
                            .px(px(10.))
                            .flex()
                            .justify_center()
                            .text_color(page.mu)
                            .child("No activity yet."),
                    )
                }),
        )
}

/// A card header's quiet link, "View reports" or "Open inbox": a tab stop with a focus ring.
fn link(
    id: &'static str,
    text: &'static str,
    focus: &FocusHandle,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(text)
        .track_focus(focus)
        .rounded(px(4.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|link| link.border_color(tokens::FOCUS_RING))
        .cursor_pointer()
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(text)
}

/// One Activity row: avatar, who and what, when and where, and a dot while unread.
pub(super) fn activity_row(
    at: usize,
    recent: Recent,
    slot: Option<usize>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let (fill, ink) = slot.map_or((p.avatar, p.avatar_text), |slot| {
        tokens::avatar(slot, p.mode)
    });
    let unread = if recent.read { "" } else { ", unread" };
    let label = format!("{} {}, {}{unread}", recent.name, recent.text, recent.meta);
    let id = recent.id;
    let selector = format!("home-activity-{at}");
    div()
        .id(("home-activity-row", at))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .track_focus(focus)
        .flex()
        .gap(px(10.))
        .py(px(9.))
        .px(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(move |row| row.bg(page.row_hov_card))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| this.open_in_inbox(id, window, cx)))
        .child(
            div()
                .flex_none()
                .size(px(26.))
                .rounded_full()
                .bg(fill)
                .text_color(ink)
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(theme::initials(&recent.name)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.2))
                        // The name at 500 in tx, what they did in tx3.
                        .text_color(page.tx3)
                        .child(
                            StyledText::new(format!("{} {}", recent.name, recent.text))
                                .with_highlights([(
                                    0..recent.name.len(),
                                    HighlightStyle {
                                        color: Some(page.tx.into()),
                                        font_weight: Some(FontWeight::MEDIUM),
                                        ..HighlightStyle::default()
                                    },
                                )]),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(page.mu)
                        .child(recent.meta),
                ),
        )
        .child(
            div()
                .flex_none()
                .mt(px(6.))
                .size(px(7.))
                .rounded_full()
                .when(!recent.read, |dot| dot.bg(page.acc)),
        )
        .into_any_element()
}
