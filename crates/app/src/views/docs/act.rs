//! What one can do with the folders and documents of the page: pick, move, delete, bring back,
//! download and drag them.
use std::path::PathBuf;

use client::{FileError, Model, saved_name};
use domain::{AttachmentId, FolderId, ProjectId, disk_name, free_file_name};
use gpui_kit::{
    ClickEvent, ClipboardItem, Div, ExternalPaths, FontWeight, PathPromptOptions, SharedString,
    Stateful, Window, div, prelude::*,
};
use protocol::Op;

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        files::Item,
        panel::Aim,
        picker::{Picker, Value},
        planning::plain,
    },
    Place, Thing, name,
};
use crate::{
    icons::Icon,
    links,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// What is dragged over the page: the picked things, or the one under the pointer.
#[derive(Clone)]
pub(super) struct Held {
    pub(super) things: Vec<Thing>,
    pub(super) name: SharedString,
}

impl Render for Held {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let name = match self.things.len() {
            1 => self.name.clone(),
            count => format!("{count} items").into(),
        };
        div()
            .max_w(px(260.))
            .px(px(12.))
            .py(px(7.))
            .rounded(px(10.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
            .shadow(ui::lifted(&p))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.tx)
            .child(div().truncate().child(name))
    }
}

/// Files and folders from Explorer light `part` up and upload into `into`.
pub(super) fn takes_files(
    part: Stateful<Div>,
    into: Option<FolderId>,
    may: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    if !may {
        return part;
    }
    let lit = page.drop_bg;
    part.drag_over::<ExternalPaths>(move |part, _, _, _| part.bg(lit))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
            this.bring(into, paths.paths().to_vec(), window, cx);
        }))
}

/// As [`takes_files`], and things of the page dropped on it move there.
pub(super) fn takes_drops(
    part: Stateful<Div>,
    into: Option<FolderId>,
    may: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let lit = page.drop_bg;
    takes_files(part, into, may, page, cx).when(may, |part| {
        part.drag_over::<Held>(move |part, held, _, _| {
            let itself = into.is_some_and(|into| held.things.contains(&Thing::Folder(into)));
            if itself { part } else { part.bg(lit) }
        })
        .on_drop(cx.listener(move |this, held: &Held, _, cx| {
            this.move_docs(&held.things, into, cx);
        }))
    })
}

/// The project a folder or document is of.
fn project_of(model: &Model, thing: Thing) -> Option<ProjectId> {
    match thing {
        Thing::Folder(id) => model.folder(id).map(|folder| folder.project),
        Thing::File(id) => model.attachment(id).map(|file| file.project),
    }
}

/// What `things` are called together: the name of one, or how many.
fn called(model: &Model, things: &[Thing]) -> String {
    match things {
        [Thing::Folder(id)] => model.folder(*id).map(|folder| folder.name.clone()),
        [Thing::File(id)] => model.attachment(*id).map(|file| file.name.clone()),
        _ => None,
    }
    .unwrap_or_else(|| format!("{} items", things.len()))
}

/// A write that puts `thing` in the trash, or takes it out.
const fn archive(thing: Thing, archived: bool) -> Op {
    match thing {
        Thing::Folder(id) => Op::ArchiveFolder { id, archived },
        Thing::File(id) => Op::ArchiveAttachment { id, archived },
    }
}

impl Workspace {
    pub(in crate::views) fn in_docs_trash(&self) -> bool {
        let screen = self.docs.as_ref();
        screen.is_some_and(|screen| screen.place == Place::Trash)
    }

    /// The picked things, when `thing` is one of them; else that one alone.
    pub(in crate::views) fn docs_with(&self, thing: Thing) -> Vec<Thing> {
        let picked = self.docs.as_ref().map(|screen| &screen.walk.picked);
        match picked {
            Some(picked) if picked.contains(&thing) => picked.clone(),
            _ => vec![thing],
        }
    }

    pub(super) fn toggle_doc(&mut self, thing: Thing, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.docs else { return };
        screen.from = Some(thing);
        let picked = &mut screen.walk.picked;
        match picked.iter().position(|other| *other == thing) {
            Some(at) => {
                picked.remove(at);
            }
            None => picked.push(thing),
        }
        cx.notify();
    }

    /// As in Explorer a press picks a row and a second one opens it, as Enter does. Ctrl adds it to
    /// what is picked, and Shift all up to it.
    pub(super) fn press_doc(
        &mut self,
        thing: Thing,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.modifiers();
        if modifiers.shift {
            return self.pick_docs_to(thing, cx);
        }
        if modifiers.secondary(cx) {
            return self.toggle_doc(thing, cx);
        }
        if event.is_keyboard() || event.click_count() == 2 {
            return self.open_doc(thing, window, cx);
        }
        if let Some(screen) = &mut self.docs {
            screen.walk.picked = vec![thing];
            screen.from = Some(thing);
            cx.notify();
        }
    }

    /// Opens a folder, or a file in its preview. Nothing in the trash opens.
    pub(super) fn open_doc(&mut self, thing: Thing, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_docs_trash() {
            return self.toggle_doc(thing, cx);
        }
        match thing {
            Thing::Folder(id) => self.show_docs_at(Place::In(Some(id)), window, cx),
            Thing::File(id) => {
                let item = self.engine.model().attachment(id).map(Item::stored);
                if let Some(item) = item {
                    self.preview(&item, window, cx);
                }
            }
        }
    }

    pub(super) fn pick_docs_to(&mut self, thing: Thing, cx: &mut Context<Self>) {
        let Some(project) = self.selected else { return };
        let order = self.docs_order(project);
        let Some(screen) = &mut self.docs else { return };
        let at = |thing| order.iter().position(|other| *other == thing);
        let from = screen.from.and_then(at);
        let Some(to) = at(thing) else { return };
        let from = from.unwrap_or(to);
        screen.from = Some(order[from]);
        screen.walk.picked = order[from.min(to)..=from.max(to)].to_vec();
        cx.notify();
    }

    /// Ctrl+X: what is picked goes to the folder Ctrl+V is pressed in.
    pub(super) fn cut_docs(&mut self, cx: &mut Context<Self>) {
        let may = self.selected.is_some_and(|id| self.may_edit_docs(id));
        if !may || self.in_docs_trash() {
            return;
        }
        let names = {
            let Some(screen) = &self.docs else { return };
            let model = self.engine.model();
            let names = screen.walk.picked.iter();
            let names = names.map(|thing| called(&model, std::slice::from_ref(thing)));
            names.collect::<Vec<_>>().join("\n")
        };
        let Some(screen) = &mut self.docs else { return };
        if screen.walk.picked.is_empty() {
            return;
        }
        screen.cut = Some((names.clone(), screen.walk.picked.clone()));
        // Whatever is copied later, here or elsewhere, is pasted instead.
        cx.write_to_clipboard(ClipboardItem::new_string(names));
        cx.notify();
    }

    /// Whether there is a folder to paste into and something was cut for it.
    pub(super) fn may_paste_docs(&self) -> bool {
        let screen = self.docs.as_ref();
        screen.is_some_and(|screen| screen.cut.is_some() && matches!(screen.place, Place::In(_)))
    }

    /// Ctrl+V: true when what was cut is still what the clipboard holds; it moves here.
    pub(super) fn paste_cut_docs(
        &mut self,
        item: Option<&ClipboardItem>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.may_paste_docs() {
            return false;
        }
        let cut = self.docs.as_mut().and_then(|screen| screen.cut.take());
        let Some((names, things)) = cut else {
            return false;
        };
        cx.notify();
        if item.and_then(ClipboardItem::text).as_ref() != Some(&names) {
            return false;
        }
        self.move_docs(&things, self.docs_folder(), cx);
        true
    }

    /// True if a name was typed or things were picked. They are not now, and the keyboard is back
    /// on the page.
    pub(in crate::views) fn clear_doc_picks(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.leave_doc_name(window, cx) {
            return true;
        }
        let Some(screen) = &mut self.docs else {
            return false;
        };
        let cut = screen.cut.take().is_some();
        if std::mem::take(&mut screen.walk.picked).is_empty() && !cut {
            return false;
        }
        screen.focus.focus(window, cx);
        cx.notify();
        true
    }

    fn forget_doc_picks(&mut self) {
        if let Some(screen) = &mut self.docs {
            screen.walk.picked.clear();
        }
    }

    /// F2: a new name for a folder or a file.
    pub(super) fn ask_doc_name(
        &mut self,
        thing: Thing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_docs_trash() || self.name_doc(thing, window, cx) {
            return;
        }
        if let Some(on) = name::on(self, thing) {
            self.ask_name(&on, window, cx);
        }
    }

    /// Moves `things` into a folder, or to the top.
    pub(in crate::views) fn move_docs(
        &mut self,
        things: &[Thing],
        into: Option<FolderId>,
        cx: &mut Context<Self>,
    ) {
        let (ops, name) = {
            let model = self.engine.model();
            let to_move = |thing: &Thing| match *thing {
                Thing::Folder(id) => {
                    let folder = model.folder(id)?;
                    // Not into itself, nor into a folder in it.
                    let path = into.map(|into| model.folders(folder.project).path(into));
                    let within = path.is_some_and(|path| path.contains(&id));
                    let moves = !within && folder.parent != into;
                    moves.then_some(Op::MoveFolder { id, parent: into })
                }
                Thing::File(id) => {
                    let file = model.attachment(id)?;
                    (file.folder != into).then_some(Op::MoveAttachment { id, folder: into })
                }
            };
            let ops: Vec<_> = things.iter().filter_map(to_move).collect();
            let project = things.first().and_then(|thing| project_of(&model, *thing));
            let name = match into {
                Some(id) => model.folder(id).map(|folder| folder.name.clone()),
                None => project
                    .and_then(|id| model.project(id))
                    .map(|row| row.name.clone()),
            };
            (ops, name.unwrap_or_default())
        };
        if ops.is_empty() {
            return;
        }
        if let Some(step) = self.edit(ops, cx) {
            self.forget_doc_picks();
            self.show_undo(format!("Moved to {name}."), step, cx);
        }
    }

    /// Asks which folder `things` go to; those they cannot go to are left out.
    pub(in crate::views) fn open_move(
        &mut self,
        things: Vec<Thing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choices = {
            let model = self.engine.model();
            let Some(project) = things.first().and_then(|thing| project_of(&model, *thing)) else {
                return;
            };
            let folders = model.folders(project);
            let top = model.project(project).map(|row| row.name.clone());
            let takes = |into: Option<FolderId>| {
                folders.is_there(into).is_ok()
                    && things.iter().all(|thing| match *thing {
                        Thing::Folder(id) => folders.may_put(Some(id), into).is_ok(),
                        Thing::File(_) => true,
                    })
            };
            // Where all of them are already.
            let mut homes = things.iter().map(|thing| match *thing {
                Thing::Folder(id) => model.folder(id).and_then(|folder| folder.parent),
                Thing::File(id) => model.attachment(id).and_then(|file| file.folder),
            });
            let first = homes.next();
            let home = first.filter(|first| homes.all(|home| home == *first));
            let mut places: Vec<(String, Option<FolderId>)> = folders
                .iter()
                .map(|folder| {
                    let path = folders.path(folder.id);
                    let names = path.iter().filter_map(|id| folders.get(*id));
                    let names: Vec<_> = names.map(|folder| folder.name).collect();
                    (names.join(" / "), Some(folder.id))
                })
                .collect();
            places.sort_by_cached_key(|(path, _)| path.to_lowercase());
            places.insert(0, (format!("{} (top)", top.unwrap_or_default()), None));
            let places = places.into_iter();
            places
                .filter(|(_, into)| home != Some(*into) && takes(*into))
                .map(|(path, into)| plain(path, Value::Folder(into)))
                .collect::<Vec<_>>()
        };
        if choices.is_empty() {
            return self.show_toast("There is no other folder yet. Make one first.", cx);
        }
        self.show_picker(Aim::Move(things), window, cx, |window, cx| {
            Picker::new("Move to", choices, None, window, cx)
        });
    }

    /// Moves `things` to the trash after a question; the toast takes it back.
    pub(in crate::views) fn trash_docs(
        &mut self,
        things: Vec<Thing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_docs_trash() {
            return self.erase_docs(things, window, cx);
        }
        let (called, may) = {
            let model = self.engine.model();
            let project = things.first().and_then(|thing| project_of(&model, *thing));
            let called = called(&model, &things);
            drop(model);
            (
                called,
                project.is_some_and(|project| self.may_edit_docs(project)),
            )
        };
        if !may {
            return self.show_toast("You can read these documents but not delete them.", cx);
        }
        let folders = things.iter().any(|thing| matches!(thing, Thing::Folder(_)));
        let question = Question {
            title: match things.as_slice() {
                [Thing::Folder(_)] => format!("Delete the folder \u{201c}{called}\u{201d}?"),
                [_] => format!("Delete the file \u{201c}{called}\u{201d}?"),
                _ => format!("Delete {called}?"),
            },
            text: if folders {
                "Everything in it goes to the trash too, for everyone. You can restore it from there."
            } else {
                "It goes to the trash for everyone. You can restore it from there."
            }
            .to_owned(),
            verb: "Delete",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let ops = things.iter().map(|thing| archive(*thing, true)).collect();
            if let Some(step) = this.edit(ops, cx) {
                this.forget_doc_picks();
                this.show_undo(format!("Moved {called} to the trash."), step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    pub(in crate::views) fn restore_docs(&mut self, things: &[Thing], cx: &mut Context<Self>) {
        let called = called(&self.engine.model(), things);
        let ops = things.iter().map(|thing| archive(*thing, false)).collect();
        if let Some(step) = self.edit(ops, cx) {
            self.forget_doc_picks();
            self.show_undo(format!("Restored {called}."), step, cx);
        }
    }

    pub(in crate::views) fn erase_docs(
        &mut self,
        things: Vec<Thing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_erase() {
            return self.show_toast("Only owners and admins erase files for good.", cx);
        }
        let called = called(&self.engine.model(), &things);
        let question = Question {
            title: format!("Erase {called} for good?"),
            text: "It leaves the server at once, with everything in it, and nobody can bring it \
                   back."
                .to_owned(),
            verb: "Erase",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let ops = things.iter().map(|thing| match *thing {
                Thing::Folder(id) => Op::EraseFolder { id },
                Thing::File(id) => Op::EraseAttachment { id },
            });
            if this.send(ops.collect(), cx) {
                this.forget_doc_picks();
                this.show_toast(format!("Erased {called}."), cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    pub(in crate::views) fn copy_folder_link(&mut self, id: FolderId, cx: &mut Context<Self>) {
        let name = called(&self.engine.model(), &[Thing::Folder(id)]);
        let link = links::folder(self.engine.workspace(), id);
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.show_toast(format!("Link to {name} copied"), cx);
    }

    /// Opens what a link to a folder names, once it is known; false until then.
    pub(in crate::views) fn follow_folder_link(
        &mut self,
        id: FolderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let project = {
            let model = self.engine.model();
            let project = model.folder(id).map(|folder| folder.project);
            project.filter(|project| model.folders(*project).is_there(Some(id)).is_ok())
        };
        let Some(project) = project else {
            return false;
        };
        self.close_inbox(window, cx);
        self.select_project(project, window, cx);
        self.open_docs(window, cx);
        self.show_docs_at(Place::In(Some(id)), window, cx);
        true
    }

    /// The files among `things` and in their folders, each with the folders to make for it.
    fn docs_to_save(&self, things: &[Thing]) -> Vec<(PathBuf, String, AttachmentId)> {
        let model = self.engine.model();
        let project = things.first().and_then(|thing| project_of(&model, *thing));
        let Some(project) = project else {
            return Vec::new();
        };
        let folders = model.folders(project);
        let files = model.documents(project).into_iter().filter_map(|file| {
            let path = file.folder.map_or_default(|id| folders.path(id));
            let from = if things.contains(&Thing::File(file.id)) {
                path.len()
            } else {
                let held = |id: &FolderId| things.contains(&Thing::Folder(*id));
                path.iter().position(held)?
            };
            let names = path[from..].iter().filter_map(|id| folders.get(*id));
            let into = names.map(|folder| disk_name(folder.name)).collect();
            Some((into, saved_name(&file.name), file.id))
        });
        files.collect()
    }

    /// Asks for a folder on this computer, then writes the files there in their folders. Nothing
    /// that is there already is written over.
    pub(in crate::views) fn download_docs(&mut self, things: &[Thing], cx: &mut Context<Self>) {
        if let [Thing::File(id)] = things {
            let item = self.engine.model().attachment(*id).map(Item::stored);
            if let Some(item) = item {
                Self::download(&item, cx);
            }
            return;
        }
        let files = self.docs_to_save(things);
        if files.is_empty() {
            return self.show_toast("There are no files in it.", cx);
        }
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Download here".into()),
        });
        let count = match files.len() {
            1 => "1 file".to_owned(),
            count => format!("{count} files"),
        };
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            let Some(to) = paths.into_iter().next() else {
                return;
            };
            let started = format!("Downloading {count}…");
            let _ = this.update(cx, |this, cx| this.show_toast(started, cx));
            let mut wrong: Option<FileError> = None;
            let mut missed = 0_usize;
            for (into, name, id) in files {
                let folder = to.join(into);
                let made = cx.background_executor().spawn(async move {
                    std::fs::create_dir_all(&folder)?;
                    let name = free_file_name(&name, |name| folder.join(name).exists());
                    Ok::<_, std::io::Error>(folder.join(name))
                });
                let saved = match made.await {
                    Ok(path) => {
                        let job = this.update(cx, |this, _| this.engine.save_file(id, path));
                        let Ok(job) = job else { return };
                        let Some(saved) = job.await else { return };
                        saved
                    }
                    Err(error) => Err(error.into()),
                };
                if let Err(error) = saved {
                    missed += 1;
                    wrong.get_or_insert(error);
                }
            }
            let text = match wrong {
                None => format!("Downloaded {count} to {}", to.display()),
                Some(error) => format!("Could not download {missed} of {count}: {error}."),
            };
            let _ = this.update(cx, |this, cx| this.show_toast(text, cx));
        })
        .detach();
    }
}
