//! Files on tasks, in projects and in chat: their pictures, sending more of them, and all one can
//! do with a file. The cards are in `card`, the preview screen in `viewer`.
use std::{collections::HashMap, io::Cursor, path::PathBuf, sync::Arc};

use client::{FileError, FilePart, FileSource, NewFile, TEXT_SHOWN_BYTES, saved_name};
use domain::{
    Action, AttachmentId, CopySize, FileKind, FolderId, IssueId, MessageId, ProjectId, Target,
    UserId, can_change_file, can_purge, file_text, opens_outside,
};
use gpui_kit::{
    App, Bounds, ClipboardEntry, ClipboardItem, ExternalPaths, FocusHandle, Image, ImageFormat,
    MouseButton, MouseMoveEvent, PathPromptOptions, Pixels, PlatformInput, Point, SharedString,
    Task, Window, prelude::*, size,
};
use image::codecs::webp::WebPDecoder;
use protocol::{
    AttachTo, AttachmentRow, FileCopy, FileDetails, FileEntry, MessageFile, Op, VoiceNote,
};
use uuid::Uuid;

use super::{
    Workspace,
    chat::Chat,
    confirm::{self, Question},
    docs::{Place, Thing},
};
use crate::{icons::Icon, links, paths, scale::px, spots};

mod card;
mod found;
mod popup;
mod text;
mod viewer;

pub(super) use card::{
    arriving, art_or_tile, cover, file_keys, keys_on, more, more_on, row, section, sending,
    takes_files, tile,
};
pub(super) use found::{line, place};
pub(super) use popup::{folder_facts, layers};
pub(super) use viewer::{CONTEXT, From, Viewer, layer};

/// Where the keys of a file work: on it, and in its preview.
pub(super) const ON_FILE: &str = "File || FilePreview";

/// How many pictures of `size` stay ready to draw; the rest come back from the disk.
const fn art_kept(size: CopySize) -> usize {
    match size {
        CopySize::Small => 240,
        CopySize::Screen | CopySize::Large => 24,
    }
}

pub(super) const NO_FOLDERS: &str = "Drop files, not folders.";

/// Where a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Home {
    Task(IssueId),
    Project(ProjectId),
    /// On a message; it goes with that.
    Chat(MessageId),
}

/// A file as the cards and the preview show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Item {
    pub(super) id: AttachmentId,
    pub(super) name: SharedString,
    pub(super) size: u64,
    pub(super) kind: FileKind,
    pub(super) mime: String,
    pub(super) home: Home,
    pub(super) by: Option<UserId>,
    pub(super) at_ms: Option<i64>,
    /// What is shown of a spoken message.
    pub(super) voice: Option<VoiceNote>,
}

impl Item {
    pub(super) fn stored(row: &AttachmentRow) -> Self {
        Self {
            id: row.id,
            name: row.name.clone().into(),
            size: row.size,
            kind: FileKind::of_type(&row.mime),
            mime: row.mime.clone(),
            home: row.issue.map_or(Home::Project(row.project), Home::Task),
            by: Some(row.uploader),
            at_ms: Some(row.created_ms),
            voice: None,
        }
    }

    pub(super) fn said(file: &MessageFile, on: MessageId, by: UserId, at_ms: Option<i64>) -> Self {
        Self {
            id: file.id,
            name: file.name.clone().into(),
            size: file.size,
            kind: FileKind::of_type(&file.mime),
            mime: file.mime.clone(),
            home: Home::Chat(on),
            by: Some(by),
            at_ms,
            voice: file.voice.clone(),
        }
    }

    /// From one of the server's lists; `None` for a file nobody sent yet.
    pub(super) fn listed(file: &FileEntry) -> Option<Self> {
        let home = match (file.issue, file.project, file.message) {
            (Some(issue), ..) => Home::Task(issue),
            (None, Some(project), _) => Home::Project(project),
            (None, None, Some(message)) => Home::Chat(message),
            (None, None, None) => return None,
        };
        Some(Self {
            id: file.id,
            name: file.name.clone().into(),
            size: file.size,
            kind: file.kind,
            mime: file.mime.clone(),
            home,
            by: Some(file.uploader),
            at_ms: Some(file.created_ms),
            voice: None,
        })
    }

    /// Whether a picture of it can be shown.
    pub(super) fn has_art(&self) -> bool {
        domain::has_copies(self.kind, &self.mime)
    }
}

/// A picture of a file, or why there is none.
pub(super) enum Art {
    Coming(#[expect(dead_code, reason = "dropping it stops the fetching")] Task<()>),
    Here(Arc<Image>),
    None(Missing),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Missing {
    /// This kind of file has none, or the server could not make one.
    Never,
    /// Trying again may help.
    Now(SharedString),
}

/// What a menu, or a key pressed on it, is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum On {
    File(Item),
    Folder(FolderId),
    /// What is picked on the Documents page.
    Many(Vec<Thing>),
}

/// A file on its way to a task or a project.
pub(super) struct Sending {
    file: NewFile,
    to: AttachTo,
    /// The document that goes to the trash once this one is there.
    replaces: Option<AttachmentId>,
    size: Option<u64>,
    sent: u64,
    state: Way,
    run: Option<Task<()>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Way {
    Going,
    /// It is there; its card comes with the next sync.
    There,
    Failed(SharedString),
}

impl Sending {
    /// How much of it is there, from 0 to 100.
    fn percent(&self) -> u64 {
        percent(self.sent, self.size)
    }
}

/// What is done of `size`, from 0 to 100. The last part waits for the server's answer.
pub(super) fn percent(sent: u64, size: Option<u64>) -> u64 {
    size.filter(|&size| size > 0)
        .map_or(0, |size| (sent.min(size) * 100 / size).min(99))
}

/// What one can do with a file besides looking at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Open,
    Download,
    OpenOutside,
    CopyPicture,
    CopyText,
    CopyLink,
    Rename,
    Move,
    Details,
    Delete,
    Restore,
    Erase,
}

#[derive(Default)]
pub(super) struct Files {
    art: HashMap<(AttachmentId, CopySize), (u64, Art)>,
    /// Counts draws, to know which pictures were not shown for longest.
    drawn: u64,
    about: HashMap<AttachmentId, About>,
    sending: Vec<Sending>,
    /// Rows instead of cards on a task.
    rows: bool,
    /// The Tab stops of cards and their buttons.
    focus: HashMap<Uuid, FocusHandle>,
    views: Option<[FocusHandle; 2]>,
    menu: Option<popup::OpenMenu>,
    dialog: Option<popup::Dialog>,
    pub(super) viewer: Option<Viewer>,
    /// What was shown when it was last drawn.
    over: Option<viewer::Over>,
}

enum About {
    Coming(#[expect(dead_code, reason = "dropping it stops the fetching")] Task<()>),
    Here(FileDetails),
    /// Why nothing is known.
    None(SharedString),
}

impl Files {
    /// What has the keyboard while something of a file lies over the page.
    pub(super) fn over_page(&self) -> Option<&FocusHandle> {
        let dialog = self.dialog.as_ref().map(popup::Dialog::focus);
        dialog.or_else(|| self.viewer.as_ref().map(Viewer::focus))
    }

    pub(super) fn focus(&mut self, id: Uuid, cx: &mut App) -> FocusHandle {
        let handle = self.focus.entry(id);
        handle
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    /// Why nothing is known about it, once it was asked for in vain.
    fn unknown(&self, id: AttachmentId) -> Option<SharedString> {
        match self.about.get(&id) {
            Some(About::None(why)) => Some(why.clone()),
            _ => None,
        }
    }

    fn about(&self, id: AttachmentId) -> Option<&FileDetails> {
        match self.about.get(&id) {
            Some(About::Here(details)) => Some(details),
            _ => None,
        }
    }
}

/// The format the server's answer is drawn in; nothing that could run or load anything.
pub(super) fn format_of(mime: &str) -> Option<ImageFormat> {
    Some(match mime {
        "image/webp" => ImageFormat::Webp,
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/bmp" => ImageFormat::Bmp,
        "image/tiff" => ImageFormat::Tiff,
        _ => return None,
    })
}

/// The most memory the first picture of a file that moves is unpacked into.
const FIRST_MAX: u64 = 256 * 1024 * 1024;

/// The picture in the server's answer. Of one that moves only the first: it can hold thousands,
/// and GPUI would keep them all unpacked.
fn still(mime: &str, bytes: Vec<u8>) -> Option<Image> {
    let format = format_of(mime)?;
    let moves = match format {
        ImageFormat::Gif => Some(image::ImageFormat::Gif),
        ImageFormat::Webp => WebPDecoder::new(Cursor::new(&bytes))
            .is_ok_and(|picture| picture.has_animation())
            .then_some(image::ImageFormat::WebP),
        _ => None,
    };
    let Some(moves) = moves else {
        return Some(Image::from_bytes(format, bytes));
    };
    let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), moves);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(FIRST_MAX);
    reader.limits(limits);
    let first = reader.decode().ok()?;
    let mut drawn = Cursor::new(Vec::new());
    first.write_to(&mut drawn, image::ImageFormat::Png).ok()?;
    Some(Image::from_bytes(ImageFormat::Png, drawn.into_inner()))
}

/// What came of asking for a picture.
fn art(got: Option<Result<client::Seen, FileError>>) -> Art {
    match got {
        Some(Ok(seen)) => match still(&seen.mime, seen.bytes) {
            Some(image) => Art::Here(Arc::new(image)),
            None => Art::None(Missing::Never),
        },
        Some(Err(FileError::NoPreview)) => Art::None(Missing::Never),
        Some(Err(error)) => Art::None(Missing::Now(why(&error))),
        None => Art::None(Missing::Now("Loomis was stopped.".into())),
    }
}

/// "Not on this device yet", or why it cannot be shown, as a sentence.
pub(super) fn why(error: &FileError) -> SharedString {
    match error {
        FileError::NotHere => "Not on this device yet".into(),
        other => sentence(&other.to_string()),
    }
}

/// `text` with a capital first and a stop at its end.
fn sentence(text: &str) -> SharedString {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str()).into()
}

/// The files on the clipboard: pictures, or files copied in Explorer. Programs put a picture
/// beside the text they copy; then the text is meant.
pub(super) fn on_clipboard(item: &ClipboardItem) -> Vec<(String, FileSource)> {
    let mut files = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(image) => {
                let ending = match image.format {
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Gif => "gif",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Bmp => "bmp",
                    _ => "png",
                };
                let bytes = FileSource::Memory(image.bytes.as_slice().into());
                files.push((format!("Screenshot.{ending}"), bytes));
            }
            ClipboardEntry::ExternalPaths(paths) => return on_disk(paths.paths()),
            ClipboardEntry::String(_) => return Vec::new(),
        }
    }
    files
}

/// The files at `paths`, folders left out.
pub(super) fn on_disk(paths: &[PathBuf]) -> Vec<(String, FileSource)> {
    let files = paths.iter().filter(|path| path.is_file());
    files
        .map(|path| {
            let name = path.file_name().map_or_else(
                || "file".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
            (name, FileSource::Disk(path.clone()))
        })
        .collect()
}

impl Art {
    /// The same picture can be in the log and in the preview: it stays decoded until both let go.
    fn claim(&self, cx: &mut App) {
        if let Self::Here(image) = self {
            image.claim_asset(cx);
        }
    }

    fn release(&self, cx: &mut App) {
        if let Self::Here(image) = self {
            Arc::clone(image).release_asset(cx);
        }
    }
}

impl Workspace {
    /// The window goes on without this workspace: its pictures leave the memory.
    pub(super) fn let_go_of_pictures(&mut self, cx: &mut App) {
        self.drop_viewer(cx);
        for (_, art) in self.files.art.values() {
            art.release(cx);
        }
    }

    /// What leaving this workspace does to files that are being sent; nothing without any.
    pub(super) fn files_on_the_way(&self) -> Option<String> {
        let going = self.files.sending.iter();
        let going = going.filter(|file| file.state == Way::Going).count();
        match going + self.chat.as_ref().map_or(0, Chat::files_on_the_way) {
            0 => None,
            1 => Some("1 file is still being sent. It stops when you leave.".to_owned()),
            n => Some(format!(
                "{n} files are still being sent. They stop when you leave."
            )),
        }
    }

    /// The small picture of `item`, asked for the first time it is drawn.
    pub(super) fn small_art(&mut self, item: &Item, cx: &mut Context<Self>) -> Option<&Art> {
        self.art(item, CopySize::Small, cx)
    }

    /// The pictures of `item` that are here for a message, the sharpest first.
    pub(super) fn message_art(&mut self, item: &Item, cx: &mut Context<Self>) -> Vec<Arc<Image>> {
        let sizes: &[CopySize] = match item.kind {
            FileKind::Picture => &[CopySize::Screen, CopySize::Small],
            _ => &[CopySize::Small],
        };
        let mut here = Vec::new();
        for &size in sizes {
            if let Some(Art::Here(image)) = self.art(item, size, cx) {
                here.push(Arc::clone(image));
            }
        }
        here
    }

    fn art(&mut self, item: &Item, size: CopySize, cx: &mut Context<Self>) -> Option<&Art> {
        if !item.has_art() {
            return None;
        }
        let key = (item.id, size);
        if !self.files.art.contains_key(&key) {
            let copy = FileCopy {
                size,
                square: false,
                page: None,
            };
            let job = self.engine.file(item.id, FilePart::Copy(copy));
            let coming = cx.spawn(async move |this, cx| {
                let got = job.await;
                let got = cx.background_executor().spawn(async move { art(got) });
                let got = got.await;
                // The window may be gone.
                let _ = this.update(cx, |this, cx| {
                    let drawn = this.files.drawn;
                    got.claim(cx);
                    this.files.art.insert(key, (drawn, got));
                    this.drop_old_art(size, cx);
                    cx.notify();
                });
            });
            let coming = (self.files.drawn, Art::Coming(coming));
            self.files.art.insert(key, coming);
        }
        let drawn = self.files.drawn;
        let (seen, art) = self.files.art.get_mut(&key)?;
        *seen = drawn;
        Some(art)
    }

    /// Lets go of the pictures of `size` that were not drawn for longest.
    fn drop_old_art(&mut self, size: CopySize, cx: &mut App) {
        let files = &mut self.files;
        let kept = art_kept(size);
        let of_size = files.art.iter().filter(|((_, of), _)| *of == size);
        let mut seen: Vec<u64> = of_size.map(|(_, (seen, _))| *seen).collect();
        if seen.len() <= kept {
            return;
        }
        seen.sort_unstable();
        // What was drawn last stays, however much it is.
        let oldest = seen[seen.len() - kept / 2].min(files.drawn.saturating_sub(1));
        files.art.retain(|(_, of), (seen, art)| {
            let stays = *of != size || *seen > oldest;
            if !stays {
                art.release(cx);
            }
            stays
        });
    }

    /// Asks again for everything of `id` that could not be had.
    pub(super) fn retry_art(&mut self, id: AttachmentId, cx: &mut Context<Self>) {
        let none = |art: &Art| matches!(art, Art::None(_));
        let art = &mut self.files.art;
        art.retain(|(of, _), (_, art)| *of != id || !none(art));
        if matches!(self.files.about.get(&id), Some(About::None(_))) {
            self.files.about.remove(&id);
        }
        cx.notify();
    }

    /// Back online: what was not on this device can be asked for now.
    pub(super) fn retry_missing_art(&mut self) {
        let now = |art: &Art| matches!(art, Art::None(Missing::Now(_)));
        self.files.art.retain(|_, (_, art)| !now(art));
        self.files
            .about
            .retain(|_, about| !matches!(about, About::None(_)));
        if let Some(viewer) = &mut self.files.viewer {
            viewer.retry();
        }
    }

    /// What the server knows about a file, asked for once.
    fn know_about(&mut self, id: AttachmentId, cx: &mut Context<Self>) {
        // A PDF's pages are counted a moment after it was sent.
        let waits = |details: &FileDetails| details.copies == protocol::FileState::Waiting;
        let again = self.files.about(id).is_some_and(waits)
            && self.files.viewer.as_ref().is_some_and(Viewer::asks_again);
        if self.files.about.contains_key(&id) && !again {
            return;
        }
        let job = self.engine.file_details(id);
        let coming = cx.spawn(async move |this, cx| {
            let got = job.await;
            let _ = this.update(cx, |this, cx| {
                let about = match got {
                    Some(Ok(details)) => About::Here(details),
                    Some(Err(error)) => About::None(why(&error)),
                    None => About::None("Loomis was stopped.".into()),
                };
                this.files.about.insert(id, about);
                cx.notify();
            });
        });
        self.files.about.insert(id, About::Coming(coming));
    }

    /// The live files of a task, oldest first.
    pub(super) fn task_files(&self, issue: IssueId) -> Vec<Item> {
        let model = self.engine.model();
        let files = model.attachments(issue).into_iter();
        files.map(Item::stored).collect()
    }

    /// Whether this person may rename, delete and restore `item`, as far as this device knows.
    pub(super) fn may_change_file(&self, item: &Item) -> bool {
        let model = self.engine.model();
        let (project, assignee) = match item.home {
            Home::Task(issue) => match model.issue(issue) {
                Some(issue) => (issue.project, issue.assignee),
                None => return false,
            },
            Home::Project(project) => (project, None),
            Home::Chat(_) => return false,
        };
        let row = model.project(project).filter(|row| !row.archived);
        let (Some(row), Some(actor)) = (row, model.actor(Some(project))) else {
            return false;
        };
        let target = Target {
            visibility: row.visibility,
            assignee,
        };
        let on_task = matches!(item.home, Home::Task(_));
        item.by
            .is_some_and(|by| can_change_file(&actor, on_task, by, &target))
    }

    /// Whether this person may erase what is in the trash at once.
    pub(super) fn may_erase(&self) -> bool {
        let actor = self.engine.model().actor(None);
        actor.is_some_and(|actor| can_purge(&actor))
    }

    /// What this person can do with `item`, in the menu's order.
    pub(super) fn file_acts(&self, item: &Item) -> Vec<Act> {
        let changes = self.may_change_file(item);
        let row = self
            .engine
            .model()
            .attachment(item.id)
            .map(|row| row.archived);
        if row == Some(true) {
            return self.trash_acts(changes);
        }
        let mut acts = vec![Act::Open, Act::Download];
        if opens_outside(&item.name, &[]) {
            acts.push(Act::OpenOutside);
        }
        if item.kind == FileKind::Picture && item.has_art() {
            acts.push(Act::CopyPicture);
        }
        if item.kind == FileKind::Text && item.size <= TEXT_SHOWN_BYTES {
            acts.push(Act::CopyText);
        }
        if !matches!(item.home, Home::Chat(_)) {
            acts.push(Act::CopyLink);
        }
        if changes {
            acts.push(Act::Rename);
        }
        if changes && matches!(item.home, Home::Project(_)) {
            acts.push(Act::Move);
        }
        acts.push(Act::Details);
        if changes {
            acts.push(Act::Delete);
        }
        acts
    }

    pub(super) fn act_on_file(
        &mut self,
        item: &Item,
        act: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            Act::Open => self.preview(item, window, cx),
            Act::Download => Self::download(item, cx),
            Act::OpenOutside => self.open_outside(item, cx),
            Act::CopyPicture | Act::CopyText => self.copy_file(item, act, cx),
            Act::CopyLink => {
                let link = links::file(self.engine.workspace(), item.id);
                cx.write_to_clipboard(ClipboardItem::new_string(link));
                self.show_toast(format!("Link to {} copied", item.name), cx);
            }
            Act::Rename => self.ask_name(&On::File(item.clone()), window, cx),
            Act::Move => self.open_move(vec![Thing::File(item.id)], window, cx),
            Act::Details => {
                self.preview(item, window, cx);
                if let Some(viewer) = &mut self.files.viewer {
                    viewer.show_details();
                }
            }
            Act::Delete => self.trash_file(item, window, cx),
            Act::Restore => self.restore_file(item.id, &item.name, cx),
            Act::Erase => Self::ask_erase(item, window, cx),
        }
    }

    /// What one can do with something in the trash.
    fn trash_acts(&self, changes: bool) -> Vec<Act> {
        let restore = changes.then_some(Act::Restore);
        let erase = self.may_erase().then_some(Act::Erase);
        restore.into_iter().chain(erase).collect()
    }

    /// What this person can do with a file, a folder or what is picked, in the menu's order.
    pub(super) fn acts_on(&self, on: &On) -> Vec<Act> {
        let id = match on {
            On::File(item) => return self.file_acts(item),
            On::Folder(id) => *id,
            On::Many(_) => {
                let changes = self.selected.is_some_and(|id| self.may_edit_docs(id));
                if self.in_docs_trash() {
                    return self.trash_acts(changes);
                }
                let changing = |act| changes.then_some(act);
                let acts = [
                    changing(Act::Move),
                    Some(Act::Download),
                    changing(Act::Delete),
                ];
                return acts.into_iter().flatten().collect();
            }
        };
        let folder = {
            let model = self.engine.model();
            model
                .folder(id)
                .map(|folder| (folder.project, folder.archived))
        };
        let Some((project, archived)) = folder else {
            return Vec::new();
        };
        let changes = self.may_edit_docs(project);
        if archived {
            return self.trash_acts(changes);
        }
        let mut acts = vec![Act::Open, Act::Download, Act::CopyLink];
        if changes {
            acts.extend([Act::Rename, Act::Move]);
        }
        acts.push(Act::Details);
        if changes {
            acts.push(Act::Delete);
        }
        acts
    }

    /// Does `act` to `on`, or to all that is picked when `on` is among it.
    pub(super) fn act_on(
        &mut self,
        on: &On,
        act: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = self.widened(on);
        let one = match &on {
            On::File(item) => Some(Thing::File(item.id)),
            On::Folder(id) => Some(Thing::Folder(*id)),
            On::Many(_) => None,
        };
        if act == Act::Rename && one.is_some_and(|thing| self.name_doc(thing, window, cx)) {
            return;
        }
        let things = match on {
            On::File(item) if act == Act::Delete && self.in_docs_trash() => {
                return Self::ask_erase(&item, window, cx);
            }
            On::File(item) => return self.act_on_file(&item, act, window, cx),
            On::Folder(id) => vec![Thing::Folder(id)],
            On::Many(things) => things,
        };
        match (act, things.as_slice()) {
            (Act::Open, [Thing::Folder(id)]) => {
                self.show_docs_at(Place::In(Some(*id)), window, cx);
            }
            (Act::CopyLink, [Thing::Folder(id)]) => self.copy_folder_link(*id, cx),
            (Act::Rename, [Thing::Folder(id)]) => self.ask_name(&On::Folder(*id), window, cx),
            (Act::Details, [Thing::Folder(id)]) => self.about_folder(*id, window, cx),
            (Act::Download, _) => self.download_docs(&things, cx),
            (Act::Move, _) => self.open_move(things, window, cx),
            (Act::Delete, _) => self.trash_docs(things, window, cx),
            (Act::Restore, _) => self.restore_docs(&things, cx),
            (Act::Erase, _) => self.erase_docs(things, window, cx),
            _ => {}
        }
    }

    /// All that is picked, when `on` is among it.
    pub(super) fn widened(&self, on: &On) -> On {
        let thing = match on {
            On::File(item) => Thing::File(item.id),
            On::Folder(id) => Thing::Folder(*id),
            On::Many(_) => return on.clone(),
        };
        let things = self.docs_with(thing);
        if things.len() > 1 {
            On::Many(things)
        } else {
            on.clone()
        }
    }

    /// Moves a file to the trash; the toast takes it back.
    pub(super) fn trash_file(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(item.home, Home::Chat(_)) {
            return self.show_toast("Delete the message to take this file away.", cx);
        }
        if !self.may_change_file(item) {
            return self.show_toast("You can look at this file but not delete it.", cx);
        }
        let question = Question {
            title: format!("Delete the file \u{201c}{}\u{201d}?", item.name),
            text: "It goes to the trash for everyone. You can restore it from there.".to_owned(),
            verb: "Delete file",
            icon: Icon::Trash,
        };
        let (id, name) = (item.id, item.name.clone());
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let op = Op::ArchiveAttachment { id, archived: true };
            // The preview goes on to the next one.
            let next = this.viewer_after(id);
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(format!("Moved {name} to the trash."), step, cx);
                this.leave_viewer_file(next, window, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    pub(super) fn restore_file(&mut self, id: AttachmentId, name: &str, cx: &mut Context<Self>) {
        let op = Op::ArchiveAttachment {
            id,
            archived: false,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Restored {name}."), step, cx);
        }
    }

    /// Asks where to, then writes the file as it was uploaded.
    pub(super) fn download(item: &Item, cx: &mut Context<Self>) {
        let (id, name) = (item.id, item.name.clone());
        let suggested = saved_name(&name);
        let asked = cx.prompt_for_new_path(&paths::downloads(), Some(&suggested));
        cx.spawn(async move |this, cx| {
            let to = match asked.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let text = format!("Could not ask where to save {name}: {error}");
                    let _ = this.update(cx, |this, cx| this.show_toast(text, cx));
                    return;
                }
            };
            let folder = to.parent().unwrap_or(&to).display().to_string();
            let started = this.update(cx, |this, cx| {
                this.show_toast(format!("Downloading {name}…"), cx);
                this.engine.save_file(id, to)
            });
            let Ok(job) = started else { return };
            let text = match job.await {
                Some(Ok(())) => format!("Downloaded {name} to {folder}"),
                Some(Err(error)) => format!("Could not download {name}: {error}."),
                None => return,
            };
            let _ = this.update(cx, |this, cx| this.show_toast(text, cx));
        })
        .detach();
    }

    /// Hands a copy of the file to the program that opens its kind.
    pub(super) fn open_outside(&mut self, item: &Item, cx: &mut Context<Self>) {
        let name = item.name.clone();
        self.show_toast(format!("Opening {name}…"), cx);
        let job = self.engine.file_for_program(item.id, name.to_string());
        cx.spawn(async move |this, cx| {
            let got = job.await;
            let _ = this.update(cx, |this, cx| match got {
                Some(Ok(path)) => cx.open_with_system(&path),
                Some(Err(error)) => {
                    this.show_toast(format!("Could not open {name}: {error}."), cx);
                }
                None => {}
            });
        })
        .detach();
    }

    /// Puts the picture, or the text, on the clipboard.
    fn copy_file(&mut self, item: &Item, act: Act, cx: &mut Context<Self>) {
        let name = item.name.clone();
        let copy = FileCopy {
            size: CopySize::Large,
            square: false,
            page: None,
        };
        let as_text = act == Act::CopyText;
        let part = if as_text {
            FilePart::Start
        } else {
            FilePart::Copy(copy)
        };
        let job = self.engine.file(item.id, part);
        cx.spawn(async move |this, cx| {
            let copied = match job.await {
                Some(Ok(seen)) if as_text => Ok(ClipboardItem::new_string(file_text(&seen.bytes))),
                got => {
                    let got = cx.background_executor().spawn(async move { art(got) });
                    match got.await {
                        Art::Here(image) => Ok(ClipboardItem::new_image(&image)),
                        Art::None(Missing::Now(why)) => Err(why),
                        _ => Err("There is no picture of it.".into()),
                    }
                }
            };
            let _ = this.update(cx, |this, cx| {
                let text = match copied {
                    Ok(item) => {
                        cx.write_to_clipboard(item);
                        format!("Copied {name}")
                    }
                    Err(why) => format!("Could not copy {name}: {why}"),
                };
                this.show_toast(text, cx);
            });
        })
        .detach();
    }

    /// Whether this person may add files to `to`; says so when not.
    pub(super) fn may_add_files(&mut self, to: AttachTo, cx: &mut Context<Self>) -> bool {
        if !self.can_write(cx) {
            return false;
        }
        let refusal = match to {
            AttachTo::Issue(issue) if !self.may(issue, Action::Comment) => {
                "You can view this task but not add files to it."
            }
            AttachTo::Project(project) if !self.may_edit_docs(project) => {
                "You can read this project's documents but not add them."
            }
            _ => return true,
        };
        self.show_toast(refusal, cx);
        false
    }

    /// Asks for files, then sends each to `to`.
    pub(super) fn pick_files_for(
        &mut self,
        to: AttachTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_add_files(to, cx) {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.send_files(to, on_disk(&paths), cx));
        })
        .detach();
    }

    pub(super) fn drop_files(
        &mut self,
        to: AttachTo,
        paths: &ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        if !self.may_add_files(to, cx) {
            return;
        }
        let files = on_disk(paths.paths());
        if files.is_empty() {
            return self.show_toast(NO_FOLDERS, cx);
        }
        self.send_files(to, files, cx);
    }

    /// Ctrl+V outside a field: adds the files on the clipboard to the open task, or to the
    /// project's documents.
    pub(super) fn paste_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.panel.as_ref().filter(|_| self.panel_shown());
        let item = cx.read_from_clipboard();
        let to = match (panel, &self.docs) {
            (Some(panel), _) => AttachTo::Issue(panel.issue),
            (None, Some(_)) => return self.paste_docs(item.as_ref(), window, cx),
            (None, None) => {
                return self.show_toast("Open a task or Docs to paste files there.", cx);
            }
        };
        let files = item.as_ref().map_or_else(Vec::new, on_clipboard);
        if files.is_empty() {
            return self.show_toast("There is no picture or file on the clipboard.", cx);
        }
        if self.may_add_files(to, cx) {
            self.send_files(to, files, cx);
        }
    }

    pub(super) fn send_files(
        &mut self,
        to: AttachTo,
        files: Vec<(String, FileSource)>,
        cx: &mut Context<Self>,
    ) {
        for (name, source) in files {
            self.send_new(to, &name, source, None, cx);
        }
    }

    /// Sends one more file; `replaces` goes to the trash once it is there.
    pub(super) fn send_new(
        &mut self,
        to: AttachTo,
        name: &str,
        source: FileSource,
        replaces: Option<AttachmentId>,
        cx: &mut Context<Self>,
    ) {
        let file = NewFile {
            id: AttachmentId::from_uuid(Uuid::now_v7()),
            name: domain::attachment_name(name),
            source,
        };
        let id = file.id;
        self.files.sending.push(Sending {
            file,
            to,
            replaces,
            size: None,
            sent: 0,
            state: Way::Going,
            run: None,
        });
        self.send_file(id, cx);
    }

    fn sending(&mut self, id: AttachmentId) -> Option<&mut Sending> {
        self.files
            .sending
            .iter_mut()
            .find(|file| file.file.id == id)
    }

    /// Sends file `id`, or sends it again.
    pub(super) fn send_file(&mut self, id: AttachmentId, cx: &mut Context<Self>) {
        let Some(file) = self.sending(id) else {
            return;
        };
        let (to, file) = (file.to, file.file.clone());
        let mut going = self.engine.send_file(to, file);
        let run = cx.spawn(async move |this, cx| {
            while going.sent.changed().await.is_ok() {
                let so_far = *going.sent.borrow_and_update();
                let known = this.update(cx, |this, cx| {
                    let Some(file) = this.sending(id) else { return };
                    let before = file.percent();
                    file.sent = so_far.bytes;
                    file.size = so_far.of;
                    if file.percent() != before || before == 0 {
                        cx.notify();
                    }
                });
                if known.is_err() {
                    return;
                }
            }
            let done = going.done.await;
            let _ = this.update(cx, |this, cx| {
                let Some(file) = this.sending(id) else { return };
                let name = file.file.name.clone();
                let old = file.replaces.filter(|_| matches!(done, Some(Ok(()))));
                file.state = match done {
                    Some(Ok(())) => Way::There,
                    Some(Err(error)) => Way::Failed(error.to_string().into()),
                    None => Way::Failed("Loomis was stopped".into()),
                };
                if let Way::Failed(why) = &file.state {
                    let text = format!("Could not send {name}: {why}.");
                    this.show_toast(text, cx);
                }
                if let Some(id) = old {
                    this.send(vec![Op::ArchiveAttachment { id, archived: true }], cx);
                }
                cx.notify();
            });
        });
        if let Some(file) = self.sending(id) {
            file.sent = 0;
            file.state = Way::Going;
            file.run = Some(run);
        }
        cx.notify();
    }

    /// Stops sending file `id`, or puts a failed one away.
    pub(super) fn cancel_sending(&mut self, id: AttachmentId, cx: &mut Context<Self>) {
        self.files.sending.retain_mut(|file| {
            let stays = file.file.id != id;
            if !stays {
                file.run = None;
            }
            stays
        });
        cx.notify();
    }

    /// The files on their way to where `here` says; those whose card came by sync are done.
    fn on_their_way(&mut self, here: impl Fn(AttachTo) -> bool) -> impl Iterator<Item = &Sending> {
        let model = self.engine.model();
        self.files
            .sending
            .retain(|file| file.state != Way::There || model.attachment(file.file.id).is_none());
        drop(model);
        self.files.sending.iter().filter(move |file| here(file.to))
    }

    /// Opens what a link to a file names, once it is known; false until then.
    pub(super) fn follow_file_link(
        &mut self,
        id: AttachmentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let item = {
            let model = self.engine.model();
            let row = model.attachment(id).filter(|row| !row.archived);
            row.map(|row| (Item::stored(row), row.project, row.folder))
        };
        let Some((item, project, folder)) = item else {
            return false;
        };
        self.close_inbox(window, cx);
        self.select_project(project, window, cx);
        match item.home {
            Home::Task(issue) => self.open_panel(issue, window, cx),
            Home::Project(_) | Home::Chat(_) => {
                self.open_docs(window, cx);
                self.show_docs_at(Place::In(folder), window, cx);
            }
        }
        self.preview(&item, window, cx);
        true
    }
}

/// Where a menu opened by the right button goes.
fn at_point(at: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(at, size(px(0.), px(0.)))
}

/// Before each draw. A preview goes when the page under it does.
pub(super) fn redraw(this: &mut Workspace, window: &Window, cx: &mut Context<Workspace>) {
    if cx.has_active_drag() && window.last_input_was_keyboard() {
        // Files dragged in from another program come without a move of the pointer, and after a
        // key GPUI takes nothing to be under it: they could not be dropped anywhere.
        window.defer(cx, |window, cx| {
            let moved = MouseMoveEvent {
                position: window.mouse_position(),
                pressed_button: Some(MouseButton::Left),
                modifiers: window.modifiers(),
            };
            window.dispatch_event(PlatformInput::MouseMove(moved), cx);
        });
    }
    this.files.drawn += 1;
    let now = viewer::Over::now(this);
    // A dialog of the page would open behind it.
    let asks = this.dialog.is_some() || this.issue_dialog.is_some();
    let viewer = this.files.viewer.as_ref();
    if viewer.is_some_and(|viewer| asks || !viewer.is_over(&now)) {
        this.drop_viewer(cx);
    }
    if this.files.over.as_ref().is_some_and(|over| *over != now) {
        (this.files.menu, this.files.dialog) = (None, None);
    }
    this.files.over = Some(now);
}

/// Where the control that opened something was drawn.
fn pressed(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    let held = window.focused(cx).as_ref().and_then(spots::held);
    spots::pressed(window).or(held)
}

#[cfg(test)]
mod tests;
