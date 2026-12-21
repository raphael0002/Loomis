//! Timesheet (G then T): your week, one row per issue you logged time on, Monday to Sunday.
//! A cell logs time on its day; Left and Right pick the day whose entries show below.
use crate::components::segmented::{self, Size};
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    Day, IssueId, ProjectId, SheetRow, TimeEntryId, UserId, WEEK_TARGET_MINUTES, WeekHours,
    progress_percent, timesheet, week_hours, week_start,
};
use gpui_kit::{
    AnimationExt, AnyElement, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful,
    Window, div, prelude::*,
};
use protocol::{Op, TimeSource};

use super::{
    ColumnLeft, ColumnRight, OpenTimesheet, Workspace,
    budget::hours_text,
    planning::{clock_at, date_text, issue_key, today},
    sidebar::control,
};
use crate::{icons::Icon, motion, theme, ui};

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const DAY: f32 = 64.;
const TOTAL: f32 = 80.;
const BILLABLE: f32 = 104.;

pub(super) struct Screen {
    /// The screen itself, focused so its keys work.
    focus: FocusHandle,
    /// The week shown, by its Monday.
    monday: Day,
    /// The day picked, 0 for Monday: the entries below are its.
    day: usize,
    /// Previous week, this week, next week.
    week: [FocusHandle; 3],
    stop: FocusHandle,
    days: [FocusHandle; 7],
    /// One per issue row, in order.
    rows: Vec<FocusHandle>,
    /// One per entry of the picked day.
    entries: Vec<FocusHandle>,
    /// Submits the shown week.
    submit: FocusHandle,
    /// Approve and reject, per submitted week.
    decisions: HashMap<(UserId, Day), [FocusHandle; 2]>,
}

/// A week waiting for an admin's decision.
struct Waiting {
    user: UserId,
    monday: Day,
    label: String,
}

/// One issue's row.
struct Task {
    issue: IssueId,
    key: String,
    title: String,
    row: SheetRow<(usize, u32, IssueId)>,
}

/// A project's rows under its name.
struct Group {
    /// The project's place in name order.
    rank: usize,
    name: String,
    colour: String,
    total: u32,
    tasks: Vec<Task>,
}

/// One entry on the picked day.
struct Entry {
    id: TimeEntryId,
    title: String,
    note: String,
    source: &'static str,
    minutes: u16,
    /// "09:00 – 10:42" for a timer's.
    range: Option<String>,
}

struct Sheet {
    monday: Day,
    today: Day,
    day: usize,
    groups: Vec<Group>,
    week: WeekHours,
    entries: Vec<Entry>,
    /// Key, title and "h:mm" of your running timer.
    timer: Option<(String, String, String)>,
    /// Your week's approval and who decided it.
    approval: Option<(domain::Approval, Option<String>)>,
    /// Submitted weeks someone else owns, for an admin to decide.
    waiting: Vec<Waiting>,
}

impl Sheet {
    fn day(&self, at: usize) -> Day {
        self.monday.plus(i32::try_from(at).unwrap_or(0))
    }

    /// "Monday, Dec 7".
    fn day_name(&self, at: usize) -> String {
        let name = WEEKDAYS.get(at).copied().unwrap_or_default();
        format!("{name}, {}", date_text(self.day(at), self.today))
    }

    fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.groups.iter().flat_map(|group| &group.tasks)
    }
}

/// Opening the Timesheet from anywhere.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(
        cx.listener(|this, _: &OpenTimesheet, window, cx| this.open_timesheet(window, cx)),
    )
}

impl Workspace {
    pub(super) fn open_timesheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.timesheet.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let today = today();
            let monday = week_start(today);
            let screen = Screen {
                focus: cx.focus_handle(),
                monday,
                day: usize::try_from(today.days() - monday.days()).unwrap_or(0),
                week: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                stop: cx.focus_handle().tab_stop(true),
                days: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                rows: Vec::new(),
                entries: Vec::new(),
                submit: cx.focus_handle().tab_stop(true),
                decisions: HashMap::new(),
            };
            screen.focus.focus(window, cx);
            self.timesheet = Some(screen);
        }
        cx.notify();
    }

    /// True if the Timesheet was open; the issues come back.
    pub(super) fn close_timesheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.timesheet.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// The week `weeks` from the one shown; `None` goes back to this week. Never past it.
    fn move_week(&mut self, weeks: Option<i32>, window: &mut Window, cx: &mut Context<Self>) {
        let this_week = week_start(today());
        if let Some(screen) = self.timesheet.as_mut() {
            screen.monday = match weeks {
                Some(weeks) => screen.monday.plus(weeks * 7).min(this_week),
                None => this_week,
            };
            if screen.monday == this_week {
                // This week's button and Next go away or go still: the keys stay here.
                screen.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    /// Picks day `at` (0 for Monday) of the week shown.
    fn pick_day(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(screen) = self.timesheet.as_mut() {
            screen.day = at.min(6);
            cx.notify();
        }
    }

    /// Logs time on `issue` on day `at` of the week shown, which becomes the picked day.
    fn log_on(&mut self, issue: IssueId, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(monday) = self.timesheet.as_ref().map(|screen| screen.monday) else {
            return;
        };
        self.pick_day(at, cx);
        let day = monday.plus(i32::try_from(at.min(6)).unwrap_or(0));
        self.log_time_on(issue, day, window, cx);
    }

    /// The Stop button: stops your timer and keeps the keys on the Timesheet.
    fn stop_from_timesheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_running_timer(cx);
        if let Some(screen) = self.timesheet.as_ref() {
            screen.focus.focus(window, cx);
        }
    }

    fn sheet(&self, monday: Day, day: usize) -> Sheet {
        let model = self.engine.model();
        let mut projects: Vec<_> = model.projects().collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        let rank = |id: ProjectId| {
            projects
                .iter()
                .position(|p| p.id == id)
                .unwrap_or(usize::MAX)
        };
        // Entries on issues or projects no longer shown stay out of every figure alike.
        let mine: Vec<_> = model
            .my_entries()
            .filter_map(|e| {
                let issue = model.issue(e.issue)?;
                let at = rank(e.project);
                (at != usize::MAX).then_some((e, (at, issue.number, e.issue)))
            })
            .collect();
        let keyed: Vec<_> = mine
            .iter()
            .map(|(e, key)| (*key, e.day, e.minutes, e.billable))
            .collect();
        let mut groups: Vec<Group> = Vec::new();
        for row in timesheet(&keyed, monday) {
            let (at, _, issue) = row.key;
            let Some(found) = model.issue(issue) else {
                continue;
            };
            let task = Task {
                issue,
                key: issue_key(&model, found),
                title: found.title.clone(),
                row,
            };
            match groups.last_mut() {
                Some(group) if group.rank == at => {
                    group.total = group.total.saturating_add(task.row.total);
                    group.tasks.push(task);
                }
                _ => groups.push(Group {
                    rank: at,
                    name: projects
                        .get(at)
                        .map_or_else(String::new, |p| p.name.clone()),
                    colour: projects
                        .get(at)
                        .map_or_else(String::new, |p| p.color.clone()),
                    total: task.row.total,
                    tasks: vec![task],
                }),
            }
        }
        let week = week_hours(
            &mine
                .iter()
                .map(|(e, _)| (e.day, e.minutes, e.billable))
                .collect::<Vec<_>>(),
            monday,
        );
        let on = monday.plus(i32::try_from(day).unwrap_or(0));
        let mut picked: Vec<_> = mine
            .iter()
            .map(|(e, _)| *e)
            .filter(|e| e.day == on)
            .collect();
        picked.sort_by_key(|e| (e.started_ms.unwrap_or(i64::MAX), e.id));
        let entries = picked
            .into_iter()
            .map(|e| Entry {
                id: e.id,
                title: model
                    .issue(e.issue)
                    .map_or_else(String::new, |i| i.title.clone()),
                note: e.note.clone(),
                source: match e.source {
                    TimeSource::Timer => "Timer",
                    TimeSource::Manual | TimeSource::Unknown => "Manual",
                },
                minutes: e.minutes,
                range: e
                    .started_ms
                    .zip(e.ended_ms)
                    .map(|(from, to)| format!("{} – {}", clock_at(from), clock_at(to))),
            })
            .collect();
        drop(model);
        let (approval, waiting) = self.approvals(monday);
        Sheet {
            monday,
            today: today(),
            day,
            groups,
            week,
            entries,
            timer: self.timer_text(),
            approval,
            waiting,
        }
    }

    /// Your week's approval, and the submitted weeks someone else owns.
    fn approvals(&self, monday: Day) -> (Option<(domain::Approval, Option<String>)>, Vec<Waiting>) {
        let model = self.engine.model();
        let me = model.me();
        let approval = model.week_approval(me, monday).map(|week| {
            let by = week.decided_by.and_then(|user| {
                model.member(user).map(|member| {
                    if user == me {
                        "you".to_owned()
                    } else {
                        member.name.clone()
                    }
                })
            });
            (week.status, by)
        });
        let waiting = model
            .week_approvals()
            .into_iter()
            .filter(|week| week.user != me && week.status == domain::Approval::Submitted)
            .map(|week| Waiting {
                user: week.user,
                monday: week.week_start,
                label: format!(
                    "{} · week of {}",
                    model
                        .member(week.user)
                        .map_or("Someone", |m| m.name.as_str()),
                    date_text(week.week_start, today())
                ),
            })
            .collect();
        (approval, waiting)
    }

    /// Sends the shown week for approval.
    pub(super) fn submit_week(&mut self, cx: &mut Context<Self>) {
        let Some(monday) = self.timesheet.as_ref().map(|s| s.monday) else {
            return;
        };
        let op = Op::SubmitWeek {
            week_start: monday,
            note: String::new(),
        };
        if self.edit(vec![op], cx).is_some() {
            self.show_toast("Week submitted for approval.", cx);
        }
    }

    /// Approves or rejects someone's submitted week.
    pub(super) fn decide_week(
        &mut self,
        user: UserId,
        monday: Day,
        approved: bool,
        cx: &mut Context<Self>,
    ) {
        let op = Op::DecideWeek {
            user,
            week_start: monday,
            approved,
            note: String::new(),
        };
        if self.edit(vec![op], cx).is_some() {
            self.show_toast(
                if approved {
                    "Week approved."
                } else {
                    "Week sent back."
                },
                cx,
            );
        }
    }
}

/// The Timesheet in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (monday, day) = this.timesheet.as_ref().map(|s| (s.monday, s.day))?;
    let p = theme::palette(cx);
    let sheet = this.sheet(monday, day);
    let workspace = this.title.clone();
    let this_picker_closed = this.picker.is_none();
    let screen = this.timesheet.as_mut()?;
    let tasks = sheet.tasks().count();
    while screen.rows.len() < tasks {
        screen.rows.push(cx.focus_handle().tab_stop(true));
    }
    screen.rows.truncate(tasks);
    while screen.entries.len() < sheet.entries.len() {
        screen.entries.push(cx.focus_handle().tab_stop(true));
    }
    screen.entries.truncate(sheet.entries.len());
    if this_picker_closed && window.focused(cx).is_none() {
        screen.focus.focus(window, cx);
    }
    let focus = screen.focus.clone();
    let rows = screen.rows.clone();
    let entries = screen.entries.clone();
    let (week, stop, days) = (
        screen.week.clone(),
        screen.stop.clone(),
        screen.days.clone(),
    );
    let submit = screen.submit.clone();
    let decisions = decision_handles(screen, &sheet.waiting, cx);
    let waiting = waiting_rows(&decisions, &p, cx);
    Some(
        div()
            .id("timesheet")
            .key_context("Timesheet")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Timesheet")
            .on_action(cx.listener(|this, _: &ColumnLeft, _, cx| {
                let day = this.timesheet.as_ref().map_or(0, |s| s.day);
                this.pick_day(day.saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|this, _: &ColumnRight, _, cx| {
                let day = this.timesheet.as_ref().map_or(0, |s| s.day);
                this.pick_day(day + 1, cx);
            }))
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .id("timesheet-page")
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(28.))
                    .pt(px(20.))
                    .pb(px(28.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header(workspace, &sheet, (&week, &submit), &p, cx))
                    .children(timer(&sheet, &stop, &p, cx))
                    .child(figures(&sheet, &p))
                    .child(grid(&sheet, &rows, &p, cx))
                    .child(div().text_size(px(12.)).text_color(p.text_muted).child(
                        "Click a cell, or pick a row and press Enter, to log time on that \
                                 day. Left and Right pick the day.",
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_start()
                            .gap(px(18.))
                            .child(day_entries(&sheet, &days, &entries, &p, cx))
                            .child(by_project(&sheet, &p)),
                    )
                    .children((!waiting.is_empty()).then(|| {
                        div()
                            .id("waiting")
                            .role(Role::List)
                            .aria_label("Waiting for approval")
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.text_muted)
                                    .pb_1()
                                    .child("Waiting for approval"),
                            )
                            .children(waiting)
                    })),
            )
            .into_any_element(),
    )
}

/// "Dec 7 – 13, 2026", or "Nov 30 – Dec 6, 2026" across months.
fn week_text(monday: Day) -> String {
    let sunday = monday.plus(6);
    let (year, month, date) = sunday.ymd();
    if monday.ymd().1 == month {
        format!("{} – {date}, {year}", date_text(monday, sunday))
    } else {
        format!(
            "{} – {}, {year}",
            date_text(monday, sunday),
            date_text(sunday, sunday)
        )
    }
}

/// Your week's approval: what it reads, who decided, and whether it may be submitted.
fn approval(sheet: &Sheet) -> (&'static str, Option<String>, bool) {
    match &sheet.approval {
        None => ("Not submitted", None, true),
        Some((domain::Approval::Submitted, _)) => ("Submitted", None, false),
        Some((domain::Approval::Approved, by)) => ("Approved", by.clone(), false),
        Some((domain::Approval::Rejected, by)) => ("Sent back", by.clone(), true),
    }
}

/// The week's approval as a pill beside the title, as the reference's "Draft".
fn approval_pill(sheet: &Sheet, p: &theme::Palette) -> Stateful<Div> {
    let (text, by, _) = approval(sheet);
    // (dot, text, fill): the palette's tested text-on-fill pairs.
    let (dot, ink, fill) = match &sheet.approval {
        None => (p.text_faint, p.text_2, p.raised),
        Some((domain::Approval::Submitted, _)) => (p.accent_text, p.accent_text, p.info_bg),
        Some((domain::Approval::Approved, _)) => (theme::LIVE, p.text_2, p.raised),
        Some((domain::Approval::Rejected, _)) => (p.warn, p.warn, p.warn_bg),
    };
    let label = match &by {
        Some(by) => format!("Week approval: {text}, by {by}"),
        None => format!("Week approval: {text}"),
    };
    div()
        .id("week-approval")
        .role(Role::Group)
        .aria_label(label)
        .h(px(24.))
        .px(px(9.))
        .rounded(px(12.))
        .bg(fill)
        .text_color(ink)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().size(px(6.)).rounded_full().bg(dot))
        .child(match by {
            Some(by) => format!("{text} by {by}"),
            None => text.to_owned(),
        })
}

/// A label and two focus handles (approve, send back) per submitted week, keeping the handles
/// of weeks still waiting.
fn decision_handles(
    screen: &mut Screen,
    waiting: &[Waiting],
    cx: &mut Context<Workspace>,
) -> Vec<(String, UserId, Day, [FocusHandle; 2])> {
    screen
        .decisions
        .retain(|key, _| waiting.iter().any(|w| (w.user, w.monday) == *key));
    waiting
        .iter()
        .map(|waiting| {
            let handles = screen
                .decisions
                .entry((waiting.user, waiting.monday))
                .or_insert_with(|| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
            (
                waiting.label.clone(),
                waiting.user,
                waiting.monday,
                handles.clone(),
            )
        })
        .collect()
}

/// One row per submitted week, with Approve and Send back.
fn waiting_rows(
    rows: &[(String, UserId, Day, [FocusHandle; 2])],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    rows.iter()
        .map(|(label, user, monday, handles)| {
            let (user, monday) = (*user, *monday);
            let button = |which: usize, name: &'static str| {
                let approved = which == 0;
                control(
                    SharedString::from(format!("week-{which}-{user}-{}", monday.days())),
                    Role::Button,
                    name,
                    &handles[which],
                    p,
                )
                .h(px(26.))
                .px_2()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.decide_week(user, monday, approved, cx);
                }))
                .child(name)
            };
            div()
                .id(SharedString::from(format!(
                    "waiting-{user}-{}",
                    monday.days()
                )))
                .role(Role::ListItem)
                .aria_label(label.clone())
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(34.))
                .px_2()
                .child(div().flex_1().truncate().child(label.clone()))
                .child(button(0, "Approve"))
                .child(button(1, "Send back"))
                .into_any_element()
        })
        .collect()
}

/// A small square button with one icon.
fn square(
    id: &'static str,
    label: &'static str,
    glyph: Icon,
    enabled: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    if !enabled {
        return div()
            .id(id)
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .child(ui::icon(glyph, 14., p.text_faint));
    }
    control(id, Role::Button, label, focus, p)
        .debug_selector(move || id.to_owned())
        .size(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(glyph, 14., p.text_2))
}

/// Workspace › Timesheet, the title, and the week with its arrows.
fn header(
    workspace: SharedString,
    sheet: &Sheet,
    (week, submit): (&[FocusHandle; 3], &FocusHandle),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let current = sheet.monday >= week_start(sheet.today);
    let [previous, this_week, next] = week;
    let range = week_text(sheet.monday);
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(16.))
        .child(title(workspace, sheet, p))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .when(!current, |row| {
                    row.child(
                        ui::outlined("sheet-this-week", "This week", this_week, p)
                            .px(px(12.))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.move_week(None, window, cx)),
                            )
                            .child("This week"),
                    )
                })
                .child(
                    div()
                        .id("sheet-week")
                        .role(Role::Group)
                        .aria_label(format!("Week of {range}"))
                        .h(px(36.))
                        .px(px(3.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(p.card_border)
                        .bg(p.well)
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            square(
                                "sheet-previous",
                                "Previous week",
                                Icon::Back,
                                true,
                                previous,
                                p,
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| this.move_week(Some(-1), window, cx),
                            )),
                        )
                        .child(
                            div()
                                .min_w(px(150.))
                                .flex()
                                .justify_center()
                                .font_family(theme::MONO)
                                .text_size(px(12.5))
                                .child(range),
                        )
                        .child(
                            square("sheet-next", "Next week", Icon::Forward, !current, next, p)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.move_week(Some(1), window, cx);
                                })),
                        ),
                )
                .when(approval(sheet).2, |row| {
                    row.child(
                        ui::primary("sheet-submit", "Submit week", submit, p)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_week(cx)))
                            .child(ui::icon(Icon::Check, 14., p.on_primary))
                            .child("Submit week"),
                    )
                }),
        )
}

/// Your running timer, with its Stop button; nothing when none runs.
fn timer(
    sheet: &Sheet,
    stop: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let (key, title, clock) = sheet.timer.clone()?;
    let ring = p.accent_text;
    Some(
        div()
            .id("sheet-timer")
            .role(Role::Group)
            .aria_label(format!("Timer running on {key} {title}, {clock}"))
            .flex_none()
            .h(px(60.))
            .px(px(18.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.card)
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(8.))
                    .flex_none()
                    .rounded_full()
                    .bg(theme::LIVE),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(theme::MONO)
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(key),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                div()
                    .font_family(theme::MONO)
                    .font_features(theme::tabular())
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(clock),
            )
            .child(
                div()
                    .id("sheet-stop")
                    .debug_selector(|| "sheet-stop".to_owned())
                    .role(Role::Button)
                    .aria_label("Stop timer")
                    .track_focus(stop)
                    .h(px(36.))
                    .px(px(14.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .bg(p.stop_bg)
                    .text_color(p.danger)
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .focus_visible(move |style| style.border_color(ring))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.stop_from_timesheet(window, cx);
                    }))
                    .child(ui::icon(Icon::Stop, 12., p.danger))
                    .child("Stop"),
            ),
    )
}

/// Logged against the week's target, billable, and the picked day among the week's.
fn figures(sheet: &Sheet, p: &theme::Palette) -> Stateful<Div> {
    let week = &sheet.week;
    let target = i64::from(WEEK_TARGET_MINUTES);
    let percent = progress_percent(week.billable, week.total);
    let busiest = week.days.iter().copied().max().unwrap_or(0).max(1);
    let bars = week.days.iter().enumerate().map(|(at, minutes)| {
        let fill = if at == sheet.day {
            p.accent
        } else {
            p.border_heavy
        };
        let share = ui::share(i64::from(*minutes), i64::from(busiest));
        div().flex_1().h_full().flex().items_end().child(
            div()
                .w_full()
                .min_h(px(2.))
                .rounded(px(2.))
                .bg(fill)
                .with_animation(
                    ("sheet-bar", at),
                    gpui_kit::Animation::new(motion::GROW).with_easing(motion::ease_standard),
                    move |el, t| el.h(gpui_kit::relative(share * t)),
                ),
        )
    });
    let picked = week.days.get(sheet.day).copied().unwrap_or(0);
    ui::strip("sheet-figures", p)
        .flex_none()
        .child(ui::figure(
            "Logged",
            hours_text(week.total.into()),
            Some(format!("of {}", hours_text(target))),
            ui::meter(&[(ui::share(week.total.into(), target), p.accent)], None, p),
            p,
        ))
        .child(ui::figure(
            "Billable",
            hours_text(week.billable.into()),
            Some(format!("{percent}%")),
            ui::meter(
                &[(ui::share(week.billable.into(), week.total.into()), p.accent)],
                None,
                p,
            ),
            p,
        ))
        .child(ui::figure(
            "By day",
            hours_text(picked.into()),
            WEEKDAYS.get(sheet.day).map(|name| (*name).to_owned()),
            div().h(px(28.)).flex().gap(px(4.)).children(bars),
            p,
        ))
}

/// One cell of the grid's columns: fixed width, right-aligned, tabular.
fn cell(width: f32, text: String, colour: Rgba) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .flex()
        .justify_end()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(12.5))
        .text_color(colour)
        .child(text)
}

/// "1:30", or a dash for nothing.
fn minutes_text(minutes: u32) -> String {
    if minutes == 0 {
        "–".to_owned()
    } else {
        format!("{}:{:02}", minutes / 60, minutes % 60)
    }
}

/// The days across the top, today marked, the picked one tinted.
fn grid_head(sheet: &Sheet, p: &theme::Palette) -> Div {
    let days = (0..7).map(|at| {
        let day = sheet.day(at);
        let short = WEEKDAYS
            .get(at)
            .and_then(|name| name.get(..3))
            .unwrap_or_default();
        let (_, _, date) = day.ymd();
        let today = day == sheet.today;
        div()
            .w(px(DAY))
            .flex_none()
            .py(px(6.))
            .rounded(px(6.))
            .when(at == sheet.day, |col| col.bg(p.hover))
            .flex()
            .flex_col()
            .items_center()
            .text_size(px(12.))
            .text_color(if today { p.accent_text } else { p.text_muted })
            .when(today, |col| col.font_weight(FontWeight::SEMIBOLD))
            .child(short.to_owned())
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .child(if today {
                        "Today".to_owned()
                    } else {
                        date.to_string()
                    }),
            )
    });
    div()
        .px(px(12.))
        .pb(px(4.))
        .flex()
        .items_center()
        .gap(px(4.))
        .border_b_1()
        .border_color(p.card_border)
        .child(
            div()
                .flex_1()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child("Task"),
        )
        .children(days)
        .child(cell(TOTAL, "Total".to_owned(), p.text_muted).font_family(theme::FONT))
        .child(cell(BILLABLE, "Billable".to_owned(), p.text_muted).font_family(theme::FONT))
}

/// The week as a grid: a row per issue under its project, and each day's total.
fn grid(
    sheet: &Sheet,
    rows: &[FocusHandle],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let total = sheet.week.total;
    let label = if total == 0 {
        format!("Week of {}, nothing logged", week_text(sheet.monday))
    } else {
        format!(
            "Week of {}, {} logged",
            week_text(sheet.monday),
            hours_text(total.into())
        )
    };
    let mut handles = rows.iter();
    let mut at = 0;
    let mut body: Vec<AnyElement> = Vec::new();
    for group in &sheet.groups {
        body.push(group_row(group, p).into_any_element());
        for task in &group.tasks {
            let Some(focus) = handles.next() else {
                break;
            };
            body.push(task_row(at, task, sheet, focus, p, cx).into_any_element());
            at += 1;
        }
    }
    let empty = sheet.groups.is_empty().then(|| {
        div()
            .py(px(28.))
            .flex()
            .justify_center()
            .text_size(px(13.))
            .text_color(p.text_muted)
            .child("Nothing logged this week. T starts a timer on an issue; Shift+T logs time.")
    });
    div()
        .id("sheet-grid")
        .role(Role::Group)
        .aria_label(label)
        .flex_none()
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card)
        .pt(px(10.))
        .flex()
        .flex_col()
        .child(grid_head(sheet, p))
        .child(
            div()
                .id("sheet-rows")
                .role(Role::List)
                .aria_label("Issues this week")
                .flex()
                .flex_col()
                .children(body),
        )
        .children(empty)
        .child(totals_row(sheet, p))
}

/// A project's name, how many issues, and their total.
fn group_row(group: &Group, p: &theme::Palette) -> Div {
    let count = group.tasks.len();
    let tasks = if count == 1 { "issue" } else { "issues" };
    div()
        .h(px(34.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(p.well)
        .border_b_1()
        .border_color(p.card_border)
        .child(
            div()
                .size(px(8.))
                .flex_none()
                .rounded(px(2.))
                .bg(theme::hex(&group.colour, p.accent)),
        )
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(group.name.clone()),
        )
        .child(
            div()
                .flex_1()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(format!("{count} {tasks}")),
        )
        .child(cell(TOTAL, hours_text(group.total.into()), p.text_2))
}

/// One issue: its title and key, a cell per day, its total and how much is billable.
/// One day of a task row: a click logs time on that day, which also highlights the day
/// picked on the sheet.
fn day_cell(
    at: usize,
    day: usize,
    task: &Task,
    sheet: &Sheet,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let minutes = task.row.days.get(day).copied().unwrap_or(0);
    let logged = if minutes == 0 {
        "nothing logged".to_owned()
    } else {
        hours_text(minutes.into())
    };
    let picked = day == sheet.day;
    let issue = task.issue;
    let id = format!("sheet-cell-{at}-{day}");
    let selector = id.clone();
    let fill = SharedString::from(format!("{id}-fill"));
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(format!("{} on {}, {logged}", task.key, sheet.day_name(day)))
        .w(px(DAY))
        .h(px(32.))
        .flex_none()
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(12.5))
        .text_color(if minutes == 0 { p.text_faint } else { p.text })
        .cursor_pointer()
        .relative()
        .when(picked, |cell| cell.bg(p.hover))
        .child(ui::hover_fill(
            fill,
            6.,
            if picked {
                p.hover
            } else {
                p.raised.opacity(0.)
            },
            p.raised,
        ))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.log_on(issue, day, window, cx);
        }))
        .child(minutes_text(minutes))
}

fn task_row(
    at: usize,
    task: &Task,
    sheet: &Sheet,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let issue = task.issue;
    let row = &task.row;
    let cells: Vec<_> = (0..7)
        .map(|day| day_cell(at, day, task, sheet, p, cx))
        .collect();
    let (billable, colour) = match (row.billable, row.total) {
        (0, _) => ("Non-billable", p.text_faint),
        (b, t) if b == t => ("Billable", p.accent_text),
        _ => ("Part billable", p.text_2),
    };
    control(
        SharedString::from(format!("sheet-row-{at}")),
        Role::ListItem,
        format!(
            "{} {}, {} this week",
            task.key,
            task.title,
            hours_text(row.total.into())
        ),
        focus,
        p,
    )
    .debug_selector(move || format!("sheet-row-{at}"))
    .min_h(px(52.))
    .px(px(12.))
    .rounded_none()
    .border_b_1()
    .border_color(p.card_border)
    .flex()
    .items_center()
    .gap(px(4.))
    .on_click(cx.listener(move |this, _, window, cx| {
        let day = this.timesheet.as_ref().map_or(0, |s| s.day);
        this.log_on(issue, day, window, cx);
    }))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .truncate()
                    .text_size(px(13.5))
                    .child(task.title.clone()),
            )
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .text_color(p.text_muted)
                    .child(task.key.clone()),
            ),
    )
    .children(cells)
    .child(cell(TOTAL, hours_text(row.total.into()), p.text).font_weight(FontWeight::SEMIBOLD))
    .child(
        div()
            .w(px(BILLABLE))
            .flex_none()
            .flex()
            .justify_end()
            .text_size(px(12.))
            .text_color(colour)
            .child(billable),
    )
}

/// Each day's total, the week's, and its billable share.
fn totals_row(sheet: &Sheet, p: &theme::Palette) -> Div {
    let week = &sheet.week;
    let days = week.days.iter().enumerate().map(|(at, minutes)| {
        div()
            .w(px(DAY))
            .flex_none()
            .py(px(6.))
            .rounded(px(6.))
            .when(at == sheet.day, |col| col.bg(p.hover))
            .flex()
            .justify_center()
            .font_family(theme::MONO)
            .font_features(theme::tabular())
            .text_size(px(12.5))
            .text_color(if *minutes == 0 { p.text_faint } else { p.text })
            .child(minutes_text(*minutes))
    });
    div()
        .min_h(px(48.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(4.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().flex_1().text_size(px(13.5)).child("Day total"))
        .children(days)
        .child(cell(TOTAL, hours_text(week.total.into()), p.text))
        .child(cell(
            BILLABLE,
            format!("{}%", progress_percent(week.billable, week.total)),
            p.text_muted,
        ))
}

/// A titled card with a line under the title.
fn card(title: String, detail: String, p: &theme::Palette) -> Div {
    div()
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card)
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(detail),
                ),
        )
}

/// The picked day's entries, with a tab per day; an entry opens to change or remove it.
fn day_entries(
    sheet: &Sheet,
    days: &[FocusHandle; 7],
    entries: &[FocusHandle],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let minutes = sheet.week.days.get(sheet.day).copied().unwrap_or(0);
    let count = sheet.entries.len();
    let noun = if count == 1 { "entry" } else { "entries" };
    let name = sheet.day_name(sheet.day);
    let tabs: Vec<_> = days
        .iter()
        .enumerate()
        .map(|(at, focus)| {
            let logged = sheet.week.days.get(at).copied().unwrap_or(0);
            let letter = WEEKDAYS
                .get(at)
                .and_then(|name| name.get(..1))
                .unwrap_or_default();
            segmented::tab(
                SharedString::from(format!("sheet-day-{at}")),
                format!("{}, {}", sheet.day_name(at), hours_text(logged.into())),
                at == sheet.day,
                focus,
                Size::Small,
                p.mode,
            )
            .w(px(32.))
            .px_0()
            .text_size(px(12.))
            .on_click(cx.listener(move |this, _, _, cx| this.pick_day(at, cx)))
            .child(letter.to_owned())
        })
        .collect();
    let list: Vec<_> = sheet
        .entries
        .iter()
        .zip(entries)
        .enumerate()
        .map(|(at, (entry, focus))| entry_row(at, entry, focus, p, cx))
        .collect();
    let empty = list.is_empty().then(|| {
        div()
            .py(px(20.))
            .text_size(px(13.))
            .text_color(p.text_muted)
            .child("Nothing logged on this day.")
    });
    div()
        .id("sheet-entries")
        .role(Role::Group)
        .aria_label(format!("Entries on {name}, {}", hours_text(minutes.into())))
        .flex_1()
        .min_w(px(420.))
        .child(
            card(
                name,
                format!("{} across {count} {noun}", hours_text(minutes.into())),
                p,
            )
            .child(
                segmented::track("sheet-days", "Day", Size::Small, p.mode)
                    .rounded(px(9.))
                    .bg(crate::ui::tokens::page(p.mode).card)
                    .children(tabs),
            )
            .child(
                div()
                    .id("sheet-entry-list")
                    .role(Role::List)
                    .aria_label("Entries")
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(list),
            )
            .children(empty),
        )
}

/// One entry: when, what, how it was logged, and how long.
fn entry_row(
    at: usize,
    entry: &Entry,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = entry.id;
    let length = hours_text(entry.minutes.into());
    control(
        SharedString::from(format!("sheet-entry-{at}")),
        Role::ListItem,
        format!("{}, {}, {length}", entry.title, entry.source),
        focus,
        p,
    )
    .debug_selector(move || format!("sheet-entry-{at}"))
    .min_h(px(52.))
    .px(px(8.))
    .rounded(px(8.))
    .flex()
    .items_center()
    .gap(px(12.))
    .on_click(cx.listener(move |this, _, window, cx| this.open_entry(id, window, cx)))
    .child(
        div()
            .w(px(110.))
            .flex_none()
            .font_family(theme::MONO)
            .text_size(px(11.5))
            .text_color(p.text_muted)
            .child(entry.range.clone().unwrap_or_else(|| "–".to_owned())),
    )
    .child(
        div()
            .w(px(2.))
            .h(px(30.))
            .flex_none()
            .rounded(px(1.))
            .bg(p.accent),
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
                    .truncate()
                    .text_size(px(13.5))
                    .child(entry.title.clone()),
            )
            .when(!entry.note.is_empty(), |text| {
                text.child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(entry.note.clone()),
                )
            }),
    )
    .child(
        div()
            .flex_none()
            .h(px(22.))
            .px(px(8.))
            .rounded(px(6.))
            .bg(p.well)
            .flex()
            .items_center()
            .text_size(px(11.5))
            .text_color(p.text_2)
            .child(entry.source),
    )
    .child(cell(56., length, p.text).font_weight(FontWeight::SEMIBOLD))
}

/// Each project's share of the week's hours, as one bar and a line each.
fn by_project(sheet: &Sheet, p: &theme::Palette) -> Stateful<Div> {
    let total = i64::from(sheet.week.total);
    let colour = |group: &Group| theme::hex(&group.colour, p.accent);
    let parts: Vec<_> = sheet
        .groups
        .iter()
        .map(|group| (ui::share(group.total.into(), total), colour(group)))
        .collect();
    let lines = sheet.groups.iter().map(|group| {
        let percent = progress_percent(group.total, sheet.week.total);
        div()
            .h(px(32.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.))
            .child(
                div()
                    .size(px(8.))
                    .flex_none()
                    .rounded(px(2.))
                    .bg(colour(group)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(group.name.clone()),
            )
            .child(cell(44., format!("{percent}%"), p.text_muted))
            .child(
                cell(72., hours_text(group.total.into()), p.text).font_weight(FontWeight::SEMIBOLD),
            )
    });
    div()
        .id("sheet-by-project")
        .role(Role::Group)
        .aria_label(format!("By project, {} this week", hours_text(total)))
        .w(px(380.))
        .flex_none()
        .child(
            card(
                "By project".to_owned(),
                format!("Share of {} logged this week", hours_text(total)),
                p,
            )
            .child(ui::meter(&parts, None, p))
            .children(lines),
        )
}

/// The breadcrumb, then the title with the week's approval beside it.
fn title(workspace: SharedString, sheet: &Sheet, p: &theme::Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .text_color(p.text_muted)
                .child(workspace)
                .child(ui::icon(Icon::Chevron, 12., p.text_faint))
                .child(div().text_color(p.text).child("Timesheet")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .id("timesheet-title")
                        .role(Role::Heading)
                        .aria_label("Timesheet")
                        .text_size(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Timesheet"),
                )
                .child(approval_pill(sheet, p)),
        )
}
