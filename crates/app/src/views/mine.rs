//! Home (G then H) and My tasks (G then M): this person's tasks across every project. Home picks
//! out what needs them now and shows how each project is coming along (`home.rs`); My tasks lists
//! or boards everything of theirs (`mine/`). J/K move, Enter opens the task in its project, Esc
//! closes.
mod board;
pub(super) mod menu;
mod page;
pub(super) mod task;
mod work;

use std::collections::{HashMap, HashSet};

use domain::{IssueId, Layout, ProjectId};
use gpui_kit::{
    AnyElement, Bounds, FocusHandle, Pixels, Role, ScrollHandle, Stateful, Window, div, point,
    prelude::*, size,
};

use super::{
    Dismiss, OpenHome, OpenMyIssues, Workspace,
    home::{self, Home},
};
use crate::{scale::px, theme, ui::tokens};
use work::Work;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Home,
    MyIssues,
}

pub(super) struct Screen {
    kind: Kind,
    /// The screen itself, focused while it has no rows, so its keys still work.
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    rows: HashMap<Target, FocusHandle>,
    /// The rows' one tab stop: the focused row, else the first.
    roving: Option<Target>,
    /// The row last seen focused, so the page scrolls to one only when the focus moves.
    here: Option<IssueId>,
    /// What Home alone keeps.
    pub(super) home: Option<Home>,
    /// What My tasks alone keeps.
    work: Option<Work>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Target {
    Issue(IssueId),
    Project(ProjectId),
}

impl Target {
    fn issue(self) -> Option<IssueId> {
        match self {
            Self::Issue(id) => Some(id),
            Self::Project(_) => None,
        }
    }
}

/// Opening either screen from anywhere.
pub(super) fn actions(
    root: Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> Stateful<gpui_kit::Div> {
    root.on_action(
        cx.listener(|this, _: &OpenHome, window, cx| this.open_mine(Kind::Home, window, cx)),
    )
    .on_action(cx.listener(|this, _: &OpenMyIssues, window, cx| {
        this.open_mine(Kind::MyIssues, window, cx);
    }))
}

impl Workspace {
    pub(super) fn open_mine(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.close_people(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.mine.as_ref().map(|screen| screen.kind) != Some(kind) {
            self.close_picker(window, cx);
            self.close_reply(cx);
            self.mine = Some(Screen {
                kind,
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                rows: HashMap::new(),
                roving: None,
                here: None,
                home: (kind == Kind::Home).then(|| Home::new(window, cx)),
                work: (kind == Kind::MyIssues).then(|| Work::new(window, cx)),
            });
        }
        // Pressed again while open, the focused row stays.
        if let Some(screen) = &self.mine
            && !screen.focus.contains_focused(window, cx)
        {
            screen.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Whether `kind` is the open screen.
    pub(super) fn showing(&self, kind: Kind) -> bool {
        self.mine.as_ref().is_some_and(|screen| screen.kind == kind)
    }

    /// Whether tasks are selected on the page, so its bulk bar floats over the foot.
    pub(super) fn choosing_tasks(&self) -> bool {
        let listed = self.layout == Layout::List && !self.screen_open();
        self.work().is_some_and(|work| !work.chosen.is_empty())
            || self.picking()
            || (listed && !self.list.chosen.is_empty())
    }

    /// True if Home or My tasks was open; the issues come back.
    pub(super) fn close_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A reply's thread goes with it.
        self.close_reply(cx);
        if self.mine.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// Gives the keys back to the page itself.
    pub(super) fn focus_mine(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(screen) = &self.mine {
            screen.focus.focus(window, cx);
        }
    }

    fn focused_line(&self, window: &Window) -> Option<Target> {
        self.mine
            .as_ref()?
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(target, _)| *target)
    }

    /// J/K and ↑/↓ on Home or My tasks, through every group in order.
    pub(super) fn step_mine(&mut self, rows: isize, window: &mut Window, cx: &mut Context<Self>) {
        let order = if self.showing(Kind::Home) {
            self.home_order()
        } else {
            self.work_order(cx)
        };
        let at = self
            .focused_line(window)
            .and_then(|target| order.iter().position(|t| *t == target));
        let next = match at {
            Some(at) => at
                .saturating_add_signed(rows)
                .min(order.len().saturating_sub(1)),
            None => 0,
        };
        let Some(target) = order.get(next).copied() else {
            return;
        };
        self.reveal_card(target, cx);
        if let Some(screen) = &mut self.mine {
            screen
                .rows
                .entry(target)
                .or_insert_with(|| cx.focus_handle())
                .focus(window, cx);
        }
        // The row may be out of view and not drawn yet.
        cx.notify();
    }

    /// Enter or a click: an issue opens in its project with its panel; a project opens.
    pub(super) fn open_line(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (project, issue) = match target {
            Target::Issue(issue) => {
                let Some(project) = self.engine.model().issue(issue).map(|row| row.project) else {
                    return;
                };
                (project, Some(issue))
            }
            Target::Project(project) => (project, None),
        };
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.select_project(project, window, cx);
        if let Some(issue) = issue {
            self.open_panel(issue, window, cx);
        }
    }
}

impl Screen {
    pub(super) fn kind(&self) -> Kind {
        self.kind
    }

    /// Drops the focus handles of rows no longer shown, keeping the keys working if the focused
    /// row was one, and picks the row that is the screen's one tab stop: the focused one, else
    /// the first.
    pub(super) fn settle(
        &mut self,
        order: &[Target],
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let present: HashSet<Target> = order.iter().copied().collect();
        // A row that left (done, reassigned) takes its focus along; the screen keeps the keys.
        let lost = self
            .rows
            .iter()
            .any(|(target, focus)| !present.contains(target) && focus.is_focused(window));
        self.rows.retain(|target, _| present.contains(target));
        if lost {
            self.focus.focus(window, cx);
        }
        self.roving = self
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(target, _)| *target)
            .or_else(|| order.first().copied());
    }

    /// `target`'s row handle, the screen's one tab stop when it is the roving one.
    pub(super) fn row_focus(&mut self, target: Target, cx: &mut Context<Workspace>) -> FocusHandle {
        self.rows
            .entry(target)
            .or_insert_with(|| cx.focus_handle())
            .clone()
            .tab_stop(self.roving == Some(target))
    }

    /// The focused row's place in `ids`, drawn from `list`'s top; a row the keys have just moved
    /// to is scrolled into view.
    fn follow(
        &mut self,
        ids: &[IssueId],
        list: Bounds<Pixels>,
        height: Pixels,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> Option<usize> {
        let at = ids.iter().position(|id| {
            self.rows
                .get(&Target::Issue(*id))
                .is_some_and(|focus| focus.is_focused(window))
        })?;
        let row = Bounds::new(
            point(list.left(), list.top() + height * at),
            size(list.size.width, height),
        );
        self.reveal(ids[at], row, window, cx);
        Some(at)
    }

    /// Scrolls the page, and the board sideways, to the row or card at `place` when the keys have
    /// just moved to it.
    fn reveal(
        &mut self,
        id: IssueId,
        place: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) {
        let moved = self.here.replace(id) != Some(id);
        if !moved || !window.last_input_was_keyboard() {
            return;
        }
        // How far `start..end` is outside `from..to`; the start wins when it cannot all fit.
        let by = |start: Pixels, end: Pixels, from: Pixels, to: Pixels| {
            if start < from {
                from - start
            } else {
                (to - end).min(px(0.)).max(from - start)
            }
        };
        let view = self.scroll.bounds();
        let down = by(place.top(), place.bottom(), view.top(), view.bottom());
        let board = self.work.as_ref().filter(|work| work.board);
        let side = board.map_or(px(0.), |work| {
            let view = work.across.bounds();
            let side = by(place.left(), place.right(), view.left(), view.right());
            let offset = work.across.offset();
            work.across.set_offset(point(offset.x + side, offset.y));
            side
        });
        if down != px(0.) || side != px(0.) {
            let offset = self.scroll.offset();
            self.scroll.set_offset(point(offset.x, offset.y + down));
            // This frame is laid out already, and a notify while drawing is dropped.
            let workspace = cx.entity_id();
            cx.defer(move |cx| cx.notify(workspace));
        }
    }
}

/// Home or My tasks in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let kind = this.mine.as_ref()?.kind;
    let (name, page) = match kind {
        Kind::Home => ("Home", home::render(this, &p, window, cx)?),
        Kind::MyIssues => ("My tasks", page::render(this, &p, window, cx)?),
    };
    let focus = this.mine.as_ref()?.focus.clone();
    let region = div()
        .id("mine")
        .key_context("Mine")
        .track_focus(&focus)
        .role(Role::Region)
        .aria_label(name)
        .flex_1()
        .min_w_0()
        .h_full()
        // Home's parts change theme one by one, over the page's own fill.
        .when(kind == Kind::MyIssues, |region| {
            region.bg(tokens::page(p.mode).bg)
        })
        .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
            if !this.leave_home_field(window, cx) && !this.leave_work(window, cx) {
                cx.propagate();
            }
        }));
    let region = task::row_actions(region, cx);
    let region = if kind == Kind::MyIssues {
        page::keys(region, cx)
    } else {
        region
    };
    Some(region.child(page).into_any_element())
}
