//! Words found inside files: the line they stand in, and the preview at their page.
use std::time::Duration;

use client::Model;
use gpui_kit::{Context, FontWeight, HighlightStyle, Rgba, StyledText, Task, Window};
use protocol::{FileEntry, FileHits, FileSearch, HitPiece};

use super::{From, Item};
use crate::views::{Workspace, chat::channel_title, planning::issue_key};

/// How long typing rests before the server is asked.
const TYPING: Duration = Duration::from_millis(220);

/// "WEB-12 Fix the login", "Documents · Website", "#design".
pub(in crate::views) fn place(model: &Model, file: &FileEntry) -> String {
    if let Some(issue) = file.issue.and_then(|id| model.issue(id)) {
        return format!("{} {}", issue_key(model, issue), issue.title);
    }
    if let Some(project) = file.project.and_then(|id| model.project(id)) {
        return if file.issue.is_some() {
            project.name.clone()
        } else {
            format!("Documents · {}", project.name)
        };
    }
    let channel = file.channel.and_then(|id| model.channel(id));
    channel.map_or_else(|| "A chat".to_owned(), |row| channel_title(model, row))
}

/// The line round the words, with these in `ink`.
pub(in crate::views) fn line(pieces: &[HitPiece], ink: Rgba) -> StyledText {
    let mut text = String::new();
    let mut marks = Vec::new();
    for piece in pieces {
        let from = text.len();
        // A line of a file may break; it is shown as one.
        text.extend(
            piece
                .text
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c }),
        );
        if piece.found {
            let style = HighlightStyle {
                color: Some(ink.into()),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..HighlightStyle::default()
            };
            marks.push((from..text.len(), style));
        }
    }
    StyledText::new(text).with_highlights(marks)
}

impl Workspace {
    /// Looks for words inside the files one may open, once typing rests. `done` gets `None` when
    /// the server could not be asked. Dropping the task drops the answer.
    pub(in crate::views) fn look_in_files(
        &mut self,
        asked: FileSearch,
        done: impl FnOnce(&mut Self, Option<FileHits>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let answer = this.update(cx, |this, _| {
                this.engine.ask(async move |auth, token, workspace| {
                    auth.file_search(&token, workspace, &asked).await
                })
            });
            let Ok(answer) = answer else {
                return;
            };
            let hits = answer.await.ok().and_then(Result::ok);
            // The window may be gone, and nobody waits for the answer then.
            let _ = this.update(cx, |this, cx| {
                done(this, hits, cx);
                cx.notify();
            });
        })
    }

    /// Opens a found file where the words are, the others found beside it.
    pub(in crate::views) fn preview_found(
        &mut self,
        file: &FileEntry,
        page: u32,
        others: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = Item::listed(file) {
            self.preview_among(&item, From::Chat(others), window, cx);
            if let Some(viewer) = &mut self.files.viewer {
                viewer.open_at(page);
            }
        }
    }
}
