//! The signed-in window: sidebar, issue list, offline banner and toasts. Views and view state
//! only; rules come from `domain`, every write goes through the engine.
mod board;
mod list;
mod new_project;
mod panel;
mod picker;
mod sidebar;
mod view_bar;

use std::{collections::VecDeque, time::Duration};

use client::{Connection, Engine, EngineError};
use domain::{Layout, ProjectId};
use gpui_kit::{
    App, Entity, EventEmitter, FocusHandle, KeyBinding, Role, SharedString, Task, Window, actions,
    div, prelude::*, px,
};
use protocol::{Op, RejectCode};

use crate::theme;
use list::IssueList;
use new_project::{NewProject, Submitted};

actions!(
    loomis,
    [
        CreateProject,
        CreateIssue,
        Dismiss,
        NextIssue,
        PreviousIssue,
        FocusNext,
        FocusPrevious,
        PickStatus,
        PickPriority,
        PickAssignee,
        EditDescription,
        ToggleLayout,
        ColumnLeft,
        ColumnRight,
        MoveUp,
        MoveDown,
        MoveLeft,
        MoveRight,
        OpenFilter,
        ClearFilters,
        ToggleChosen,
        Undo
    ]
);

const CONTEXT: &str = "Workspace";
const TOAST_FOR: Duration = Duration::from_secs(4);

pub(crate) fn bind_keys(cx: &mut App) {
    // Single-key shortcuts must not fire while typing.
    let free = Some("Workspace && !Input");
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-n", CreateProject, Some(CONTEXT)),
        KeyBinding::new("c", CreateIssue, free),
        KeyBinding::new("j", NextIssue, free),
        KeyBinding::new("down", NextIssue, free),
        KeyBinding::new("k", PreviousIssue, free),
        KeyBinding::new("up", PreviousIssue, free),
        KeyBinding::new("escape", Dismiss, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(CONTEXT)),
        KeyBinding::new("s", PickStatus, free),
        KeyBinding::new("p", PickPriority, free),
        KeyBinding::new("a", PickAssignee, free),
        KeyBinding::new("e", EditDescription, free),
        KeyBinding::new("ctrl-b", ToggleLayout, free),
        KeyBinding::new("h", ColumnLeft, free),
        KeyBinding::new("left", ColumnLeft, free),
        KeyBinding::new("l", ColumnRight, free),
        KeyBinding::new("right", ColumnRight, free),
        KeyBinding::new("ctrl-up", MoveUp, free),
        KeyBinding::new("ctrl-down", MoveDown, free),
        KeyBinding::new("ctrl-left", MoveLeft, free),
        KeyBinding::new("ctrl-right", MoveRight, free),
        KeyBinding::new("f", OpenFilter, free),
        KeyBinding::new("shift-f", ClearFilters, free),
        KeyBinding::new("x", ToggleChosen, free),
        KeyBinding::new("ctrl-z", Undo, free),
        // The filter field would otherwise take the arrows for its own cursor.
        KeyBinding::new("up", picker::Up, Some("Picker > Input")),
        KeyBinding::new("down", picker::Down, Some("Picker > Input")),
    ]);
}

pub(crate) enum WorkspaceEvent {
    SignOut,
    /// The server refused the access token; the shell refreshes it at once.
    NeedsAuth,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

pub(crate) struct Workspace {
    engine: Engine,
    title: SharedString,
    user_name: SharedString,
    focus: FocusHandle,
    selected: Option<ProjectId>,
    sidebar: sidebar::Focus,
    dialog: Option<Entity<NewProject>>,
    list: IssueList,
    board: board::Board,
    layout: Layout,
    view: view_bar::ViewState,
    bar: view_bar::Bar,
    /// The List and Board tabs.
    layout_tabs: [FocusHandle; 2],
    panel: Option<panel::Panel>,
    picker: Option<panel::OpenPicker>,
    /// Oldest first; at most `TOASTS` show at once.
    toasts: VecDeque<Toast>,
    next_toast: u64,
    /// Last connection state seen, so `NeedsAuth` is reported once per refusal.
    connection: Connection,
    _bridge: Task<()>,
}

struct Toast {
    id: u64,
    text: SharedString,
    /// What Ctrl+Z or the Undo button sends.
    undo: Option<Op>,
    _expire: Task<()>,
}

const TOASTS: usize = 3;

impl Workspace {
    pub(crate) fn new(
        engine: Engine,
        title: SharedString,
        user_name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut status = engine.watch();
        // Wakes only when the engine changes something: no polling, no idle timers.
        let bridge = cx.spawn(async move |this, cx| {
            while status.changed().await.is_ok() {
                if this.update(cx, Workspace::synced).is_err() {
                    break;
                }
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // A focused row can scroll out of the list; the keyboard must keep working.
        cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx))
            .detach();
        // The cache is loaded already: show it now, not on the first network event.
        let selected = engine.model().projects().map(|p| p.id).min();
        let connection = engine.watch().borrow().connection;
        Self {
            engine,
            title,
            user_name,
            focus,
            selected,
            sidebar: sidebar::Focus::new(cx),
            dialog: None,
            list: IssueList::new(cx),
            board: board::Board::new(),
            layout: Layout::List,
            view: view_bar::ViewState::default(),
            bar: view_bar::Bar::new(cx),
            layout_tabs: [cx.focus_handle(), cx.focus_handle()],
            panel: None,
            picker: None,
            toasts: VecDeque::new(),
            next_toast: 0,
            connection,
            _bridge: bridge,
        }
    }

    pub(crate) fn engine(&self) -> &Engine {
        &self.engine
    }

    /// True when writes are possible; otherwise explains why not.
    fn can_write(&mut self, cx: &mut Context<Self>) -> bool {
        let connection = self.engine.watch().borrow().connection;
        let reason = match connection {
            Connection::Online => return true,
            Connection::Connecting => "Still connecting. Try again in a moment.",
            Connection::Offline => "You're offline. New work can start once Loomis reconnects.",
            Connection::NeedsAuth => "Signing you in again. Try again in a moment.",
        };
        self.show_toast(reason, cx);
        false
    }

    /// The engine changed the model or the connection.
    fn synced(&mut self, cx: &mut Context<Self>) {
        while let Ok(rejection) = self.engine.rejections().try_recv() {
            self.show_toast(refusal(rejection.code), cx);
        }
        self.drop_vanished_issue(cx);
        if self
            .selected
            .is_none_or(|id| self.engine.model().project(id).is_none())
        {
            self.selected = self.engine.model().projects().map(|p| p.id).min();
        }
        let connection = self.engine.watch().borrow().connection;
        if connection == Connection::NeedsAuth && self.connection != Connection::NeedsAuth {
            cx.emit(WorkspaceEvent::NeedsAuth);
        }
        self.connection = connection;
        cx.notify();
    }

    pub(crate) fn show_toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.push_toast(text.into(), None, cx);
    }

    /// A toast whose Undo button, or Ctrl+Z, sends `undo`.
    fn show_undo(&mut self, text: impl Into<SharedString>, undo: Op, cx: &mut Context<Self>) {
        self.push_toast(text.into(), Some(undo), cx);
    }

    /// Ctrl+Z: the newest toast's undo.
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .toasts
            .iter()
            .rev()
            .find(|toast| toast.undo.is_some())
            .map(|toast| toast.id)
        else {
            return;
        };
        self.undo_toast(id, cx);
    }

    /// By id: the toast may have moved or expired since it was drawn.
    fn undo_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        let Some(at) = self.toasts.iter().position(|toast| toast.id == id) else {
            return;
        };
        if let Some(op) = self.toasts.remove(at).and_then(|toast| toast.undo) {
            self.mutate(op, cx);
        }
    }

    fn push_toast(&mut self, text: SharedString, undo: Option<Op>, cx: &mut Context<Self>) {
        // A repeat moves to the end with a fresh timer instead of stacking.
        self.toasts.retain(|toast| toast.text != text);
        let id = self.next_toast;
        self.next_toast += 1;
        let expire = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST_FOR).await;
            // The window may be gone; nothing to clear then.
            let _ = this.update(cx, |this, cx| {
                this.toasts.retain(|toast| toast.id != id);
                cx.notify();
            });
        });
        if self.toasts.len() == TOASTS {
            self.toasts.pop_front();
        }
        self.toasts.push_back(Toast {
            id,
            text,
            undo,
            _expire: expire,
        });
        cx.notify();
    }

    /// Shows `op` at once and sends it; offline it explains instead.
    fn mutate(&mut self, op: Op, cx: &mut Context<Self>) -> bool {
        match self.engine.mutate(op) {
            Ok(_) => {
                cx.notify();
                true
            }
            Err(EngineError::Offline) => {
                // The connection dropped between the check and the write.
                if self.can_write(cx) {
                    self.show_toast("The connection dropped. Try again in a moment.", cx);
                }
                false
            }
            Err(error) => {
                self.show_toast(error.to_string(), cx);
                false
            }
        }
    }

    fn create_project(&mut self, _: &CreateProject, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        let taken = self.engine.model().projects().count();
        let dialog = cx.new(|cx| NewProject::new(taken, window, cx));
        cx.subscribe_in(&dialog, window, |this, _, Submitted(op), window, cx| {
            this.dialog = None;
            if let Op::CreateProject { id, .. } = op {
                this.select_project(*id, window, cx);
            }
            this.mutate(op.clone(), cx);
            this.focus.focus(window, cx);
        })
        .detach();
        self.dialog = Some(dialog);
        cx.notify();
    }

    fn create_issue(&mut self, _: &CreateIssue, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        if self.selected.is_none() {
            self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        } else if !self.list.open_input(window, cx) {
            self.show_toast(
                "This project is still being set up. Try again in a moment.",
                cx,
            );
        }
    }

    /// The selected issue in the current layout, if it is shown.
    fn selection(&self) -> Option<domain::IssueId> {
        match self.layout {
            Layout::List => self.list.active(),
            Layout::Board => self.board.active(),
        }
    }

    /// Selects and focuses `id` in the current layout.
    fn focus_issue(&mut self, id: domain::IssueId, window: &mut Window, cx: &mut Context<Self>) {
        match self.layout {
            Layout::List => self.list.focus_row(id, window, cx),
            Layout::Board => self.board.focus_card(id, window, cx),
        }
    }

    /// J/K, H/L and the arrows; the list has rows only, so sideways does nothing there.
    fn step(&mut self, rows: isize, columns: isize, window: &mut Window, cx: &mut Context<Self>) {
        match self.layout {
            Layout::List if columns == 0 => self.list.step(rows, window, cx),
            Layout::List => return,
            Layout::Board if columns == 0 => self.board.step_row(rows, window, cx),
            Layout::Board => self.board.step_column(columns, window, cx),
        }
        self.follow_selection(window, cx);
    }

    /// Switches layout and carries the selection over.
    fn set_layout(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout == layout {
            return;
        }
        let selected = self.selection();
        self.layout = layout;
        let project = self.selected.and_then(|id| {
            let model = self.engine.model();
            model.project(id).map(|p| (p.id, p.key.clone()))
        });
        // Build the new layout now, so the selected item can be scrolled to and focused.
        if let Some((project, key)) = project {
            self.list.refresh(&self.engine, project, &key, &self.view);
            self.board.refresh(&self.engine, project, &key, &self.view);
        }
        match selected {
            Some(id) => self.focus_issue(id, window, cx),
            None => self.focus.focus(window, cx),
        }
        cx.notify();
    }

    /// Esc closes the innermost thing first: picker, dialog, inline input or view name,
    /// description edit, title edit, the X selection, panel, then the newest toast.
    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.close_picker(window, cx) {
            return;
        }
        if self.dialog.take().is_some() || self.list.close_input() || self.bar.close_naming() {
            self.focus.focus(window, cx);
            return;
        }
        let closed = self.cancel_description(window, cx)
            || self.revert_title(window, cx)
            || !std::mem::take(&mut self.list.chosen).is_empty()
            || self.close_panel(window, cx)
            || self.toasts.pop_back().is_some();
        if !closed {
            cx.propagate();
        }
    }
}

fn refusal(code: RejectCode) -> &'static str {
    match code {
        RejectCode::Forbidden => "You're not allowed to do that here. The change was undone.",
        RejectCode::NotFound => "That item no longer exists. The change was undone.",
        RejectCode::Conflict => {
            "That already exists, for example a project key. The change was undone."
        }
        RejectCode::VersionTooOld => {
            "This version of Loomis is too old. Update it to keep editing."
        }
        RejectCode::Invalid | RejectCode::Unknown => {
            "The server could not accept that change. It was undone."
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let connection = self.engine.watch().borrow().connection;
        div()
            .id("workspace")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::create_project))
            .on_action(cx.listener(Self::create_issue))
            .on_action(cx.listener(Self::dismiss))
            .map(|root| navigation(root, cx))
            .map(|root| view_actions(root, cx))
            .on_action(cx.listener(|this, _: &PickStatus, window, cx| {
                this.open_picker(panel::Property::Status, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PickPriority, window, cx| {
                this.open_picker(panel::Property::Priority, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PickAssignee, window, cx| {
                this.open_picker(panel::Property::Assignee, window, cx);
            }))
            .on_action(cx.listener(|this, _: &EditDescription, window, cx| {
                this.edit_description(window, cx);
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .size_full()
            .relative()
            .flex()
            .bg(p.canvas)
            .text_color(p.text)
            .text_size(px(13.))
            .font_family(theme::FONT)
            .child(sidebar::render(self, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .p_2()
                    .pl_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(connection == Connection::Offline, |main| {
                        main.child(banner(&p))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .flex()
                            .gap_2()
                            .child(list::render(self, window, cx))
                            .children(panel::render(self, window, cx)),
                    ),
            )
            .when_some(self.dialog.clone(), ParentElement::child)
            .when_some(
                self.picker.as_ref().map(panel::OpenPicker::view),
                |root, picker| {
                    root.child(
                        div()
                            .absolute()
                            .top(px(96.))
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(picker),
                    )
                },
            )
            .when(!self.toasts.is_empty(), |root| {
                root.child(
                    div()
                        .absolute()
                        .bottom_4()
                        .right_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(self.toasts.iter().map(|toast| toast_view(toast, &p, cx))),
                )
            })
    }
}

/// Moving the selection and the selected card, and switching layout.
fn navigation(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &NextIssue, window, cx| this.step(1, 0, window, cx)))
        .on_action(cx.listener(|this, _: &PreviousIssue, window, cx| {
            this.step(-1, 0, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ColumnLeft, window, cx| this.step(0, -1, window, cx)))
        .on_action(cx.listener(|this, _: &ColumnRight, window, cx| this.step(0, 1, window, cx)))
        .on_action(cx.listener(|this, _: &MoveUp, window, cx| this.move_card(-1, 0, window, cx)))
        .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.move_card(1, 0, window, cx)))
        .on_action(cx.listener(|this, _: &MoveLeft, window, cx| this.move_card(0, -1, window, cx)))
        .on_action(cx.listener(|this, _: &MoveRight, window, cx| this.move_card(0, 1, window, cx)))
        .on_action(cx.listener(|this, _: &ToggleLayout, window, cx| {
            let other = match this.layout {
                Layout::List => Layout::Board,
                Layout::Board => Layout::List,
            };
            this.set_layout(other, window, cx);
        }))
}

/// Filters, the X selection and Undo.
fn view_actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenFilter, window, cx| this.open_filter(window, cx)))
        .on_action(cx.listener(|this, _: &ClearFilters, _, cx| this.clear_filters(cx)))
        .on_action(cx.listener(|this, _: &ToggleChosen, _, cx| this.toggle_chosen(cx)))
        .on_action(cx.listener(Workspace::undo))
}

fn banner(p: &theme::Palette) -> impl IntoElement {
    let text = "Offline. Changes wait until Loomis reconnects.";
    div()
        .id("offline")
        .role(Role::Status)
        .aria_label(text)
        .px_3()
        .py_1p5()
        .rounded(px(6.))
        .bg(p.raised)
        .border_1()
        .border_color(p.danger)
        .text_color(p.text)
        .child(text)
}

fn toast_view(
    toast: &Toast,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    div()
        .id(("toast", toast.id))
        .role(Role::Alert)
        .aria_label(toast.text.clone())
        .max_w(px(420.))
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(8.))
        .bg(p.raised)
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .child(toast.text.clone())
        .when(toast.undo.is_some(), |row| {
            let id = toast.id;
            // Ctrl+Z does the same from the keyboard, so this is not a Tab stop.
            row.child(
                div()
                    .id("undo")
                    .role(Role::Button)
                    .aria_label("Undo")
                    .aria_keyshortcuts("Control+Z")
                    .cursor_pointer()
                    .px_2()
                    .rounded(px(4.))
                    .text_color(p.accent_text)
                    .hover(move |style| style.bg(p.border))
                    .on_click(cx.listener(move |this, _, _, cx| this.undo_toast(id, cx)))
                    .child("Undo"),
            )
        })
}

#[cfg(test)]
mod tests;
