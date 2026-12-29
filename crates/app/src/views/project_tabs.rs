//! The tabs under a project's name, the same on each of its pages: Board, List, Timeline, Backlog,
//! Sprints, Milestones, Documents and GitHub. The ones the page has no room for are in More.
use crate::ui::Clickable as _;
use domain::Layout;
use gpui_kit::{
    ClickEvent, Div, FontWeight, Role, SharedString, Stateful, Window, component::tooltip::Tooltip,
    div, prelude::*, transparent_black,
};

use super::{
    Workspace,
    sprints::menu::{self, Look, Mark, Row},
};
use crate::{
    icons::Icon,
    keys,
    scale::px,
    theme::Palette,
    ui::{self, tokens},
};

/// The space between two tabs.
const GAP: f32 = 2.;
/// What More takes at the row's end.
const MORE: f32 = 88.;

/// A page of a project that has a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Board,
    List,
    Timeline,
    Backlog,
    Sprints,
    Milestones,
    Documents,
    Github,
}

pub(super) const TABS: [Tab; 8] = [
    Tab::Board,
    Tab::List,
    Tab::Timeline,
    Tab::Backlog,
    Tab::Sprints,
    Tab::Milestones,
    Tab::Documents,
    Tab::Github,
];

impl Tab {
    /// Its name, its icon and the keys that open it.
    const fn parts(self) -> (&'static str, Icon, &'static str) {
        match self {
            Self::Board => ("Board", Icon::Board, "ctrl-b"),
            Self::List => ("List", Icon::List, "ctrl-b"),
            Self::Timeline => ("Timeline", Icon::Timeline, "g a"),
            Self::Backlog => ("Backlog", Icon::Backlog, "g b"),
            Self::Sprints => ("Sprints", Icon::Sprint, "g s"),
            Self::Milestones => ("Milestones", Icon::Flag, "g e"),
            Self::Documents => ("Documents", Icon::Doc, "g d"),
            Self::Github => ("GitHub", Icon::Github, "ctrl-shift-g"),
        }
    }

    /// The most room it takes: its padding and icon, and 7.6 px for each letter.
    fn width(self) -> f32 {
        let letters = u16::try_from(self.parts().0.len()).unwrap_or(u16::MAX);
        41. + 7.6 * f32::from(letters)
    }
}

/// The tabs that fit in `room`, `now` always among them, and the ones that go into More.
fn split(room: f32, now: Tab) -> (Vec<Tab>, Vec<Tab>) {
    let whole: f32 = TABS.iter().map(|tab| tab.width() + GAP).sum();
    if whole <= room {
        return (TABS.to_vec(), Vec::new());
    }
    let mut left = room - MORE - now.width() - GAP;
    let mut full = false;
    TABS.into_iter().partition(|tab| {
        if *tab == now {
            return true;
        }
        left -= tab.width() + GAP;
        full = full || left < 0.;
        !full
    })
}

impl Workspace {
    /// The tab of the page that is open.
    fn tab(&self) -> Tab {
        if self.github.is_some() {
            Tab::Github
        } else if self.docs.is_some() {
            Tab::Documents
        } else if self.sprints.is_some() {
            Tab::Sprints
        } else if self.milestones.is_some() {
            Tab::Milestones
        } else if self.backlog.is_some() {
            Tab::Backlog
        } else if self.timeline.is_some() {
            Tab::Timeline
        } else if self.layout == Layout::Board {
            Tab::Board
        } else {
            Tab::List
        }
    }

    fn open_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if tab == self.tab() {
            return;
        }
        match tab {
            Tab::Board | Tab::List => {
                self.close_screens(window, cx);
                let layout = if tab == Tab::Board {
                    Layout::Board
                } else {
                    Layout::List
                };
                self.set_layout(layout, window, cx);
                cx.notify();
            }
            Tab::Timeline => self.open_timeline(window, cx),
            Tab::Backlog => self.open_backlog(window, cx),
            Tab::Sprints => self.open_sprints(window, cx),
            Tab::Milestones => self.open_milestones(window, cx),
            Tab::Documents => self.open_docs(window, cx),
            Tab::Github => self.open_github(window, cx),
        }
    }
}

pub(super) fn render(
    this: &mut Workspace,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let now = this.tab();
    let (shown, hidden) = split(this.page_width(window) - 56., now);
    let tabs: Vec<_> = shown
        .into_iter()
        .map(|tab| {
            let (name, icon, keys) = tab.parts();
            piece(
                this,
                (format!("layout-{name}").into(), name),
                tab as usize,
                tab == now,
                p,
            )
            .role(Role::Tab)
            .aria_selected(tab == now)
            .tooltip(move |window, cx| {
                Tooltip::new(format!("{name}, {}", keys::label(keys))).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| this.open_tab(tab, window, cx)))
            .child(ui::icon(
                icon,
                15.,
                if tab == now { page.tx } else { page.mu },
            ))
            .child(name)
        })
        .collect();
    let more = (!hidden.is_empty()).then(|| more(this, hidden, p, cx));
    div()
        .id("layout")
        .role(Role::TabList)
        .aria_label("Pages of the project")
        .flex()
        .gap(px(GAP))
        .border_b_1()
        .border_color(page.b1)
        .children(tabs)
        .children(more)
}

/// One control of the row, with the line under it while it is `on`.
fn piece(
    this: &Workspace,
    (id, name): (SharedString, &'static str),
    at: usize,
    on: bool,
    p: &Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let selector = id.to_string();
    let (ink, hover) = (page.tx, page.hov);
    div()
        .id(id)
        .debug_selector(move || selector)
        .aria_label(name)
        .track_focus(&this.layout_tabs[at])
        .relative()
        .flex_none()
        .h(px(32.))
        .mb(px(6.))
        .px(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if on { page.tx } else { page.mu })
        .clickable()
        .hover(move |tab| tab.text_color(ink).bg(hover))
        .focus_visible(|tab| tab.border_color(tokens::FOCUS_RING))
        .when(on, |tab| {
            tab.child(
                div()
                    .absolute()
                    .left(px(8.))
                    .right(px(8.))
                    .bottom(px(-8.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(page.acc),
            )
        })
}

fn more(this: &mut Workspace, hidden: Vec<Tab>, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let id = "layout-More";
    let button = piece(this, (id.into(), "More pages"), TABS.len(), false, p)
        .role(Role::Button)
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_menu(&id.into(), event, window, cx);
        }))
        .child("More")
        .child(ui::icon(Icon::ChevronDown, 12., tokens::page(p.mode).mu));
    let look = Look {
        title: "More pages".into(),
        width: 210.,
        right: false,
        under: 34.,
    };
    let rows = |_: &Workspace| {
        let row = |tab: Tab| {
            let (name, icon, keys) = tab.parts();
            Row::new(name, move |this, window, cx| this.open_tab(tab, window, cx))
                .mark(Mark::Icon(icon))
                .hint(keys::label(keys))
        };
        hidden.into_iter().map(row).collect()
    };
    let menu = menu::under(this, id, &look, rows, p, cx);
    div().relative().child(button).children(menu)
}

#[cfg(test)]
mod tests;
