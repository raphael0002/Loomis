//! What the page's search finds inside the project's files, under those found by name.
use domain::file_words;
use gpui_kit::{Context, FontWeight, Role, SharedString, Stateful, Task, div, prelude::*};
use protocol::{FileHit, FileHits, FileSearch};

use super::{super::Workspace, Screen};
use crate::{
    scale::px,
    ui::{self, tokens::PageColors},
    views::{
        files::{Item, line, place, tile},
        people::kit as parts,
    },
};

/// How many are listed; more words find fewer.
const MOST: usize = 12;

/// The files with the searched words in them, as the server last answered.
#[derive(Default)]
pub(super) struct Inside {
    hits: Vec<FileHit>,
    more: bool,
    looking: Option<Task<()>>,
}

impl Screen {
    /// Those that pass the filters of the page too.
    fn found_inside(&self) -> impl Iterator<Item = &FileHit> {
        self.inside.hits.iter().filter(|hit| {
            self.kind.is_none_or(|kind| kind == hit.file.kind)
                && self.person.is_none_or(|person| person == hit.file.uploader)
        })
    }

    /// Whether anything is listed, or may still come.
    pub(super) fn has_inside(&self) -> bool {
        self.inside.looking.is_some() || self.found_inside().next().is_some()
    }
}

impl Workspace {
    /// Asks for the project's files with the searched words in them.
    pub(super) fn look_inside_docs(&mut self, cx: &mut Context<Self>) {
        let online = self.online();
        let (Some(screen), Some(project)) = (&mut self.docs, self.selected) else {
            return;
        };
        screen.inside = Inside::default();
        if !online || file_words(&screen.query).is_none() {
            return;
        }
        let asked = FileSearch {
            text: screen.query.clone(),
            project: Some(project),
            file: None,
        };
        let done = |this: &mut Self, found: Option<FileHits>, _: &mut Context<Self>| {
            if let Some(screen) = &mut this.docs {
                let (hits, more) = found
                    .map(|found| (found.hits, found.more))
                    .unwrap_or_default();
                screen.inside = Inside {
                    hits,
                    more,
                    looking: None,
                };
            }
        };
        let looking = self.look_in_files(asked, done, cx);
        if let Some(screen) = &mut self.docs {
            screen.inside.looking = Some(looking);
        }
    }
}

/// The found files, each with the line round the words. `None` while there are none.
pub(super) fn render(
    this: &mut Workspace,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<gpui_kit::Div>> {
    let screen = this.docs.as_ref()?;
    let all: Vec<FileHit> = screen.found_inside().cloned().collect();
    let more = screen.inside.more || all.len() > MOST;
    if all.is_empty() {
        return None;
    }
    let others: Vec<Item> = (all.iter())
        .filter_map(|hit| Item::listed(&hit.file))
        .collect();
    let rows: Vec<_> = (all.iter().take(MOST).enumerate())
        .filter_map(|(at, hit)| row(this, (at, hit), &others, page, cx))
        .collect();
    let head = div()
        .px(px(16.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx2)
        .child("Inside files")
        .when(more, |head| {
            head.child(
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(page.mu)
                    .child("The best matches. Add a word to find fewer."),
            )
        });
    Some(
        parts::card(page)
            .id("docs-inside")
            .role(Role::List)
            .aria_label("Inside files")
            .overflow_hidden()
            .child(head)
            .children(rows),
    )
}

fn row(
    this: &mut Workspace,
    (at, hit): (usize, &FileHit),
    others: &[Item],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<gpui_kit::Div>> {
    let item = Item::listed(&hit.file)?;
    let place = place(&this.engine.model(), &hit.file);
    let place = if hit.page > 1 {
        format!("Page {} \u{b7} {place}", hit.page)
    } else {
        place
    };
    let words: String = hit.line.iter().map(|piece| piece.text.as_str()).collect();
    let label: SharedString = format!("Open {}, {place}, {words}", hit.file.name).into();
    let art = tile(this, &item, (32., 8.), page, cx);
    let (hit, others) = (hit.clone(), others.to_vec());
    let (name, pieces) = (hit.file.name.clone(), hit.line.clone());
    let id = SharedString::from(format!("docs-inside-{at}"));
    let press = move |this: &mut Workspace, window: &mut gpui_kit::Window, cx: &mut Context<_>| {
        this.preview_found(&hit.file, hit.page, others.clone(), window, cx);
    };
    Some(
        parts::pressable(id.clone(), label, press, cx)
            .w_full()
            .justify_start()
            .gap(px(12.))
            .px(px(16.))
            .py(px(9.))
            .border_t_1()
            .border_color(page.b1)
            .child(ui::hover_fill(
                SharedString::from(format!("{id}-fill")),
                0.,
                page.soft.opacity(0.),
                page.soft,
            ))
            .child(art)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_color(page.tx).child(name))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(page.mu)
                            .child(line(&pieces, page.tx)),
                    ),
            )
            .child(
                div()
                    .max_w(px(260.))
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(page.mu)
                    .child(place),
            ),
    )
}
