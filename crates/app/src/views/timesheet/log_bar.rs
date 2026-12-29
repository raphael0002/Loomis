//! The log bar: a task, a note, a day and how long (`Timesheet.dc.html:123`), and the menus that
//! pick a task.
use crate::ui::Clickable as _;
use std::collections::HashSet;

use domain::{Action, IssueId, NOTE_MAX, StatusCategory, parse_day_time, total_text};
use gpui_kit::{
    App, BoxShadow, Div, Entity, FocusHandle, Focusable, FontWeight, Role, Stateful, Styled,
    Subscription, Window,
    component::{
        button::Button,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    transparent_black,
};

use super::{
    Open, Screen, card, drop_menu,
    grid::picked_day,
    sheet::{Sheet, day_at},
    weekday,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::{design, px},
    theme,
    ui::{self, tokens},
    views::{
        Workspace, menu,
        planning::{date_text, issue_key},
    },
};

/// Tasks a menu offers.
// ponytail: the grid's and your newest open tasks, no search; Shift+T reaches any other.
const OFFERED: usize = 30;

pub(super) struct LogBar {
    /// The task picked; until then the week's first.
    task: Option<Choice>,
    note: Entity<InputState>,
    time: Entity<InputState>,
    pub(super) task_button: FocusHandle,
    pub(super) day_button: FocusHandle,
    add: FocusHandle,
    _typed: [Subscription; 2],
}

/// One task a menu offers.
#[derive(Clone)]
pub(super) struct Choice {
    pub(super) issue: IssueId,
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) colour: String,
}

impl LogBar {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let mut field = |hint: &'static str| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let typed = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.log_line(window, cx),
                // The bar's edge and glow follow focus.
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::Change => {}
            });
            (field, typed)
        };
        let (note, on_note) = field("What did you work on?");
        let (time, on_time) = field("0:30");
        Self {
            task: None,
            note,
            time,
            task_button: cx.focus_handle().tab_stop(true),
            day_button: cx.focus_handle().tab_stop(true),
            add: cx.focus_handle().tab_stop(true),
            _typed: [on_note, on_time],
        }
    }

    /// Whether the note or the duration has the keys.
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        [&self.note, &self.time]
            .iter()
            .any(|field| field.focus_handle(cx).is_focused(window))
    }
}

impl Workspace {
    /// Tasks to log on: the grid's, then your open ones, newest first; for Add a task only those
    /// without a row.
    pub(super) fn task_choices(&self, new_only: bool) -> Vec<Choice> {
        let Some(screen) = &self.timesheet else {
            return Vec::new();
        };
        let rows = screen.grid.order();
        let mine: Vec<IssueId> = {
            let model = self.engine.model();
            let me = model.me();
            let closed: HashSet<_> = model
                .states()
                .filter(|s| matches!(s.category, StatusCategory::Done | StatusCategory::Canceled))
                .map(|s| s.id)
                .collect();
            let mut mine: Vec<IssueId> = model
                .issues()
                .filter(|i| i.assignee == Some(me) && !i.archived && !closed.contains(&i.state))
                .map(|i| i.id)
                .filter(|id| !rows.contains(id))
                .collect();
            mine.sort_unstable_by(|a, b| b.cmp(a));
            mine
        };
        let offered: Vec<IssueId> = rows
            .into_iter()
            .filter(|_| !new_only)
            .chain(mine)
            .filter(|issue| self.may(*issue, Action::EditIssue))
            .take(OFFERED)
            .collect();
        let model = self.engine.model();
        offered
            .into_iter()
            .filter_map(|id| {
                let issue = model.issue(id)?;
                let project = model.project(issue.project)?;
                Some(Choice {
                    issue: id,
                    title: issue.title.clone(),
                    detail: format!("{} · {}", issue_key(&model, issue), project.name),
                    colour: project.color.clone(),
                })
            })
            .collect()
    }

    /// The task the log bar logs on: the one picked, or the week's first.
    pub(super) fn log_task(&self) -> Option<Choice> {
        let picked = self.timesheet.as_ref()?.log.task.clone();
        picked.or_else(|| self.task_choices(false).into_iter().next())
    }

    /// The menu's pick: the log bar's task, or a new row.
    fn pick_task(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let adding = self
            .timesheet
            .as_ref()
            .is_some_and(|screen| screen.menu.is_open(Open::Add));
        self.close_timesheet_menu(window, cx);
        if adding {
            self.add_row(choice.issue, cx);
        } else if let Some(screen) = &mut self.timesheet {
            screen.log.task = Some(choice);
        }
    }

    /// Log time: what the bar says, on its day.
    fn log_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = &self.timesheet else {
            return;
        };
        let (day, at) = (picked_day(screen), screen.day);
        let first = screen.grid.order().first().copied();
        let task = screen.log.task.as_ref().map(|task| task.issue).or(first);
        let note = screen.log.note.read(cx).value().trim().to_owned();
        let typed = screen.log.time.read(cx).value();
        let Some(minutes) = parse_day_time(&typed).ok().filter(|m| *m > 0) else {
            return self.show_toast("Type how long it took, like 0:30 or 45m", cx);
        };
        let Some(issue) = task else {
            return self.show_toast("Choose a task first", cx);
        };
        if note.chars().count() > NOTE_MAX {
            return self.show_toast(format!("A note holds up to {NOTE_MAX} characters"), cx);
        }
        if self.week_locked() {
            return self.show_toast("This week is locked", cx);
        }
        if self.add_time(issue, day, minutes, note, None, cx).is_none() {
            return;
        }
        self.show_toast(
            format!("Logged {} on {}", total_text(minutes.into()), weekday(at)),
            cx,
        );
        if let Some(screen) = &self.timesheet {
            for field in [&screen.log.note, &screen.log.time] {
                field.update(cx, |field, cx| field.set_value("", window, cx));
            }
        }
    }
}

/// The open task menu's panel: a dot, the title, and key and project under it.
pub(super) fn task_menu(
    title: &'static str,
    screen: &Screen,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let rows: Vec<_> = screen
        .choices
        .iter()
        .enumerate()
        .map(|(at, choice)| {
            let picked = choice.clone();
            menu::item(
                format!("sheet-task-{at}"),
                screen.menu.rows().get(at),
                menu::Text {
                    name: choice.title.clone(),
                    sub: Some(choice.detail.clone()),
                    mark: menu::Mark::Dot(theme::hex(&choice.colour, page.acc)),
                    ..menu::Text::default()
                },
                false,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_task(picked.clone(), window, cx);
            }))
        })
        .collect();
    drop_menu(title, 310., page, cx).child(
        Scroller::new("sheet-tasks", Role::Group, title, page.menu)
            .most(px(380.))
            .children(rows),
    )
}

fn day_menu(
    sheet: &Sheet,
    screen: &Screen,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let rows: Vec<_> = (0..7)
        .map(|at| {
            let day = day_at(sheet.monday, at);
            menu::item(
                format!("sheet-pick-day-{at}"),
                screen.menu.rows().get(at),
                menu::Text {
                    name: weekday(at).to_owned(),
                    hint: date_text(day, day),
                    ..menu::Text::default()
                },
                screen.day == at,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_timesheet_menu(window, cx);
                this.pick_day(at, cx);
            }))
        })
        .collect();
    drop_menu("Day", 190., page, cx).children(rows)
}

/// The task's button: its project's dot, its title and an arrow.
fn task_button(
    sheet: &Sheet,
    screen: &Screen,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (title, colour) = match (&screen.log.task, sheet.tasks.first()) {
        (Some(task), _) => (task.title.clone(), Some(&task.colour)),
        (None, Some(task)) => (task.title.clone(), Some(&task.colour)),
        (None, None) => ("Choose a task".to_owned(), None),
    };
    let dot = colour.map_or(page.b4, |colour| theme::hex(colour, page.acc));
    let open = screen.menu.is_open(Open::Task);
    let hov = page.hov;
    let menu = open.then(|| {
        let panel = task_menu("Task", screen, page, cx);
        menu::under(34., menu::Side::Left, panel)
    });
    div()
        .relative()
        .child(
            div()
                .id("sheet-log-task")
                .debug_selector(|| "sheet-log-task".to_owned())
                .role(Role::Button)
                .aria_label(format!("Task, {title}"))
                .aria_expanded(open)
                .track_focus(&screen.log.task_button)
                .h(px(34.))
                .max_w(px(300.))
                .px(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(transparent_black())
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .clickable()
                .hover(move |button| button.bg(hov))
                .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(|this, event, window, cx| {
                    this.press_sheet_menu(Open::Task, event, window, cx);
                }))
                .child(div().size(px(8.)).flex_none().rounded_full().bg(dot))
                .child(div().min_w_0().truncate().child(title))
                .child(div().flex_none().opacity(0.6).child(ui::icon(
                    Icon::ChevronDown,
                    12.,
                    page.tx,
                ))),
        )
        .children(menu)
}

/// The day's button: "Today", or its name.
fn day_button(
    sheet: &Sheet,
    screen: &Screen,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let open = screen.menu.is_open(Open::Day);
    let name = weekday(screen.day);
    let shown = if picked_day(screen) == sheet.today {
        "Today"
    } else {
        name
    };
    let menu = open.then(|| {
        let panel = day_menu(sheet, screen, page, cx);
        menu::under(34., menu::Side::Left, panel)
    });
    let button = Button::new("sheet-log-day")
        .debug_selector(|| "sheet-log-day".to_owned())
        .outline()
        .accessibility_label(format!("Day, {name}"))
        .aria_expanded(open)
        .track_focus(&screen.log.day_button)
        .flex_none()
        .h(px(34.))
        .px(px(12.))
        .rounded(px(10.))
        .gap(px(7.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .on_click(cx.listener(|this, event, window, cx| {
            this.press_sheet_menu(Open::Day, event, window, cx);
        }))
        .child(ui::icon(Icon::Calendar, 14., page.tx))
        .child(ui::words(shown));
    div().relative().child(button).children(menu)
}

/// `box-shadow: 0 0 0 3px rgba(99,102,241,.15)`, round a field with the keys.
fn glow() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(0.), tokens::FOCUS_RING.opacity(0.15).into())
            .spread_radius(px(3.)),
    ]
}

/// The duration's 72 px field.
fn time_field(field: &Entity<InputState>, timing: bool, page: &tokens::PageColors) -> Div {
    let edge = page.b4;
    div()
        .debug_selector(|| "sheet-log-time".to_owned())
        .w(px(72.))
        .h(px(34.))
        .flex_none()
        .px(px(9.))
        .rounded(px(9.))
        .border_1()
        .border_color(if timing { page.acc } else { page.b2 })
        .map(|field| {
            if timing {
                field.shadow(glow())
            } else {
                field.hover(move |field| field.border_color(edge))
            }
        })
        .bg(page.card)
        .flex()
        .items_center()
        .font_features(theme::tabular())
        .child(
            Input::new(field)
                .aria_label("Duration")
                .appearance(false)
                .px_0()
                .text_center()
                .text_size(px(13.))
                .text_color(page.tx),
        )
}

pub(super) fn render(
    sheet: &Sheet,
    screen: &Screen,
    window: &Window,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let log = &screen.log;
    let wide = design(window.viewport_size().width) >= 600.;
    let timing = log.time.focus_handle(cx).is_focused(window);
    let within = log.typing(window, cx)
        || [&log.task_button, &log.day_button, &log.add]
            .iter()
            .any(|button| button.is_focused(window));
    let note = div()
        .debug_selector(|| "sheet-log-note".to_owned())
        .flex_1()
        .min_w(px(120.))
        .child(
            Styled::h(
                Input::new(&log.note).aria_label("Note").appearance(false),
                px(34.),
            )
            .px(px(6.))
            .text_size(px(13.5))
            .text_color(page.tx),
        );
    let add = ui::primary("sheet-log", "Log time", &log.add, p)
        .h(px(34.))
        .on_click(cx.listener(|this, _, window, cx| this.log_line(window, cx)))
        .child(ui::words("Log time"));
    card("sheet-log-bar", "Log time", &page)
        .when(within, |bar| bar.border_color(page.acc).shadow(glow()))
        .p(px(8.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(task_button(sheet, screen, &page, cx))
        .when(wide, |bar| {
            bar.child(div().w(px(1.)).h(px(20.)).flex_none().bg(page.b1))
        })
        .child(note)
        .child(
            // One piece, so that a narrow bar never leaves its button alone on a line.
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(day_button(sheet, screen, &page, cx))
                .child(time_field(&log.time, timing, &page))
                .child(add),
        )
}
