//! The calendar's popover: what an entry says and what can be done to it, or a new entry on the
//! hours just drawn.
use crate::keys::hint;
use crate::ui::Clickable as _;
use domain::{
    NOTE_MAX, TimeEntryId, clock_text, day_clock_text, parse_clock, parse_day_time, start_fits,
    total_text,
};
use gpui_kit::{
    Anchor, AnyElement, Div, Entity, FocusHandle, FontWeight, MouseDownEvent, Role, SharedString,
    Stateful, Subscription, Toggled, Window, anchored,
    component::{
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    deferred, div,
    prelude::*,
    relative, transparent_black,
};
use protocol::{Op, Set};

use super::{
    super::{
        Open,
        log_bar::Choice,
        sheet::{Block, day_at},
        weekday,
    },
    Scene, Slot,
    drag::archive_op,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{
        Workspace, menu,
        planning::{date_text, ms_at},
    },
};

const WIDTH: f32 = 308.;

pub(in super::super) struct Editor {
    /// The hours a new entry is for.
    pub(super) slot: Option<Slot>,
    task: Option<Choice>,
    /// Whether the new entry's tasks are listed.
    picking: bool,
    billable: bool,
    start: Entity<InputState>,
    length: Entity<InputState>,
    note: Entity<InputState>,
    panel: FocusHandle,
    task_button: FocusHandle,
    bill: FocusHandle,
    /// Why what was typed could not be saved.
    wrong: Option<&'static str>,
    _typed: [Subscription; 3],
}

impl Editor {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let mut field = |hint: &'static str| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let typed = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save_editor(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {}
            });
            (field, typed)
        };
        let (start, on_start) = field("Any time");
        let (length, on_length) = field("1:00");
        let (note, on_note) = field("What did you work on?");
        Self {
            slot: None,
            task: None,
            picking: false,
            billable: true,
            start,
            length,
            note,
            panel: cx.focus_handle(),
            task_button: cx.focus_handle().tab_stop(true),
            bill: cx.focus_handle().tab_stop(true),
            wrong: None,
            _typed: [on_start, on_length, on_note],
        }
    }

    /// The start, length and note as typed, or what is wrong with them.
    fn read(&self, timed: bool, cx: &gpui_kit::App) -> Result<Typed, &'static str> {
        let start = self.start.read(cx).value();
        let start = if start.trim().is_empty() {
            None
        } else {
            Some(parse_clock(&start).ok_or("Type a start like 9:30 or 2:15 pm")?)
        };
        let minutes = parse_day_time(&self.length.read(cx).value())
            .ok()
            .filter(|minutes| *minutes > 0)
            .ok_or("Type how long it took, like 1:30 or 45m")?;
        if start.is_some_and(|start| !start_fits(start, minutes, timed)) {
            return Err("An entry ends by midnight");
        }
        if start.is_none() && timed {
            return Err("A timer's entry keeps its start");
        }
        let note = self.note.read(cx).value().trim().to_owned();
        if note.chars().count() > NOTE_MAX {
            return Err("A note holds up to 500 characters");
        }
        Ok(Typed {
            start,
            minutes,
            note,
        })
    }
}

struct Typed {
    start: Option<u16>,
    minutes: u16,
    note: String,
}

impl Workspace {
    fn editor(&mut self) -> Option<&mut Editor> {
        let screen = self.timesheet.as_mut()?;
        Some(&mut screen.calendar.editor)
    }

    fn fill_editor(
        &mut self,
        (start, minutes, note): (Option<u16>, u16, &str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor() else {
            return;
        };
        editor.wrong = None;
        editor.picking = false;
        let fields = [
            (
                &editor.start,
                start.map_or_else(String::new, day_clock_text),
            ),
            (&editor.length, clock_text(minutes.into())),
            (&editor.note, note.to_owned()),
        ];
        for (field, text) in fields {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
    }

    /// Opens the popover of entry `id`.
    pub(super) fn open_entry_editor(
        &mut self,
        id: TimeEntryId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.entry_block(id) else {
            return;
        };
        self.fill_editor((block.start, block.minutes, &block.note), window, cx);
        let Some(screen) = &mut self.timesheet else {
            return;
        };
        screen.menu.open(Open::Entry(id), 0, 0, window, cx);
        let editor = &mut screen.calendar.editor;
        editor.billable = block.billable;
        if block.running {
            editor.panel.focus(window, cx);
        } else {
            editor.start.update(cx, |field, cx| field.focus(window, cx));
        }
        cx.notify();
    }

    /// Opens the popover that logs time on `slot`.
    pub(super) fn open_new_entry(
        &mut self,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choices = self.task_choices(false);
        if choices.is_empty() {
            return self.show_toast(
                hint("No open task is assigned to you. Shift+T logs time on any task."),
                cx,
            );
        }
        let task = self.log_task();
        self.fill_editor((Some(slot.start), slot.minutes, ""), window, cx);
        let Some(screen) = &mut self.timesheet else {
            return;
        };
        let count = choices.len();
        screen.choices = choices;
        // None of the tasks has the keys: they are not listed yet.
        screen.menu.open(Open::New, count, count, window, cx);
        let editor = &mut screen.calendar.editor;
        editor.slot = Some(slot);
        editor.task = task;
        editor.note.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// Enter, or the popover's main button.
    fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = match self.timesheet.as_ref().and_then(|s| s.menu.kind()) {
            Some(Open::Entry(id)) => self.save_entry(id, cx),
            Some(Open::New) => self.log_drawn(cx),
            _ => return,
        };
        match saved {
            Ok(()) => {
                self.close_timesheet_menu(window, cx);
            }
            Err(wrong) => {
                if let Some(editor) = self.editor() {
                    editor.wrong = Some(wrong);
                }
                cx.notify();
            }
        }
    }

    /// Sends what differs from the entry, as one step with an Undo.
    fn save_entry(&mut self, id: TimeEntryId, cx: &mut Context<Self>) -> Result<(), &'static str> {
        let (Some(block), Some(screen)) = (self.entry_block(id), &self.timesheet) else {
            return Ok(());
        };
        if block.running {
            return Ok(());
        }
        let editor = &screen.calendar.editor;
        let typed = editor.read(block.timed, cx)?;
        let started_ms = if typed.start == block.start {
            None
        } else {
            let day = day_at(screen.monday, block.day);
            Some(Set::from_option(
                typed.start.and_then(|start| ms_at(day, start)),
            ))
        };
        let billable = (editor.billable != block.billable).then_some(editor.billable);
        let minutes = (typed.minutes != block.minutes).then_some(typed.minutes);
        let note = (typed.note != block.note).then_some(typed.note);
        if started_ms.is_none() && billable.is_none() && minutes.is_none() && note.is_none() {
            return Ok(());
        }
        let op = Op::UpdateTimeEntry {
            id,
            billable,
            minutes,
            archived: None,
            note,
            day: None,
            started_ms,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo("Entry updated", step, cx);
        }
        Ok(())
    }

    /// Logs the drawn hours on the task picked; Undo takes the entry off again.
    fn log_drawn(&mut self, cx: &mut Context<Self>) -> Result<(), &'static str> {
        let Some(screen) = &self.timesheet else {
            return Ok(());
        };
        let editor = &screen.calendar.editor;
        let Some(slot) = editor.slot else {
            return Ok(());
        };
        let typed = editor.read(false, cx)?;
        let issue = editor.task.as_ref().ok_or("Choose a task first")?.issue;
        let day = day_at(screen.monday, slot.day);
        let start = typed.start.and_then(|start| ms_at(day, start));
        if let Some(id) = self.add_time(issue, day, typed.minutes, typed.note, start, cx) {
            let step = self.push_undo(vec![archive_op(id)]);
            let text = format!(
                "Logged {} on {}",
                total_text(typed.minutes.into()),
                weekday(slot.day)
            );
            self.show_undo(text, step, cx);
        }
        Ok(())
    }

    /// A press outside: an entry keeps what was typed, a new one is not logged.
    fn leave_editor(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.timesheet.as_ref().and_then(|s| s.menu.kind());
        if let Some(Open::Entry(id)) = kind
            && let Err(wrong) = self.save_entry(id, cx)
        {
            self.show_toast(format!("Not saved. {wrong}"), cx);
        }
        if let Some(screen) = &mut self.timesheet {
            screen.menu.pressed_outside(event.position);
        }
        self.close_timesheet_menu(window, cx);
    }
}

/// The popover's box, `panel` within it.
fn surface(
    label: impl Into<SharedString>,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let walk: menu::Step = |this, forward, window, cx| {
        if let Some(screen) = &this.timesheet
            && screen.calendar.editor.picking
        {
            screen.menu.step(forward, window, cx);
        }
    };
    menu::surface("sheet-editor", label, WIDTH, &scene.page, walk, cx)
        .debug_selector(|| "sheet-editor".to_owned())
        .role(Role::Dialog)
        .track_focus(&scene.screen.calendar.editor.panel)
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .cursor_default()
        .text_size(px(13.))
        .on_mouse_down_out(cx.listener(|this, event, window, cx| {
            this.leave_editor(event, window, cx);
        }))
        // A press on the popover is not one on the hours behind it.
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Puts `panel` beside a block `tall` px high on `day`, on the side with more days; under it when
/// few days show.
fn beside(day: usize, tall: f32, scene: &Scene<'_>, panel: Stateful<Div>) -> Div {
    let (at, shown) = (day.saturating_sub(scene.days.start), scene.days.len());
    let panel = motion::pop_in("sheet-editor-in", panel);
    if shown < 4 {
        return menu::under(tall, menu::Side::Left, panel);
    }
    let (place, anchor) = if at * 2 < shown {
        (div().left(relative(1.)).ml(px(6.)), Anchor::TopLeft)
    } else {
        (div().right(relative(1.)).mr(px(6.)), Anchor::TopRight)
    };
    place.absolute().top_0().child(deferred(
        anchored()
            .anchor(anchor)
            .snap_to_window_with_margin(px(8.))
            .child(panel),
    ))
}

/// The popover of `block`, `tall` px high, when it is open.
pub(super) fn popover(
    block: &Block,
    tall: f32,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if !scene.screen.menu.is_open(Open::Entry(block.id)) {
        return None;
    }
    let (id, issue, page) = (block.id, block.issue, &scene.page);
    let day = scene.sheet.day(block.day);
    let when = format!(
        "{}, {} · {}",
        weekday(block.day),
        date_text(day, day),
        total_text(block.minutes.into())
    );
    let head = div()
        .flex()
        .items_start()
        .gap(px(9.))
        .child(
            div()
                .size(px(9.))
                .mt(px(5.))
                .flex_none()
                .rounded(px(3.))
                .bg(block.colour),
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
                        .text_size(px(14.))
                        .line_height(px(19.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(block.title.clone()),
                )
                .children([block.detail.clone(), when].map(|line| {
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(line)
                })),
        )
        .child(
            ui::icon_button("sheet-entry-open", "Open task", Icon::OpenTask, scene.p)
                .debug_selector(|| "sheet-entry-open".to_owned())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_timesheet_menu(window, cx);
                    this.open_panel(issue, window, cx);
                })),
        );
    let panel = surface(block.title.clone(), scene, cx).child(head);
    let panel = if block.running {
        let since = day_clock_text(block.start.unwrap_or(0));
        let stop = ui::sheet_button("sheet-entry-stop", "Stop timer", true, scene.p)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_timesheet_menu(window, cx);
                this.stop_running_timer(cx);
            }))
            .child(ui::words("Stop timer"));
        panel.child(
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_color(page.tx3)
                        .child(format!("Running since {since}")),
                )
                .child(stop),
        )
    } else {
        let delete = Button::new("sheet-entry-delete")
            .debug_selector(|| "sheet-entry-delete".to_owned())
            .ghost()
            .accessibility_label("Delete entry")
            .h(px(34.))
            .px(px(10.))
            .rounded(px(9.))
            .gap(px(7.))
            .text_color(page.bad_fg)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_timesheet_menu(window, cx);
                this.delete_entry(id, window, cx);
            }))
            .child(ui::icon(Icon::Bin, 15., page.bad_fg))
            .child(ui::words("Delete"));
        panel
            .children(fields(scene))
            .child(bill_box(scene, cx))
            .children(wrong(scene))
            .child(foot(delete, main_button("Save", cx, scene)))
    };
    Some(beside(block.day, tall, scene, panel))
}

/// The popover that logs `slot`, `tall` px high, when it is open.
pub(super) fn draft_popover(
    slot: Slot,
    tall: f32,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if !scene.screen.menu.is_open(Open::New) {
        return None;
    }
    let page = &scene.page;
    let day = scene.sheet.day(slot.day);
    let title = format!("Log time on {}, {}", weekday(slot.day), date_text(day, day));
    let cancel = ui::sheet_button("sheet-entry-cancel", "Cancel", false, scene.p)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_timesheet_menu(window, cx);
        }))
        .child(ui::words("Cancel"));
    let panel = surface(title.clone(), scene, cx)
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(title),
        )
        .child(task_field(scene, cx))
        .children(tasks(scene, cx))
        .children(fields(scene))
        .children(wrong(scene))
        .child(foot(cancel, main_button("Log time", cx, scene)));
    Some(beside(slot.day, tall, scene, panel))
}

fn foot(other: Button, main: Button) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(other)
        .child(main)
}

fn main_button(label: &'static str, cx: &mut Context<Workspace>, scene: &Scene<'_>) -> Button {
    ui::sheet_button("sheet-entry-save", label, true, scene.p)
        .on_click(cx.listener(|this, _, window, cx| this.save_editor(window, cx)))
        .child(ui::words(label))
}

/// Start and length side by side, then the note.
fn fields(scene: &Scene<'_>) -> [AnyElement; 2] {
    let editor = &scene.screen.calendar.editor;
    let input = |selector: &'static str, label: &'static str, state: &Entity<InputState>| {
        let input = div()
            .debug_selector(move || selector.to_owned())
            .child(Input::new(state).aria_label(label));
        ui::field(label, input, scene.p)
    };
    [
        div()
            .flex()
            .gap(px(10.))
            .child(input("sheet-entry-start", "Start", &editor.start))
            .child(input("sheet-entry-length", "Length", &editor.length))
            .into_any_element(),
        div()
            .flex()
            .child(input("sheet-entry-note", "Note", &editor.note))
            .into_any_element(),
    ]
}

fn wrong(scene: &Scene<'_>) -> Option<Stateful<Div>> {
    let wrong = scene.screen.calendar.editor.wrong?;
    Some(ui::field_error("sheet-entry-wrong", wrong, scene.p).mt_0())
}

fn bill_box(scene: &Scene<'_>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let (page, editor) = (&scene.page, &scene.screen.calendar.editor);
    let on = editor.billable;
    div()
        .id("sheet-entry-billable")
        .debug_selector(|| "sheet-entry-billable".to_owned())
        .role(Role::CheckBox)
        .aria_label("Billable")
        .aria_toggled(Toggled::from(on))
        .track_focus(&editor.bill)
        .h(px(28.))
        .mx(px(-6.))
        .px(px(5.))
        .rounded(px(7.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(9.))
        .text_color(page.tx)
        .clickable()
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(editor) = this.editor() {
                editor.billable = !editor.billable;
                cx.notify();
            }
        }))
        .child(
            div()
                .flex_none()
                .size(px(17.))
                .rounded(px(5.))
                .border(px(1.5))
                .flex()
                .items_center()
                .justify_center()
                .map(|check| {
                    if on {
                        check.border_color(page.pri).bg(page.pri).child(ui::icon(
                            Icon::Tick,
                            10.,
                            page.onpri,
                        ))
                    } else {
                        check.border_color(page.b4)
                    }
                }),
        )
        .child("Billable")
}

/// The new entry's task; a press lists the others under it.
fn task_field(scene: &Scene<'_>, cx: &mut Context<Workspace>) -> Div {
    let (page, editor) = (&scene.page, &scene.screen.calendar.editor);
    let (title, colour) = match &editor.task {
        Some(task) => (task.title.clone(), theme::hex(&task.colour, page.acc)),
        None => ("Choose a task".to_owned(), page.b4),
    };
    let hov = page.hov;
    let button = div()
        .id("sheet-entry-task")
        .debug_selector(|| "sheet-entry-task".to_owned())
        .role(Role::Button)
        .aria_label(format!("Task, {title}"))
        .aria_expanded(editor.picking)
        .track_focus(&editor.task_button)
        .h(px(34.))
        .px(px(10.))
        .rounded(px(9.))
        .border_1()
        .border_color(page.b2)
        .flex()
        .items_center()
        .gap(px(8.))
        .text_color(page.tx)
        .clickable()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(|this, _, window, cx| {
            let Some(screen) = &mut this.timesheet else {
                return;
            };
            let picking = !screen.calendar.editor.picking;
            screen.calendar.editor.picking = picking;
            if let Some(row) = screen.menu.rows().first().filter(|_| picking) {
                row.focus(window, cx);
            }
            cx.notify();
        }))
        .child(div().size(px(8.)).flex_none().rounded_full().bg(colour))
        .child(div().flex_1().min_w_0().truncate().child(title))
        .child(ui::icon(Icon::ChevronDown, 12., page.mu));
    ui::field("Task", button, scene.p).flex_none()
}

fn tasks(scene: &Scene<'_>, cx: &mut Context<Workspace>) -> Option<Div> {
    let (page, screen) = (&scene.page, scene.screen);
    if !screen.calendar.editor.picking {
        return None;
    }
    let rows: Vec<_> = screen
        .choices
        .iter()
        .enumerate()
        .map(|(at, choice)| {
            let picked = choice.clone();
            let text = menu::Text {
                name: choice.title.clone(),
                sub: Some(choice.detail.clone()),
                mark: menu::Mark::Dot(theme::hex(&choice.colour, page.acc)),
                ..menu::Text::default()
            };
            let chosen = screen.calendar.editor.task.as_ref();
            let chosen = chosen.is_some_and(|task| task.issue == choice.issue);
            menu::item(
                format!("sheet-entry-task-{at}"),
                screen.menu.rows().get(at),
                text,
                chosen,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(editor) = this.editor() {
                    editor.task = Some(picked.clone());
                    editor.picking = false;
                    editor.wrong = None;
                    editor.note.update(cx, |field, cx| field.focus(window, cx));
                    cx.notify();
                }
            }))
        })
        .collect();
    let list = Scroller::new("sheet-entry-tasks", Role::Menu, "Tasks", page.menu)
        .most(px(190.))
        .p(px(4.))
        .children(rows);
    Some(
        div()
            .mt(px(-6.))
            .rounded(px(9.))
            .border_1()
            .border_color(page.b1)
            .child(list),
    )
}
