//! What opens at a file: its menu, a new name for it, and the files deleted from a task or a
//! project.
use client::Model;
use domain::{Day, FOLDER_NAME_MAX, FolderId, ProjectId, file_rename, folder_name};
use gpui_kit::{
    AnyElement, Bounds, Div, Entity, FocusHandle, Focusable, FontWeight, Pixels, Role,
    ScrollHandle, SharedString, Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    deferred, div,
    prelude::*,
    transparent_black,
};
use protocol::{AttachTo, Op};
use uuid::Uuid;

use super::{Act, Item, On, Workspace, card::tile, pressed, viewer::KEYS};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    keys,
    scale::px,
    spots, theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        confirm::{self, Question},
        docs::{Clashes, same_dialog},
        menu::{self, Mark, Menu},
        people::kit::{self, Ends},
        planning::{date_text, size_text, today},
    },
};

/// The key context of a file that has the keyboard.
pub(super) const CARD: &str = "File";
const WIDTH: f32 = 240.;

pub(super) struct OpenMenu {
    on: On,
    title: SharedString,
    menu: Menu<()>,
    at: Bounds<Pixels>,
    back: Option<FocusHandle>,
}

pub(super) struct Dialog {
    ends: Ends,
    back: Option<FocusHandle>,
    what: What,
}

enum What {
    Name {
        of: Named,
        input: Entity<InputState>,
        /// What was typed when it was refused, and why it was.
        refused: Option<(SharedString, SharedString)>,
        _typed: Subscription,
    },
    Trash(AttachTo, ScrollHandle),
    /// What is known of a folder.
    About(FolderId),
    Same(Clashes),
}

/// What gets a name.
enum Named {
    File(Item),
    /// A folder as it is called now.
    Folder(FolderId, SharedString),
    /// A new folder, and what it lies in.
    New(ProjectId, Option<FolderId>),
}

impl Named {
    /// The title of the dialog, what its field is, and a line under that.
    const fn words(&self) -> [&'static str; 3] {
        match self {
            Self::File(_) => [
                "Rename file",
                "Name of the file",
                "The ending stays when you leave it out.",
            ],
            Self::Folder(..) => [
                "Rename folder",
                "Name of the folder",
                "Everyone in the project sees the new name.",
            ],
            Self::New(..) => [
                "New folder",
                "Name of the folder",
                "Everyone in the project sees it.",
            ],
        }
    }

    /// The write for the name `typed` and what the toast says then, or why it cannot be that.
    /// `None` when nothing changes.
    fn write(&self, model: &Model, typed: &str) -> Result<Option<(Op, String)>, SharedString> {
        let (id, project, parent) = match self {
            Self::File(item) => {
                let refusal = "Not a name a file can have here. Programs are refused.";
                let name = file_rename(&item.name, typed).map_err(|_| refusal)?;
                let text = format!("Renamed to {name}.");
                let changes = name != item.name.as_ref();
                let op = Op::RenameAttachment { id: item.id, name };
                return Ok(changes.then_some((op, text)));
            }
            Self::Folder(id, _) => {
                let Some(row) = model.folder(*id) else {
                    return Ok(None);
                };
                (Some(*id), row.project, row.parent)
            }
            Self::New(project, parent) => (None, *project, *parent),
        };
        let name = folder_name(typed).map_err(|_| {
            format!("A folder has a name of 1 to {FOLDER_NAME_MAX} letters, without slashes in it.")
        })?;
        let same = model.folders(project).named(parent, &name);
        if same.is_some() && same != id {
            return Err(format!("There is already a folder called {name} here.").into());
        }
        let Some(id) = id else {
            let text = format!("Made the folder {name}.");
            let id = FolderId::from_uuid(Uuid::now_v7());
            let op = Op::CreateFolder {
                id,
                project,
                parent,
                name,
            };
            return Ok(Some((op, text)));
        };
        let text = format!("Renamed to {name}.");
        let changes = model.folder(id).is_some_and(|row| row.name != name);
        Ok(changes.then_some((Op::RenameFolder { id, name }, text)))
    }
}

impl Dialog {
    pub(super) const fn focus(&self) -> &FocusHandle {
        &self.ends.all
    }
}

impl Act {
    /// Its name, icon and keys.
    pub(in crate::views) const fn look(self) -> (&'static str, Icon, &'static str) {
        match self {
            Self::Open => ("Open", Icon::Eye, "Enter"),
            Self::Download => ("Download", Icon::Download, "Ctrl+S"),
            Self::OpenOutside => ("Open in its program", Icon::Outward, ""),
            Self::CopyPicture => ("Copy picture", Icon::Copy, ""),
            Self::CopyText => ("Copy text", Icon::Copy, ""),
            Self::CopyLink => ("Copy link", Icon::Link, ""),
            Self::Rename => ("Rename", Icon::Edit, "F2"),
            Self::Details => ("Details", Icon::About, ""),
            Self::Delete => ("Delete", Icon::Trash, "Delete"),
            Self::Move => ("Move to\u{2026}", Icon::Folder, ""),
            Self::Restore => ("Restore", Icon::Undo, ""),
            Self::Erase => ("Erase", Icon::Trash, ""),
        }
    }

    /// Its name as a part of an id.
    pub(in crate::views) fn slug(self) -> String {
        let (name, ..) = self.look();
        let name = name.trim_end_matches('\u{2026}');
        name.to_lowercase().replace(' ', "-")
    }

    /// What it does cannot be seen here any more.
    pub(in crate::views) const fn is_danger(self) -> bool {
        matches!(self, Self::Delete | Self::Erase)
    }
}

impl Workspace {
    /// Opens the menu of `item` at `at`, or at the control that was pressed.
    pub(in crate::views) fn open_file_menu(
        &mut self,
        item: &Item,
        at: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu_on(&On::File(item.clone()), at, window, cx);
    }

    /// Opens the menu of a file, a folder, or all that is picked when `on` is among it.
    pub(in crate::views) fn open_menu_on(
        &mut self,
        on: &On,
        at: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = at.or_else(|| pressed(window, cx)) else {
            return;
        };
        let on = self.widened(on);
        let acts = self.menu_acts(&on);
        if acts.is_empty() {
            return;
        }
        let title = match &on {
            On::File(item) => item.name.clone(),
            On::Folder(id) => {
                let model = self.engine.model();
                let name = model.folder(*id).map(|folder| folder.name.clone());
                name.unwrap_or_default().into()
            }
            On::Many(things) => format!("{} selected", things.len()).into(),
        };
        let back = window.focused(cx);
        let mut menu = Menu::new();
        menu.open((), acts.len(), 0, window, cx);
        self.files.menu = Some(OpenMenu {
            on,
            title,
            menu,
            at,
            back,
        });
        cx.notify();
    }

    /// The rows of the menu; what the preview shows already is not offered in it.
    fn menu_acts(&self, on: &On) -> Vec<Act> {
        let mut acts = self.acts_on(on);
        if self.files.viewer.is_some() {
            acts.retain(|act| !matches!(act, Act::Open | Act::Details | Act::Download));
        }
        acts
    }

    /// True if a menu or dialog of a file was open.
    pub(in crate::views) fn close_file_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let menu = self.files.menu.take().map(|menu| menu.back);
        let back = menu.or_else(|| self.files.dialog.take().map(|dialog| dialog.back));
        let Some(back) = back else {
            return false;
        };
        match back {
            Some(back) => back.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
        cx.notify();
        true
    }

    fn pick_from_file_menu(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(on) = self.files.menu.as_ref().map(|menu| menu.on.clone()) else {
            return;
        };
        self.close_file_popup(window, cx);
        self.act_on(&on, act, window, cx);
    }

    /// What `on` is to be named as, or why this person cannot name it; `None` when it is gone.
    fn named(&self, on: &On) -> Option<Result<Named, SharedString>> {
        let (of, may) = match on {
            On::File(item) => (Named::File(item.clone()), self.may_change_file(item)),
            On::Folder(id) => {
                let (name, project) = {
                    let model = self.engine.model();
                    let row = model.folder(*id)?;
                    (row.name.clone(), row.project)
                };
                let of = Named::Folder(*id, name.into());
                (of, self.may_edit_docs(project))
            }
            On::Many(_) => return None,
        };
        let refusal = "You can look at this but not rename it.";
        Some(may.then_some(of).ok_or_else(|| refusal.into()))
    }

    /// Asks for a new name for a file or a folder.
    pub(in crate::views) fn ask_name(
        &mut self,
        on: &On,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.named(on) {
            Some(Ok(of)) => self.open_naming(of, window, cx),
            Some(Err(why)) => self.show_toast(why, cx),
            None => {}
        }
    }

    /// Gives a file or a folder the name `typed`, or says why it cannot have it.
    pub(in crate::views) fn rename_to(
        &mut self,
        on: &On,
        typed: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        let Some(of) = self.named(on) else {
            return Ok(());
        };
        let write = of?.write(&self.engine.model(), typed)?;
        self.save_named(write, cx);
        Ok(())
    }

    fn save_named(&mut self, write: Option<(Op, String)>, cx: &mut Context<Self>) {
        let Some((op, text)) = write else { return };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(text, step, cx);
        }
    }

    pub(in crate::views) fn ask_new_folder(
        &mut self,
        project: ProjectId,
        parent: Option<FolderId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.may_add_files(AttachTo::Project(project), cx) {
            self.open_naming(Named::New(project, parent), window, cx);
        }
    }

    fn open_naming(&mut self, of: Named, window: &mut Window, cx: &mut Context<Self>) {
        let now = match &of {
            Named::File(item) => item.name.clone(),
            Named::Folder(_, name) => name.clone(),
            Named::New(..) => SharedString::default(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(now));
        let typed =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.save_name(window, cx),
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
                },
            );
        input.focus_handle(cx).focus(window, cx);
        let what = What::Name {
            of,
            input: input.clone(),
            refused: None,
            _typed: typed,
        };
        self.open_dialog(what, window, cx);
        input.focus_handle(cx).focus(window, cx);
    }

    /// Opens a dialog of a file or folder; its first button has the keyboard.
    fn open_dialog(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        let (ends, back) = (Ends::new(cx), window.focused(cx));
        ends.first.focus(window, cx);
        self.files.dialog = Some(Dialog { ends, back, what });
        cx.notify();
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(What::Name {
            of, input, refused, ..
        }) = self.files.dialog.as_mut().map(|dialog| &mut dialog.what)
        else {
            return;
        };
        let typed = input.read(cx).value();
        let write = match of.write(&self.engine.model(), &typed) {
            Ok(write) => write,
            Err(why) => {
                *refused = Some((typed, why));
                return cx.notify();
            }
        };
        self.close_file_popup(window, cx);
        self.save_named(write, cx);
    }

    pub(in crate::views) fn about_folder(
        &mut self,
        id: FolderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog(What::About(id), window, cx);
    }

    /// Asks what to do with files whose names are taken.
    pub(in crate::views) fn ask_same(
        &mut self,
        clashes: Clashes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog(What::Same(clashes), window, cx);
        if let Some(dialog) = &self.files.dialog {
            dialog.ends.last.focus(window, cx);
        }
    }

    pub(in crate::views) fn clashes(&mut self) -> Option<&mut Clashes> {
        match &mut self.files.dialog.as_mut()?.what {
            What::Same(clashes) => Some(clashes),
            _ => None,
        }
    }

    pub(in crate::views) fn open_file_trash(
        &mut self,
        of: AttachTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog(What::Trash(of, ScrollHandle::new()), window, cx);
    }

    /// The deleted files of a task or a project, by name.
    pub(in crate::views) fn trashed_files(&self, of: AttachTo) -> Vec<Item> {
        let model = self.engine.model();
        let (project, issue) = match of {
            AttachTo::Issue(issue) => match model.issue(issue) {
                Some(row) => (row.project, Some(issue)),
                None => return Vec::new(),
            },
            AttachTo::Project(project) => (project, None),
            AttachTo::Folder(_) | AttachTo::Channel(_) => return Vec::new(),
        };
        let files = model.trashed(project, issue).into_iter();
        files.map(Item::stored).collect()
    }

    pub(super) fn ask_erase(item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Erase {} for good?", item.name),
            text: "It leaves the server at once and nobody can bring it back.".to_owned(),
            verb: "Erase",
            icon: Icon::Trash,
        };
        let (id, done) = (item.id, format!("Erased {}.", item.name));
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if this.send(vec![Op::EraseAttachment { id }], cx) {
                this.show_toast(done, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// The open menu and dialog, over everything but a question.
pub(in crate::views) fn layers(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> [Option<AnyElement>; 2] {
    [menu_layer(this, window, cx), dialog_layer(this, window, cx)]
}

fn step(this: &mut Workspace, forward: bool, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(open) = &this.files.menu {
        open.menu.step(forward, window, cx);
    }
}

fn menu_layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let open = this.files.menu.as_ref()?;
    let acts = this.menu_acts(&open.on);
    let page = tokens::page(theme::palette(cx).mode);
    let rows = acts.into_iter().enumerate().map(|(at, act)| {
        let (name, icon, key) = act.look();
        let text = menu::Text {
            name: name.to_owned(),
            hint: keys::hint(key).to_owned(),
            mark: Mark::Icon(icon),
            danger: act.is_danger(),
            ..menu::Text::default()
        };
        let id = format!("file-{}", act.slug());
        menu::item(id, open.menu.rows().get(at), text, false, &page).on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                this.pick_from_file_menu(act, window, cx);
            },
        ))
    });
    let rows: Vec<_> = rows.collect();
    let panel = menu::surface("file-menu", open.title.clone(), WIDTH, &page, step, cx)
        .debug_selector(|| "file-menu".to_owned())
        // The keys of the page under the preview stay quiet, as in the preview itself.
        .when(this.files.viewer.is_some(), |panel| panel.key_context(KEYS))
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            this.close_file_popup(window, cx);
        }))
        .child(menu::title(open.title.clone(), &page).truncate())
        .children(rows);
    let popup = spots::popup(open.at, WIDTH, panel, window);
    Some(deferred(popup).with_priority(1).into_any_element())
}

fn dialog_layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(theme::palette(cx).mode);
    let dialog = this.files.dialog.as_ref()?;
    let of = match &dialog.what {
        What::Name { .. } => return name_dialog(this, &page, window, cx),
        What::About(id) => return about_dialog(this, *id, &page, window, cx),
        What::Same(clashes) => {
            return same_dialog(this, (clashes, &dialog.ends), &page, window, cx);
        }
        What::Trash(of, _) => *of,
    };
    trash_dialog(this, of, &page, window, cx)
}

/// The title of a dialog, a line under it, and Close.
fn head(
    title: &'static str,
    line: SharedString,
    ends: &Ends,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(17.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().text_size(px(12.5)).text_color(page.mu).child(line));
    div()
        .flex()
        .items_start()
        .pt(px(16.))
        .pl(px(20.))
        .pr(px(12.))
        .child(words)
        .child(
            kit::button("file-dialog-close", "Close", page, kit::close, cx)
                .track_focus(&ends.first)
                .size(px(32.))
                .px_0()
                .border_color(transparent_black())
                .bg(transparent_black())
                .child(ui::icon(Icon::Cancel, 15., page.mu)),
        )
}

fn name_dialog(
    this: &Workspace,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let dialog = this.files.dialog.as_ref()?;
    let What::Name {
        of, input, refused, ..
    } = &dialog.what
    else {
        return None;
    };
    let [title, label, hint] = of.words();
    let line = match of {
        Named::File(item) => item.name.clone(),
        Named::Folder(_, name) => name.clone(),
        Named::New(project, parent) => {
            let model = this.engine.model();
            let within = match parent {
                Some(id) => model.folder(*id).map(|folder| folder.name.clone()),
                None => model.project(*project).map(|row| row.name.clone()),
            };
            format!("In {}", within.unwrap_or_default()).into()
        }
    };
    let typed = input.read(cx).value();
    let wrong = refused.as_ref().filter(|(refused, _)| *refused == typed);
    let edge = if wrong.is_some() {
        page.bad_fg
    } else if input.focus_handle(cx).is_focused(window) {
        tokens::FOCUS_RING
    } else {
        page.b2
    };
    let field = kit::field_box(page)
        .debug_selector(|| "file-name".to_owned())
        .border_color(edge)
        .child(
            div().flex_1().min_w_0().child(
                Input::new(input)
                    .aria_label(label)
                    .appearance(false)
                    .px_0()
                    .py_0()
                    .text_size(px(13.5)),
            ),
        );
    let (hint, role, ink) = match wrong {
        Some((_, why)) => (why.clone(), Role::Alert, page.bad_fg),
        None => (hint.into(), Role::Label, page.mu),
    };
    let hint = div()
        .id("file-name-hint")
        .role(role)
        .aria_label(hint.clone())
        .text_size(px(12.5))
        .text_color(ink)
        .child(hint);
    let verb = match of {
        Named::New(..) => "Make folder",
        Named::File(_) | Named::Folder(..) => "Rename",
    };
    let foot = div()
        .flex()
        .justify_end()
        .gap(px(10.))
        .py(px(12.))
        .px(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .child(kit::button("file-name-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary("file-name-save", verb, page, Workspace::save_name, cx)
                .track_focus(&dialog.ends.last)
                .child(verb),
        );
    let body = div()
        .flex()
        .flex_col()
        .child(head(title, line, &dialog.ends, page, cx))
        .child(
            div()
                .px(px(20.))
                .pt(px(14.))
                .pb(px(18.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field)
                .child(hint),
        )
        .child(foot);
    let frame = kit::Dialog {
        id: "file-name-dialog",
        label: title.into(),
        width: 440.,
        top: 0.2,
        stays: false,
    };
    Some(frame.show(&dialog.ends, body, page, window, cx))
}

/// What is known of a folder: where it lies, what is in it, and when it was made.
/// The name of a folder, where it lies, what is in it and when it was made.
pub(in crate::views) fn folder_facts(
    this: &Workspace,
    id: FolderId,
) -> Option<(SharedString, [(&'static str, String); 4])> {
    let model = this.engine.model();
    let row = model.folder(id)?;
    let folders = model.folders(row.project);
    let inside =
        |folder: Option<FolderId>| folder.is_some_and(|folder| folders.path(folder).contains(&id));
    let documents = model.documents(row.project).into_iter();
    let files: Vec<_> = documents.filter(|file| inside(file.folder)).collect();
    let within = folders
        .iter()
        .filter(|folder| !folder.archived && inside(folder.parent));
    let bytes: u64 = files.iter().map(|file| file.size).sum();
    let project = model.project(row.project).map(|row| row.name.clone());
    let mut path = vec![project.unwrap_or_default()];
    path.extend(row.parent.into_iter().flat_map(|parent| {
        let path = folders.path(parent).into_iter();
        path.filter_map(|id| folders.get(id).map(|folder| folder.name.to_owned()))
    }));
    let made = Day::from_ms(id.made_ms().unwrap_or_default());
    let lines = [
        ("In", path.join(" / ")),
        ("Files", format!("{}, {}", files.len(), size_text(bytes))),
        ("Folders", within.count().to_string()),
        ("Made", date_text(made, today())),
    ];
    Some((SharedString::from(row.name.clone()), lines))
}

fn about_dialog(
    this: &Workspace,
    id: FolderId,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let dialog = this.files.dialog.as_ref()?;
    let (name, lines) = folder_facts(this, id)?;
    let lines = lines.map(|(label, value)| {
        div()
            .id(label)
            .role(Role::Label)
            .aria_label(format!("{label}: {value}"))
            .flex()
            .gap(px(12.))
            .text_size(px(13.))
            .line_height(px(20.))
            .child(
                div()
                    .w(px(70.))
                    .flex_none()
                    .text_color(page.mu)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().text_color(page.tx).child(value))
    });
    let body = div()
        .flex()
        .flex_col()
        .child(head("Folder", name.clone(), &dialog.ends, page, cx))
        .child(
            div()
                .px(px(20.))
                .pt(px(14.))
                .pb(px(20.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(lines),
        );
    let frame = kit::Dialog {
        id: "folder-about",
        label: format!("Folder {name}").into(),
        width: 400.,
        top: 0.2,
        stays: false,
    };
    Some(frame.show(&dialog.ends, body, page, window, cx))
}

fn trash_dialog(
    this: &mut Workspace,
    of: AttachTo,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let files = this.trashed_files(of);
    let erases = this.may_erase();
    let rows: Vec<_> = files
        .iter()
        .map(|item| trashed(this, item, erases, page, cx))
        .collect();
    let asking = this.confirming.is_some();
    let dialog = this.files.dialog.as_ref()?;
    let What::Trash(_, scroll) = &dialog.what else {
        return None;
    };
    let list = if rows.is_empty() {
        let line = "Files deleted here can be brought back from it.";
        kit::nothing("The trash is empty", line, page).into_any_element()
    } else {
        let label = format!("Deleted files, {}", rows.len());
        Scroller::new("trashed-files", Role::List, label, page.menu)
            .track(scroll)
            .px(px(12.))
            .py(px(8.))
            .children(rows)
            .into_any_element()
    };
    let line = "They are erased for good once this workspace's time for the trash is over.";
    let foot = div()
        .flex()
        .justify_end()
        .py(px(12.))
        .px(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .child(
            kit::button("file-trash-done", "Done", page, kit::close, cx)
                .track_focus(&dialog.ends.last)
                .child("Done"),
        );
    let body = div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(head("Deleted files", line.into(), &dialog.ends, page, cx))
        .child(list)
        .child(foot);
    let frame = kit::Dialog {
        id: "file-trash-dialog",
        label: "Deleted files".into(),
        width: 560.,
        top: 0.12,
        // A press on the question over it is not a press beside it.
        stays: asking,
    };
    Some(frame.show(&dialog.ends, body, page, window, cx))
}

fn trashed(
    this: &mut Workspace,
    item: &Item,
    erases: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let art = tile(this, item, (34., 8.), page, cx);
    let may = this.may_change_file(item);
    let selector = format!("trashed-{}", item.name);
    let by = item.by.and_then(|by| {
        let model = this.engine.model();
        model.member(by).map(|member| member.name.clone())
    });
    let line = match by {
        Some(name) => format!("{}, added by {name}", size_text(item.size)),
        None => size_text(item.size),
    };
    let restore = may.then(|| {
        let (id, name) = (item.id, item.name.clone());
        let back = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.restore_file(id, &name, cx);
        };
        let id = format!("restore-{}", item.id);
        kit::button(id, format!("Restore {}", item.name), page, back, cx)
            .h(px(30.))
            .child("Restore")
    });
    let erase = erases.then(|| {
        let gone = item.clone();
        let ask = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            Workspace::ask_erase(&gone, window, cx);
        };
        let id = format!("erase-{}", item.id);
        kit::button(id, format!("Erase {} for good", item.name), page, ask, cx)
            .h(px(30.))
            .text_color(page.bad_fg)
            .child("Erase")
    });
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(item.name.clone()),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(page.mu)
                .truncate()
                .child(line.clone()),
        );
    div()
        .id(SharedString::from(format!("trashed-{}", item.id)))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(format!("{}, {line}", item.name))
        .min_h(px(50.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(art)
        .child(words)
        .children(restore)
        .children(erase)
        .into_any_element()
}
