//! Timesheet (G then T): your week (`Timesheet.dc.html`). Week is a grid you type hours into,
//! Calendar its entries on their hours, Team approvals the weeks an admin decides.
use crate::keys::hint;
use std::collections::HashMap;

use domain::{
    Approval, DAY_TARGET_MINUTES, Day, Money, TimeEntryId, UserId, WEEK_TARGET_MINUTES,
    nearest_percent, total_text, week_start,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FocusHandle, FontWeight, MouseDownEvent, Rgba, Role, ScrollHandle,
    SharedString, Stateful, Window, div, prelude::*, relative,
};
use protocol::Op;

use super::{
    ColumnLeft, ColumnRight, OpenTimesheet, WithdrawWeek, Workspace,
    menu::{self, Menu},
    planning::{WEEKDAYS, date_text, today},
    sidebar::control,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    theme::{self},
    ui::{self, tokens},
};

mod approvals;
mod calendar;
mod charts;
mod grid;
mod log_bar;
mod sheet;

use log_bar::Choice;
use sheet::Sheet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Week,
    Calendar,
    Approvals,
}

const TABS: [(Tab, &str, &str); 3] = [
    (Tab::Week, "Week", "sheet-tab-week"),
    (Tab::Calendar, "Calendar", "sheet-tab-calendar"),
    (Tab::Approvals, "Team approvals", "sheet-tab-approvals"),
];

/// The page's menus, one open at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// The log bar's task and day.
    Task,
    Day,
    /// Add a task, under the grid.
    Add,
    /// An entry of the calendar, and one being logged there.
    Entry(TimeEntryId),
    New,
}

pub(super) struct Screen {
    /// The screen itself, focused so its keys work.
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    /// The week shown, by its Monday.
    monday: Day,
    /// The day the log bar logs on, 0 for Monday.
    day: usize,
    tab: Tab,
    tabs: [FocusHandle; 3],
    /// Previous week, this week, next week.
    week: [FocusHandle; 3],
    /// Submits the shown week, or takes it back while it waits.
    submit: FocusHandle,
    copy: FocusHandle,
    menu: Menu<Open>,
    /// What the open task menu offers.
    choices: Vec<Choice>,
    log: log_bar::LogBar,
    grid: grid::Grid,
    calendar: calendar::Calendar,
    /// The calendar's entries.
    entries: HashMap<TimeEntryId, FocusHandle>,
    /// Approve and Send back, per submitted week.
    decisions: HashMap<(UserId, Day), [FocusHandle; 2]>,
}

/// Opening the Timesheet from anywhere.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(
        cx.listener(|this, _: &OpenTimesheet, window, cx| this.open_timesheet(window, cx)),
    )
    .on_action(cx.listener(|this, _: &WithdrawWeek, window, cx| {
        this.open_timesheet(window, cx);
        this.withdraw_week(cx);
    }))
}

impl Workspace {
    /// The timesheet at `monday`'s week, or at the weeks this person decides.
    pub(super) fn open_week(
        &mut self,
        monday: Day,
        decides: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_timesheet(window, cx);
        if let Some(screen) = &mut self.timesheet {
            screen.monday = monday;
            screen.tab = if decides { Tab::Approvals } else { Tab::Week };
        }
        cx.notify();
    }

    pub(super) fn open_timesheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.timesheet.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let today = today();
            let monday = week_start(today);
            let stop = || cx.focus_handle().tab_stop(true);
            let screen = Screen {
                focus: stop().tab_stop(false),
                scroll: ScrollHandle::new(),
                monday,
                day: usize::try_from(today.days() - monday.days()).unwrap_or(0),
                tab: Tab::Week,
                tabs: std::array::from_fn(|_| stop()),
                week: std::array::from_fn(|_| stop()),
                submit: stop(),
                copy: stop(),
                menu: Menu::new(),
                choices: Vec::new(),
                log: log_bar::LogBar::new(window, cx),
                grid: grid::Grid::new(window, cx),
                calendar: calendar::Calendar::new(window, cx),
                entries: HashMap::new(),
                decisions: HashMap::new(),
            };
            screen.focus.focus(window, cx);
            self.timesheet = Some(screen);
        }
        cx.notify();
    }

    /// True if the Timesheet was open; what was typed in a cell is saved and the issues come back.
    pub(super) fn close_timesheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.save_cell(cx);
        if self.timesheet.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// The week `weeks` from the one shown; `None` goes back to this week. Never past it.
    fn move_week(&mut self, weeks: Option<i32>, window: &mut Window, cx: &mut Context<Self>) {
        self.save_cell(cx);
        let this_week = week_start(today());
        if let Some(screen) = self.timesheet.as_mut() {
            screen.monday = match weeks {
                Some(weeks) => screen.monday.plus(weeks * 7).min(this_week),
                None => this_week,
            };
            screen.grid.clear();
            screen.calendar.leave();
            if screen.monday == this_week {
                // This week's button and Next go away or go still: the keys stay here.
                screen.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    /// Picks the day the log bar logs on, 0 for Monday.
    fn pick_day(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(screen) = self.timesheet.as_mut() {
            screen.day = at.min(6);
            cx.notify();
        }
    }

    fn pick_sheet_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.save_cell(cx);
        if let Some(screen) = self.timesheet.as_mut() {
            screen.tab = tab;
            screen.calendar.leave();
            cx.notify();
        }
    }

    /// Whether the shown week was submitted or approved, so its time stands.
    fn week_locked(&self) -> bool {
        self.timesheet
            .as_ref()
            .is_some_and(|screen| self.engine.model().week_locked(screen.monday))
    }

    /// True if one of the page's menus was open; focus goes back to its button.
    pub(super) fn close_timesheet_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &mut self.timesheet else {
            return false;
        };
        let button = match screen.menu.close() {
            None => return false,
            Some(Open::Task) => Some(&screen.log.task_button),
            Some(Open::Day) => Some(&screen.log.day_button),
            Some(Open::Add) => Some(&screen.grid.add),
            Some(Open::Entry(id)) => screen.entries.get(&id),
            Some(Open::New) => None,
        };
        button.unwrap_or(&screen.focus).focus(window, cx);
        cx.notify();
        true
    }

    /// A menu's button: opens `kind`, or closes it when it is the one open.
    fn press_sheet_menu(
        &mut self,
        kind: Open,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.timesheet.as_mut().is_none_or(|screen| {
            screen.menu.is_open(kind) || screen.menu.just_closed(event) == Some(kind)
        });
        self.close_timesheet_menu(window, cx);
        if open {
            return;
        }
        let choices = match kind {
            Open::Task => self.task_choices(false),
            Open::Add => self.task_choices(true),
            Open::Day | Open::Entry(_) | Open::New => Vec::new(),
        };
        let rows = match kind {
            Open::Day => 7,
            // The calendar opens its own.
            Open::Entry(_) | Open::New => return,
            Open::Task | Open::Add if choices.is_empty() => {
                return self.show_toast(
                    hint("No other task is assigned to you. Shift+T logs time on any task."),
                    cx,
                );
            }
            Open::Task | Open::Add => choices.len(),
        };
        if let Some(screen) = &mut self.timesheet {
            screen.choices = choices;
            screen.menu.open(kind, rows, 0, window, cx);
            cx.notify();
        }
    }

    /// Esc on the page's text fields: a cell drops what was typed, then the field lets go of the
    /// keys. False when none has them.
    pub(super) fn leave_sheet_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.revert_cell(window, cx) {
            return true;
        }
        let Some(screen) = &self.timesheet else {
            return false;
        };
        let typing = screen.log.typing(window, cx);
        if typing {
            screen.focus.focus(window, cx);
        }
        typing
    }

    /// Sends the shown week for approval.
    fn submit_week(&mut self, cx: &mut Context<Self>) {
        // Submitting locks the week: what was typed must be in it first.
        if !self.save_cell(cx) {
            return;
        }
        let Some(monday) = self.timesheet.as_ref().map(|s| s.monday) else {
            return;
        };
        let op = Op::SubmitWeek {
            week_start: monday,
            note: String::new(),
        };
        if self.send(vec![op], cx) {
            self.show_toast("Sent for approval", cx);
        }
    }

    /// Takes the shown week back before it is decided; Undo sends it again.
    fn withdraw_week(&mut self, cx: &mut Context<Self>) {
        let Some(monday) = self.timesheet.as_ref().map(|s| s.monday) else {
            return;
        };
        let waits = {
            let model = self.engine.model();
            model
                .week_approval(model.me(), monday)
                .is_some_and(|week| week.status.waits())
        };
        if !waits {
            return self.show_toast("This week is not waiting for approval", cx);
        }
        if let Some(step) = self.edit(vec![Op::WithdrawWeek { week_start: monday }], cx) {
            self.show_undo("Week withdrawn. Submit it again when it is ready", step, cx);
        }
    }
}

/// The Timesheet in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let screen = this.timesheet.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let sheet = this.sheet(screen.monday, &screen.grid.order());
    let workspace = this.title.clone();
    let picker_closed = this.picker.is_none();
    let screen = this.timesheet.as_mut()?;
    screen.sync(&sheet, window, cx);
    if picker_closed && window.focused(cx).is_none() {
        screen.focus.focus(window, cx);
    }
    let width = this.page_width(window);
    let screen = this.timesheet.as_ref()?;
    screen.grid.follow_focus(&sheet, window, cx);
    let editable = !sheet.locked() && screen.tab != Tab::Approvals;
    let body = match screen.tab {
        Tab::Week => grid::render(&sheet, screen, &p, cx),
        Tab::Calendar => calendar::render(&sheet, screen, window, &p, cx),
        Tab::Approvals => approvals::render(&sheet, screen, &p, cx),
    };
    let hint = match screen.tab {
        Tab::Week => {
            Some("Type 1:30, 1.5 or 90m. Enter moves down, and each day fills towards 8 hours.")
        }
        Tab::Calendar if sheet.locked() => Some("This week is locked."),
        Tab::Calendar => Some(
            "Drag an entry to move it, or its lower edge to change its length. Press or drag on \
             empty hours to log time there.",
        ),
        Tab::Approvals => None,
    };
    let log = editable.then(|| log_bar::render(&sheet, screen, window, &p, cx));
    let rise = |id: &'static str, child: Stateful<Div>, delay| {
        div().child(motion::rise_over(id, child, delay, motion::RISE))
    };
    let content = div()
        .pt(px(22.))
        .px(px(28.))
        .pb(px(40.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(header(workspace, &sheet, screen, &p, cx))
        .child(rise("sheet-figures-in", figures(&sheet, &p), 0))
        .child(toolbar(&sheet, screen, editable, &p, cx))
        .children(log.map(|log| rise("sheet-log-in", log, 0)))
        .child(rise("sheet-body-in", body, 30))
        .children(hint.map(|hint| {
            div()
                .mt(px(-6.))
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(hint)
        }))
        .when(screen.tab == Tab::Week, |column| {
            column.child(charts::render(&sheet, width, &p, window, cx))
        })
        .when(screen.tab == Tab::Calendar, |column| {
            column.child(rise("sheet-projects-in", by_project(&sheet, &p), 60))
        });
    Some(
        div()
            .id("timesheet")
            .key_context("Timesheet")
            .track_focus(&screen.focus)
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
            .overflow_y_scroll()
            .track_scroll(&screen.scroll)
            .child(content)
            .into_any_element(),
    )
}

impl Screen {
    /// Focus handles for what `sheet` shows, keeping those of what is still there.
    fn sync(&mut self, sheet: &Sheet, window: &Window, cx: &mut Context<Workspace>) {
        let mut stop = || cx.focus_handle().tab_stop(true);
        self.grid.sync(&sheet.tasks, &mut stop);
        self.entries
            .retain(|id, _| sheet.blocks.iter().any(|block| block.id == *id));
        for block in &sheet.blocks {
            self.entries.entry(block.id).or_insert_with(&mut stop);
        }
        self.decisions
            .retain(|key, _| sheet.people.iter().any(|p| (p.user, p.monday) == *key));
        for person in &sheet.people {
            self.decisions
                .entry((person.user, person.monday))
                .or_insert_with(|| std::array::from_fn(|_| stop()));
        }
        if self.tab == Tab::Calendar {
            self.calendar.sync(sheet, window);
        }
        if self.tab == Tab::Approvals && !sheet.approver {
            self.tab = Tab::Week;
        }
    }
}

/// A menu of the page: a press outside or Esc closes it, Down and Up walk its rows.
fn drop_menu(
    title: impl Into<SharedString>,
    width: f32,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let walk: menu::Step = |this, forward, window, cx| {
        if let Some(screen) = &this.timesheet {
            screen.menu.step(forward, window, cx);
        }
    };
    menu::panel(title, width, page, walk, cx).on_mouse_down_out(cx.listener(
        |this, event: &MouseDownEvent, window, cx| {
            if let Some(screen) = &mut this.timesheet {
                screen.menu.pressed_outside(event.position);
            }
            this.close_timesheet_menu(window, cx);
        },
    ))
}

/// "Dec 7 – 13", or "Nov 30 – Dec 6" across months (`Timesheet.dc.html:271`).
fn week_text(monday: Day) -> String {
    let sunday = monday.plus(6);
    let (_, month, date) = sunday.ymd();
    if monday.ymd().1 == month {
        format!("{} – {date}", date_text(monday, monday))
    } else {
        format!(
            "{} – {}",
            date_text(monday, monday),
            date_text(sunday, sunday)
        )
    }
}

/// `height: 24px; padding: 0 9px`, a dot and a word in one ink (`Timesheet.dc.html:107, 138`).
fn pill(text: &'static str, (fill, ink): (Rgba, Rgba)) -> Div {
    div()
        .h(px(24.))
        .px(px(9.))
        .rounded_full()
        .flex_none()
        .bg(fill)
        .text_color(ink)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().size(px(6.)).rounded_full().bg(ink))
        .child(text)
}

/// How a week stands, with `open` for one never sent: its word, and its fill and ink.
fn standing(
    status: Option<Approval>,
    open: &'static str,
    page: &tokens::PageColors,
) -> (&'static str, (Rgba, Rgba)) {
    match status {
        None => (open, (page.warn_bg, page.warn_fg)),
        Some(Approval::Submitted) => ("Submitted", (page.info_bg, page.info_fg)),
        Some(Approval::Approved) => ("Approved", (page.ok_bg, page.ok_fg)),
        Some(Approval::Rejected) => ("Sent back", (page.bad_bg, page.bad_fg)),
        Some(Approval::Withdrawn) => ("Withdrawn", (page.warn_bg, page.warn_fg)),
    }
}

/// The title with how the week stands beside it (`Timesheet.dc.html:107`).
fn title(sheet: &Sheet, page: &tokens::PageColors) -> Div {
    let (word, look) = standing(sheet.approval, "Draft", page);
    let by = |verb: &str| {
        sheet
            .decided_by
            .as_ref()
            .map(|name| format!("{verb} by {name}"))
    };
    let note = match sheet.approval {
        None => None,
        Some(Approval::Submitted) => Some("Waiting for approval".to_owned()),
        Some(Approval::Approved) => by("Approved"),
        Some(Approval::Rejected) => by("Sent back"),
        Some(Approval::Withdrawn) => Some("Not sent for approval".to_owned()),
    };
    let label = note
        .iter()
        .fold(format!("Week approval: {word}"), |label, note| {
            format!("{label}, {note}")
        });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(10.))
        .gap_y(px(8.))
        .child(
            div()
                .id("timesheet-title")
                .role(Role::Heading)
                .aria_label("Timesheet")
                .text_size(px(24.))
                .line_height(px(30.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Timesheet"),
        )
        .child(
            pill(word, look)
                .id("week-approval")
                .role(Role::Group)
                .aria_label(label),
        )
        .children(note.map(|note| div().text_size(px(13.)).text_color(page.mu).child(note)))
}

/// One arrow of the week switch: 34 px, still and faint when there is no week that way.
fn arrow(
    id: &'static str,
    label: &'static str,
    glyph: Icon,
    enabled: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    let button = if enabled {
        control(id, Role::Button, label, focus, p).debug_selector(move || id.to_owned())
    } else {
        div().id(id).opacity(0.35)
    };
    button
        .size(px(34.))
        .rounded(px(9.))
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(glyph, 14., tokens::page(p.mode).tx3))
}

/// Workspace › Timesheet, the title, the week with its arrows, and Submit week or Withdraw
/// (`Timesheet.dc.html:104-110`).
fn header(
    workspace: SharedString,
    sheet: &Sheet,
    screen: &Screen,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let current = sheet.this_week();
    let [previous, this_week, next] = &screen.week;
    let range = week_text(sheet.monday);
    let back = (!current).then(|| {
        ui::outlined("sheet-this-week", "This week", this_week, p)
            .px(px(12.))
            .rounded(px(10.))
            .on_click(cx.listener(|this, _, window, cx| this.move_week(None, window, cx)))
            .child(ui::words("This week"))
    });
    let switch = div()
        .id("sheet-week")
        .role(Role::Group)
        .aria_label(format!("Week of {range}"))
        .h(px(36.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .items_center()
        .child(
            arrow(
                "sheet-previous",
                "Previous week",
                Icon::Previous,
                true,
                previous,
                p,
            )
            .on_click(cx.listener(|this, _, window, cx| this.move_week(Some(-1), window, cx))),
        )
        .child(
            div()
                .min_w(px(118.))
                .flex()
                .justify_center()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .font_features(theme::tabular())
                .text_color(page.tx)
                .child(range),
        )
        .child(
            arrow("sheet-next", "Next week", Icon::Chevron, !current, next, p).when(
                !current,
                |next| {
                    next.on_click(
                        cx.listener(|this, _, window, cx| this.move_week(Some(1), window, cx)),
                    )
                },
            ),
        );
    let send = send_button(sheet, &screen.submit, p, cx);
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "timesheet-crumbs",
                    [workspace],
                    "Timesheet",
                    &page,
                ))
                .child(title(sheet, &page)),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .children(back)
                .child(switch)
                .children(send),
        )
}

/// Submit week while its time may change, Withdraw while it waits; nothing once it is approved.
fn send_button(
    sheet: &Sheet,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    if sheet.approval.is_some_and(Approval::waits) {
        let withdraw = ui::outlined("sheet-withdraw", "Withdraw week", focus, p)
            .px(px(12.))
            .rounded(px(10.))
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                // It stands where Submit stood: the second press of a double click is not for it.
                if event.click_count() < 2 {
                    this.withdraw_week(cx);
                }
            }))
            .child(ui::words("Withdraw"));
        return Some(withdraw.into_any_element());
    }
    (!sheet.locked()).then(|| {
        ui::primary("sheet-submit", "Submit week", focus, p)
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                // It stands where Withdraw stood, too.
                if event.click_count() < 2 {
                    this.submit_week(cx);
                }
            }))
            .child(ui::icon(Icon::EventStatus, 14., page.onpri))
            .child(ui::words("Submit week"))
            .into_any_element()
    })
}

/// Logged, billable, what that is worth (finance members), and what is left of 40 hours
/// (`Timesheet.dc.html:111-115, 281`).
fn figures(sheet: &Sheet, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let week = &sheet.week;
    let (total, billable) = (i64::from(week.total), i64::from(week.billable));
    let target = i64::from(WEEK_TARGET_MINUTES);
    let share = if total == 0 {
        String::new()
    } else {
        format!("{}% of logged", nearest_percent(billable, total))
    };
    let value = sheet.money.as_ref().map(|money| {
        ui::stat(
            "Value",
            Money::new(money.minor, money.currency).short(),
            (money.rate_text(), page.mu),
            ui::meter(&[(ui::share(billable, target), tokens::MARK_DONE)], p),
            p,
        )
    });
    let (left, amount) = match WEEK_TARGET_MINUTES.checked_sub(week.total) {
        None | Some(0) => ("Full week logged", "Done".to_owned()),
        Some(left) => ("Left to 40 hours", total_text(left)),
    };
    let against = if sheet.this_week() {
        let sign = if week.total >= sheet.last {
            "+"
        } else {
            "\u{2212}"
        };
        let change = total_text(week.total.abs_diff(sheet.last));
        format!("{sign}{change} on last week")
    } else if sheet.locked() {
        "Final".to_owned()
    } else {
        "Not submitted".to_owned()
    };
    // Monday to Friday, each a fifth of the bar less the gaps.
    let days: Vec<(f32, Rgba)> = week.days[..5]
        .iter()
        .map(|minutes| {
            let full = *minutes >= DAY_TARGET_MINUTES;
            let part = ui::share((*minutes).into(), DAY_TARGET_MINUTES.into()).min(1.);
            (part * 0.194, if full { tokens::MARK_DONE } else { page.b4 })
        })
        .collect();
    ui::strip("sheet-figures", p)
        .role(Role::Group)
        .aria_label("This week in numbers")
        .child(ui::stat(
            "Logged",
            total_text(week.total),
            (
                format!("{}% of 40h", nearest_percent(total, target)),
                page.mu,
            ),
            ui::meter(&[(ui::share(total, target), page.acc)], p),
            p,
        ))
        .child(ui::stat(
            "Billable",
            total_text(week.billable),
            (share, page.mu),
            ui::meter(&[(ui::share(billable, total), tokens::MARK_DONE)], p),
            p,
        ))
        .children(value)
        .child(ui::stat(
            left,
            amount,
            (against, page.mu),
            ui::meter(&days, p),
            p,
        ))
}

/// Week, Calendar and, for admins, Team approvals; Copy last week (`Timesheet.dc.html:116-122`).
fn toolbar(
    sheet: &Sheet,
    screen: &Screen,
    editable: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let waiting = sheet.waiting();
    let tabs = TABS
        .iter()
        .zip(&screen.tabs)
        .filter(|((tab, _, _), _)| *tab != Tab::Approvals || sheet.approver)
        .map(|(&(tab, name, id), focus)| {
            let count = (tab == Tab::Approvals).then_some(waiting);
            let label = count.map_or_else(|| name.to_owned(), |n| format!("{name}, {n} waiting"));
            segmented::tab(
                id.into(),
                label,
                screen.tab == tab,
                focus,
                Size::Large,
                p.mode,
            )
            .px(px(12.))
            .gap(px(7.))
            .on_click(cx.listener(move |this, _, _, cx| this.pick_sheet_tab(tab, cx)))
            .child(name)
            .children(count.map(|n| {
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .font_features(theme::tabular())
                    .text_color(page.mu)
                    .child(n.to_string())
            }))
        });
    let copy = editable.then(|| {
        ui::outlined("sheet-copy", "Copy last week", &screen.copy, p)
            .px(px(12.))
            .rounded(px(10.))
            .gap(px(7.))
            .on_click(cx.listener(|this, _, _, cx| this.copy_last_week(cx)))
            .child(ui::icon(Icon::Copy, 15., page.tx))
            .child(ui::words("Copy last week"))
    });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(segmented::track("sheet-tabs", "View", Size::Large, p.mode).children(tabs))
        .child(div().flex_1())
        .children(copy)
}

/// `border: 1px solid b1; border-radius: 14px; background: card`.
fn card(
    id: &'static str,
    label: impl Into<SharedString>,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
}

/// A project's swatch, name, hours and what they are worth.
fn project_entry(
    at: usize,
    project: &sheet::Share,
    sheet: &Sheet,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let worth = sheet
        .money
        .as_ref()
        .and(project.value.clone())
        .or_else(|| (project.billable == 0).then(|| "Not billed".to_owned()));
    let hours = total_text(project.minutes);
    let label = [
        Some(project.name.clone()),
        Some(hours.clone()),
        worth.clone(),
    ];
    div()
        .id(("sheet-project", at))
        .role(Role::ListItem)
        .aria_label(label.into_iter().flatten().collect::<Vec<_>>().join(", "))
        .flex_1()
        .min_w(px(190.))
        .flex()
        .gap(px(9.))
        .text_size(px(13.))
        .child(
            div()
                .size(px(9.))
                .mt(px(5.))
                .flex_none()
                .rounded(px(3.))
                .bg(theme::hex(&project.colour, page.acc)),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_color(page.tx2)
                        .child(project.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .font_features(theme::tabular())
                        .text_color(page.mu)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(page.tx)
                                .child(hours),
                        )
                        .children(worth.map(|worth| format!("\u{a0}· {worth}"))),
                ),
        )
}

/// Each project's share of the week, largest first (`Timesheet.dc.html:140`).
fn by_project(sheet: &Sheet, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let total = i64::from(sheet.week.total);
    let colour = |hex: &str| theme::hex(hex, page.acc);
    let bar = sheet.projects.iter().map(|project| {
        div()
            .h_full()
            .w(relative(ui::share(project.minutes.into(), total)))
            .rounded(px(4.))
            .bg(colour(&project.colour))
    });
    let legend = sheet
        .projects
        .iter()
        .enumerate()
        .map(|(at, project)| project_entry(at, project, sheet, &page));
    let billed = sheet
        .money
        .as_ref()
        .and_then(sheet::Value::per_hour)
        .map(|rate| format!("Billed at {rate} an hour"));
    card(
        "sheet-by-project",
        format!(
            "Where the week went, {} logged",
            total_text(sheet.week.total)
        ),
        &page,
    )
    .pt(px(13.))
    .px(px(16.))
    .pb(px(16.))
    .flex()
    .flex_col()
    .gap(px(14.))
    .child(
        div()
            .min_h(px(30.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(140.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(page.tx)
                    .child("Where the week went"),
            )
            .children(
                billed.map(|billed| div().text_size(px(12.5)).text_color(page.mu).child(billed)),
            ),
    )
    .child(div().h(px(10.)).flex().gap(px(3.)).children(bar))
    .child(
        div()
            .id("sheet-projects")
            .role(Role::List)
            .aria_label("Projects")
            .flex()
            .flex_wrap()
            .gap_x(px(24.))
            .gap_y(px(12.))
            .children(legend),
    )
}

/// "Monday", 0 for Monday.
fn weekday(at: usize) -> &'static str {
    WEEKDAYS.get(at).copied().unwrap_or_default()
}

/// "Mon", 0 for Monday.
fn short_weekday(at: usize) -> &'static str {
    weekday(at).get(..3).unwrap_or_default()
}
