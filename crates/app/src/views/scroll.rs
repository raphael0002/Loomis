//! Page up, page down, Home and End scroll the open page, or the details sheet while it is open.
use gpui_kit::{Div, ListOffset, ListState, Pixels, ScrollHandle, Stateful, point, prelude::*};

use super::{
    Layout, PageDown, PageEnd, PageStart, PageUp, Workspace, chat, inbox, list, mine::Kind,
};
use crate::scale::px;

/// How much of the view a page key moves, so a line or two stays to read on from.
const STEP: f32 = 0.9;

#[derive(Clone, Copy)]
enum To {
    Up,
    Down,
    Start,
    End,
}

/// What scrolls: a plain page, or a list that draws only the rows in view, with a row's height.
enum Page {
    Whole(ScrollHandle),
    Rows(ListState, f32),
}

impl Page {
    fn go(&self, to: To) {
        match self {
            Self::Whole(scroll) => {
                let (now, most) = (scroll.offset(), scroll.max_offset().y);
                let step = scroll.bounds().size.height * STEP;
                let y = match to {
                    To::Up => now.y + step,
                    To::Down => now.y - step,
                    To::Start => Pixels::ZERO,
                    To::End => -most,
                };
                scroll.set_offset(point(now.x, y.clamp(-most, Pixels::ZERO)));
            }
            Self::Rows(rows, height) => {
                // The list forgets the height of rows not drawn yet when its width changes, and
                // would count them as nothing.
                let rows = rows.clone().with_uniform_item_height(px(*height));
                let step = rows.viewport_bounds().size.height * STEP;
                match to {
                    To::Up => rows.scroll_by(-step),
                    To::Down => rows.scroll_by(step),
                    To::Start => rows.scroll_to(ListOffset::default()),
                    To::End => rows.scroll_to_end(),
                }
            }
        }
    }
}

/// The line that is a list's one Tab stop: `wanted` while it is in view, else the first row in
/// view. Lines out of view are not drawn, so Tab would pass the whole list.
pub(super) fn tab_line(
    list: &ListState,
    wanted: Option<usize>,
    height: f32,
    is_row: impl Fn(usize) -> bool,
) -> Option<usize> {
    let (view, top) = (list.viewport_bounds(), list.logical_scroll_top().item_ix);
    // Sent to its end and not laid out since: the last row is the one sure to be in view.
    if top >= list.item_count() {
        return (0..list.item_count()).rev().find(|line| is_row(*line));
    }
    let in_view = |line: &usize| match list.bounds_for_item(*line) {
        Some(row) => row.intersects(&view),
        // Not measured since the lines last changed.
        None => {
            *line >= top
                && (view.is_empty() || px(height) * line.saturating_sub(top) < view.size.height)
        }
    };
    let first = || (top..list.item_count()).find(|line| is_row(*line));
    wanted.filter(in_view).or_else(first)
}

impl Workspace {
    /// The open page's scroll, or the open sheet's, when all of it is drawn.
    pub(super) fn whole_page(&self) -> Option<&ScrollHandle> {
        // A sheet can stay open, unseen, behind another page.
        let sheet = self.panel.as_ref();
        let sheet = sheet.filter(|_| self.sheet_fits() && self.panel_shown());
        let pages = [
            sheet.map(|panel| &panel.scroll),
            self.people.as_ref().map(|page| &page.scroll),
            self.work.as_ref().map(|page| &page.scroll),
            self.insights.as_ref().map(|page| &page.scroll),
            self.mine
                .as_ref()
                .filter(|page| page.kind() == Kind::Home)
                .map(|page| &page.scroll),
            self.reports.as_ref().map(|page| &page.scroll),
            self.timesheet.as_ref().map(|page| &page.scroll),
            self.github.as_ref().map(|page| &page.walk.scroll),
            self.docs.as_ref().map(|page| &page.walk.scroll),
            self.backlog.as_ref().map(|page| &page.walk.scroll),
            self.sprints.as_ref().map(|page| &page.walk.scroll),
            self.milestones.as_ref().map(|page| &page.walk.scroll),
            self.subscriptions.as_ref().map(|page| &page.walk.scroll),
            self.triage.as_ref().map(|page| &page.scroll),
        ];
        pages.into_iter().flatten().next()
    }

    /// `None` on the board and on Time & budget, whose parts scroll one by one.
    fn page_scroll(&self) -> Option<Page> {
        if let Some(scroll) = self.whole_page() {
            return Some(Page::Whole(scroll.clone()));
        }
        if self.chat_shown() {
            return self.chat_log().map(|log| Page::Rows(log, chat::ROW));
        }
        if let Some(inbox) = &self.inbox {
            return Some(Page::Rows(inbox.scroll.clone(), inbox::ROW));
        }
        if let Some(timeline) = &self.timeline {
            let rows = timeline.scroll.0.borrow().base_handle.clone();
            return Some(Page::Whole(rows));
        }
        let shown = self.shown_layout() == Some(Layout::List);
        shown.then(|| Page::Rows(self.list.scroll.clone(), list::ISSUE_ROW))
    }

    fn scroll_page(&self, to: To, cx: &mut Context<Self>) {
        if self.dialog.is_some()
            || self.issue_dialog.is_some()
            || self.completing()
            || self.title_menu.kind().is_some()
        {
            return;
        }
        if let Some(page) = self.page_scroll() {
            page.go(to);
            cx.notify();
        }
    }
}

/// The keys inside `part`, which scrolls on its own beside the page: they move it, not the page.
pub(super) fn keys(
    part: Stateful<Div>,
    scroll: &ScrollHandle,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let go = |to| {
        let page = Page::Whole(scroll.clone());
        move |cx: &mut Context<Workspace>| {
            page.go(to);
            cx.notify();
        }
    };
    let [up, down, start, end] = [To::Up, To::Down, To::Start, To::End].map(go);
    part.on_action(cx.listener(move |_, _: &PageUp, _, cx| up(cx)))
        .on_action(cx.listener(move |_, _: &PageDown, _, cx| down(cx)))
        .on_action(cx.listener(move |_, _: &PageStart, _, cx| start(cx)))
        .on_action(cx.listener(move |_, _: &PageEnd, _, cx| end(cx)))
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &PageUp, _, cx| this.scroll_page(To::Up, cx)))
        .on_action(cx.listener(|this, _: &PageDown, _, cx| this.scroll_page(To::Down, cx)))
        .on_action(cx.listener(|this, _: &PageStart, _, cx| this.scroll_page(To::Start, cx)))
        .on_action(cx.listener(|this, _: &PageEnd, _, cx| this.scroll_page(To::End, cx)))
}
