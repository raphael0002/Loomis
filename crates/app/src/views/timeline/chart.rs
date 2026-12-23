//! The Timeline's drawing: the dates, the days behind the bars, the links and the lines
//! themselves (`Timeline.dc.html:132-181`).
use std::collections::HashMap;

use domain::{Calendar, Day, Edge, IssueId, PlanItem, Span, UserId};
use gpui_kit::{
    AnimationExt as _, AnyElement, BoxShadow, ClickEvent, Div, FocusHandle, FontWeight,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Rgba, Role, SharedString, Stateful,
    component::tooltip::Tooltip, div, point, prelude::*, transparent_black,
};

use super::{
    super::{
        Workspace,
        conversation::initials,
        planning::{LONG_MONTHS, weekday},
        project_header::avatar_slots,
        sprints::kit::Person,
    },
    Handles, ROW, Timeline, View,
    drag::{Draft, Held},
    float,
    links::{self, Dot, Drawn},
    plan::{self, Group, Item, Line, Plan, Show},
    top_of,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors, TimelineColors},
    },
};

/// Height of the dates.
const DATES: f32 = 66.;
const LETTERS: [char; 7] = ['M', 'T', 'W', 'T', 'F', 'S', 'S'];
/// Bars keep their name inside from this width, plus some for each face.
const NAME_INSIDE: f32 = 120.;
/// How far a sub-task's name moves right for each level.
const INDENT: f32 = 16.;

/// The colours a bar can have.
pub(super) const SWATCHES: [(&str, &str); 7] = [
    ("Red", "#DC2626"),
    ("Orange", "#C2410C"),
    ("Green", "#15803D"),
    ("Teal", "#0F766E"),
    ("Blue", "#2563EB"),
    ("Violet", "#7C3AED"),
    ("Pink", "#DB2777"),
];

/// The colour someone picked for a task, or the one its number gives it.
pub(super) fn colour_of(item: &Item) -> Rgba {
    let number = item.key.rsplit('-').next();
    let number = number.and_then(|number| number.parse().ok()).unwrap_or(0);
    colour(item.color.as_deref(), number)
}

pub(super) fn colour(color: Option<&str>, number: u32) -> Rgba {
    let at = usize::try_from(number).unwrap_or(0) % SWATCHES.len();
    let own = theme::hex(SWATCHES[at].1, theme::hex_const(0x0025_63EB));
    color.map_or(own, |color| theme::hex(color, own))
}

/// The days on screen, one more at each side.
fn shown(view: &View) -> impl Iterator<Item = Day> + use<> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a chart spans a few thousand days at most"
    )]
    let (from, count) = (
        view.left.floor() as i32,
        (view.width / view.day).ceil() as i32 + 1,
    );
    let (first, end, start) = (view.first, view.end, view.today.plus(from));
    (0..=count)
        .map(move |at| start.plus(at))
        .filter(move |day| first <= *day && *day < end)
}

/// The columns' names, then the months over their days.
pub(super) fn dates(view: &View, work: &Calendar, critical: bool, p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    let mut months = Vec::new();
    let mut cells = Vec::new();
    for day in shown(view) {
        if months.is_empty() || day.ymd().2 == 1 {
            months.push(month(day, view, &page));
        }
        cells.extend(day_cell(day, view, work, &page));
    }
    div()
        .flex_none()
        .h(px(DATES))
        .w_full()
        .flex()
        .border_b_1()
        .border_color(page.b1)
        .child(
            columns(
                view,
                div().child("Task"),
                div().child(if critical { "Spare" } else { "Length" }),
                div().child("Progress"),
            )
            .flex_none()
            .w(px(view.side))
            .h_full()
            .pl(px(28.))
            .pr(px(24.))
            .border_r_1()
            .border_color(page.b1)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.mu),
        )
        .child(
            div()
                .id("timeline-dates")
                .role(Role::Group)
                .aria_label("Dates")
                .relative()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .children(months)
                .children(cells),
        )
}

/// `grid-template-columns: 1fr 62px 112px; gap: 14px`, the name alone in a narrow window.
fn columns(view: &View, name: Div, length: Div, progress: Div) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .child(name.flex_1().min_w_0())
        .when(view.side >= super::SIDE, |line| {
            line.child(length.flex_none().w(px(62.)))
                .child(progress.flex_none().w(px(112.)))
        })
}

/// The month `day` is in, its name held at the chart's left edge while the month passes.
fn month(day: Day, view: &View, page: &PageColors) -> Div {
    let (year, number, date) = day.ymd();
    let back = i32::try_from(date).unwrap_or(1) - 1;
    let start = day.plus(-back).max(view.first);
    let next = (1..=31)
        .map(|days| day.plus(days))
        .find(|day| day.ymd().2 == 1)
        .unwrap_or(view.end)
        .min(view.end);
    let (x, end) = (view.x(start), view.x(next));
    let from = x.max(-1.);
    let name = usize::try_from(number.saturating_sub(1))
        .ok()
        .and_then(|at| LONG_MONTHS.get(at))
        .unwrap_or(&"");
    div()
        .absolute()
        .top(px(10.))
        .left(px(from))
        .w(px((end - from).max(0.)))
        .h(px(18.))
        .overflow_hidden()
        .when(start > view.first && x > -1., |month| {
            month.border_l_1().border_color(page.b1)
        })
        .pl(px(10.))
        .text_size(px(12.))
        .text_color(page.mu)
        .whitespace_nowrap()
        .child(format!("{name} {year}"))
}

/// A day's letter and date, as many as the zoom has room for; today always.
fn day_cell(day: Day, view: &View, work: &Calendar, page: &PageColors) -> Option<Div> {
    let away = day.days() - view.today.days();
    let today = away == 0;
    let named = if view.day >= 44. {
        true
    } else if view.day >= 30. {
        away % 2 == 0
    } else {
        weekday(day) == 0 && away.abs() > 1
    };
    if !named && !today {
        return None;
    }
    let date = day.ymd().2;
    let letter = usize::try_from(weekday(day))
        .ok()
        .and_then(|at| LETTERS.get(at))
        .filter(|_| view.day >= 44.);
    let text = letter.map_or_else(|| date.to_string(), |letter| format!("{letter} {date}"));
    let ink = if work.works(day) { page.tx3 } else { page.mu2 };
    // A pill wider than its day stays centred on it.
    let over = 20.;
    Some(
        div()
            .absolute()
            .top(px(34.))
            .left(px(view.x(day) - over))
            .w(px(over.mul_add(2., view.day)))
            .h(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .h(px(22.))
                    .px(px(6.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .font_features(theme::tabular())
                    .whitespace_nowrap()
                    .map(|pill| {
                        if today {
                            pill.min_w(px(26.))
                                .bg(page.acc_fill)
                                .text_color(gpui_kit::white())
                                .font_weight(FontWeight::SEMIBOLD)
                        } else {
                            pill.text_color(ink)
                        }
                    })
                    .child(text),
            ),
    )
}

/// Days off and today, behind everything.
pub(super) fn backdrop(view: &View, work: &Calendar, p: &Palette) -> Div {
    let colours = tokens::timeline(p.mode);
    let column = |day: Day, fill: Rgba| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(view.x(day)))
            .w(px(view.day))
            .bg(fill)
    };
    let off = shown(view)
        .filter(|day| !work.works(*day))
        .map(|day| column(day, colours.off));
    div()
        .absolute()
        .inset_0()
        .children(off)
        .child(column(view.today, colours.today))
}

/// Where a link meets `item`: the bar's end, or just off a milestone's diamond.
pub(super) fn end_of(plan: &Plan, view: &View, item: PlanItem, edge: Edge) -> Option<Dot> {
    let line = *plan.at.get(&item)?;
    let shown = plan.item(item)?;
    let (x, width) = view.bar(shown.span);
    let x = if shown.is_milestone() {
        links::side(edge).mul_add(12., x + width / 2.)
    } else {
        match edge {
            Edge::Start => x,
            Edge::End => x + width,
        }
    };
    Some((x, top_of(line) + ROW / 2.))
}

/// The lines between linked bars, the lit ones last.
pub(super) fn links(this: &Workspace, plan: &Plan, view: &View, p: &Palette) -> Vec<Drawn> {
    let page = tokens::page(p.mode);
    let colours = tokens::timeline(p.mode);
    let Some(screen) = &this.timeline else {
        return Vec::new();
    };
    if !screen.show.contains(&Show::Links) {
        return Vec::new();
    }
    let quiet = screen.show.contains(&Show::Critical);
    let open = screen.settings.as_ref().map(|settings| settings.link);
    let mut drawn: Vec<Drawn> = plan
        .links
        .iter()
        .filter_map(|joined| {
            let link = joined.link;
            let ends = (link.before, link.after);
            let (out, into) = links::ends(link.rule);
            let from = end_of(plan, view, link.before, out)?;
            let to = end_of(plan, view, link.after, into)?;
            let lit = [screen.over, open].contains(&Some(ends))
                || [Some(link.before), Some(link.after)].contains(&screen.hover);
            let front = lit || joined.broken || joined.critical;
            let colour = if joined.broken {
                page.bad
            } else if joined.critical {
                colours.critical
            } else if lit {
                page.acc
            } else if quiet {
                colours.link.opacity(0.35)
            } else {
                colours.link
            };
            let short = (links::side(into).mul_add(7., to.0), to.1);
            Some(Drawn {
                link: ends,
                corners: links::route(from, out, short, into, ROW),
                tip: (to, into),
                colour,
                width: if front { 2.2 } else { 1.6 },
                dashed: joined.broken,
                front,
            })
        })
        .collect();
    drawn.sort_by_key(|link| link.front);
    drawn
}

/// The links, and the press that opens one's settings. They lie under the bars.
pub(super) fn link_layer(
    screen: &Timeline,
    plan: &Plan,
    scrolled: f32,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let over = screen.over.and_then(|(before, after)| {
        let joined = plan
            .links
            .iter()
            .find(|joined| (joined.link.before, joined.link.after) == (before, after))?;
        let (first, then) = (plan.item(before)?, plan.item(after)?);
        let says = plan::sentence(joined.link.rule, &first.title, &then.title);
        Some(SharedString::from(format!("{says}. Click to change.")))
    });
    div()
        .id("timeline-links")
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .overflow_hidden()
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            this.over_link(event.position, cx);
        }))
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            this.open_link_settings(event.position(), window, cx);
        }))
        .when_some(over, |layer, says| {
            layer
                .cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
        })
        .child(links::paint(screen.links.clone(), (0., scrolled)))
}

/// What every line needs to draw itself.
struct Scene<'a> {
    view: &'a View,
    p: &'a Palette,
    page: PageColors,
    colours: TimelineColors,
    people: HashMap<UserId, Person>,
    /// Whether this person may change the plan.
    may: bool,
    critical: bool,
    first_plan: bool,
    /// The line whose grips and dots show.
    hover: Option<PlanItem>,
    /// The bar being dragged, and the task open in the sheet.
    dragged: Option<PlanItem>,
    open: Option<PlanItem>,
    link: Option<&'a Draft>,
}

impl Scene<'_> {
    fn is_on(&self, item: PlanItem) -> bool {
        self.dragged == Some(item) || self.open == Some(item)
    }
}

/// The lines in `range`, for the list.
pub(super) fn lines(
    this: &mut Workspace,
    plan: &Plan,
    view: &View,
    range: std::ops::Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let p = theme::palette(cx);
    let people = {
        let model = this.engine.model();
        let slots = avatar_slots(&model);
        let person = |m: &protocol::MemberRow| {
            let person = Person {
                user: m.user,
                name: m.name.clone(),
                slot: slots.get(&m.user).copied(),
            };
            (m.user, person)
        };
        model.members().map(person).collect()
    };
    let may = this.may_plan_timeline();
    let open = this
        .panel
        .as_ref()
        .filter(|_| this.panel_shown())
        .map(|panel| PlanItem::Issue(panel.issue));
    let shown = plan.lines.get(range.clone()).unwrap_or_default();
    let mut handles = Vec::new();
    for line in shown {
        handles.push(match line {
            Line::Group(group) => {
                let id = group.key.map_or_else(
                    || "timeline-group-none".to_owned(),
                    |key| format!("timeline-group-{}", key.as_uuid()),
                );
                (Some(this.sidebar.keyed(&id.into(), cx)), None)
            }
            Line::Item(item) => {
                let screen = this.timeline.as_mut();
                (None, screen.map(|screen| screen.handles(item.item, cx)))
            }
        });
    }
    let Some(screen) = &this.timeline else {
        return Vec::new();
    };
    let (dragged, link) = match &screen.held {
        Some(Held::Bar(bar)) if bar.started => (Some(bar.item), None),
        Some(Held::Link(draft)) => (None, Some(draft)),
        _ => (None, None),
    };
    let scene = Scene {
        view,
        p: &p,
        page: tokens::page(p.mode),
        colours: tokens::timeline(p.mode),
        people,
        may,
        critical: screen.show.contains(&Show::Critical),
        first_plan: screen.show.contains(&Show::FirstPlan),
        hover: screen.hover.filter(|_| screen.held.is_none()),
        dragged,
        open,
        link,
    };
    range
        .zip(shown)
        .zip(handles)
        .filter_map(|((at, line), (toggle, handles))| match line {
            Line::Group(group) => Some(group_line(group, at, &toggle?, &scene, cx)),
            Line::Item(item) => Some(item_line(item, at, &handles?, &scene, cx)),
        })
        .collect()
}

/// The percent bar and its number.
fn progress(percent: u32, fill: Rgba, scene: &Scene<'_>) -> Div {
    let share = f32::from(u16::try_from(percent).unwrap_or(100)) / 100.;
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(div().flex_1().child(ui::meter(&[(share, fill)], scene.p)))
        .child(
            div()
                .w(px(34.))
                .flex_none()
                .text_right()
                .text_size(px(12.5))
                .font_features(theme::tabular())
                .text_color(scene.page.tx3)
                .child(format!("{percent}%")),
        )
}

fn length(text: String, ink: Rgba) -> Div {
    div()
        .text_size(px(13.))
        .font_features(theme::tabular())
        .whitespace_nowrap()
        .text_color(ink)
        .child(text)
}

/// The columns' side of a line.
fn side(pad: f32, scene: &Scene<'_>) -> Div {
    div()
        .flex_none()
        .w(px(scene.view.side))
        .h_full()
        .py(px(pad))
        .pl(px(16.))
        .pr(px(10.))
        .bg(scene.page.bg)
        .border_r_1()
        .border_color(scene.page.b1)
}

/// The chart's side of a line.
fn lane() -> Div {
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
}

fn chevron(
    group: &Group,
    at: usize,
    toggle: &FocusHandle,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (key, open, hov) = (group.key, group.open, page.hov);
    let icon = if open {
        Icon::ChevronDown
    } else {
        Icon::Chevron
    };
    div()
        .id(("timeline-toggle", at))
        .debug_selector(move || format!("timeline-toggle-{at}"))
        .role(Role::Button)
        .aria_label(format!(
            "{} {}",
            if open { "Collapse" } else { "Expand" },
            group.name
        ))
        .aria_expanded(open)
        .track_focus(toggle)
        .flex_none()
        .size(px(24.))
        .ml(px(-4.))
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|toggle| toggle.border_color(FOCUS_RING))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |toggle| toggle.bg(hov))
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(screen) = &mut this.timeline {
                if !screen.closed.remove(&key) {
                    screen.closed.insert(key);
                }
                cx.notify();
            }
        }))
        .child(ui::icon(icon, 14., page.mu))
}

fn group_line(
    group: &Group,
    at: usize,
    toggle: &FocusHandle,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = &scene.page;
    let name = div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(chevron(group, at, toggle, page, cx))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(group.name.clone()),
        );
    let days = if scene.critical || group.span.is_none() {
        String::new()
    } else {
        plan::count(group.days, "day")
    };
    let columns = columns(
        scene.view,
        name,
        length(days, page.tx3),
        progress(group.percent, page.acc, scene),
    );
    let bar = group.span.map(|span| {
        let (x, width) = scene.view.bar(span);
        lane()
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .w(px(width))
                    .top(px(24.))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(scene.colours.sum),
            )
            .child(
                beside(x + width + 10., page.mu)
                    .text_size(px(12.5))
                    .child(group.name.clone()),
            )
    });
    div()
        .id(("timeline-row", at))
        .debug_selector(move || format!("timeline-row-{at}"))
        .role(Role::Heading)
        .aria_label(format!("{}, {}% done", group.name, group.percent))
        .w_full()
        .h(px(ROW))
        .flex()
        .child(
            side(6., scene).child(
                columns
                    .h_full()
                    .pl(px(12.))
                    .pr(px(12.))
                    .rounded(px(10.))
                    .bg(scene.colours.group),
            ),
        )
        .child(bar.unwrap_or_else(lane))
        .into_any_element()
}

/// Text on the chart beside a bar.
fn beside(x: f32, ink: Rgba) -> Div {
    div()
        .absolute()
        .left(px(x))
        .top_0()
        .h(px(ROW))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_color(ink)
}

/// The tick, or a milestone's diamond, and the name with its marks.
fn name_cell(
    item: &Item,
    at: usize,
    handles: &Handles,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = &scene.page;
    let (mark, name) = match item.item {
        PlanItem::Issue(id) => (
            tick(item, id, at, handles, page, cx),
            title(item, id, at, handles, cx).into_any_element(),
        ),
        PlanItem::Milestone(_) => (
            div()
                .flex_none()
                .w(px(17.))
                .flex()
                .justify_center()
                .child(diamond(10., page.tx))
                .into_any_element(),
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(item.title.clone())
                .into_any_element(),
        ),
    };
    let depth = f32::from(u8::try_from(item.depth.min(4)).unwrap_or(4));
    let note = |name: &'static str, icon: Icon, size: f32, ink: Rgba| {
        div()
            .id((name, at))
            .role(Role::Image)
            .aria_label(name)
            .flex_none()
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .child(ui::icon(icon, size, ink))
    };
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .pl(px(depth * INDENT))
        .text_size(px(13.5))
        .text_color(if item.done { page.mu } else { page.tx })
        .child(mark)
        .child(name)
        .when(item.conflict, |cell| {
            cell.child(note("Date conflict", Icon::Conflict, 14., page.bad))
        })
        .when(item.locked, |cell| {
            cell.child(note("Dates locked", Icon::DatesLocked, 13., page.mu))
        })
}

/// A task's name, which opens it.
fn title(
    item: &Item,
    id: IssueId,
    at: usize,
    handles: &Handles,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let title = SharedString::from(item.title.clone());
    let says = title.clone();
    div()
        .id(("timeline-title", at))
        .debug_selector(move || format!("timeline-title-{at}"))
        .role(Role::Button)
        .aria_label(title.clone())
        .track_focus(&handles.title)
        .min_w_0()
        .truncate()
        .rounded(px(4.))
        .cursor_pointer()
        .focus_visible(|name| name.shadow(focus_ring()))
        .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
        .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
        .child(title)
}

fn tick(
    item: &Item,
    id: IssueId,
    at: usize,
    handles: &Handles,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (title, done) = (item.title.clone(), item.done);
    let label = format!("Mark {title} done");
    div()
        .id(("timeline-tick", at))
        .debug_selector(move || format!("timeline-tick-{at}"))
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(done.into())
        .track_focus(&handles.tick)
        .flex_none()
        .size(px(17.))
        .rounded_full()
        .border(px(1.5))
        .border_color(if done { page.acc_fill } else { page.b4 })
        .when(done, |tick| tick.bg(page.acc_fill))
        .focus_visible(|tick| tick.border_color(FOCUS_RING))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.tick_line(id, &title, done, cx)))
        .when(done, |tick| {
            tick.child(ui::icon(Icon::Tick, 10., gpui_kit::white().into()))
        })
        .into_any_element()
}

/// A square of `side` px standing on its corner.
fn diamond(side: f32, ink: Rgba) -> gpui_kit::Svg {
    ui::icon(Icon::Milestone, side * 24. / 18., ink)
}

/// `box-shadow: 0 0 0 {gap}px {inner}, 0 0 0 {reach}px {outer}`.
fn ring(gap: f32, reach: f32, inner: Rgba, outer: Rgba) -> Vec<BoxShadow> {
    let band = |by, ink: Rgba| BoxShadow::new(px(0.), px(0.), ink.into()).spread_radius(px(by));
    vec![band(reach, outer), band(gap, inner)]
}

fn focus_ring() -> Vec<BoxShadow> {
    ring(0., 2., FOCUS_RING, FOCUS_RING)
}

fn item_line(
    item: &Item,
    at: usize,
    handles: &Handles,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (page, id) = (&scene.page, item.item);
    let lit = scene.hover == Some(id) || scene.is_on(id);
    let days = match item.spare {
        _ if item.is_milestone() => plan::short(item.span.start),
        Some(_) if item.done => "Done".to_owned(),
        Some(0) => "None".to_owned(),
        Some(spare) => plan::count(spare, "day"),
        None if !item.dated => "No dates".to_owned(),
        None => plan::count(item.days, "day"),
    };
    let ink = if item.critical() {
        page.bad_fg
    } else {
        page.tx3
    };
    let share = if item.is_milestone() {
        div()
    } else {
        progress(item.percent, tokens::progress(item.percent), scene)
    };
    let cells = columns(
        scene.view,
        name_cell(item, at, handles, scene, cx),
        length(days, ink),
        share,
    );
    div()
        .id(("timeline-row", at))
        .debug_selector(move || format!("timeline-row-{at}"))
        .role(Role::ListItem)
        .aria_label(item.label())
        .w_full()
        .h(px(ROW))
        .flex()
        .child(
            side(0., scene)
                .id(("timeline-side", at))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        this.hover_line(id, cx);
                    }
                }))
                .child(
                    cells
                        .h_full()
                        .pl(px(14.))
                        .pr(px(12.))
                        .rounded(px(10.))
                        .when(lit, |cells| cells.bg(page.row_hov_card)),
                ),
        )
        .child(item_lane(item, at, &handles.bar, scene, cx))
        .into_any_element()
}

/// How a bar stands out: the end a link would land on, being open or dragged, or having no spare
/// time.
fn bar_ring(item: &Item, colour: Rgba, scene: &Scene<'_>) -> Option<(f32, Rgba)> {
    let target = scene.link.and_then(Draft::target) == Some(item.item);
    if target {
        Some((4., scene.page.acc))
    } else if scene.is_on(item.item) {
        Some((4., colour))
    } else if item.critical() {
        Some((3.5, scene.colours.critical))
    } else {
        None
    }
}

/// A line's bar or diamond with all that belongs to it.
fn item_lane(
    item: &Item,
    at: usize,
    focus: &FocusHandle,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> Div {
    let id = item.item;
    let (x, width) = scene.view.bar(item.span);
    let hovered = scene.hover == Some(id);
    let source = scene.link.is_some_and(|link| link.from == id);
    let linkable = scene.link.is_some_and(|link| link.linkable.contains(&id));
    let dim =
        (scene.critical && !item.critical()) || (scene.link.is_some() && !source && !linkable);
    let fade = if dim { 0.28 } else { 1. };
    let bar = if item.is_milestone() {
        milestone(item, at, focus, scene, cx).into_any_element()
    } else {
        task_bar(item, at, focus, fade, scene, cx)
    };
    let label = outside(item, width, scene).map(|(text, ink, weight)| {
        let (from, most) = if item.is_milestone() {
            (x + width / 2. + 20., 480.)
        } else if hovered || scene.link.is_some() {
            (x + width + 26., 240.)
        } else {
            (x + width + 12., 240.)
        };
        beside(from, ink)
            .max_w(px(most))
            .text_size(px(13.))
            .font_weight(weight)
            .when(!item.is_milestone(), |label| label.opacity(fade))
            .child(div().truncate().child(text))
    });
    let grips = (hovered && scene.may && !item.is_milestone())
        .then(|| [Edge::Start, Edge::End].map(|edge| grip(id, edge, at, (x, width), cx)));
    let dots = (scene.may && (hovered || source || linkable)).then(|| {
        [Edge::Start, Edge::End].map(|edge| {
            let left = match (edge, item.is_milestone()) {
                (Edge::Start, true) => x + width / 2. - 32.,
                (Edge::End, true) => x + width / 2. + 16.,
                (Edge::Start, false) => x - 21.,
                (Edge::End, false) => x + width + 7.,
            };
            let full = scene.link.is_some_and(|link| link.touches(id, edge));
            dot(id, edge, at, (left, full), &scene.page, cx)
        })
    });
    lane()
        .children(planned(item, at, scene))
        .children(label)
        .child(bar)
        .children(grips.into_iter().flatten())
        .children(dots.into_iter().flatten())
}

/// The thin bar where the task was first planned.
fn planned(item: &Item, at: usize, scene: &Scene<'_>) -> Option<Stateful<Div>> {
    let first = item.first.filter(|_| scene.first_plan)?;
    let (x, width) = scene.view.bar(first);
    let says = SharedString::from(format!(
        "Planned {} – {}",
        plan::short(first.start),
        plan::short(first.end)
    ));
    Some(
        div()
            .id(("timeline-planned", at))
            .role(Role::Label)
            .aria_label(says.clone())
            .absolute()
            .left(px(x))
            .w(px(width))
            .top(px(45.))
            .h(px(4.))
            .rounded(px(2.))
            .bg(scene.colours.sum)
            .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx)),
    )
}

/// The text beside a bar: a milestone's name and date, a name too long for its bar, or how late
/// a task ends against its first plan.
fn outside(item: &Item, width: f32, scene: &Scene<'_>) -> Option<(String, Rgba, FontWeight)> {
    let page = &scene.page;
    if item.is_milestone() {
        let ink = if item.conflict { page.bad_fg } else { page.tx };
        let text = format!("{} · {}", item.title, plan::short(item.span.start));
        return Some((text, ink, FontWeight::MEDIUM));
    }
    let late = (scene.first_plan && item.late > 0).then(|| plan::count(item.late, "day"));
    let text = match (item.dated, inside(item, width), late) {
        (false, ..) => format!("{} · no dates", item.title),
        (true, true, Some(late)) => format!("{late} later than planned"),
        (true, true, None) => return None,
        (true, false, Some(late)) => format!("{} · {late} late", item.title),
        (true, false, None) => item.title.clone(),
    };
    Some((text, page.tx3, FontWeight::NORMAL))
}

/// Whether the bar has room for its name.
fn inside(item: &Item, width: f32) -> bool {
    let faces = f32::from(u16::try_from(item.people.len()).unwrap_or(u16::MAX));
    item.dated && width >= faces.mul_add(16., NAME_INSIDE)
}

/// What every bar and diamond answers to.
fn bar_controls(
    item: &Item,
    at: usize,
    focus: &FocusHandle,
    may: bool,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = item.item;
    let help = if may {
        ". Press Enter for actions, arrow keys to move."
    } else {
        ". Press Enter for actions."
    };
    div()
        .id(("timeline-bar", at))
        .debug_selector(move || format!("bar-{at}"))
        .role(Role::Button)
        .aria_label(format!("{}{help}", item.label()))
        .track_focus(focus)
        .block_mouse_except_scroll()
        .map(|bar| {
            if may {
                bar.cursor_grab()
            } else {
                bar.cursor_pointer()
            }
        })
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            if *over {
                this.hover_line(id, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.hold_bar(id, None, event.position, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.open_bar_menu(id, event.position, window, cx);
            }),
        )
        // The pointer's press is `hold_bar`'s; this is Enter, Space and a screen reader's press.
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if let ClickEvent::Keyboard(key) = event {
                let under = point(key.bounds.left().max(px(8.)), key.bounds.bottom());
                this.open_bar_menu(id, under, window, cx);
            }
        }))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            let days = match event.keystroke.key.as_str() {
                "left" if event.keystroke.modifiers.shift => -1,
                "right" if event.keystroke.modifiers.shift => 1,
                _ => return,
            };
            cx.stop_propagation();
            this.stretch_bar(id, days, cx);
        }))
}

fn milestone(
    item: &Item,
    at: usize,
    focus: &FocusHandle,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = &scene.page;
    let (x, width) = scene.view.bar(item.span);
    let ink = if item.conflict { page.bad } else { page.tx };
    let centred = |side: f32, ink: Rgba| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(diamond(side, ink))
    };
    let ring =
        bar_ring(item, page.tx, scene).map(|(_, ink)| [centred(26., ink), centred(22., page.bg)]);
    bar_controls(item, at, focus, scene.may, cx)
        .absolute()
        .left(px(x + width / 2. - 11.))
        .top(px(15.))
        .size(px(22.))
        .rounded(px(6.))
        .focus_visible(|bar| bar.shadow(focus_ring()))
        .children(ring.into_iter().flatten())
        .child(centred(18., ink))
}

fn task_bar(
    item: &Item,
    at: usize,
    focus: &FocusHandle,
    fade: f32,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = scene.page;
    let colour = colour_of(item);
    let (x, width) = scene.view.bar(item.span);
    let faces = item
        .people
        .iter()
        .filter(|_| item.dated)
        .filter_map(|user| scene.people.get(user))
        .enumerate()
        .map(|(n, person)| {
            initials(&person.name, person.slot, 24., 8.5, scene.p)
                .font_weight(FontWeight::BOLD)
                .border_2()
                .border_color(colour)
                .when(n > 0, |face| face.ml(px(-8.)))
        });
    let hovered = scene.hover == Some(item.item);
    let bright = brighter(colour);
    let bar = bar_controls(item, at, focus, scene.may, cx)
        .absolute()
        .top(px(9.))
        .h(px(34.))
        .pl(px(if hovered { 11. } else { 6. }))
        .pr(px(12.))
        .rounded(px(10.))
        .opacity(fade)
        .flex()
        .items_center()
        .gap(px(8.))
        .overflow_hidden()
        .map(|bar| {
            if item.dated {
                bar.bg(colour).hover(move |bar| bar.bg(bright))
            } else {
                bar.border_1()
                    .border_dashed()
                    .border_color(colour)
                    .bg(colour.opacity(0.08))
            }
        })
        .when_some(bar_ring(item, colour, scene), |bar, (reach, ink)| {
            bar.shadow(ring(2., reach, page.bg, ink))
        })
        .focus_visible(move |bar| bar.shadow(ring(2., 4., page.bg, FOCUS_RING)))
        .child(div().flex_none().flex().children(faces))
        .when(inside(item, width), |bar| {
            bar.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(gpui_kit::white())
                    .child(item.title.clone()),
            )
        });
    // What a drag takes along slides to its new days; everything else is where it is.
    if scene.dragged.is_some_and(|dragged| dragged != item.item) {
        slide(bar, item.span, at, scene.view)
    } else {
        bar.left(px(x)).w(px(width)).into_any_element()
    }
}

/// Eases a bar to its days. The springs run in days, so scrolling and zooming stay instant.
fn slide(bar: Stateful<Div>, span: Span, at: usize, view: &View) -> AnyElement {
    let view = *view;
    let to = |days: i32| {
        gpui_kit::SpringAnimation::new(motion::EXPAND_SPRING)
            .to(float(days))
            .from(float(days))
            .with_epsilon(0.005)
    };
    let start = to(span.start.days() - view.today.days());
    let length = to(span.end.days() - span.start.days() + 1);
    bar.with_spring(("timeline-slide", at), start, move |bar, start| {
        bar.left(px((start - view.left) * view.day))
    })
    .with_spring(("timeline-stretch", at), length, move |bar, days| {
        bar.map_element(move |bar| bar.w(px(days * view.day)))
    })
    .into_any_element()
}

/// `filter: brightness(1.06)`.
fn brighter(colour: Rgba) -> Rgba {
    let up = |part: f32| (part * 1.06).min(1.);
    Rgba {
        r: up(colour.r),
        g: up(colour.g),
        b: up(colour.b),
        a: colour.a,
    }
}

/// The strip at one end of a bar that changes that date.
fn grip(
    item: PlanItem,
    edge: Edge,
    at: usize,
    (x, width): (f32, f32),
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (name, says, left) = match edge {
        Edge::Start => ("start", "Drag to change the start", x),
        Edge::End => ("end", "Drag to change the end", x + width - 9.),
    };
    div()
        .id((says, at))
        .debug_selector(move || format!("grip-{name}-{at}"))
        .absolute()
        .left(px(left))
        .top(px(9.))
        .w(px(9.))
        .h(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_ew_resize()
        .block_mouse_except_scroll()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.hold_bar(item, Some(edge), event.position, cx);
            }),
        )
        .tooltip(move |window, cx| Tooltip::new(says).build(window, cx))
        .child(
            div()
                .w(px(3.))
                .h(px(14.))
                .rounded(px(2.))
                .bg(gpui_kit::white().opacity(0.75)),
        )
}

/// The dot off one end of a bar, which draws a link to another.
fn dot(
    item: PlanItem,
    edge: Edge,
    at: usize,
    (left, full): (f32, bool),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let acc = page.acc;
    let (name, says) = match edge {
        Edge::Start => ("start", "Drag to another task to link from the start"),
        Edge::End => ("end", "Drag to another task to link from the end"),
    };
    div()
        .id((says, at))
        .debug_selector(move || format!("link-{name}-{at}"))
        .absolute()
        .left(px(left))
        .top(px(19.))
        .size(px(14.))
        .rounded_full()
        .border_2()
        .border_color(acc)
        .bg(if full { acc } else { page.bg })
        // `scale(1.35)`: a filled dot 19 px wide.
        .hover(move |dot| dot.bg(acc).shadow(ring(0., 2.5, acc, acc)))
        .cursor_crosshair()
        .block_mouse_except_scroll()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.hold_link(item, edge, event.position, cx);
            }),
        )
        .tooltip(move |window, cx| Tooltip::new(says).build(window, cx))
}
