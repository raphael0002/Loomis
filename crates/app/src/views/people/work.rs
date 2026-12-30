//! People (G then P): what each person logged and finished, worked out by the server from the
//! records of their work (`design/v3/source/People.dc.html`). The page never scores or ranks
//! anyone: people stand by name, and every measure beside the range usual in the workspace.
mod access;
mod person;
mod team;

use crate::ui::Clickable as _;
use std::time::Duration;

use domain::{Level, PEOPLE_WEEKS, Permission, UserId, UsualRange, days_tenths, reaches};
use gpui_kit::{
    AnyElement, Div, FocusHandle, MouseDownEvent, Rgba, Role, ScrollHandle, SharedString, Stateful,
    Window, div, prelude::*, transparent_black,
};
use protocol::{AuditPage, PeopleReport, PersonReport};

use super::{
    super::{
        OpenWork, Workspace,
        insights::{days_text, tenths_text},
        menu::{self, Menu, Side},
        pager::Paging,
        planning::today,
        sprints::dates,
    },
    ask::Asked,
    kit,
};
use crate::{
    components::charts::trend::trend,
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// The parts of one person's page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Work,
    Log,
}

pub(in crate::views) struct Screen {
    /// The page itself, focused so its keys work.
    pub(in crate::views) focus: FocusHandle,
    pub(in crate::views) scroll: ScrollHandle,
    /// The period, one of `PEOPLE_WEEKS`.
    weeks: u16,
    /// Whose page is open; everyone's when `None`.
    person: Option<UserId>,
    team: Asked<PeopleReport>,
    one: Asked<PersonReport>,
    tab: Tab,
    tabs: [FocusHandle; 3],
    /// The page of their tasks that shows.
    paging: Paging,
    /// The people of the table, as last drawn.
    rows: Vec<FocusHandle>,
    /// The period's menu.
    menu: Menu<()>,
    /// Who can see this, while open.
    access: Option<kit::Ends>,
    /// Who opened the page lately, for those who may read the audit log.
    views: Asked<AuditPage>,
    /// What had the keyboard before the menu or the sheet took it.
    back: Option<FocusHandle>,
    exporting: bool,
}

impl Screen {
    fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            weeks: PEOPLE_WEEKS[0],
            person: None,
            team: Asked::default(),
            one: Asked::default(),
            tab: Tab::Overview,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            paging: Paging::first(cx),
            rows: Vec::new(),
            menu: Menu::new(),
            access: None,
            views: Asked::default(),
            back: None,
            exporting: false,
        }
    }

    pub(in crate::views) const fn person(&self) -> Option<UserId> {
        self.person
    }

    fn show(&mut self, person: Option<UserId>) {
        if self.person != person {
            self.person = person;
            self.one = Asked::default();
            self.tab = Tab::Overview;
            self.paging.restart();
            self.scroll.set_offset(gpui_kit::Point::default());
        }
    }
}

/// Opening People from anywhere.
pub(in crate::views) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenWork, window, cx| this.open_work(None, window, cx)))
}

impl Workspace {
    /// Whose work I may see: nobody's, my own, my team's or everyone's. Guests see none.
    fn work_level(&self) -> Level {
        let actor = self.engine.model().actor(None);
        actor
            .filter(|me| !me.kind.guest() && reaches(me, Permission::SeePeople, me.user, false))
            .map_or(Level::No, |me| me.rights.level(Permission::SeePeople))
    }

    pub(in crate::views) fn has_work_page(&self) -> bool {
        self.work_level() != Level::No
    }

    /// Whether I may open `user`'s page: they work here now, and my right reaches them.
    pub(super) fn sees_work_of(&self, user: UserId) -> bool {
        let model = self.engine.model();
        let works = model.member(user).is_some_and(|member| {
            member.status == domain::MembershipStatus::Active && !model.held(member).kind.guest()
        });
        works
            && self.has_work_page()
            && model
                .actor(None)
                .is_some_and(|me| reaches(&me, Permission::SeePeople, user, model.leads(user)))
    }

    /// Opens everyone's work, or `person`'s. Whoever sees only their own page goes to it.
    pub(in crate::views) fn open_work(
        &mut self,
        person: Option<UserId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let person = match self.work_level() {
            Level::No => {
                return self.show_toast("Your role doesn’t include People.", cx);
            }
            Level::Own => Some(self.engine.model().me()),
            Level::Team | Level::All => person,
        };
        if self.work.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            self.work = Some(Screen::new(cx));
        }
        self.close_work_popup(window, cx);
        if let Some(work) = &mut self.work {
            work.show(person);
            work.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// True if People was open; the issues come back.
    pub(in crate::views) fn close_work(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.work.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        cx.notify();
        true
    }

    /// Esc on someone's page goes back to everyone's; true if it did.
    pub(in crate::views) fn leave_worker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = self.work.as_ref().is_some_and(|work| work.person.is_some());
        let leaves = open && self.work_level() > Level::Own;
        if leaves {
            self.open_work(None, window, cx);
        }
        leaves
    }

    /// True if the period's menu or the sheet was open; the keyboard goes back to where it was.
    pub(in crate::views) fn close_work_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(work) = &mut self.work else {
            return false;
        };
        let open = work.menu.close().is_some() || work.access.take().is_some();
        if open {
            if let Some(back) = work.back.take() {
                back.focus(window, cx);
            }
            cx.notify();
        }
        open
    }

    /// J/K and ↑/↓ walk the people of the table.
    pub(in crate::views) fn step_work(
        &mut self,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = |work: &&Screen| work.person.is_none() && work.access.is_none();
        if let Some(work) = self.work.as_ref().filter(open) {
            menu::step(&work.rows, rows > 0, window, cx);
        }
    }

    fn open_period(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        if let Some(work) = &mut self.work {
            work.back = focused.or_else(|| Some(work.focus.clone()));
            let at = PEOPLE_WEEKS.iter().position(|weeks| *weeks == work.weeks);
            let count = PEOPLE_WEEKS.len();
            work.menu.open((), count, at.unwrap_or(0), window, cx);
        }
        cx.notify();
    }

    fn pick_period(&mut self, weeks: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.close_work_popup(window, cx);
        if let Some(work) = self.work.as_mut().filter(|work| work.weeks != weeks) {
            work.weeks = weeks;
            work.team = Asked::default();
            work.one = Asked::default();
            work.paging.restart();
        }
    }
}

/// Asking the server.
impl Workspace {
    /// Asks for what the page shows and has not got.
    fn ask_work(&mut self, cx: &mut Context<Self>) {
        let online = self.online();
        let Some(work) = &self.work else {
            return;
        };
        let views = work.access.is_some() && work.views.wanted(online);
        match work.person {
            None if work.team.wanted(online) => self.ask_team(cx),
            Some(user) if work.one.wanted(online) => self.ask_person(user, cx),
            _ => {}
        }
        if views && self.holds(Permission::ReadAudit) {
            self.ask_views(cx);
        }
    }

    fn ask_team(&mut self, cx: &mut Context<Self>) {
        let weeks = self
            .work
            .as_ref()
            .map_or(PEOPLE_WEEKS[0], |work| work.weeks);
        self.fetch(
            |this| Some(&mut this.work.as_mut()?.team),
            Duration::ZERO,
            async move |auth, token, workspace| auth.people(&token, workspace, weeks).await,
            cx,
        );
    }

    fn ask_person(&mut self, user: UserId, cx: &mut Context<Self>) {
        let weeks = self
            .work
            .as_ref()
            .map_or(PEOPLE_WEEKS[0], |work| work.weeks);
        self.fetch(
            |this| Some(&mut this.work.as_mut()?.one),
            Duration::ZERO,
            async move |auth, token, workspace| auth.person(&token, workspace, user, weeks).await,
            cx,
        );
    }

    /// Saves the table as a spreadsheet where the person picks. The server notes it in the audit
    /// log.
    fn export_work(&mut self, cx: &mut Context<Self>) {
        let Some(work) = &mut self.work else {
            return;
        };
        if std::mem::replace(&mut work.exporting, true) {
            return;
        }
        let weeks = work.weeks;
        self.ask_once(
            "People was not exported.",
            async move |auth, token, workspace| auth.export_people(&token, workspace, weeks).await,
            |this, csv: Option<String>, cx| {
                if let Some(work) = &mut this.work {
                    work.exporting = false;
                }
                if let Some(csv) = csv {
                    let stem = format!("loomis-people-{}", today());
                    Self::save_export(&stem, vec![("csv", csv.into_bytes())], cx);
                }
            },
            cx,
        )
        .detach();
        cx.notify();
    }
}

/// People in place of the issues, when open.
pub(in crate::views) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.work.as_ref()?;
    let level = this.work_level();
    let me = this.engine.model().me();
    if let Some(work) = this.work.as_mut().filter(|_| level == Level::Own) {
        // The right to see the others may go while the page is open.
        work.show(Some(me));
    }
    if level != Level::No {
        this.ask_work(cx);
    }
    let work = this.work.as_mut()?;
    let people = work.team.here().map_or(0, |report| report.people.len());
    work.rows
        .resize_with(people, || cx.focus_handle().tab_stop(true));
    let (focus, scroll, person) = (work.focus.clone(), work.scroll.clone(), work.person);
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let width = this.page_width(window);
    let body = match person {
        _ if level == Level::No => {
            let line = "Your role doesn’t include it any more.";
            div().child(kit::card(&page).child(kit::nothing("No People here", line, &page)))
        }
        None => team::render(this, width, &p, window, cx),
        Some(user) => person::render(this, user, width, &p, window, cx),
    };
    let side = if width <= NARROW { 16. } else { 28. };
    Some(
        div()
            .id("work")
            .key_context("Work")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("People")
            .flex_1()
            .min_w_0()
            .h_full()
            .text_color(page.tx)
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(
                body.pt(px(if width <= NARROW { 16. } else { 22. }))
                    .px(px(side))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(18.)),
            )
            .children(access::sheet(this, &page, window, cx))
            .into_any_element(),
    )
}

/// The page width from which down its margins shrink (`People.dc.html`, `.pg`).
const NARROW: f32 = 720.;
/// And from which down the figures go without their small lines (`.h5`).
const SMALL: f32 = 480.;

fn weeks_text(weeks: u16) -> String {
    format!("Last {weeks} weeks")
}

/// The period, with a menu to change it.
fn period(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let work = this.work.as_ref()?;
    let (weeks, open) = (work.weeks, work.menu.is_open(()));
    let label = format!("Period, {}. Change", weeks_text(weeks));
    let button = kit::button("work-period", label, page, Workspace::open_period, cx)
        .aria_expanded(open)
        .child(ui::icon(Icon::Calendar, 15., page.tx))
        .child(weeks_text(weeks))
        .child(ui::icon(Icon::ChevronDown, 12., page.mu));
    let step: menu::Step = |this, forward, window, cx| {
        if let Some(work) = &this.work {
            work.menu.step(forward, window, cx);
        }
    };
    let panel = open.then(|| {
        let day = today();
        let items = PEOPLE_WEEKS.iter().zip(work.menu.rows());
        let items: Vec<_> = items
            .map(|(&each, focus)| {
                let text = menu::Text {
                    name: weeks_text(each),
                    hint: dates(domain::period_start(day, each), day),
                    ..menu::Text::default()
                };
                let id = format!("work-period-{each}");
                menu::item(id, Some(focus), text, each == weeks, page).on_click(cx.listener(
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.pick_period(each, window, cx);
                    },
                ))
            })
            .collect();
        let panel = menu::panel("Period", 270., page, step, cx).children(items);
        let close = cx.listener(|this, _: &MouseDownEvent, window, cx| {
            this.close_work_popup(window, cx);
        });
        menu::place(panel, Side::Right, false, 6., window, close)
    });
    Some(div().relative().flex_none().child(button).children(panel))
}

/// What stands under a figure: how its weeks went, or a bar and its ticks.
enum Mark {
    Trend(Vec<u32>),
    Bar(Vec<(f32, Rgba)>, Vec<(f32, Rgba)>),
}

/// One figure of a page's strip: its name and detail, the value and its mark.
fn figure(
    (name, value, detail): (&'static str, String, String),
    mark: Mark,
    width: f32,
    p: &Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (track, line) = match mark {
        Mark::Bar(parts, ticks) => (ui::meter_marked(&parts, &ticks, p), None),
        Mark::Trend(weeks) => {
            let weeks: Vec<i64> = weeks.into_iter().map(i64::from).collect();
            let id = format!("{name}-{}", weeks.len());
            (div().h(px(5.)), trend(id, &weeks, 34., page.acc))
        }
    };
    let line = line.filter(|_| width > SMALL).map(|line| {
        div()
            .absolute()
            .right(px(16.))
            .bottom(px(12.))
            .w(px(100.))
            .h(px(34.))
            .child(line)
    });
    ui::stat(name, value, (detail, page.mu), track, p)
        .relative()
        .children(line)
}

/// "2.1 days", or "5 h" for less than one.
fn span(hours: u32) -> String {
    if hours < 24 {
        format!("{hours} h")
    } else {
        days_text(days_tenths(hours))
    }
}

/// "87% – 105%": a usual range as `text` says its ends.
fn between(range: UsualRange, text: impl Fn(u32) -> String) -> String {
    if range.low == range.high {
        text(range.low)
    } else {
        format!("{} – {}", text(range.low), text(range.high))
    }
}

fn percent(value: u32) -> String {
    format!("{value}%")
}

/// "1 task", "3 tasks".
fn tasks(count: u32) -> String {
    if count == 1 {
        "1 task".to_owned()
    } else {
        format!("{count} tasks")
    }
}

/// `parts` equal pieces of a bar, `on` of them filled.
fn pieces(on: u32, parts: u32, page: &PageColors) -> Vec<(f32, Rgba)> {
    let share = ui::share(1, i64::from(parts.max(1))) * 0.99;
    (0..parts)
        .map(|at| (share, if at < on { page.acc } else { page.b4 }))
        .collect()
}

/// "40 hours a week", "37.5 hours a week".
fn week_text(minutes: u16) -> String {
    let tenths = (u32::from(minutes) + 3) / 6;
    format!("{} hours a week", tenths_text(tenths))
}

/// Presses anywhere on the row it is the last child of.
fn cover(
    id: String,
    label: String,
    focus: Option<&FocusHandle>,
    press: impl kit::Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let selector = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(label)
        .map(|cover| match focus {
            Some(focus) => cover.track_focus(focus),
            None => cover.tab_index(0),
        })
        .absolute()
        .inset_0()
        .rounded(px(8.))
        .border_2()
        .border_color(transparent_black())
        .clickable()
        .focus_visible(|cover| cover.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            press(this, window, cx);
        }))
}

/// Someone as the page names them.
struct Named {
    name: String,
    /// What they do; empty when they have not said.
    title: String,
    slot: Option<ui::Face>,
}

impl Named {
    fn of(this: &Workspace, user: UserId) -> Self {
        let model = this.engine.model();
        let slot = super::super::project_header::avatar_slots(&model)
            .get(&user)
            .copied();
        let member = model.member(user);
        Self {
            name: member.map_or_else(|| "Former member".to_owned(), |m| m.name.clone()),
            title: member.map_or_else(String::new, |m| m.title.clone()),
            slot,
        }
    }

    fn first(&self) -> &str {
        super::super::conversation::first_name(&self.name)
    }
}

#[cfg(test)]
mod tests;
