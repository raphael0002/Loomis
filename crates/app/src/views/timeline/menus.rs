//! The Timeline's menus: what the page shows, the dates that break a link, and what one bar can
//! do (`filterPop`, `viewPop`, `badPop` and `menu`, `Timeline.dc.html`).
use crate::ui::Clickable as _;
use domain::{IssueId, Link, LinkRule, LinkedMoves, PlanItem, Schedule, Span};
use gpui_kit::{
    AnyElement, BoxShadow, ClipboardItem, Pixels, Point, Role, SharedString, Window,
    component::tooltip::Tooltip, div, prelude::*, transparent_black,
};
use protocol::{IssuePatch, Op, ProjectPatch, Set};

use super::{
    super::{
        Workspace,
        planning::today,
        sprints::menu::{self, Look, Mark, Row},
    },
    Said,
    chart::{SWATCHES, colour_of},
    drag::linked,
    plan::{self, Conflict, Item, Plan, Show},
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::tokens::{self, FOCUS_RING},
};

const BAR: &str = "timeline-bar-menu";
const AFTER: &str = "timeline-link-after";
pub(super) const BEFORE: &str = "timeline-link-before";

fn switch(this: &Workspace, what: Show, name: &'static str) -> Row {
    let on = this.shows(what);
    Row::new(name, move |this, _, cx| {
        if let Some(screen) = &mut this.timeline {
            if !screen.show.remove(&what) {
                screen.show.insert(what);
            }
            cx.notify();
        }
    })
    .on(on)
    .keep()
}

pub(super) fn filters(this: &Workspace) -> Vec<Row> {
    vec![
        switch(this, Show::OnlyMine, "Only my tasks"),
        switch(this, Show::HideDone, "Hide finished tasks"),
    ]
}

/// The page's switches, then, for who runs the project, what linked tasks do when one moves.
pub(super) fn display(this: &Workspace) -> Vec<Row> {
    let mut rows = vec![
        switch(this, Show::Links, "Links between tasks"),
        switch(this, Show::Critical, "Critical path").sub("Tasks with no spare time".into()),
        switch(this, Show::FirstPlan, "Original plan").sub("Thin bars show the first dates".into()),
        switch(this, Show::SkipDaysOff, "Skip days off")
            .sub("Weekends and company holidays".into()),
    ];
    let Some(id) = this.selected.filter(|id| this.may_manage(*id)) else {
        return rows;
    };
    let now = this.engine.model().project(id).map(|row| row.linked_moves);
    let moves = [
        (
            LinkedMoves::IfNeeded,
            "Move linked tasks only if needed",
            "Keeps their dates when there is room",
        ),
        (
            LinkedMoves::Together,
            "Move linked tasks together",
            "Keeps the same gap between them",
        ),
        (
            LinkedMoves::Leave,
            "Leave linked tasks",
            "Shows a conflict instead",
        ),
    ];
    for (at, (moves, name, sub)) in moves.into_iter().enumerate() {
        let row = Row::new(name, move |this, _, cx| {
            let patch = ProjectPatch {
                linked_moves: Some(moves),
                ..ProjectPatch::default()
            };
            this.edit(vec![Op::UpdateProject { id, patch }], cx);
        })
        .sub(sub.to_owned())
        .on(now == Some(moves))
        .keep();
        rows.push(if at == 0 { row.ruled() } else { row });
    }
    rows
}

pub(super) fn conflicts(conflicts: &[Conflict]) -> Vec<Row> {
    conflicts
        .iter()
        .map(|conflict| {
            let link = conflict.link;
            Row::new(conflict.why.clone(), move |this, _, cx| {
                this.fix_link(&link, cx);
            })
            .sub(conflict.fix.clone())
            .mark(Mark::Icon(Icon::Conflict))
        })
        .collect()
}

impl Workspace {
    /// Moves the later task of a broken link to where it holds.
    pub(super) fn fix_link(&mut self, link: &Link<PlanItem>, cx: &mut Context<Self>) {
        let fixed = self.page_schedule().and_then(|schedule| schedule.fix(link));
        if let Some((item, to)) = fixed {
            self.move_bar(item, to, Said::Moved, cx);
        }
    }

    pub(super) fn open_bar_menu(
        &mut self,
        item: PlanItem,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Someone who may only look can do nothing with a milestone.
        if matches!(item, PlanItem::Milestone(_)) && !self.may_plan_timeline() {
            return;
        }
        if let Some(screen) = &mut self.timeline {
            screen.aim = Some((item, at));
            screen.hover = Some(item);
        }
        self.open_page_menu(&BAR.into(), window, cx);
    }

    /// Where `item` goes when it starts today.
    fn starting_today(&self, item: PlanItem) -> Option<Span> {
        let schedule = self.page_schedule()?;
        let day = schedule.calendar.step(today(), 0);
        Some(schedule.task(item).map_or(
            Span {
                start: day,
                end: day,
            },
            |task| schedule.calendar.place(task, today()),
        ))
    }
}

/// The menu of the bar last pressed with the right button or Enter, or one of its two pickers.
pub(super) fn bar_menu(
    this: &mut Workspace,
    plan: &Plan,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (id, at) = this.timeline.as_ref()?.aim?;
    let item = plan.item(id)?;
    let may = this.may_plan_timeline();
    let look = |title: SharedString, width: f32| Look {
        title,
        width,
        right: false,
        under: 0.,
    };
    let title = if item.is_milestone() {
        item.title.clone()
    } else {
        format!("{} · {}", item.key, item.title)
    };
    let head = match id {
        PlanItem::Issue(issue) if may => Some(swatches(this, issue, item, p, cx)),
        _ => None,
    };
    let bar = look(title.into(), 240.);
    let rows = |this: &Workspace| rows(this, item, may);
    let shown = menu::at(this, (BAR, at), &bar, head, rows, p, cx);
    if shown.is_some() {
        return shown;
    }
    [
        (AFTER, "Which task comes after?"),
        (BEFORE, "Which task comes before?"),
    ]
    .into_iter()
    .find_map(|(name, title)| {
        let rows = |this: &Workspace| {
            let schedule = this.page_schedule();
            schedule.map_or_else(Vec::new, |schedule| {
                partners(plan, &schedule, item, name == AFTER, p)
            })
        };
        menu::at(
            this,
            (name, at),
            &look(title.into(), 280.),
            None,
            rows,
            p,
            cx,
        )
    })
}

/// What `item` can be linked with: nothing that would close a loop or is linked with it already.
fn partners(
    plan: &Plan,
    schedule: &Schedule<PlanItem>,
    item: &Item,
    after: bool,
    p: &Palette,
) -> Vec<Row> {
    let id = item.item;
    let link = move |other: PlanItem| {
        let (before, after) = if after { (id, other) } else { (other, id) };
        Link {
            before,
            after,
            rule: LinkRule::FinishStart,
            gap: 0,
        }
    };
    let loops = linked(&schedule.links, id, after);
    let known = |other: PlanItem| {
        let new = link(other);
        (schedule.links.iter()).any(|old| (old.before, old.after) == (new.before, new.after))
    };
    let tx = tokens::page(p.mode).tx;
    plan.items()
        .filter(|other| other.item != id && !loops.contains(&other.item) && !known(other.item))
        // A milestone waits on tasks, never on another milestone.
        .filter(|other| !other.is_milestone() || (after && !item.is_milestone()))
        .map(|other| {
            let link = link(other.item);
            let colour = if other.is_milestone() {
                tx
            } else {
                colour_of(other)
            };
            let hint = if other.dated {
                plan::short(other.span.start)
            } else {
                String::new()
            };
            Row::new(other.title.clone(), move |this, _, cx| this.join(link, cx))
                .mark(Mark::Dot(colour))
                .hint(hint)
        })
        .collect()
}

fn rows(this: &Workspace, item: &Item, may: bool) -> Vec<Row> {
    let (id, title) = (item.item, item.title.clone());
    let mut rows = Vec::new();
    if let PlanItem::Issue(issue) = id {
        let open = Row::new("Open task", move |this, window, cx| {
            this.open_panel(issue, window, cx);
        });
        rows.push(open.mark(Mark::Icon(Icon::OpenTask)));
    }
    if may {
        for (name, menu) in [
            ("Link a task after this", AFTER),
            ("Link a task before this", BEFORE),
        ] {
            let pick = Row::new(name, move |this, window, cx| {
                this.open_page_menu(&menu.into(), window, cx);
            });
            rows.push(pick.mark(Mark::Icon(Icon::Link)));
        }
        rows.extend(moves(this, item));
        let locked = item.locked;
        let name = if locked { "Unlock dates" } else { "Lock dates" };
        let said = if locked {
            format!("{title} can move again")
        } else {
            format!("{title} is locked. Linked changes won't move it")
        };
        let lock = Row::new(name, move |this, _, cx| {
            let op = Op::LockDates {
                item: id,
                locked: !locked,
            };
            this.plan_edit(op, said.clone(), cx);
        });
        rows.push(lock.mark(Mark::Icon(Icon::DatesLocked)));
    }
    if let PlanItem::Issue(issue) = id {
        let key = item.key.clone();
        let copy = Row::new("Copy task ID", move |this, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(key.clone()));
            this.show_toast(format!("{key} copied"), cx);
        });
        rows.push(copy.mark(Mark::Icon(Icon::Copy)));
        if may {
            let delete = Row::new("Delete", move |this, window, cx| {
                this.archive_or_restore(&[issue], window, cx);
            });
            rows.push(delete.mark(Mark::Icon(Icon::Trash)).ruled().danger());
        }
    }
    rows
}

/// "Start today" and "Move one week later", with the dates they give.
fn moves(this: &Workspace, item: &Item) -> Vec<Row> {
    let id = item.item;
    let row = |name: &'static str, to: Span| {
        Row::new(name, move |this, _, cx| {
            this.move_bar(id, to, Said::Moved, cx);
        })
        .mark(Mark::Icon(Icon::Calendar))
        .hint(plan::short(to.start))
    };
    let start = this
        .starting_today(id)
        .map(|to| row("Start today", to).ruled());
    let later = item
        .dated
        .then(|| row("Move one week later", item.span.moved(7)));
    start.into_iter().chain(later).collect()
}

/// The seven colours a task's bar can have; the menu stays open.
fn swatches(
    this: &mut Workspace,
    id: IssueId,
    item: &Item,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let now = colour_of(item);
    let dots = SWATCHES.map(|(name, hex)| {
        let focus = this.sidebar.keyed(&format!("swatch-{name}").into(), cx);
        let colour = theme::hex(hex, now);
        let band = |by: f32, ink: gpui_kit::Rgba| {
            BoxShadow::new(px(0.), px(0.), ink.into()).spread_radius(px(by))
        };
        div()
            .id(name)
            .debug_selector(move || format!("swatch-{name}"))
            .role(Role::RadioButton)
            .aria_label(name)
            .aria_selected(colour == now)
            .track_focus(&focus)
            .size(px(20.))
            .rounded_full()
            .border_2()
            .border_color(transparent_black())
            .bg(colour)
            .when(colour == now, |dot| {
                dot.shadow(vec![band(4., colour), band(2., page.menu)])
            })
            .focus_visible(|dot| dot.border_color(FOCUS_RING))
            .clickable()
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                let patch = IssuePatch {
                    color: Some(Set::To(hex.to_owned())),
                    ..IssuePatch::default()
                };
                this.edit(vec![Op::UpdateIssue { id, patch }], cx);
            }))
    });
    div()
        .id("timeline-swatches")
        .role(Role::RadioGroup)
        .aria_label("Colour")
        .flex()
        .justify_between()
        .px(px(9.))
        .pt(px(7.))
        .pb(px(10.))
        .mb(px(4.))
        .border_b_1()
        .border_color(page.b1)
        .children(dots)
        .into_any_element()
}
