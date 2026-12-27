//! The composer under a conversation and under a thread, with a draft for each, and the field a
//! sent message is changed in (`Inbox.dc.html:192-199`).
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use client::Connection;
use domain::{
    AttachmentId, CHAT_FILE_MAX_BYTES, ChannelId, FILES_PER_MESSAGE_MAX, IssueId, MessageId,
    PROGRAM_HEAD, UserId, is_program, mention_handle, mention_handles, message_text,
};
use gpui_kit::{
    AnyElement, BoxShadow, ClipboardEntry, ClipboardItem, Div, Entity, FocusHandle, Focusable,
    Image, ImageFormat, PathPromptOptions, Role, SharedString, Subscription, Task, Window,
    component::{
        Disableable as _, Sizable as _,
        input::{InputEvent, Textarea, TextareaState},
    },
    div,
    prelude::*,
    relative,
};
use protocol::{AttachTo, Op};
use uuid::Uuid;

use super::{EMPTY, Side, Spot, Workspace, channel_title, menus::Kind, message, tool};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self, Button,
        tokens::{self, PageColors},
    },
    views::{
        mention,
        people::kit,
        planning::{issue_key, size_text},
    },
};

/// A channel, or a thread in it: each keeps its own draft.
pub(in crate::views) type Place = (ChannelId, Option<MessageId>);

/// A picture larger than this is sent without being kept to draw.
const DRAWN_MAX: usize = 12 * 1024 * 1024;

pub(super) struct Composer {
    pub(super) input: Entity<TextareaState>,
    /// "Message #design", also what a screen reader calls the field.
    hint: SharedString,
    send: FocusHandle,
    files: Vec<Upload>,
    card: Option<IssueId>,
    _events: Subscription,
}

/// A file on its way to the server, before its message is.
struct Upload {
    key: Uuid,
    name: String,
    size: Option<u64>,
    /// Where it is read from; nowhere for one that is there already.
    source: Option<Source>,
    state: Progress,
    /// Reads and sends it; a cross stops it.
    run: Option<Task<()>>,
}

#[derive(Clone)]
enum Source {
    File(PathBuf),
    Pasted(Arc<Image>),
}

enum Progress {
    Sending,
    Ready(AttachmentId),
    Failed(String),
}

/// A sent message being changed.
pub(super) struct Edit {
    pub(super) input: Entity<TextareaState>,
    _events: Subscription,
}

/// The format of a picture Loomis can draw, by its ending.
pub(super) fn picture_format(name: &str) -> Option<ImageFormat> {
    Some(match message::ending(name).as_str() {
        "PNG" => ImageFormat::Png,
        "JPG" | "JPEG" => ImageFormat::Jpeg,
        "GIF" => ImageFormat::Gif,
        "WEBP" => ImageFormat::Webp,
        "BMP" => ImageFormat::Bmp,
        _ => return None,
    })
}

/// The file at `path`, whole; or why it cannot be sent.
fn read_file(name: &str, path: &Path) -> Result<Vec<u8>, String> {
    let unreadable = |_| "it could not be read".to_owned();
    let size = std::fs::metadata(path).map_err(unreadable)?.len();
    if size > u64::try_from(CHAT_FILE_MAX_BYTES).unwrap_or(u64::MAX) {
        return Err("files can be at most 50 MB".to_owned());
    }
    let bytes = std::fs::read(path).map_err(unreadable)?;
    checked(name, bytes)
}

fn checked(name: &str, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if bytes.is_empty() {
        Err("it is empty".to_owned())
    } else if is_program(name, &bytes[..bytes.len().min(PROGRAM_HEAD)]) {
        Err("programs cannot be sent".to_owned())
    } else {
        Ok(bytes)
    }
}

fn refusal(error: &client::AuthError) -> String {
    use client::AuthError;
    match error {
        AuthError::Server(413) => "files can be at most 50 MB".to_owned(),
        AuthError::Server(403 | 404) => "you cannot add files here".to_owned(),
        AuthError::Server(415) => "this kind of file cannot be sent".to_owned(),
        AuthError::Server(401) => "your session is being renewed, try again".to_owned(),
        AuthError::Http(_) => "the server could not be reached".to_owned(),
        other => other.to_string(),
    }
}

/// The people `text` mentions, of those who read `channel`.
fn mentioned(model: &client::Model, channel: ChannelId, text: &str) -> Vec<UserId> {
    let handles = mention_handles(text);
    let readers = model.channel_readers(channel).into_iter();
    readers
        .filter(|user| {
            let handle = model.member(*user).and_then(|m| mention_handle(&m.email));
            handle.is_some_and(|handle| handles.contains(&handle))
        })
        .collect()
}

fn too_long() -> String {
    format!(
        "A message can have at most {} characters.",
        domain::MESSAGE_MAX
    )
}

impl Workspace {
    /// The composer of `place`, with what was typed there before.
    pub(super) fn composer(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &mut Composer {
        let hint = self.composer_hint(place);
        let chat = self
            .chat
            .get_or_insert_with(|| super::Chat::new(window, cx));
        let composer =
            chat.composers.entry(place).or_insert_with(|| {
                let input = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(1, 8)
                        .submit_on_enter(true)
                });
                let events =
                    cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                        match event {
                            InputEvent::PressEnter {
                                secondary: false,
                                shift: false,
                            } => this.send_message(place, window, cx),
                            InputEvent::Change => {
                                this.mention_typed(input.entity_id(), cx);
                                if !input.read(cx).value().trim().is_empty() {
                                    this.engine.typing(place.0, place.1);
                                }
                                cx.notify();
                            }
                            _ => {}
                        }
                    });
                Composer {
                    input,
                    hint: SharedString::default(),
                    send: cx.focus_handle().tab_stop(true),
                    files: Vec::new(),
                    card: None,
                    _events: events,
                }
            });
        if composer.hint != hint {
            composer.hint = hint.clone().into();
            composer
                .input
                .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
        composer
    }

    /// "Message #design", "Message Rohan" or "Reply in thread".
    fn composer_hint(&self, (channel, thread): Place) -> String {
        if thread.is_some() {
            return "Reply in thread".to_owned();
        }
        let model = self.engine.model();
        let name = model
            .channel(channel)
            .map_or_else(String::new, |row| channel_title(&model, row));
        if model.direct_with(channel).is_some() {
            format!("Message {}", super::conversation::first_name(&name))
        } else {
            format!("Message #{name}")
        }
    }

    /// The field with this id and the channel its text is for, for `@` and `#`.
    pub(in crate::views) fn chat_field(
        &self,
        id: gpui_kit::EntityId,
    ) -> Option<(Entity<TextareaState>, ChannelId)> {
        let chat = self.chat.as_ref()?;
        let mut composers = chat.composers.iter();
        if let Some(((channel, _), composer)) =
            composers.find(|(_, composer)| composer.input.entity_id() == id)
        {
            return Some((composer.input.clone(), *channel));
        }
        let mut edits = chat.editing.iter();
        let (spot, edit) = edits.find(|(_, edit)| edit.input.entity_id() == id)?;
        Some((edit.input.clone(), self.channel_of(spot.1)?))
    }

    pub(super) fn send_message(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(composer) = self.chat.as_ref().and_then(|c| c.composers.get(&place)) else {
            return;
        };
        let raw = composer.input.read(cx).value().to_string();
        let mut files = Vec::new();
        for file in &composer.files {
            match file.state {
                Progress::Ready(id) => files.push(id),
                Progress::Sending => {
                    return self.show_toast("Your files are still on their way.", cx);
                }
                Progress::Failed(_) => {
                    return self.show_toast("Send the file again or take it off first.", cx);
                }
            }
        }
        let card = composer.card;
        let text = match message_text(&raw, !files.is_empty() || card.is_some()) {
            Ok(text) => text.to_owned(),
            // Enter in an empty composer does nothing.
            Err(domain::DomainError::EmptyMessage) => return,
            Err(_) => return self.show_toast(too_long(), cx),
        };
        if !self.can_write(cx) {
            return;
        }
        let mentions = mentioned(&self.engine.model(), place.0, &text);
        let op = Op::PostMessage {
            id: super::message_id(),
            channel: place.0,
            thread: place.1,
            text,
            mentions,
            files,
            card,
            share: None,
        };
        if !self.mutate(op, cx) {
            return;
        }
        let Some(chat) = &mut self.chat else {
            return;
        };
        chat.log(side_of(place)).to_end();
        if let Some(composer) = chat.composers.get_mut(&place) {
            composer.files.clear();
            composer.card = None;
            composer
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    /// What the server did not take goes back to where it was written, before anything typed there
    /// since.
    pub(in crate::views) fn put_back(
        &mut self,
        refused: &[client::Rejection],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut lost: Vec<&str> = Vec::new();
        for rejection in refused.iter().rev() {
            let Op::PostMessage {
                channel,
                thread,
                text,
                files,
                card,
                share: None,
                ..
            } = &rejection.op
            else {
                continue;
            };
            if self.engine.model().channel(*channel).is_none() {
                lost.insert(0, text);
                continue;
            }
            let files: Vec<Upload> = {
                let model = self.engine.model();
                let files = files.iter().filter_map(|id| model.uploaded_file(*id));
                let upload = |file: &protocol::MessageFile| Upload {
                    key: Uuid::now_v7(),
                    name: file.name.clone(),
                    size: Some(file.size),
                    source: None,
                    state: Progress::Ready(file.id),
                    run: None,
                };
                files.map(upload).collect()
            };
            let composer = self.composer((*channel, *thread), window, cx);
            composer.files.splice(0..0, files);
            composer.card = composer.card.or(*card);
            let newer = composer.input.read(cx).value();
            let both = if newer.trim().is_empty() {
                text.clone()
            } else if text.is_empty() {
                newer.to_string()
            } else {
                format!("{text}\n{newer}")
            };
            composer
                .input
                .update(cx, |input, cx| input.set_value(both, window, cx));
        }
        if !lost.is_empty() {
            lost.retain(|text| !text.is_empty());
            let text = if lost.is_empty() {
                "You are no longer in that conversation."
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(lost.join("\n")));
                "You are no longer in that conversation. What you wrote is copied: paste it \
                 somewhere else."
            };
            self.show_toast(text, cx);
        }
    }

    /// Writes `text` where the cursor of `place` is; `apart` puts a space before it when one is
    /// missing.
    pub(super) fn add_to_composer(
        &mut self,
        place: Place,
        text: &str,
        apart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.composer(place, window, cx).input.clone();
        input.update(cx, |input, cx| {
            let before = input.value()[..input.cursor()].chars().next_back();
            let space = apart && before.is_some_and(|c| !c.is_whitespace());
            let text = format!("{}{text}", if space { " " } else { "" });
            input.replace(text, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Asks for files to send from `place`.
    pub(super) fn pick_files(place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            // The window may be gone; nothing to attach to then.
            let _ = this.update_in(cx, |this, window, cx| {
                this.attach_paths(place, paths, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn attach_paths(
        &mut self,
        place: Place,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = paths.into_iter().map(|path| {
            let name = path.file_name().map_or_else(
                || "file".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
            (name, Source::File(path))
        });
        self.attach_files(place, files.collect(), window, cx);
    }

    fn attach_files(
        &mut self,
        place: Place,
        files: Vec<(String, Source)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer(place, window, cx);
        let left = FILES_PER_MESSAGE_MAX.saturating_sub(composer.files.len());
        let over = files.len() > left;
        let mut keys = Vec::new();
        for (name, source) in files.into_iter().take(left) {
            let key = Uuid::now_v7();
            keys.push(key);
            composer.files.push(Upload {
                key,
                name,
                size: None,
                source: Some(source),
                state: Progress::Sending,
                run: None,
            });
        }
        let input = composer.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        for key in keys {
            self.upload_file(place, key, cx);
        }
        if over {
            let text = format!("A message can carry {FILES_PER_MESSAGE_MAX} files.");
            self.show_toast(text, cx);
        }
        cx.notify();
    }

    fn file(&mut self, place: Place, key: Uuid) -> Option<&mut Upload> {
        let composer = self.chat.as_mut()?.composers.get_mut(&place)?;
        composer.files.iter_mut().find(|file| file.key == key)
    }

    /// Reads file `key` and sends it to the server, where it waits for its message.
    fn upload_file(&mut self, place: Place, key: Uuid, cx: &mut Context<Self>) {
        let Some(file) = self.file(place, key) else {
            return;
        };
        let (name, Some(source)) = (file.name.clone(), file.source.clone()) else {
            return;
        };
        let run = cx.spawn(async move |this, cx| {
            let named = name.clone();
            let read = cx.background_executor().spawn(async move {
                match source {
                    Source::File(path) => read_file(&named, &path),
                    Source::Pasted(image) => checked(&named, image.bytes.clone()),
                }
            });
            let bytes = read.await;
            let sent = this.update(cx, |this, cx| {
                cx.notify();
                let file = this.file(place, key)?;
                let bytes = match bytes {
                    Ok(bytes) => bytes,
                    Err(reason) => {
                        file.state = Progress::Failed(reason);
                        return None;
                    }
                };
                file.size = u64::try_from(bytes.len()).ok();
                let kind = picture_format(&name).filter(|_| bytes.len() <= DRAWN_MAX);
                let image = kind.map(|kind| Arc::new(Image::from_bytes(kind, bytes.clone())));
                let to = AttachTo::Channel(place.0);
                Some((this.engine.upload(to, name, bytes), image))
            });
            let Ok(Some((sent, image))) = sent else {
                return;
            };
            let outcome = sent.await;
            // The window may have closed meanwhile; a file with no message goes away by itself.
            let _ = this.update(cx, |this, cx| {
                let state = match outcome {
                    Ok(Ok(id)) => {
                        if let (Some(chat), Some(image)) = (&mut this.chat, image) {
                            chat.pictures.insert(id, image);
                        }
                        Progress::Ready(id)
                    }
                    Ok(Err(error)) => Progress::Failed(refusal(&error)),
                    Err(_) => Progress::Failed("Loomis was stopped".to_owned()),
                };
                if let Some(file) = this.file(place, key) {
                    file.state = state;
                }
                cx.notify();
            });
        });
        if let Some(file) = self.file(place, key) {
            file.state = Progress::Sending;
            file.run = Some(run);
        }
        cx.notify();
    }

    /// Takes file `key` off the message, and stops sending it.
    fn take_off(&mut self, place: Place, key: Uuid, cx: &mut Context<Self>) {
        let composers = self.chat.as_mut().map(|chat| &mut chat.composers);
        if let Some(composer) = composers.and_then(|all| all.get_mut(&place)) {
            composer.files.retain_mut(|file| {
                let stays = file.key != key;
                if !stays {
                    file.run = None;
                }
                stays
            });
        }
        cx.notify();
    }

    /// Puts `issue`'s card on the message being written in `place`, or takes it off.
    pub(super) fn attach_card(
        &mut self,
        place: Place,
        issue: Option<IssueId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer(place, window, cx);
        composer.card = issue;
        let input = composer.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Pictures and files on the clipboard go on the message; text goes where the cursor is.
    fn pasted(
        &mut self,
        place: Place,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
                    let source = Source::Pasted(Arc::new(image.clone()));
                    files.push((format!("Screenshot.{ending}"), source));
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    let paths = paths.paths().to_vec();
                    self.attach_paths(place, paths, window, cx);
                    return true;
                }
                // Programs put a picture beside the text they copy; the text is meant.
                ClipboardEntry::String(_) => return false,
            }
        }
        let any = !files.is_empty();
        if any {
            self.attach_files(place, files, window, cx);
        }
        any
    }

    /// ↑ in an empty composer: this person's last message there, if they may still change it.
    pub(super) fn edit_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &self.chat else {
            return;
        };
        let mut composers = chat.composers.iter();
        let written = composers.find(|(_, c)| c.input.focus_handle(cx).is_focused(window));
        let side = written.map_or(Side::Log, |(place, _)| side_of(*place));
        let last = {
            let model = self.engine.model();
            let lines = chat.log(side).lines.iter().rev();
            lines.filter_map(|line| line.message()).find(|id| {
                model.message(*id).is_some_and(|message| {
                    message.author == model.me() && !message.deleted && !message.text.is_empty()
                })
            })
        };
        if let Some(last) = last {
            self.edit_message((side, last), window, cx);
        }
    }

    pub(super) fn edit_message(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let text = {
            let model = self.engine.model();
            model.message(spot.1).map(|message| message.text.clone())
        };
        let (Some(text), Some(chat)) = (text, &mut self.chat) else {
            return;
        };
        if let Some(edit) = chat.editing.get(&spot) {
            return edit.input.update(cx, |input, cx| input.focus(window, cx));
        }
        let end = text.len();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .default_value(text)
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.set_selected_range(end..end, cx);
        });
        let events =
            cx.subscribe_in(
                &input,
                window,
                move |this, input, event, window, cx| match event {
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    } => this.save_edit(spot, window, cx),
                    InputEvent::Change => {
                        this.mention_typed(input.entity_id(), cx);
                        cx.notify();
                    }
                    _ => {}
                },
            );
        let edit = Edit {
            input,
            _events: events,
        };
        chat.editing.insert(spot, edit);
        let log = chat.log(spot.0);
        let at = log.lines.iter().position(|l| l.message() == Some(spot.1));
        if let Some(at) = at.filter(|_| !log.at_end()) {
            log.scroll.scroll_to_reveal_item(at);
        }
        cx.notify();
    }

    fn save_edit(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let edit = self.chat.as_ref().and_then(|chat| chat.editing.get(&spot));
        let Some(raw) = edit.map(|edit| edit.input.read(cx).value().to_string()) else {
            return;
        };
        let op = {
            let model = self.engine.model();
            let Some(message) = model.message(spot.1) else {
                return;
            };
            let carries =
                !message.files.is_empty() || message.card.is_some() || message.shared.is_some();
            message_text(&raw, carries).map(|text| {
                (text != message.text).then(|| Op::EditMessage {
                    id: spot.1,
                    text: text.to_owned(),
                    mentions: mentioned(&model, message.channel, text),
                })
            })
        };
        match op {
            Ok(op) => {
                self.edit(op.into_iter().collect(), cx);
            }
            Err(domain::DomainError::EmptyMessage) => {
                return self.show_toast("Write something, or delete the message instead.", cx);
            }
            Err(_) => return self.show_toast(too_long(), cx),
        }
        self.end_edit(spot, window, cx);
    }

    /// True if a message on the screen was being changed; it stays as it was.
    pub(super) fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let spot = self.chat.as_ref().and_then(|chat| {
            let shown = |(side, id): Spot| {
                let mut lines = chat.log(side).lines.iter();
                self.on_screen(side, window) && lines.any(|line| line.message() == Some(id))
            };
            let here = |edit: &Edit| edit.input.focus_handle(cx).is_focused(window);
            // A thread or the details lying over the messages close first.
            let aside = chat.thread.is_some() || self.details_shown(window);
            let under = aside && self.room(window).floats;
            let edits = (chat.editing.iter())
                .filter(|(spot, _)| shown(**spot))
                .filter(|(spot, edit)| spot.0 == Side::Thread || !under || here(edit));
            let edit = edits.max_by_key(|(_, edit)| here(edit));
            edit.map(|(spot, _)| *spot)
        });
        if let Some(spot) = spot {
            self.end_edit(spot, window, cx);
        }
        spot.is_some()
    }

    fn end_edit(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = &mut self.chat {
            chat.editing.remove(&spot);
        }
        self.write_message(spot.0, window, cx);
    }

    /// Something else opens: the messages being changed stay so only where the text differs.
    pub(super) fn close_idle_edits(&mut self, cx: &gpui_kit::App) {
        let model = self.engine.model();
        if let Some(chat) = &mut self.chat {
            chat.editing.retain(|(_, id), edit| {
                let text = edit.input.read(cx).value();
                (model.message(*id)).is_some_and(|message| *text != *message.text)
            });
        }
    }

    /// Whether this person may write in `place`, and whether they have to join its channel first.
    pub(super) fn writes(&self, (channel, thread): Place) -> Option<(bool, bool)> {
        let model = self.engine.model();
        let (actor, room) = (model.actor(None)?, model.room(channel)?);
        let join = thread.is_none()
            && !room.member
            && domain::can_add_to_channel(&actor, room, actor.kind, actor.status);
        Some((domain::can_post(&actor, room), join))
    }

    /// The composer under `side`, or why this person cannot write there.
    pub(super) fn writing(
        &mut self,
        side: Side,
        tight: bool,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let place = self.writing_place(side)?;
        let (post, join) = self.writes(place)?;
        if join {
            let name = {
                let model = self.engine.model();
                channel_title(&model, model.channel(place.0)?)
            };
            return Some(join_bar(place.0, &name, p, cx));
        }
        if !post {
            return Some(bar("You can read this channel but not write in it.", p));
        }
        self.composer(place, window, cx);
        let said = self.mention_said(window, cx);
        let composer = self.chat.as_ref()?.composers.get(&place)?;
        let card = {
            let model = self.engine.model();
            let issue = composer.card.and_then(|id| model.issue(id));
            issue.map(|issue| (issue_key(&model, issue), issue.title.clone()))
        };
        let offline = self.engine.watch().borrow().connection != Connection::Online;
        let input = composer.input.clone();
        let text = input.read(cx).value();
        let state = State {
            blank: text.trim().is_empty() && composer.files.is_empty() && card.is_none(),
            empty: text.is_empty(),
            focused: input.focus_handle(cx).is_focused(window),
            offline,
            tight: tight || side == Side::Thread,
            label: mention::label(composer.hint.clone(), input.entity_id(), said.as_ref()),
            send: composer.send.clone(),
        };
        let key = SharedString::from(format!("chat-composer-{}", side.name()));
        let drawn = {
            let page = tokens::page(p.mode);
            let files = composer.files.iter();
            let files: Vec<_> = files.map(|file| chip(place, file, p, cx)).collect();
            let card = card.map(|card| card_chip(place, card, p, cx));
            let glow = BoxShadow::new(px(0.), px(0.), tokens::FOCUS_RING.opacity(0.15).into())
                .spread_radius(px(3.));
            let field = field(place, side, &input, &state, &page, cx);
            div().flex_none().px(px(16.)).pb(px(16.)).child(
                div()
                    .debug_selector(move || key.to_string())
                    .rounded(px(14.))
                    .border_1()
                    .border_color(if state.focused { page.acc } else { page.b2 })
                    .bg(page.card)
                    .when(state.focused, |card| card.shadow(vec![glow]))
                    .when(!files.is_empty() || card.is_some(), |column| {
                        column.child(
                            div()
                                .pt(px(10.))
                                .px(px(10.))
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .children(card)
                                .children(files),
                        )
                    })
                    .child(field)
                    .child(tools(place, side, &state, p, cx)),
            )
        };
        Some(drawn.into_any_element())
    }
}

const fn side_of((_, thread): Place) -> Side {
    if thread.is_some() {
        Side::Thread
    } else {
        Side::Log
    }
}

/// How a composer is drawn now.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent state of the composer"
)]
struct State {
    blank: bool,
    empty: bool,
    focused: bool,
    offline: bool,
    tight: bool,
    label: SharedString,
    send: FocusHandle,
}

fn field(
    place: Place,
    side: Side,
    input: &Entity<TextareaState>,
    state: &State,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let this = cx.weak_entity();
    div()
        .when(state.empty, |field| field.key_context(EMPTY))
        .debug_selector(move || format!("chat-input-{}", side.name()))
        .pt(px(12.))
        .px(px(14.))
        .pb(px(6.))
        .child(
            Textarea::new(input)
                .aria_label(state.label.clone())
                .appearance(false)
                .xsmall()
                .p_0()
                .text_size(px(14.))
                .line_height(relative(1.5))
                .text_color(page.tx)
                .on_paste(move |item, window, cx| {
                    // The window may be on its way out; nothing takes the paste then.
                    this.update(cx, |this, cx| this.pasted(place, item, window, cx))
                        .unwrap_or(false)
                }),
        )
}

/// Attach, Mention, Task and Emoji, then Send.
fn tools(place: Place, side: Side, state: &State, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let id = |part: &str| SharedString::from(format!("chat-{part}-{}", side.name()));
    let hint = if state.offline {
        "Offline: messages go out when you are back"
    } else {
        "Enter to send, Shift Enter for a new line"
    };
    div()
        .px(px(8.))
        .pb(px(8.))
        .flex()
        .items_center()
        .gap(px(2.))
        .child(tool(
            id("attach"),
            "Attach",
            (Icon::Attach, 16.),
            p,
            move |this, window, cx| this.open_chat_menu(Kind::Attach(side), None, window, cx),
            cx,
        ))
        .child(tool(
            id("mention"),
            "Mention someone",
            (Icon::AtSign, 16.),
            p,
            move |this, window, cx| this.add_to_composer(place, "@", true, window, cx),
            cx,
        ))
        .child(tool(
            id("link-task"),
            "Link a task",
            (Icon::Check, 16.),
            p,
            move |this, window, cx| this.add_to_composer(place, "#", true, window, cx),
            cx,
        ))
        .child(tool(
            id("write-emoji"),
            "Emoji",
            (Icon::Emoji, 16.),
            p,
            move |this, window, cx| this.open_chat_menu(Kind::Write(side), None, window, cx),
            cx,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pr(px(8.))
                .flex()
                .justify_end()
                .when(!state.tight || state.offline, |row| {
                    row.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(page.mu)
                            .child(hint),
                    )
                }),
        )
        .child(send_button(place, side, state, p, cx))
}

fn send_button(
    place: Place,
    side: Side,
    state: &State,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Button {
    let page = tokens::page(p.mode);
    let id = match side {
        Side::Log => "chat-send",
        Side::Thread => "chat-send-reply",
    };
    ui::primary(id, "Send, Enter", &state.send, p)
        .w(px(34.))
        .h(px(32.))
        .p_0()
        .rounded(px(9.))
        // The kit keeps these over its disabled look; the design only fades it.
        .bg(page.pri)
        .text_color(page.onpri)
        .disabled(state.blank)
        .when(state.blank, |button| button.opacity(0.35))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.send_message(place, window, cx);
            this.write_message(side, window, cx);
        }))
        .child(ui::icon(Icon::SendUp, 16., page.onpri))
}

/// A box for something that goes with the message, with a cross that takes it off.
fn chip_box(label: String, page: &PageColors) -> gpui_kit::Stateful<Div> {
    div()
        .id(SharedString::from(label.clone()))
        .role(Role::Group)
        .aria_label(label)
        .max_w(px(260.))
        .h(px(44.))
        .pl(px(8.))
        .pr(px(6.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b1)
        .bg(page.soft)
        .flex()
        .items_center()
        .gap(px(9.))
}

fn two_lines(name: String, line: String, ink: gpui_kit::Rgba, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .line_height(relative(1.35))
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .truncate()
                .text_size(px(11.5))
                .text_color(ink)
                .child(line),
        )
}

fn chip(place: Place, file: &Upload, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(p.mode);
    let (key, name) = (file.key, file.name.clone());
    let size = file.size.map(size_text);
    let (line, ink) = match &file.state {
        // ponytail: the client says only when a file is there, so no part done can be shown.
        Progress::Sending => ("Uploading…".to_owned(), page.mu),
        Progress::Ready(_) => (size.unwrap_or_default(), page.mu),
        Progress::Failed(reason) => (format!("Not sent: {reason}"), page.bad_fg),
    };
    let tile = match file.state {
        Progress::Sending => div()
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(super::menus::spinner(&page))
            .into_any_element(),
        _ => message::file_tile(&name, 28., 7., &page).into_any_element(),
    };
    chip_box(format!("{name}, {line}"), &page)
        .debug_selector(|| "chat-upload".to_owned())
        .child(tile)
        .child(two_lines(name.clone(), line, ink, &page))
        .when(matches!(file.state, Progress::Failed(_)), |chip| {
            chip.child(
                tool(
                    SharedString::from(format!("chat-again-{key}")),
                    format!("Send {name} again"),
                    (Icon::Reset, 13.),
                    p,
                    move |this, _, cx| this.upload_file(place, key, cx),
                    cx,
                )
                .size(px(24.)),
            )
        })
        .child(
            tool(
                SharedString::from(format!("chat-off-{key}")),
                format!("Remove {name}"),
                (Icon::Remove, 14.),
                p,
                move |this, _, cx| this.take_off(place, key, cx),
                cx,
            )
            .size(px(24.)),
        )
        .into_any_element()
}

fn card_chip(
    place: Place,
    (key, title): (String, String),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    chip_box(format!("Task {key}, {title}"), &page)
        .debug_selector(|| "chat-card-chip".to_owned())
        .child(
            div()
                .size(px(28.))
                .flex_none()
                .rounded(px(7.))
                .bg(page.info_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::OpenTask, 14., page.info_fg)),
        )
        .child(two_lines(title, key.clone(), page.mu, &page))
        .child(
            tool(
                SharedString::from(format!("chat-off-{key}")),
                format!("Remove {key}"),
                (Icon::Remove, 14.),
                p,
                move |this, window, cx| this.attach_card(place, None, window, cx),
                cx,
            )
            .size(px(24.)),
        )
        .into_any_element()
}

/// The field in place of a message's text while it is being changed.
pub(super) fn editor(
    spot: Spot,
    input: &Entity<TextareaState>,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let focused = input.focus_handle(cx).is_focused(window);
    div()
        .debug_selector(|| "chat-edit".to_owned())
        .rounded(px(10.))
        .border_1()
        .border_color(if focused { page.acc } else { page.b2 })
        .bg(page.card)
        .pl(px(12.))
        .pr(px(6.))
        .py(px(4.))
        .flex()
        .items_end()
        .gap(px(6.))
        .child(
            div().flex_1().min_w_0().py(px(5.)).child(
                Textarea::new(input)
                    .aria_label("Edit message")
                    .appearance(false)
                    .xsmall()
                    .p_0()
                    .text_size(px(14.))
                    .line_height(relative(1.5))
                    .text_color(page.tx),
            ),
        )
        .child(
            kit::primary(
                format!("chat-edit-save-{}-{}", spot.0.name(), spot.1),
                "Save, Enter",
                &page,
                move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                    this.save_edit(spot, window, cx);
                },
                cx,
            )
            .h(px(28.))
            .mb(px(2.))
            .px(px(10.))
            .rounded(px(8.))
            .text_size(px(12.5))
            .child("Save"),
        )
}

/// What stands where the composer would.
fn bar(text: &'static str, p: &Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    div()
        .flex_none()
        .px(px(16.))
        .pb(px(16.))
        .child(
            div()
                .id("chat-cannot-write-text")
                .role(Role::Label)
                .aria_label(text)
                .min_h(px(46.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(14.))
                .border_1()
                .border_color(page.b1)
                .bg(page.soft)
                .flex()
                .items_center()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(text),
        )
        .into_any_element()
}

/// Under a public channel this person is not in.
fn join_bar(
    channel: ChannelId,
    name: &str,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let text = format!("You are looking at #{name}. Join to write and to follow what is new.");
    let page = tokens::page(p.mode);
    let join = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.join_channel(channel, cx);
        this.write_message(Side::Log, window, cx);
    };
    div()
        .flex_none()
        .px(px(16.))
        .pb(px(16.))
        .child(
            div()
                .min_h(px(56.))
                .pl(px(14.))
                .pr(px(9.))
                .py(px(9.))
                .rounded(px(14.))
                .border_1()
                .border_color(page.b2)
                .bg(page.card)
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_color(page.tx2)
                        .child(text),
                )
                .child(
                    kit::primary("chat-join", format!("Join #{name}"), &page, join, cx)
                        .child("Join channel"),
                ),
        )
        .into_any_element()
}
