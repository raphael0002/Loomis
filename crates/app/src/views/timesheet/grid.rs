//! The Week tab: a row per task and a cell per day you type hours into (`Timesheet.dc.html:125-128`).
use crate::ui::Clickable as _;
use domain::{
    DAY_TARGET_MINUTES, Day, IssueId, Retimed, TimeEntryId, clock_text, duration_text,
    parse_day_time, retime, total_text, week_start,
};
use gpui_kit::{
    AnimationExt, BoxShadow, Div, Entity, FocusHandle, Focusable, FontWeight, Rgba, Role,
    SharedString, Stateful, Styled, Subscription, Window,
    component::{
        input::{Enter, Input, InputEvent, InputState, MoveDown, MoveUp},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::Op;
use uuid::Uuid;

use super::{
    super::confirm::{self, Question},
    Open, Screen,
    calendar::archive_op,
    card, log_bar,
    sheet::{Sheet, Task, day_at, place_in},
    short_weekday, weekday,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{
        Workspace, menu,
        planning::{date_text, issue_key},
    },
};

/// The columns' shares of the table (`Timesheet.dc.html:125`): Task, each day, Total, Billable.
const TASK: f32 = 0.30;
const DAY: f32 = 0.08;
const TOTAL: f32 = 0.09;
const BILLABLE: f32 = 0.05;

pub(super) struct Row {
    issue: IssueId,
    cells: [FocusHandle; 7],
    remove: FocusHandle,
    billable: FocusHandle,
}

/// The cell being typed in, and what it read before.
struct Edit {
    issue: IssueId,
    day: Day,
    was: String,
}

pub(super) struct Grid {
    /// One text field for the whole grid: it stands in the cell being typed in.
    editor: Entity<InputState>,
    edit: Option<Edit>,
    /// The week's rows, in the order they came.
    rows: Vec<Row>,
    pub(super) add: FocusHandle,
    _typed: Subscription,
}

impl Grid {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let editor = cx.new(|cx| InputState::new(window, cx).placeholder("–"));
        let typed = cx.subscribe_in(&editor, window, |this, editor, event, window, cx| {
            // The field moves from cell to cell: only when the keys left it is it done.
            if matches!(event, InputEvent::Blur) && !editor.focus_handle(cx).is_focused(window) {
                this.save_cell(cx);
            }
        });
        Self {
            editor,
            edit: None,
            rows: Vec::new(),
            add: cx.focus_handle().tab_stop(true),
            _typed: typed,
        }
    }

    pub(super) fn order(&self) -> Vec<IssueId> {
        self.rows.iter().map(|row| row.issue).collect()
    }

    /// Forgets the rows, for another week's.
    pub(super) fn clear(&mut self) {
        self.rows.clear();
    }

    /// Follows `tasks`, which keep the rows' order; new ones get handles from `stop`.
    pub(super) fn sync(&mut self, tasks: &[Task], stop: &mut impl FnMut() -> FocusHandle) {
        self.rows
            .retain(|row| tasks.iter().any(|task| task.issue == row.issue));
        for task in tasks.iter().skip(self.rows.len()) {
            self.push(task.issue, stop);
        }
    }

    fn push(&mut self, issue: IssueId, stop: &mut impl FnMut() -> FocusHandle) {
        self.rows.push(Row {
            issue,
            cells: std::array::from_fn(|_| stop()),
            remove: stop(),
            billable: stop(),
        });
    }

    /// A cell the keys or the pointer came to takes the text field.
    pub(super) fn follow_focus(
        &self,
        sheet: &Sheet,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let reached = self.rows.iter().find_map(|row| {
            let at = row.cells.iter().position(|cell| cell.is_focused(window))?;
            Some((row.issue, sheet.day(at)))
        });
        if let Some((issue, day)) = reached {
            cx.defer_in(window, move |this, window, cx| {
                this.edit_cell(issue, day, window, cx);
            });
        }
    }
}

impl Workspace {
    /// Your entries on `issue` on `day`, oldest first.
    fn cell_entries(&self, issue: IssueId, day: Day) -> Vec<(TimeEntryId, u16)> {
        let model = self.engine.model();
        let mut entries: Vec<_> = model
            .my_entries()
            .filter(|e| e.issue == issue && e.day == day)
            .map(|e| (e.started_ms.unwrap_or(i64::MAX), e.id, e.minutes))
            .collect();
        entries.sort_unstable();
        entries
            .into_iter()
            .map(|(_, id, minutes)| (id, minutes))
            .collect()
    }

    /// Puts the text field in the cell of `issue` and `day`, its text picked out.
    fn edit_cell(&mut self, issue: IssueId, day: Day, window: &mut Window, cx: &mut Context<Self>) {
        self.save_cell(cx);
        if self.week_locked() {
            return;
        }
        let total = self
            .cell_entries(issue, day)
            .iter()
            .map(|(_, minutes)| u32::from(*minutes))
            .sum();
        let was = cell_text(total);
        let Some(screen) = &mut self.timesheet else {
            return;
        };
        screen.grid.edit = Some(Edit {
            issue,
            day,
            was: was.clone(),
        });
        screen.grid.editor.update(cx, |editor, cx| {
            editor.set_value(was, window, cx);
            editor.focus(window, cx);
            editor.select_all(window, cx);
        });
        cx.notify();
    }

    /// Ends the typing and makes what was typed the cell's total. False when it is not a time or
    /// could not be saved.
    pub(super) fn save_cell(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(screen) = &mut self.timesheet else {
            return true;
        };
        let Some(edit) = screen.grid.edit.take() else {
            return true;
        };
        cx.notify();
        let typed = screen.grid.editor.read(cx).value();
        if typed.trim() == edit.was {
            return true;
        }
        let Ok(total) = parse_day_time(&typed) else {
            self.show_toast("Type a time like 1:30, 1.5 or 90m", cx);
            return false;
        };
        self.set_cell(edit.issue, edit.day, total, cx)
    }

    /// Makes `total` the cell's time; false, saying why, when it could not.
    fn set_cell(&mut self, issue: IssueId, day: Day, total: u16, cx: &mut Context<Self>) -> bool {
        if self.week_locked() {
            self.show_toast("This week is locked", cx);
            return false;
        }
        let entries = self.cell_entries(issue, day);
        let had: Vec<u16> = entries.iter().map(|(_, minutes)| *minutes).collect();
        let Retimed {
            entries: minutes,
            new,
        } = retime(&had, total);
        if new > 0 {
            return self
                .add_time(issue, day, new, String::new(), None, cx)
                .is_some();
        }
        let ops: Vec<Op> = entries
            .iter()
            .zip(minutes)
            .filter(|((_, had), minutes)| had != minutes)
            .map(|((id, _), minutes)| Op::UpdateTimeEntry {
                id: *id,
                billable: None,
                minutes: (minutes > 0).then_some(minutes),
                archived: (minutes == 0).then_some(true),
                note: None,
                day: None,
                started_ms: None,
            })
            .collect();
        ops.is_empty() || self.send(ops, cx)
    }

    /// Logs `minutes` of your time on `issue` on `day`, from `started_ms` when that is known; `None`,
    /// saying why, when it could not. It is billable unless all of that week's time on the task is
    /// marked as not.
    pub(super) fn add_time(
        &mut self,
        issue: IssueId,
        day: Day,
        minutes: u16,
        note: String,
        started_ms: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Option<TimeEntryId> {
        if !self.may(issue, domain::Action::EditIssue) {
            self.show_toast("You can view this task but not log time on it.", cx);
            return None;
        }
        let billable = {
            let model = self.engine.model();
            let mut week = model
                .my_entries()
                .filter(|e| e.issue == issue && place_in(week_start(day), e.day).is_some())
                .peekable();
            week.peek().is_none() || week.any(|e| e.billable)
        };
        let id = TimeEntryId::from_uuid(Uuid::now_v7());
        let op = Op::LogTime {
            id,
            issue,
            day,
            minutes,
            note,
            billable,
            started_ms,
        };
        self.send(vec![op], cx).then_some(id)
    }

    /// Enter and Down go to the next row's cell of the same day, Up to the row above; past the
    /// ends the typing is over.
    fn step_cell(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = &self.timesheet else {
            return;
        };
        let rows = &screen.grid.rows;
        let next = screen.grid.edit.as_ref().and_then(|edit| {
            let at = rows.iter().position(|row| row.issue == edit.issue)?;
            let next = if down {
                rows.get(at + 1)
            } else {
                rows.get(at.checked_sub(1)?)
            };
            Some((next?.issue, edit.day))
        });
        if let Some((issue, day)) = next {
            return self.edit_cell(issue, day, window, cx);
        }
        screen.focus.focus(window, cx);
        self.save_cell(cx);
    }

    /// Esc in a cell: back to what it read; again, out of it. False when no cell has the keys.
    pub(super) fn revert_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(screen) = &mut self.timesheet else {
            return false;
        };
        let Some(edit) = &screen.grid.edit else {
            return false;
        };
        let typed = screen.grid.editor.read(cx).value();
        if typed.as_ref() == edit.was {
            screen.grid.edit = None;
            screen.focus.focus(window, cx);
        } else {
            let was = edit.was.clone();
            screen.grid.editor.update(cx, |editor, cx| {
                editor.set_value(was, window, cx);
                editor.select_all(window, cx);
            });
        }
        cx.notify();
        true
    }

    /// Gives `issue` a row, which stays until the week changes.
    pub(super) fn add_row(&mut self, issue: IssueId, cx: &mut Context<Self>) {
        // A sync may have brought it one while the menu that adds it was open.
        if let Some(screen) = &mut self.timesheet
            && !screen.grid.order().contains(&issue)
        {
            screen
                .grid
                .push(issue, &mut || cx.focus_handle().tab_stop(true));
            cx.notify();
        }
    }

    /// Last week's tasks that have no row yet get one.
    pub(super) fn copy_last_week(&mut self, cx: &mut Context<Self>) {
        self.save_cell(cx);
        let Some(screen) = &self.timesheet else {
            return;
        };
        let have = screen.grid.order();
        let last = self.sheet(screen.monday.plus(-7), &[]);
        let missing: Vec<IssueId> = last
            .tasks
            .iter()
            .map(|task| task.issue)
            .filter(|issue| !have.contains(issue))
            .collect();
        let text = match (last.tasks.len(), missing.len()) {
            (0, _) => "Nothing was logged last week".to_owned(),
            (_, 0) => "All of last week’s tasks are already here".to_owned(),
            (_, 1) => "1 task added from last week".to_owned(),
            (_, n) => format!("{n} tasks added from last week"),
        };
        for issue in missing {
            self.add_row(issue, cx);
        }
        self.show_toast(text, cx);
    }

    /// Bills all of a row's week, or none of it (`Timesheet.dc.html:286`).
    fn bill_row(&mut self, issue: IssueId, billable: bool, cx: &mut Context<Self>) {
        self.save_cell(cx);
        let Some(monday) = self.timesheet.as_ref().map(|screen| screen.monday) else {
            return;
        };
        let entries: Vec<TimeEntryId> = self
            .engine
            .model()
            .my_entries()
            .filter(|e| e.issue == issue && e.billable != billable)
            .filter(|e| place_in(monday, e.day).is_some())
            .map(|e| e.id)
            .collect();
        self.bill_entries(entries, billable, cx);
    }

    /// Asks before a row's time goes with it; a row without time just goes.
    fn ask_remove_row(&mut self, issue: IssueId, window: &mut Window, cx: &mut Context<Self>) {
        self.save_cell(cx);
        let Some(monday) = self.timesheet.as_ref().map(|screen| screen.monday) else {
            return;
        };
        let (logged, ops): (Vec<u32>, Vec<Op>) = {
            let model = self.engine.model();
            let week = (model.my_entries())
                .filter(|entry| entry.issue == issue && place_in(monday, entry.day).is_some());
            week.map(|entry| (u32::from(entry.minutes), archive_op(entry.id)))
                .unzip()
        };
        if ops.is_empty() {
            return self.remove_row(issue, window, cx);
        }
        if self.permitted(ops, cx).is_empty() {
            return;
        }
        let logged = logged.into_iter().sum();
        let question = Question {
            title: "Remove this task from the week?".to_owned(),
            text: format!(
                "The {} you logged on it this week is deleted.",
                duration_text(logged)
            ),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.remove_row(issue, window, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Takes a row and its week's time off the sheet; Undo brings the time back.
    fn remove_row(&mut self, issue: IssueId, window: &mut Window, cx: &mut Context<Self>) {
        self.save_cell(cx);
        let Some(monday) = self.timesheet.as_ref().map(|screen| screen.monday) else {
            return;
        };
        let (key, ops): (String, Vec<Op>) = {
            let model = self.engine.model();
            let key = model
                .issue(issue)
                .map_or_else(String::new, |row| issue_key(&model, row));
            let ops = model
                .my_entries()
                .filter(|e| e.issue == issue && place_in(monday, e.day).is_some())
                .map(|e| archive_op(e.id))
                .collect();
            (key, ops)
        };
        let text = format!("{key} removed from this week");
        if ops.is_empty() {
            self.show_toast(text, cx);
        } else {
            let Some(step) = self.edit(ops, cx) else {
                return;
            };
            self.show_undo(text, step, cx);
        }
        if let Some(screen) = &mut self.timesheet {
            screen.grid.rows.retain(|row| row.issue != issue);
            screen.focus.focus(window, cx);
        }
    }
}

/// "1:30", or nothing.
fn cell_text(minutes: u32) -> String {
    if minutes == 0 {
        String::new()
    } else {
        clock_text(minutes)
    }
}

/// "1:30", or a dash for nothing.
pub(super) fn sum_text(minutes: u32) -> String {
    if minutes == 0 {
        "–".to_owned()
    } else {
        clock_text(minutes)
    }
}

/// The tint of a day's column: today, and the weekend (`Timesheet.dc.html:271`).
fn column(sheet: &Sheet, at: usize, page: &tokens::PageColors) -> Rgba {
    if sheet.day(at) == sheet.today {
        page.row_sel
    } else if at > 4 {
        page.thead
    } else {
        page.card
    }
}

/// The days across the top, today marked.
fn head(sheet: &Sheet, page: &tokens::PageColors) -> Div {
    let days = (0..7).map(|at| {
        let day = sheet.day(at);
        let today = day == sheet.today;
        let (name, date) = match (today, at > 4) {
            (true, _) => (page.info_fg, page.info_fg),
            (false, true) => (page.mu, page.mu),
            (false, false) => (page.tx2, page.mu),
        };
        div()
            .w(relative(DAY))
            .h_full()
            .flex_none()
            .bg(column(sheet, at, page))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(1.))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(name)
                    .child(short_weekday(at)),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(date)
                    .child(if today {
                        "Today".to_owned()
                    } else {
                        date_text(day, day)
                    }),
            )
    });
    div()
        .h(px(52.))
        .border_b_1()
        .border_color(page.line)
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu)
        .child(
            div()
                .w(relative(TASK))
                .flex_none()
                .pl(px(16.))
                .child("Task"),
        )
        .children(days)
        .child(
            div()
                .w(relative(TOTAL))
                .flex_none()
                .px(px(6.))
                .flex()
                .justify_end()
                .child("Total"),
        )
}

/// The Week tab's card.
pub(super) fn render(
    sheet: &Sheet,
    screen: &Screen,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let rows: Vec<_> = sheet
        .tasks
        .iter()
        .zip(&screen.grid.rows)
        .enumerate()
        .map(|(at, (task, row))| task_row(at, task, sheet, (row, &screen.grid), &page, cx))
        .collect();
    let empty = rows.is_empty().then(|| {
        div()
            .h(px(54.))
            .px(px(16.))
            .flex()
            .items_center()
            .text_size(px(13.))
            .text_color(page.mu)
            .child("Nothing logged this week.")
    });
    let logged = if sheet.week.total == 0 {
        "nothing logged".to_owned()
    } else {
        format!("{} logged", total_text(sheet.week.total))
    };
    card(
        "sheet-grid",
        format!("Week of {}, {logged}", super::week_text(sheet.monday)),
        &page,
    )
    .overflow_hidden()
    .child(
        div()
            .id("sheet-grid-scroll")
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .child(
                div()
                    .min_w(px(660.))
                    .font_features(theme::tabular())
                    .child(head(sheet, &page))
                    .child(
                        div()
                            .id("sheet-rows")
                            .role(Role::List)
                            .aria_label("Tasks this week")
                            .children(rows),
                    )
                    .children(empty)
                    .child(foot(sheet, screen, &page, cx)),
            ),
    )
    .children(ui::corners(14., page.b1, page.bg))
}

/// The text field, standing in the cell being typed in (`Timesheet.dc.html:88`).
fn field(editor: &Entity<InputState>, label: SharedString, page: &tokens::PageColors) -> Input {
    let ring = BoxShadow::new(px(0.), px(0.), tokens::FOCUS_RING.opacity(0.15).into())
        .spread_radius(px(3.));
    Styled::h(
        Input::new(editor).aria_label(label).appearance(false),
        px(34.),
    )
    .w_full()
    .px_0()
    .rounded(px(8.))
    .border_1()
    .border_color(page.acc)
    .bg(page.card)
    .shadow(vec![ring])
    .text_center()
    .text_size(px(13.5))
    .text_color(page.tx)
}

/// One day of a task: its time, the text field when it has the keys, or plain text in a locked
/// week.
fn cell(
    (at, day): (usize, usize),
    task: &Task,
    sheet: &Sheet,
    (row, grid): (&Row, &Grid),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let minutes = task.row.days[day];
    let label = SharedString::from(format!("{}, {}", task.title, weekday(day)));
    let on = sheet.day(day);
    let issue = task.issue;
    let editing = grid
        .edit
        .as_ref()
        .is_some_and(|edit| edit.issue == issue && edit.day == on);
    let id = SharedString::from(format!("sheet-cell-{at}-{day}"));
    let content = if editing {
        field(&grid.editor, label, page).into_any_element()
    } else {
        let (edge, fill) = (page.b2, page.card);
        div()
            .id(id.clone())
            .aria_label(SharedString::from(format!(
                "{label}, {}",
                total_text(minutes)
            )))
            .w_full()
            .h(px(34.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.5))
            .text_color(if minutes == 0 { page.b4 } else { page.tx })
            .child(sum_text(minutes))
            .map(|cell| {
                if sheet.locked() {
                    return cell.role(Role::Label);
                }
                cell.role(Role::TextInput)
                    .track_focus(&row.cells[day])
                    .cursor_text()
                    .hover(move |cell| cell.border_color(edge).bg(fill))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_cell(issue, on, window, cx);
                    }))
            })
            .into_any_element()
    };
    let hov = page.row_hov_card;
    div()
        .w(relative(DAY))
        .h_full()
        .flex_none()
        .px(px(3.))
        .bg(column(sheet, day, page))
        .group_hover(row_group(at), move |cell| cell.bg(hov))
        .flex()
        .items_center()
        // Taken before the field: it would pass Enter on, to be typed over the picked out text.
        .capture_action(cx.listener(|this, _: &Enter, window, cx| {
            cx.stop_propagation();
            this.step_cell(true, window, cx);
        }))
        .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
            cx.stop_propagation();
            this.step_cell(true, window, cx);
        }))
        .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
            cx.stop_propagation();
            this.step_cell(false, window, cx);
        }))
        .child(
            div()
                .w_full()
                .debug_selector(move || id.to_string())
                .child(content),
        )
}

fn row_group(at: usize) -> SharedString {
    SharedString::from(format!("sheet-row-{at}"))
}

/// One task: its project's bar, title and key, a cell per day, its total and whether it is
/// billed.
fn task_row(
    at: usize,
    task: &Task,
    sheet: &Sheet,
    (row, grid): (&Row, &Grid),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let cells: Vec<Div> = (0..7)
        .map(|day| cell((at, day), task, sheet, (row, grid), page, cx))
        .collect();
    let hov = page.row_hov_card;
    div()
        .id(row_group(at))
        .group(row_group(at))
        .role(Role::ListItem)
        .aria_label(SharedString::from(format!(
            "{}, {}, {} this week",
            task.title,
            task.detail,
            total_text(task.row.total)
        )))
        .h(px(54.))
        .when(at > 0, |row| row.border_t_1().border_color(page.line))
        .hover(move |row| row.bg(hov))
        .flex()
        .items_center()
        .child(task_name(at, task, sheet, &row.remove, page, cx))
        .children(cells)
        .child(
            div()
                .w(relative(TOTAL))
                .flex_none()
                .px(px(6.))
                .flex()
                .justify_end()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(sum_text(task.row.total)),
        )
        .child(billable(at, task, sheet, &row.billable, page, cx))
}

/// The row's ✕, which shows under the pointer or the keys.
fn remove_button(
    at: usize,
    task: &Task,
    focus: &FocusHandle,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let issue = task.issue;
    let hov = page.hov;
    div()
        .id(("sheet-remove", at))
        .debug_selector(move || format!("sheet-remove-{at}"))
        .role(Role::Button)
        .aria_label(SharedString::from(format!(
            "Remove {} from this week",
            task.title
        )))
        .track_focus(focus)
        .flex_none()
        .size(px(26.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .opacity(0.)
        .group_hover(row_group(at), |button| button.opacity(1.))
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.opacity(1.).border_color(tokens::FOCUS_RING))
        .tooltip(|window, cx| Tooltip::new("Remove from this week").build(window, cx))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.ask_remove_row(issue, window, cx);
        }))
        .child(ui::icon(Icon::Remove, 15., page.mu))
}

/// The row's first column.
fn task_name(
    at: usize,
    task: &Task,
    sheet: &Sheet,
    focus: &FocusHandle,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let remove = (!sheet.locked()).then(|| remove_button(at, task, focus, page, cx));
    div()
        .w(relative(TASK))
        .flex_none()
        .pl(px(16.))
        .pr(px(6.))
        .flex()
        .items_center()
        .gap(px(11.))
        .child(
            div()
                .w(px(3.))
                .h(px(28.))
                .flex_none()
                .rounded(px(2.))
                .bg(theme::hex(&task.colour, page.acc)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(task.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(task.detail.clone()),
                ),
        )
        .children(remove)
}

/// Whether the row's time is billed; a press changes it, unless the week is locked or nothing is
/// logged.
fn billable(
    at: usize,
    task: &Task,
    sheet: &Sheet,
    focus: &FocusHandle,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (label, ink) = match (task.row.billable, task.row.total) {
        (0, 0) => ("Nothing logged yet", page.b4),
        (0, _) => ("Not billable", page.b4),
        (billed, total) if billed == total => ("Billable", page.ok_fg),
        _ => ("Partly billable", page.ok_fg),
    };
    let (issue, all) = (task.issue, task.row.billable == task.row.total);
    let still = sheet.locked() || task.row.total == 0;
    let tip = if still {
        label.to_owned()
    } else {
        format!("{label}. Click to change")
    };
    let hov = page.hov;
    div().w(relative(BILLABLE)).flex_none().pl(px(6.)).child(
        div()
            .id(("sheet-billable", at))
            .debug_selector(move || format!("sheet-billable-{at}"))
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .map(|mark| {
                if still {
                    return mark.role(Role::Image).aria_label(label);
                }
                mark.role(Role::Button)
                    .aria_label(SharedString::from(format!("{label}, {}", task.title)))
                    .track_focus(focus)
                    .rounded(px(8.))
                    .border_1()
                    .border_color(transparent_black())
                    .clickable()
                    .hover(move |mark| mark.bg(hov))
                    .focus_visible(|mark| mark.border_color(tokens::FOCUS_RING))
                    .on_click(cx.listener(move |this, _, _, cx| this.bill_row(issue, !all, cx)))
            })
            .child(ui::icon(Icon::Dollar, 15., ink)),
    )
}

/// A day's total over its bar, full at 8 hours (`Timesheet.dc.html:127, 289`).
fn day_total(at: usize, sheet: &Sheet, page: &tokens::PageColors) -> Div {
    let minutes = sheet.week.days[at];
    let fill = match minutes.cmp(&DAY_TARGET_MINUTES) {
        std::cmp::Ordering::Less => page.acc,
        std::cmp::Ordering::Equal => tokens::MARK_DONE,
        std::cmp::Ordering::Greater => tokens::MARK_DOING,
    };
    let share = ui::share(minutes.into(), DAY_TARGET_MINUTES.into()).min(1.);
    let left = match DAY_TARGET_MINUTES.checked_sub(minutes) {
        None | Some(0) => SharedString::from("Full day"),
        Some(left) => SharedString::from(format!("{} left", total_text(left))),
    };
    let tip = left.clone();
    div()
        .w(relative(DAY))
        .h_full()
        .flex_none()
        .bg(column(sheet, at, page))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if minutes == 0 { page.b4 } else { page.tx })
                .child(sum_text(minutes)),
        )
        .child(
            div()
                .id(("sheet-day-bar", at))
                .role(Role::Image)
                .aria_label(SharedString::from(format!(
                    "{}, {}, {left}",
                    weekday(at),
                    total_text(minutes)
                )))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .w(px(44.))
                .h(px(4.))
                .rounded(px(2.))
                .overflow_hidden()
                .bg(page.track)
                .child(
                    div().h_full().rounded(px(2.)).bg(fill).with_spring(
                        ("sheet-day-fill", at),
                        gpui_kit::SpringAnimation::new(motion::METER_SPRING)
                            .to(share)
                            .from(share)
                            .with_epsilon(0.001),
                        |bar, share| bar.w(relative(share)),
                    ),
                ),
        )
}

/// Add a task, with its menu when open (`Timesheet.dc.html:127`).
fn add_button(screen: &Screen, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let hov = page.hov;
    let open = screen.menu.is_open(Open::Add);
    let menu = open.then(|| {
        let panel = log_bar::task_menu("Add a task", screen, page, cx);
        menu::under(32., menu::Side::Left, panel)
    });
    div()
        .relative()
        .ml(px(-9.))
        .child(
            div()
                .id("sheet-add")
                .debug_selector(|| "sheet-add".to_owned())
                .role(Role::Button)
                .aria_label("Add a task")
                .aria_expanded(open)
                .track_focus(&screen.grid.add)
                .h(px(32.))
                .px(px(9.))
                .rounded(px(8.))
                .border_1()
                .border_color(transparent_black())
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx3)
                .clickable()
                .hover(move |button| button.bg(hov))
                .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(|this, event, window, cx| {
                    this.press_sheet_menu(Open::Add, event, window, cx);
                }))
                .child(ui::icon(Icon::Plus, 14., page.tx3))
                .child("Add a task"),
        )
        .children(menu)
}

/// Add a task, each day's total and the week's.
fn foot(
    sheet: &Sheet,
    screen: &Screen,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let add = (!sheet.locked()).then(|| add_button(screen, page, cx));
    div()
        .h(px(58.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .child(
            div()
                .w(relative(TASK))
                .flex_none()
                .pl(px(16.))
                .flex()
                .children(add),
        )
        .children((0..7).map(|at| day_total(at, sheet, page)))
        .child(
            div()
                .w(relative(TOTAL))
                .flex_none()
                .px(px(6.))
                .flex()
                .justify_end()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(clock_text(sheet.week.total)),
        )
}

/// The day the log bar logs on.
pub(super) fn picked_day(screen: &Screen) -> Day {
    day_at(screen.monday, screen.day)
}
