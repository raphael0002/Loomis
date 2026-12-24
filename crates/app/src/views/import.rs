//! Import tasks: an export of Jira, Linear or a spreadsheet becomes tasks of a project. The file
//! is read here first, so what will be made and what will be left out show before anything is
//! sent.
use std::path::{Path, PathBuf};

use client::AuthError;
use domain::{
    Action, Export, ImportFormat, ProjectId, Target, can, import_format, landing_state, read_export,
};
use gpui_kit::{
    AnyView, Context, Div, Entity, EventEmitter, ExternalPaths, FocusHandle, FontWeight,
    PathPromptOptions, Role, SharedString, Window, actions, div, prelude::*,
};
use protocol::ImportDone;

use super::{Dismiss, FocusNext, FocusPrevious, Workspace, home::tasks_text, new_issue::Status};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

actions!(loomis, [SubmitImport]);

/// The dialog's key context; `Input` keeps the single-key shortcuts quiet, as in New project.
pub(super) const CONTEXT: &str = "ImportTasks Input";

/// The largest file read. An export of thousands of tasks is well under it.
const FILE_MAX: u64 = 5 * 1024 * 1024;
/// How many tasks the preview lists.
const LISTED: usize = 4;
/// How many rows without a title are named.
const NAMED: usize = 5;

const FORMATS: [(ImportFormat, &str); 3] = [
    (ImportFormat::Jira, "Jira"),
    (ImportFormat::Linear, "Linear"),
    (ImportFormat::Csv, "Spreadsheet"),
];

/// An export as chosen, with what it would make.
struct Sheet {
    name: SharedString,
    text: String,
    format: ImportFormat,
    export: Export,
    /// How many tasks go to each of the project's statuses.
    counts: Vec<usize>,
}

/// The export to import.
struct Submitted(ImportFormat, String);

struct ImportTasks {
    project: SharedString,
    statuses: Vec<Status>,
    sheet: Option<Sheet>,
    /// The server is making the tasks.
    busy: bool,
    error: Option<SharedString>,
    choose: FocusHandle,
    formats: [FocusHandle; FORMATS.len()],
    cancel: FocusHandle,
    import: FocusHandle,
}

impl EventEmitter<Submitted> for ImportTasks {}

/// The file's text, or why it cannot be read.
fn read_file(path: &Path) -> Result<String, &'static str> {
    const UNREADABLE: &str = "This file could not be read. Choose another.";
    let size = std::fs::metadata(path).map_err(|_| UNREADABLE)?.len();
    if size > FILE_MAX {
        return Err("This file is over 5 MB. Split it and import the parts one by one.");
    }
    let bytes = std::fs::read(path).map_err(|_| UNREADABLE)?;
    String::from_utf8(bytes)
        .map_err(|_| "This is not a CSV text file. In a spreadsheet, save it as “CSV UTF-8”.")
}

impl ImportTasks {
    fn new(
        project: SharedString,
        statuses: Vec<Status>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        let this = Self {
            project,
            statuses,
            sheet: None,
            busy: false,
            error: None,
            choose: stop(),
            formats: std::array::from_fn(|_| stop()),
            cancel: stop(),
            import: stop(),
        };
        this.choose.focus(window, cx);
        this
    }

    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = this.update_in(cx, |this, window, cx| this.open_file(path, window, cx));
            }
        })
        .detach();
    }

    fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let name = path.file_name().map_or_else(SharedString::default, |name| {
            name.to_string_lossy().into_owned().into()
        });
        let read = (cx.background_executor()).spawn(async move { read_file(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sheet = None;
                this.error = None;
                match read {
                    // Which tracker it is from shows in its columns.
                    Ok(text) => {
                        let format = import_format(&text).unwrap_or(ImportFormat::Csv);
                        this.show(name, text, format);
                        this.import.focus(window, cx);
                    }
                    Err(why) => this.error = Some(why.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads `text` as an export of `format`; says why when it holds no task.
    fn show(&mut self, name: SharedString, text: String, format: ImportFormat) {
        let read = read_export(format, &text);
        self.error = match &read {
            Err(_) => Some("This is not a complete CSV file: a quoted text never ends.".into()),
            Ok(export) if export.issues.is_empty() => {
                let title = match format {
                    ImportFormat::Jira => "Summary",
                    ImportFormat::Linear | ImportFormat::Csv => "Title",
                };
                let why = format!(
                    "No tasks found. The first row names the columns, and one has to be “{title}”."
                );
                Some(why.into())
            }
            Ok(_) => None,
        };
        let export = read.unwrap_or_default();
        let mut counts = vec![0; self.statuses.len()];
        for issue in &export.issues {
            if let Some(at) = self.lands_in(&issue.status) {
                counts[at] += 1;
            }
        }
        self.sheet = Some(Sheet {
            name,
            text,
            format,
            export,
            counts,
        });
    }

    /// Which of the project's statuses a task with `status` gets, by its place.
    fn lands_in(&self, status: &str) -> Option<usize> {
        let found = landing_state(status, &self.statuses, |to| Some(to.look.category))?;
        self.statuses.iter().position(|to| to.id == found.id)
    }

    fn set_format(&mut self, format: ImportFormat, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(sheet) = self.sheet.take() {
            self.show(sheet.name, sheet.text, format);
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match &self.sheet {
            None => self.error = Some("Choose a file first.".into()),
            // What is wrong with it is on screen already.
            Some(sheet) if sheet.export.issues.is_empty() => {}
            Some(sheet) => {
                let sent = Submitted(sheet.format, sheet.text.clone());
                self.busy = true;
                self.error = None;
                cx.emit(sent);
            }
        }
        cx.notify();
    }

    /// Tab stays inside the dialog.
    fn cycle(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let formats = self.formats.iter().filter(|_| self.sheet.is_some());
        let stops: Vec<_> = [&self.choose]
            .into_iter()
            .chain(formats)
            .chain([&self.cancel, &self.import])
            .collect();
        let at = stops.iter().position(|stop| stop.is_focused(window));
        let next = match (at, forward) {
            (None, _) => 0,
            (Some(at), true) => (at + 1) % stops.len(),
            (Some(at), false) => (at + stops.len() - 1) % stops.len(),
        };
        stops[next].focus(window, cx);
    }
}

/// "Rows 3, 6 and 2 more have no title and will be left out."
fn left_out(rows: &[usize]) -> String {
    let shown = &rows[..rows.len().min(NAMED)];
    let more = rows.len() - shown.len();
    let mut names: Vec<String> = shown.iter().map(ToString::to_string).collect();
    if more > 0 {
        names.push(format!("{more} more"));
    }
    match names.as_slice() {
        [] => String::new(),
        [one] => format!("Row {one} has no title and will be left out."),
        [first @ .., last] => format!(
            "Rows {} and {last} have no title and will be left out.",
            first.join(", ")
        ),
    }
}

fn tasks(count: usize) -> String {
    tasks_text(u32::try_from(count).unwrap_or(u32::MAX))
}

/// What the import did, for its toast.
fn outcome(done: ImportDone, project: &str) -> String {
    let kept = match done.kept {
        0 => return format!("Imported {} into {project}", tasks_text(done.made)),
        1 => "1 was already here".to_owned(),
        kept => format!("{kept} were already here"),
    };
    match (done.made, done.kept) {
        (0, 1) => "That task was already here, so nothing changed".to_owned(),
        (0, kept) => format!(
            "All {} were already here, so nothing changed",
            tasks_text(kept)
        ),
        (made, _) => format!("Imported {} into {project}; {kept}", tasks_text(made)),
    }
}

fn refusal(error: &AuthError, project: &str) -> SharedString {
    match error {
        AuthError::Http(_) => "Loomis did not hear back from the server. Import the file again: \
                               no task is made twice."
            .into(),
        AuthError::Server(401) => "Your session is being renewed. Try again.".into(),
        AuthError::Server(400 | 403 | 404) => {
            format!("The server refused it. Check that you may still add tasks to {project}.")
                .into()
        }
        other => format!("Nothing was imported: {other}.").into(),
    }
}

impl Workspace {
    /// Opens the dialog for `project`, or the selected one.
    pub(super) fn start_import(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = project.or(self.selected) else {
            return self.show_toast("Open a project first.", cx);
        };
        let found = {
            let model = self.engine.model();
            let row = model.project(project).filter(|row| !row.archived);
            row.zip(model.actor(Some(project))).map(|(row, actor)| {
                let target = Target {
                    visibility: row.visibility,
                    assignee: None,
                };
                let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
                states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
                let statuses = states.into_iter().map(|state| Status {
                    id: state.id,
                    name: state.name.clone().into(),
                    look: theme::StatusLook::of(state),
                });
                let may = can(&actor, Action::CreateIssue, &target);
                (may, SharedString::from(&row.name), statuses.collect())
            })
        };
        let Some((may, name, statuses)) = found else {
            return self.show_toast("Open a project first.", cx);
        };
        if !may {
            return self.show_toast(format!("You can’t add tasks to {name}."), cx);
        }
        self.close_menus(window, cx);
        let dialog = cx.new(|cx| ImportTasks::new(name, statuses, window, cx));
        cx.subscribe_in(&dialog, window, move |this, dialog, sent, window, cx| {
            let Submitted(format, csv) = sent;
            this.import_into(project, dialog, (*format, csv.clone()), window, cx);
        })
        .detach();
        self.dialog = Some(dialog.into());
        cx.notify();
    }

    /// Sends the export. It goes on when the dialog is closed, so what came of it always shows.
    fn import_into(
        &self,
        project: ProjectId,
        dialog: &Entity<ImportTasks>,
        export: (ImportFormat, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let importing = self.engine.ask(async move |auth, token, workspace| {
            auth.import_tasks(&token, workspace, project, export).await
        });
        let dialog = dialog.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(done) = importing.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let open = (this.dialog.as_ref())
                    .is_some_and(|open: &AnyView| open.entity_id() == dialog.entity_id());
                let name = dialog.read(cx).project.clone();
                match done {
                    Ok(done) => {
                        if open {
                            this.dialog = None;
                            this.focus.focus(window, cx);
                        }
                        this.show_toast(outcome(done, &name), cx);
                    }
                    Err(error) if open => dialog.update(cx, |dialog, cx| {
                        dialog.busy = false;
                        dialog.error = Some(refusal(&error, &name));
                        cx.notify();
                    }),
                    Err(error) => this.show_toast(refusal(&error, &name), cx),
                }
            });
        })
        .detach();
    }
}

impl Render for ImportTasks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let line = format!("Each row of a CSV file becomes a task in {}.", self.project);
        let label: SharedString = match &self.sheet {
            _ if self.busy => "Importing…".into(),
            Some(sheet) if !sheet.export.issues.is_empty() => {
                let count = sheet.export.issues.len();
                if sheet.export.untitled.is_empty() {
                    format!("Import {}", tasks(count)).into()
                } else {
                    format!("Import the other {count}").into()
                }
            }
            _ => "Import".into(),
        };
        let footer = ui::dialog_footer(
            None,
            ui::cancel_button("cancel-import", &self.cancel),
            ui::main_button("import-tasks", label, &self.import)
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        );
        let sheet = self.sheet.as_ref();
        let formats = sheet.map(|sheet| self.format_row(sheet, &p, cx));
        let preview = sheet
            .filter(|sheet| !sheet.export.issues.is_empty())
            .map(|sheet| self.preview(sheet, &page, cx));
        ui::scrim(
            ui::dialog("import", "Import tasks", 480., &p)
                .max_w_full()
                .key_context(CONTEXT)
                .on_action(
                    cx.listener(|this, _: &FocusNext, window, cx| this.cycle(true, window, cx)),
                )
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(false, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SubmitImport, _, cx| this.submit(cx)))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    if let Some(path) = paths.paths().first() {
                        this.open_file(path.clone(), window, cx);
                    }
                }))
                // A chosen file is not thrown away by a stray press.
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    if this.sheet.is_none() {
                        window.dispatch_action(Box::new(Dismiss), cx);
                    }
                }))
                .child(
                    div()
                        .id("import-line")
                        .role(Role::Label)
                        .aria_label(line.clone())
                        .mt(px(-8.))
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(line),
                )
                .child(self.file_box(&page, cx))
                .children(formats)
                .children(preview)
                .when_some(self.error.clone(), |dialog, error| {
                    dialog.child(ui::field_error("import-error", error, &p).mt_0())
                })
                .child(footer),
        )
    }
}

impl ImportTasks {
    /// Where a file is chosen or dropped, then the chosen one.
    fn file_box(&self, page: &PageColors, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self.sheet.as_ref().map(|sheet| sheet.name.clone());
        let label = match &chosen {
            Some(name) => format!("{name}. Choose another file"),
            None => "Choose a CSV file".to_owned(),
        };
        let (title, hint) = match chosen {
            Some(name) => (name, "Choose another file"),
            None => ("Choose a CSV file".into(), "or drop it here"),
        };
        let (hov, drop, edge) = (page.hov, page.drop_bg, page.acc);
        div()
            .id("import-file")
            .debug_selector(|| "import-file".to_owned())
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&self.choose)
            .p(px(14.))
            .rounded(px(12.))
            .border_1()
            .border_dashed()
            .border_color(page.b3)
            .focus_visible(|file| file.border_color(tokens::FOCUS_RING))
            .hover(move |file| file.bg(hov))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(edge).bg(drop))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(12.))
            .on_click(cx.listener(|this, _, window, cx| this.pick_file(window, cx)))
            .child(ui::icon(Icon::Upload, 18., page.mu))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(div().text_size(px(12.5)).text_color(page.mu).child(hint)),
            )
    }

    /// Where the file came from: found by its columns, and changed here when that was wrong.
    fn format_row(&self, sheet: &Sheet, p: &Palette, cx: &mut Context<Self>) -> Div {
        let tabs = FORMATS.iter().zip(&self.formats);
        let tabs = tabs.map(|(&(format, name), focus)| {
            let id = SharedString::from(format!("import-from-{}", format.name()));
            segmented::tab(id, name, format == sheet.format, focus, Size::Small, p.mode)
                .on_click(cx.listener(move |this, _, _, cx| this.set_format(format, cx)))
                .child(name)
        });
        let track = segmented::track("import-from", "Exported from", Size::Small, p.mode);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .text_size(px(13.))
            .child("Exported from")
            .child(track.children(tabs))
    }

    /// How many tasks each status gets, the first few, and the rows left out.
    fn preview(&self, sheet: &Sheet, page: &PageColors, cx: &mut Context<Self>) -> Div {
        let count = sheet.export.issues.len();
        let totals = self.statuses.iter().zip(&sheet.counts);
        let totals = totals.filter(|(_, count)| **count > 0).enumerate();
        let totals = totals.map(|(at, (status, count))| {
            div()
                .id(("import-status", at))
                .role(Role::Label)
                .aria_label(format!("{}, {}", status.name, tasks(*count)))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(theme::status_icon("import-glyph", status.look, cx))
                .child(status.name.clone())
                .child(div().text_color(page.mu).child(count.to_string()))
        });
        let totals: Vec<_> = totals.collect();
        let rows = sheet.export.issues.iter().take(LISTED).enumerate();
        let rows = rows.map(|(at, issue)| {
            let status = self.lands_in(&issue.status).map(|at| &self.statuses[at]);
            div()
                .id(("import-row", at))
                .role(Role::ListItem)
                .aria_label(issue.title.clone())
                .h(px(34.))
                .px(px(12.))
                .when(at > 0, |row| row.border_t_1().border_color(page.b1))
                .flex()
                .items_center()
                .gap(px(9.))
                .children(status.map(|to| theme::status_icon("import-row-glyph", to.look, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(issue.title.clone()),
                )
        });
        let rows: Vec<_> = rows.collect();
        let more = count.checked_sub(LISTED).filter(|more| *more > 0);
        let more = more.map(|more| {
            div()
                .px(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(page.b1)
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(format!("and {more} more"))
        });
        let untitled = &sheet.export.untitled;
        let left = (!untitled.is_empty()).then(|| {
            let text = left_out(untitled);
            div()
                .id("import-left-out")
                .role(Role::Status)
                .aria_label(text.clone())
                .px(px(12.))
                .py(px(9.))
                .rounded(px(10.))
                .bg(page.warn_bg)
                .text_color(page.warn_fg)
                .text_size(px(12.5))
                .child(text)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(px(13.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(16.))
                    .gap_y(px(6.))
                    .children(totals),
            )
            .child(
                div()
                    .id("import-rows")
                    .role(Role::List)
                    .aria_label(format!("The first of {}", tasks(count)))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(page.b1)
                    .children(rows)
                    .children(more),
            )
            .children(left)
    }
}

#[cfg(test)]
mod tests;
