//! Ctrl+K: one field that finds commands, issues, projects and saved views, lists the
//! project's pins while empty, and reads "move WEB-5 to done" as a move. What stands inside
//! files follows once the server answers. The workspace fills the rows; this view shows and
//! picks them.
use crate::scale::px;
use client::{Hit, PinTarget};
use domain::{AttachmentId, IssueId, ProjectId, ViewId, WorkflowStateId, file_words};
use gpui_kit::{
    ElementId, Entity, EventEmitter, FocusHandle, Role, ScrollHandle, SharedString, Subscription,
    Task, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{FileHit, FileSearch, HitPiece};

use super::{
    FocusNext, FocusPrevious, OpenPalette, Workspace,
    commands::{COMMANDS, Command},
    files,
    picker::{CONTEXT, Down, Up, Value, matches},
};
use crate::{
    components::scroller::{self, Scroller},
    spots, theme, ui,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    /// An index into `commands::COMMANDS`.
    Command(usize),
    Move(IssueId, WorkflowStateId),
    Issue(IssueId),
    Project(ProjectId),
    View(ViewId),
    /// A file with the words in it, at this page.
    InFile(AttachmentId, u32),
}

pub(super) struct Row {
    pub(super) item: Item,
    pub(super) label: SharedString,
    /// A command's shortcut, or what kind of thing the row is.
    pub(super) detail: SharedString,
    /// The line of a file the words stand in.
    line: Vec<HitPiece>,
}

pub(super) enum PaletteEvent {
    Query(String),
    Chosen(Item),
    /// A click outside: the palette closes and focus goes back where it was.
    ClickedAway,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Row {
    /// What a screen reader says.
    fn words(&self) -> String {
        let line: String = self.line.iter().map(|piece| piece.text.as_str()).collect();
        if line.is_empty() {
            format!("{}, {}", self.label, self.detail)
        } else {
            format!("{}, {}, {line}", self.label, self.detail)
        }
    }
}

pub(super) struct Palette {
    rows: Vec<Row>,
    active: usize,
    query: Entity<InputState>,
    scroll: ScrollHandle,
    _events: Subscription,
}

impl Palette {
    /// Opens with the field focused; the workspace sends the first rows with `set_rows`.
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Type a command, an issue or a project…")
        });
        query.update(cx, |query, cx| query.focus(window, cx));
        let events = cx.subscribe_in(&query, window, Self::query_event);
        Self {
            rows: Vec::new(),
            active: 0,
            query,
            scroll: ScrollHandle::new(),
            _events: events,
        }
    }

    pub(super) fn set_rows(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        self.rows = rows;
        self.active = 0;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    /// New rows for the same query (the model changed): the active row stays on its item.
    fn refresh_rows(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let active = self.rows.get(self.active).map(|row| row.item);
        self.active = active
            .and_then(|item| rows.iter().position(|row| row.item == item))
            .unwrap_or(0);
        self.rows = rows;
        cx.notify();
    }

    fn query_event(
        &mut self,
        query: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => cx.emit(PaletteEvent::Query(query.read(cx).value().to_string())),
            InputEvent::PressEnter { .. } => {
                if let Some(row) = self.rows.get(self.active) {
                    cx.emit(PaletteEvent::Chosen(row.item));
                }
            }
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let was = self.active;
        self.active = was.saturating_add_signed(delta).min(last);
        scroller::reveal(&self.scroll, Some(was), self.active, last + 1);
        cx.notify();
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(at, row)| {
                let selected = at == self.active;
                let item = row.item;
                div()
                    .id(("result", at))
                    .role(Role::ListBoxOption)
                    .aria_label(row.words())
                    .aria_selected(selected)
                    // The row the input points at: GPUI honors it once the focused input is
                    // an ancestor of it (it is a sibling today), so it is set here anyway.
                    .when(selected, gpui_kit::StatefulInteractiveElement::aria_active_descendant)
                    .when(row.line.is_empty(), |option| option.h(px(32.)))
                    .when(!row.line.is_empty(), |option| option.py(px(6.)))
                    .mx_1()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(7.))
                    .relative()
                    .when(selected, |option| option.bg(p.active))
                    .when(!selected, |option| {
                        option.child(ui::hover_fill(
                            (ElementId::from(("result", at)), "fill"),
                            7.,
                            p.hover.opacity(0.),
                            p.hover,
                        ))
                    })
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(PaletteEvent::Chosen(item))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(row.label.clone()))
                            .when(!row.line.is_empty(), |words| {
                                words.child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .text_color(p.text_muted)
                                        .child(files::line(&row.line, p.text)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(p.text_muted)
                            .child(row.detail.clone()),
                    )
            })
            .collect();
        ui::popover(&p)
            .id("palette")
            .debug_selector(|| "palette".to_owned())
            .role(Role::Dialog)
            .aria_label("Command palette")
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(1, cx)))
            // Tab stays in the palette: it steps through the results.
            .on_action(cx.listener(|this, _: &FocusPrevious, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &FocusNext, _, cx| this.step(1, cx)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::ClickedAway)))
            .w(px(560.))
            .flex()
            .flex_col()
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(p.border)
                    .child(Input::new(&self.query).aria_label("Command palette")),
            )
            .child(
                Scroller::new("results", Role::ListBox, "Results", p.popover)
                    .track(&self.scroll)
                    .most(px(400.))
                    .py_1()
                    .children(rows),
            )
            // Beside the list, not in it: the empty state is not an option.
            .when(self.rows.is_empty(), |palette| {
                palette.child(
                    div()
                        .id("nothing")
                        .role(Role::Label)
                        .aria_label(NOTHING)
                        .px_3()
                        .pb_2()
                        .text_color(p.text_muted)
                        .child(NOTHING),
                )
            })
    }
}

/// The open palette and where focus goes back to when it closes.
pub(super) struct Shown {
    view: Entity<Palette>,
    back: Option<FocusHandle>,
    /// The files with the words typed last, and the request for them.
    found: Vec<FileHit>,
    looking: Option<Task<()>>,
    _events: Subscription,
}

impl Shown {
    pub(super) fn view(&self) -> Entity<Palette> {
        self.view.clone()
    }
}

/// The empty state names a way forward.
const NOTHING: &str = "Nothing matches. Try an issue key like WEB-12, or Esc to close.";

/// Search results shown at most; a key or a few words narrow them.
const RESULTS: usize = 50;

/// Files shown at most; the Documents page has them all.
const FOUND: usize = 8;

impl Workspace {
    pub(super) fn open_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog.is_some() || self.completing() {
            return;
        }
        self.close_menus(window, cx);
        if let Some(shown) = &self.palette {
            let query = shown.view.read(cx).query.clone();
            query.update(cx, |query, cx| query.focus(window, cx));
            return;
        }
        let back = self
            .picker
            .as_ref()
            .map_or_else(|| window.focused(cx), |picker| picker.back.clone());
        self.picker = None;
        let view = cx.new(|cx| Palette::new(window, cx));
        let rows = self.palette_rows("");
        view.update(cx, |palette, cx| palette.set_rows(rows, cx));
        let events = cx.subscribe_in(&view, window, Self::palette_event);
        self.palette = Some(Shown {
            view,
            back,
            found: Vec::new(),
            looking: None,
            _events: events,
        });
        cx.notify();
    }

    /// True if the palette was open; focus goes back where it was.
    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(shown) = self.palette.take() else {
            return false;
        };
        self.refocus(shown.back, window, cx);
        cx.notify();
        true
    }

    fn palette_event(
        &mut self,
        view: &Entity<Palette>,
        event: &PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PaletteEvent::Query(query) => {
                self.look_for_files(query, cx);
                let rows = self.palette_rows(query);
                view.update(cx, |palette, cx| palette.set_rows(rows, cx));
            }
            PaletteEvent::Chosen(item) => {
                let shown = self.palette.as_mut();
                let found = shown.map(|shown| std::mem::take(&mut shown.found));
                self.close_palette(window, cx);
                self.run(*item, &found.unwrap_or_default(), window, cx);
            }
            PaletteEvent::ClickedAway => {
                self.close_palette(window, cx);
            }
        }
    }

    /// Asks for files with the words of `query` in them; their rows come last, so nothing moves
    /// under the hand.
    fn look_for_files(&mut self, query: &str, cx: &mut Context<Self>) {
        let look = file_words(query).is_some() && self.online();
        let asked = FileSearch {
            text: query.to_owned(),
            project: None,
            file: None,
        };
        let looking = look.then(|| {
            let done = |this: &mut Self, hits: Option<protocol::FileHits>, cx: &mut Context<_>| {
                if let Some(shown) = &mut this.palette {
                    shown.looking = None;
                    shown.found = hits.map(|hits| hits.hits).unwrap_or_default();
                    this.refresh_palette(cx);
                }
            };
            self.look_in_files(asked, done, cx)
        });
        if let Some(shown) = &mut self.palette {
            shown.found.clear();
            shown.looking = looking;
        }
    }

    /// After a sync the open palette re-reads the model, so no row points at a row that left.
    pub(super) fn refresh_palette(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = &self.palette else {
            return;
        };
        let view = shown.view.clone();
        let query = view.read(cx).query.read(cx).value().to_string();
        let rows = self.palette_rows(&query);
        view.update(cx, |palette, cx| palette.refresh_rows(rows, cx));
    }

    /// With an empty field the selected project's pins lead; then a move, matching commands,
    /// and projects, views and issues.
    fn palette_rows(&self, query: &str) -> Vec<Row> {
        // Pins first, before the model is held: `pinned` reads it too, and a second read lock on
        // this thread can deadlock behind a waiting sync writer.
        let pins = if query.trim().is_empty() {
            self.pinned()
        } else {
            Vec::new()
        };
        let mut rows: Vec<Row> = pins
            .into_iter()
            .map(|(target, label)| Row {
                item: match target {
                    PinTarget::Issue(id) => Item::Issue(id),
                    PinTarget::View(id) => Item::View(id),
                },
                label,
                detail: "Pinned".into(),
                line: Vec::new(),
            })
            .collect();
        let model = self.engine.model();
        let key = |project| model.project(project).map_or("", |p| p.key.as_str());
        for (issue, state) in model.move_intent(query) {
            let issue = model.issue(issue);
            let state = model.states().find(|s| s.id == state);
            if let (Some(issue), Some(state)) = (issue, state) {
                rows.push(Row {
                    item: Item::Move(issue.id, state.id),
                    label: format!(
                        "Move {}-{} to {}",
                        key(issue.project),
                        issue.number,
                        state.name
                    )
                    .into(),
                    detail: "Enter".into(),
                    line: Vec::new(),
                });
            }
        }
        let listed: Vec<(usize, &Command)> = COMMANDS
            .iter()
            .enumerate()
            .filter(|(_, command)| command.listed)
            .filter(|(_, command)| self.may_create_project() || !command.creates_project())
            .collect();
        let names: Vec<&str> = listed.iter().map(|(_, command)| command.name).collect();
        rows.extend(matches(&names, query).into_iter().map(|at| {
            let (index, command) = listed[at];
            Row {
                item: Item::Command(index),
                label: command.name.into(),
                detail: command
                    .keys
                    .first()
                    .map_or_else(String::new, |k| crate::keys::label(k))
                    .into(),
                line: Vec::new(),
            }
        }));
        rows.extend(model.search(query, RESULTS).into_iter().filter_map(|hit| {
            Some(match hit {
                Hit::Project(id) => Row {
                    item: Item::Project(id),
                    label: model.project(id)?.name.clone().into(),
                    detail: "Project".into(),
                    line: Vec::new(),
                },
                Hit::View(id) => Row {
                    item: Item::View(id),
                    label: model.view(id)?.name.clone().into(),
                    detail: "Saved view".into(),
                    line: Vec::new(),
                },
                Hit::Issue(id) => {
                    let issue = model.issue(id)?;
                    Row {
                        item: Item::Issue(id),
                        label: format!("{}-{} {}", key(issue.project), issue.number, issue.title)
                            .into(),
                        detail: "Issue".into(),
                        line: Vec::new(),
                    }
                }
            })
        }));
        let found = self.palette.as_ref().map(|shown| &shown.found);
        rows.extend(found.into_iter().flatten().take(FOUND).map(|hit| {
            let place = files::place(&model, &hit.file);
            Row {
                item: Item::InFile(hit.file.id, hit.page),
                label: hit.file.name.clone().into(),
                detail: if hit.page > 1 {
                    format!("Page {} · {place}", hit.page).into()
                } else {
                    place.into()
                },
                line: hit.line.clone(),
            }
        }));
        rows
    }

    fn run(&mut self, item: Item, found: &[FileHit], window: &mut Window, cx: &mut Context<Self>) {
        spots::forget_press();
        match item {
            // Focus is back where it was, so the action reaches the same handlers a key would.
            Item::Command(index) => window.dispatch_action((COMMANDS[index].action)(), cx),
            Item::Move(issue, state) => self.move_from_palette(issue, state, cx),
            Item::Issue(id) => {
                let project = self.engine.model().issue(id).map(|issue| issue.project);
                if let Some(project) = project {
                    self.select_project(project, window, cx);
                    self.open_panel(id, window, cx);
                }
            }
            Item::Project(id) => {
                self.select_project(id, window, cx);
                self.focus.focus(window, cx);
            }
            Item::View(id) => self.open_saved_view(id, window, cx),
            Item::InFile(id, page) => {
                let hit = found.iter().find(|hit| hit.file.id == id);
                if let Some(hit) = hit {
                    let all = found
                        .iter()
                        .filter_map(|hit| files::Item::listed(&hit.file));
                    self.preview_found(&hit.file, page, all.collect(), window, cx);
                }
            }
        }
    }

    /// The issue may be off screen, so the toast says what happened and offers Undo.
    fn move_from_palette(
        &mut self,
        issue: IssueId,
        state: WorkflowStateId,
        cx: &mut Context<Self>,
    ) {
        let (name, state_name) = {
            let model = self.engine.model();
            let Some(row) = model.issue(issue) else {
                return;
            };
            let key = model.project(row.project).map_or("", |p| p.key.as_str());
            let state_name = model
                .states()
                .find(|s| s.id == state)
                .map_or_else(String::new, |s| s.name.clone());
            (format!("{key}-{}", row.number), state_name)
        };
        match self.pick_op(issue, Value::State(state)) {
            None => self.show_toast(format!("{name} is already in {state_name}."), cx),
            Some(op) => {
                if let Some(step) = self.edit(vec![op], cx) {
                    self.show_undo(format!("Moved {name} to {state_name}."), step, cx);
                }
            }
        }
    }
}
