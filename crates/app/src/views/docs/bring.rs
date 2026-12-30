//! Bringing files and whole folders to the page: the folders on this computer are walked and made
//! there too, and a file whose name is taken is asked about.
use crate::ui::Clickable as _;
use std::{
    collections::{HashSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
};

use client::FileSource;
use domain::{
    AttachmentId, FOLDER_DEPTH_MAX, FolderId, ProjectId, attachment_name, folder_name_from_disk,
    free_file_name,
};
use gpui_kit::{
    AnyElement, ClipboardEntry, ClipboardItem, FontWeight, PathPromptOptions, Role, SharedString,
    Toggled, Window, div, prelude::*, transparent_black,
};
use protocol::{AttachTo, Op};
use uuid::Uuid;

use super::super::{
    Workspace,
    confirm::{self, Question},
    files::on_clipboard,
    list::tick_box,
    people::kit::{self, Ends},
};
use crate::{
    icons::Icon,
    scale::px,
    ui::tokens::{self, PageColors},
};

/// Most folders made by one upload: each is a write of its own.
const FOLDERS_MAX: usize = 500;
/// More files than this are asked about first.
const FILES_ASKED: usize = 500;
/// What programs leave in folders and nobody means to upload.
const LEFT_BEHIND: [&str; 3] = ["thumbs.db", "desktop.ini", ".ds_store"];

/// A folder found on the disk; the one it lies in comes before it.
pub(super) struct Dir {
    inside: Option<usize>,
    name: String,
}

/// What lies at the paths that were dropped or picked.
#[derive(Default)]
pub(super) struct Found {
    pub(super) dirs: Vec<Dir>,
    pub(super) files: Vec<(Option<usize>, PathBuf)>,
    /// Folders too deep to keep, links, and what could not be read.
    pub(super) left_out: usize,
}

/// Walks `paths`. Links are not followed: they could lead out of the folder, or round in it.
/// Folders more than `room` deep are left out.
pub(super) fn walk(paths: Vec<PathBuf>, room: usize) -> Found {
    let mut found = Found::default();
    let mut next: VecDeque<_> = paths.into_iter().map(|path| (None, 1, path)).collect();
    while let Some((inside, depth, path)) = next.pop_front() {
        let name = path.file_name().map(|name| name.to_string_lossy());
        let name = name.unwrap_or_default().into_owned();
        if LEFT_BEHIND.contains(&name.to_lowercase().as_str()) {
            continue;
        }
        let Ok(about) = fs::symlink_metadata(&path) else {
            found.left_out += 1;
            continue;
        };
        if about.is_file() {
            found.files.push((inside, path));
        } else if about.is_dir() && depth <= room && found.dirs.len() <= FOLDERS_MAX {
            let Ok(within) = read(&path) else {
                found.left_out += 1;
                continue;
            };
            let at = Some(found.dirs.len());
            found.dirs.push(Dir { inside, name });
            next.extend(within.into_iter().map(|path| (at, depth + 1, path)));
        } else {
            found.left_out += 1;
        }
    }
    found
}

fn read(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut within: Vec<_> = fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()?;
    within.sort();
    Ok(within)
}

/// A file on its way into a folder.
struct Coming {
    folder: Option<FolderId>,
    name: String,
    source: FileSource,
}

/// What to do with a file whose name is taken in its folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    KeepBoth,
    /// The old one goes to the trash once the new one is there.
    Replace,
    Skip,
}

/// The files whose names are taken, with the one that has it.
pub(in crate::views) struct Clashes {
    project: ProjectId,
    files: VecDeque<(Coming, AttachmentId)>,
    /// The answer is for all that are left.
    all: bool,
}

impl Workspace {
    /// Asks for files or folders on this computer, then uploads them into the open folder. Windows
    /// asks for one or the other, never both.
    pub(super) fn pick_docs(&mut self, folders: bool, window: &mut Window, cx: &mut Context<Self>) {
        let into = self.docs_folder();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: Some("Upload".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.bring(into, paths, window, cx));
        })
        .detach();
    }

    /// Uploads the files and folders at `paths` into `into`, their own folders kept.
    pub(in crate::views) fn bring(
        &mut self,
        into: Option<FolderId>,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.selected else { return };
        if !self.may_add_files(AttachTo::Project(project), cx) {
            return;
        }
        let deep = into.map_or(0, |into| {
            self.engine.model().folders(project).path(into).len()
        });
        let room = FOLDER_DEPTH_MAX.saturating_sub(deep);
        let walked = cx
            .background_executor()
            .spawn(async move { walk(paths, room) });
        cx.spawn_in(window, async move |this, cx| {
            let found = walked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.take_in(project, into, found, window, cx);
            });
        })
        .detach();
    }

    /// Asks first when there is very much of it.
    fn take_in(
        &mut self,
        project: ProjectId,
        into: Option<FolderId>,
        found: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if found.dirs.len() > FOLDERS_MAX {
            let text = format!("That is more than {FOLDERS_MAX} folders. Upload it in parts.");
            return self.show_toast(text, cx);
        }
        if found.files.is_empty() && found.dirs.is_empty() {
            return self.show_toast("There is nothing to upload in it.", cx);
        }
        let count = found.files.len();
        if count <= FILES_ASKED {
            return self.bring_in(project, into, found, window, cx);
        }
        let question = Question {
            title: format!("Upload {count} files?"),
            text: "It can take a while. You can go on working meanwhile.".to_owned(),
            verb: "Upload",
            icon: Icon::Upload,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.bring_in(project, into, found, window, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Makes the folders that are not there yet, then sends the files.
    fn bring_in(
        &mut self,
        project: ProjectId,
        into: Option<FolderId>,
        found: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut made: Vec<FolderId> = Vec::with_capacity(found.dirs.len());
        for dir in found.dirs {
            let parent = dir.inside.map_or(into, |at| Some(made[at]));
            let name = folder_name_from_disk(&dir.name);
            let there = self.engine.model().folders(project).named(parent, &name);
            if let Some(id) = there {
                made.push(id);
                continue;
            }
            let id = FolderId::from_uuid(Uuid::now_v7());
            let op = Op::CreateFolder {
                id,
                project,
                parent,
                name,
            };
            // One at a time: each must be there for those in it.
            if !self.send(vec![op], cx) {
                return;
            }
            made.push(id);
        }
        let files = found.files.into_iter().map(|(inside, path)| {
            let name = path.file_name().map(|name| name.to_string_lossy());
            Coming {
                folder: inside.map_or(into, |at| Some(made[at])),
                name: attachment_name(&name.unwrap_or_default()),
                source: FileSource::Disk(path),
            }
        });
        self.add_docs(project, files.collect(), window, cx);
        if found.left_out > 0 {
            let text = match found.left_out {
                1 => "1 item was left out: a link, too deep, or not readable.".to_owned(),
                count => {
                    format!("{count} items were left out: links, too deep, or not readable.")
                }
            };
            self.show_toast(text, cx);
        }
    }

    /// Ctrl+V: the files on the clipboard go into the open folder.
    pub(in crate::views) fn paste_docs(
        &mut self,
        item: Option<&ClipboardItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.paste_cut_docs(item, cx) {
            return;
        }
        let Some(project) = self.selected else { return };
        let folder = self.docs_folder();
        let copied = |entry: &ClipboardEntry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
            _ => None,
        };
        if let Some(paths) = item.and_then(|item| item.entries().iter().find_map(copied)) {
            return self.bring(folder, paths, window, cx);
        }
        let files = item.map_or_else(Vec::new, on_clipboard);
        if files.is_empty() {
            return self.show_toast("There is no picture or file on the clipboard.", cx);
        }
        if !self.may_add_files(AttachTo::Project(project), cx) {
            return;
        }
        let files = files.into_iter().map(|(name, source)| Coming {
            folder,
            name: attachment_name(&name),
            source,
        });
        self.add_docs(project, files.collect(), window, cx);
    }

    /// Sends the files, and asks about those whose names are taken.
    fn add_docs(
        &mut self,
        project: ProjectId,
        files: Vec<Coming>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut taken = VecDeque::new();
        let mut free = Vec::new();
        {
            let model = self.engine.model();
            let there = model.documents(project);
            for file in files {
                let same = there.iter().find(|other| {
                    other.folder == file.folder
                        && other.name.to_lowercase() == file.name.to_lowercase()
                });
                match same.map(|other| other.id) {
                    Some(old) => taken.push_back((file, old)),
                    None => free.push(file),
                }
            }
        }
        for file in free {
            self.send_doc(project, file, None, cx);
        }
        if !taken.is_empty() {
            let clashes = Clashes {
                project,
                all: taken.len() > 1,
                files: taken,
            };
            self.ask_same(clashes, window, cx);
        }
    }

    fn send_doc(
        &mut self,
        project: ProjectId,
        file: Coming,
        replaces: Option<AttachmentId>,
        cx: &mut Context<Self>,
    ) {
        let to = file
            .folder
            .map_or(AttachTo::Project(project), AttachTo::Folder);
        self.send_new(to, &file.name, file.source, replaces, cx);
    }

    fn answer_same(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clashes) = self.clashes() else {
            return;
        };
        let project = clashes.project;
        let count = if clashes.all { clashes.files.len() } else { 1 };
        let files: Vec<_> = clashes.files.drain(..count).collect();
        let done = clashes.files.is_empty();
        for (mut file, old) in files {
            match answer {
                Answer::KeepBoth => {
                    let taken: HashSet<String> = {
                        let model = self.engine.model();
                        let there = model.documents(project).into_iter();
                        there
                            .filter(|other| other.folder == file.folder)
                            .map(|other| other.name.to_lowercase())
                            .collect()
                    };
                    file.name =
                        free_file_name(&file.name, |name| taken.contains(&name.to_lowercase()));
                    self.send_doc(project, file, None, cx);
                }
                Answer::Replace => self.send_doc(project, file, Some(old), cx),
                Answer::Skip => {}
            }
        }
        if done {
            self.close_file_popup(window, cx);
        }
        cx.notify();
    }
}

/// "There is already a file called home.png here": keep both, replace it, or skip it.
pub(in crate::views) fn same_dialog(
    this: &Workspace,
    (clashes, ends): (&Clashes, &Ends),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (file, _) = clashes.files.front()?;
    let place = match file.folder {
        Some(id) => this
            .engine
            .model()
            .folder(id)
            .map(|folder| folder.name.clone()),
        None => None,
    };
    let title = "This name is taken";
    let place = place.map_or_else(String::new, |place| format!(" in {place}"));
    let text = SharedString::from(format!(
        "There is already a file called \u{201c}{}\u{201d}{place}.",
        file.name
    ));
    let more = clashes.files.len() - 1;
    let words = div()
        .id("same-name")
        .role(Role::Alert)
        .aria_label(format!("{title}. {text}"))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(17.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_size(px(13.5))
                .line_height(px(20.))
                .text_color(page.tx2)
                .child(text),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child("Replace moves the old one to the trash."),
        );
    let answer = |answer: Answer| {
        move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.answer_same(answer, window, cx);
        }
    };
    let foot = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(10.))
        .py(px(12.))
        .px(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .child(
            kit::button("same-skip", "Skip", page, answer(Answer::Skip), cx)
                .track_focus(&ends.first)
                .child("Skip"),
        )
        .child(
            kit::button("same-replace", "Replace", page, answer(Answer::Replace), cx)
                .child("Replace"),
        )
        .child(
            kit::primary("same-keep", "Keep both", page, answer(Answer::KeepBoth), cx)
                .track_focus(&ends.last)
                .child("Keep both"),
        );
    let body = div()
        .flex()
        .flex_col()
        .child(
            div()
                .p(px(20.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(words)
                .children((more > 0).then(|| for_all(clashes.all, more, page, cx))),
        )
        .child(foot);
    let frame = kit::Dialog {
        id: "same-name-dialog",
        label: title.into(),
        width: 440.,
        top: 0.2,
        stays: true,
    };
    Some(frame.show(ends, body, page, window, cx))
}

/// "Do this for the 4 others too".
fn for_all(
    on: bool,
    more: usize,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let text = match more {
        1 => "Do this for the other one too".to_owned(),
        more => format!("Do this for the {more} others too"),
    };
    div()
        .id("same-all")
        .debug_selector(|| "same-all".to_owned())
        .role(Role::CheckBox)
        .aria_label(text.clone())
        .aria_toggled(Toggled::from(on))
        .tab_index(0)
        .min_h(px(28.))
        .px(px(4.))
        .ml(px(-4.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|line| line.border_color(tokens::FOCUS_RING))
        .clickable()
        .text_size(px(13.))
        .text_color(page.tx2)
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(clashes) = this.clashes() {
                clashes.all = !clashes.all;
                cx.notify();
            }
        }))
        .child(tick_box(Toggled::from(on), page))
        .child(text)
}
