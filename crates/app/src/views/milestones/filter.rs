//! Finding one milestone or release among many: the search, which ones show, and their order.
use std::{
    cmp::{Ordering, Reverse},
    rc::Rc,
};

use domain::{Day, Reach};
use gpui_kit::{ClickEvent, Div, FocusHandle, FontWeight, Window, div, prelude::*};

use super::{Planned, Screen, Workspace};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
    views::sprints::{
        kit,
        menu::{self, Look, Row},
    },
};

/// More reached ones than this start folded away: they are history.
const REACHED_SHOWN: usize = 5;

/// Which ones show.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Show {
    All,
    Open,
    Late,
    Done,
}

const SHOWS: [(Show, &str, &str); 4] = [
    (Show::All, "All", "milestones-show-all"),
    (Show::Open, "Open", "milestones-show-open"),
    (Show::Late, "Late", "milestones-show-late"),
    (Show::Done, "Done", "milestones-show-done"),
];

impl Show {
    fn holds(self, reach: Reach) -> bool {
        match self {
            Self::All => true,
            Self::Open => reach != Reach::Reached,
            Self::Late => reach == Reach::Late,
            Self::Done => reach == Reach::Reached,
        }
    }
}

/// How each group is sorted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    Soonest,
    Latest,
    Name,
    LeastDone,
}

const ORDERS: [(Order, &str); 4] = [
    (Order::Soonest, "Soonest first"),
    (Order::Latest, "Latest first"),
    (Order::Name, "Name"),
    (Order::LeastDone, "Least done first"),
];

impl Order {
    fn name(self) -> &'static str {
        let found = ORDERS.iter().find(|(each, _)| *each == self);
        found.map_or("Soonest first", |(_, name)| *name)
    }

    fn compare(self, one: &Planned, other: &Planned) -> Ordering {
        let soonest = |one: &Planned| {
            // The newest release first.
            let went = one.row.released.map(|day| Reverse(day.days()));
            (went, one.row.target.map_or(i32::MAX, Day::days))
        };
        let latest = |one: &Planned| {
            let went = one.row.released.map(Day::days);
            (went, Reverse(one.row.target.map_or(i32::MIN, Day::days)))
        };
        match self {
            Self::Soonest => soonest(one).cmp(&soonest(other)),
            Self::Latest => latest(one).cmp(&latest(other)),
            Self::Name => (one.row.name.to_lowercase()).cmp(&other.row.name.to_lowercase()),
            // done / total against done / total, without dividing.
            Self::LeastDone => {
                let share =
                    |one: &Planned, by: &Planned| u64::from(one.done) * u64::from(by.total.max(1));
                share(one, other).cmp(&share(other, one))
            }
        }
    }
}

/// One heading and what shows under it.
pub(super) struct Section {
    pub(super) reach: Reach,
    pub(super) count: usize,
    /// Whether its rows show.
    pub(super) open: bool,
    pub(super) rows: Vec<Rc<Planned>>,
}

impl Screen {
    fn lets(&self, one: &Planned) -> bool {
        self.show.holds(one.reach)
            && (self.query.is_empty()
                || one.row.name.to_lowercase().contains(&self.query)
                || one.row.description.to_lowercase().contains(&self.query))
    }

    /// What shows of `all`, late ones first and the reached ones last. What somebody looks for is
    /// never folded away.
    pub(super) fn sections(&self, all: &[Rc<Planned>]) -> Vec<Section> {
        let mut shown: Vec<_> = all.iter().filter(|one| self.lets(one)).cloned().collect();
        shown.sort_by(|a, b| (a.reach.cmp(&b.reach)).then_with(|| self.order.compare(a, b)));
        let looks = self.show == Show::Done || !self.query.is_empty();
        shown
            .chunk_by(|a, b| a.reach == b.reach)
            .filter_map(|rows| {
                let (reach, count) = (rows.first()?.reach, rows.len());
                let many = reach == Reach::Reached && count > REACHED_SHOWN;
                let folded = self.folds.get(&reach).copied().unwrap_or(many);
                Some(Section {
                    reach,
                    count,
                    open: looks || !folded,
                    rows: rows.to_vec(),
                })
            })
            .collect()
    }
}

/// The search, which ones show with how many there are of each, and the order.
pub(super) fn bar(
    this: &mut Workspace,
    all: &[Rc<Planned>],
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<Div> {
    let page = tokens::page(p.mode);
    // All of it stays on one row in a narrow page.
    let tight = this.page_width(window) < 900.;
    let sort = sort_button(this, tight, p, cx);
    let Some(screen) = &this.milestones else {
        return Vec::new();
    };
    let search = kit::search_field(
        ("milestones-search", "Search by name"),
        (&screen.search, if tight { 130. } else { 200. }),
        window,
        &page,
        cx,
    );
    let tabs = SHOWS
        .iter()
        .zip(&screen.shows)
        .map(|((show, name, id), focus)| {
            let show = *show;
            let n = all.iter().filter(|one| show.holds(one.reach)).count();
            let label = format!("{name}, {n}");
            let on = screen.show == show;
            segmented::tab((*id).into(), label, on, focus, Size::Large, p.mode)
                .gap(px(6.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(screen) = &mut this.milestones {
                        screen.show = show;
                        cx.notify();
                    }
                }))
                .child(*name)
                .child(
                    div()
                        .font_features(theme::tabular())
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(if show == Show::Late && n > 0 {
                            page.bad_fg
                        } else {
                            page.mu
                        })
                        .child(n.to_string()),
                )
        });
    let tabs: Vec<_> = tabs.collect();
    let track = segmented::track("milestones-shows", "Show", Size::Large, p.mode).children(tabs);
    vec![search, div().flex_none().child(track), sort]
}

fn sort_button(this: &mut Workspace, tight: bool, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.milestones else {
        return div();
    };
    let (order, focus): (Order, FocusHandle) = (screen.order, screen.sort.clone());
    let look = Look {
        title: "Sort by".into(),
        width: 190.,
        right: true,
        under: 36.,
    };
    let rows = |_: &Workspace| {
        let row = |(each, name): &(Order, &'static str)| {
            let each = *each;
            Row::new(*name, move |this, _, cx| {
                if let Some(screen) = &mut this.milestones {
                    screen.order = each;
                    cx.notify();
                }
            })
            .on(each == order)
        };
        ORDERS.iter().map(row).collect()
    };
    let menu = menu::under(this, "milestones-sort", &look, rows, p, cx);
    let button = ui::outlined("milestones-sort", "Sort by", &focus, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            this.press_menu(&"milestones-sort".into(), event, window, cx);
        }))
        .child(ui::icon(Icon::Sort, 15., page.tx))
        .when(!tight, |button| {
            button
                .child(ui::words(order.name()))
                .child(ui::icon(Icon::ChevronDown, 12., page.tx))
        });
    div().relative().flex_none().child(button).children(menu)
}
