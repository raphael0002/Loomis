//! The foot of a list that comes in pages: which rows show of how many, how many a page holds, and
//! a way to each page.
use std::ops::Range;

use domain::grouped;
use gpui_kit::{
    App, Div, FontWeight, Global, Role, SharedString, Stateful, Toggled, Window, div, prelude::*,
    transparent_black,
};

use super::{Workspace, people::kit};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens::PageColors},
};

/// How many rows a page may hold. A list that fits the smallest needs no foot.
const SIZES: [u16; 3] = [25, 50, 100];

/// How many pages are all named, and how many places their numbers take when there are more.
const NAMED: u32 = 7;

/// The size chosen last, which the next list starts with.
struct RowsPerPage(u16);

impl Global for RowsPerPage {}

/// Which page of a list shows, the first being 0, and how many rows a page holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Paging {
    page: u32,
    size: u16,
}

impl Paging {
    pub(super) fn first(cx: &App) -> Self {
        let size = cx
            .try_global::<RowsPerPage>()
            .map_or(SIZES[1], |rows| rows.0);
        Self { page: 0, size }
    }

    pub(super) const fn size(self) -> u16 {
        self.size
    }

    pub(super) const fn is_first(self) -> bool {
        self.page == 0
    }

    pub(super) fn restart(&mut self) {
        self.page = 0;
    }

    /// How many rows the pages before this one hold.
    pub(super) fn skip(self) -> u32 {
        self.page.saturating_mul(self.size.into())
    }

    fn pages(self, total: u32) -> u32 {
        total.div_ceil(self.size.into()).max(1)
    }

    /// The same page, or the last one of a list that has become shorter.
    pub(super) fn within(self, total: u32) -> Self {
        Self {
            page: self.page.min(self.pages(total) - 1),
            ..self
        }
    }

    /// The rows it shows.
    pub(super) fn range(self, total: u32) -> Range<u32> {
        let from = self.skip().min(total);
        from..from.saturating_add(self.size.into()).min(total)
    }

    /// The page of another size that has the first row of this one.
    fn resized(self, size: u16) -> Self {
        Self {
            page: self.skip() / u32::from(size),
            size,
        }
    }
}

/// The pages to name, `None` for those left out: always as many, so that no button moves from
/// under the pointer.
fn numbers(at: u32, pages: u32) -> Vec<Option<u32>> {
    let last = pages.saturating_sub(1);
    if pages <= NAMED {
        (0..pages).map(Some).collect()
    } else if at < 4 {
        (0..5).map(Some).chain([None, Some(last)]).collect()
    } else if at + 4 > last {
        let end = (last - 4..=last).map(Some);
        [Some(0), None].into_iter().chain(end).collect()
    } else {
        let near = (at - 1..=at + 1).map(Some);
        let near = [Some(0), None].into_iter().chain(near);
        near.chain([None, Some(last)]).collect()
    }
}

/// Shows another page of a list.
pub(super) type Turn = fn(&mut Workspace, Paging, &mut Context<Workspace>);

/// A list with pages: what its buttons' ids start with, and what its rows are called.
#[derive(Clone, Copy)]
pub(super) struct Listed {
    pub(super) id: &'static str,
    pub(super) rows: &'static str,
    pub(super) turn: Turn,
}

/// The foot under `total` rows; none for a short list. A `narrow` one names only its own page.
pub(super) fn foot(
    list: Listed,
    (paging, total): (Paging, u32),
    narrow: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if total <= SIZES[0].into() {
        return None;
    }
    let paging = paging.within(total);
    let (pages, shown) = (paging.pages(total), paging.range(total));
    let (first, end) = (grouped((shown.start + 1).into()), grouped(shown.end.into()));
    let all = grouped(total.into());
    let said = format!("{first} to {end} of {all} {}", list.rows);
    let range = div()
        .id(SharedString::from(format!("{}-range", list.id)))
        .role(Role::Status)
        .aria_label(said)
        .whitespace_nowrap()
        .child(format!("{first}\u{2013}{end} of {all}"));
    let sizes = sizes(list, paging, page, cx);
    let to = move |at: u32| Paging { page: at, ..paging };
    let named: Vec<_> = (numbers(paging.page, pages).into_iter())
        .filter(|_| !narrow)
        .map(|at| match at {
            Some(at) => {
                let id = format!("{}-page-{}", list.id, at + 1);
                let label = format!("Page {} of {pages}", at + 1);
                let turn = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
                    (list.turn)(this, to(at), cx);
                };
                let look = Look::choice(at == paging.page);
                let button = place(id, label, look, page, turn, cx);
                button.child(grouped((at + 1).into())).into_any_element()
            }
            None => div()
                .w(px(32.))
                .flex_none()
                .text_center()
                .child("…")
                .into_any_element(),
        })
        .collect();
    let own = narrow.then(|| {
        let text = format!("Page {} of {pages}", paging.page + 1);
        div().px(px(6.)).whitespace_nowrap().child(text)
    });
    let previous = paging.page.checked_sub(1);
    let next = Some(paging.page + 1).filter(|next| *next < pages);
    let mut step = |name: &str, icon: Icon, at: Option<u32>| {
        let label = match at {
            Some(_) => format!("{name} page"),
            None => format!("No {} page", name.to_lowercase()),
        };
        // At an end the button stays, so that the keyboard does too, but does nothing.
        let turn = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            if let Some(at) = at {
                (list.turn)(this, to(at), cx);
            }
        };
        let id = format!("{}-{}", list.id, name.to_lowercase());
        let look = at.map_or(Look::End, |_| Look::Step);
        place(id, label, look, page, turn, cx).child(ui::icon(icon, 14., page.tx2))
    };
    let previous = step("Previous", Icon::Back, previous);
    let next = step("Next", Icon::Chevron, next);
    Some(
        div()
            .debug_selector(move || format!("{}-foot", list.id))
            .min_h(px(52.))
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(page.b1)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(20.))
            .gap_y(px(6.))
            .text_size(px(13.))
            .text_color(page.mu)
            .font_features(theme::tabular())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(20.))
                    .gap_y(px(6.))
                    .child(range)
                    .child(sizes),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(previous)
                    .children(own)
                    .children(named)
                    .child(next),
            ),
    )
}

/// How many rows a page may hold.
fn sizes(list: Listed, paging: Paging, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let sizes = SIZES.map(|size| {
        let id = format!("{}-size-{size}", list.id);
        let label = format!("{size} {} a page", list.rows);
        let turn = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            cx.set_global(RowsPerPage(size));
            (list.turn)(this, paging.resized(size), cx);
        };
        let look = Look::choice(size == paging.size);
        place(id, label, look, page, turn, cx).child(size.to_string())
    });
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .child(div().mr(px(6.)).whitespace_nowrap().child("Rows per page"))
        .children(sizes)
}

/// What a button of the foot is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    /// The page or the size that holds, and one that could.
    Chosen,
    Choice,
    /// To the page beside this one, and the same where there is none.
    Step,
    End,
}

impl Look {
    const fn choice(holds: bool) -> Self {
        if holds { Self::Chosen } else { Self::Choice }
    }
}

fn place(
    id: String,
    label: String,
    look: Look,
    page: &PageColors,
    turn: impl kit::Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (hov, on) = (page.hov, look == Look::Chosen);
    kit::pressable(id.into(), label.into(), turn, cx)
        .when(on || look == Look::Choice, |button| {
            button.aria_toggled(Toggled::from(on))
        })
        .h(px(32.))
        .min_w(px(32.))
        .px(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .text_color(if on { page.info_fg } else { page.tx2 })
        .font_weight(if on {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .map(|button| match look {
            Look::Chosen => button.bg(page.info_bg),
            Look::Choice | Look::Step => button.hover(move |button| button.bg(hov)),
            Look::End => button.opacity(0.4).cursor_default(),
        })
}

#[cfg(test)]
mod tests;
