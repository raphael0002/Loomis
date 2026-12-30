//! Settings' Audit log: who changed access, took private data out or removed something, when, and
//! from which device and address, newest first, for people who may read it. A press on an entry
//! shows all that is known about it.
use std::time::Duration;

use domain::UserId;
use gpui_kit::{
    AnyElement, ClickEvent, Div, Entity, FocusHandle, FontWeight, Rgba, Role, SharedString,
    Stateful, Subscription, Task, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{AuditEntry, AuditKind, AuditPage, AuditQuery, MemberRow};
use uuid::Uuid;

use super::{
    super::{
        Workspace,
        planning::{clock_at, date_text, day_at, day_heading, exact_moment, ms_at, today},
        project_header::avatar_slots,
        sprints::{
            kit::Person,
            menu::{self, Look, Mark, Row},
        },
    },
    ask::{self, Asked},
    kit,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    shell::provider_name,
    theme::Palette,
    ui::{self, tokens::PageColors},
};

/// The filters, each with its tab's id.
const KINDS: [(Option<AuditKind>, &str, &str); 6] = [
    (None, "audit-all", "Everything"),
    (Some(AuditKind::Private), "audit-private", "Private data"),
    (Some(AuditKind::Role), "audit-roles", "Roles"),
    (Some(AuditKind::Member), "audit-members", "Members"),
    (Some(AuditKind::Security), "audit-security", "Security"),
    (Some(AuditKind::Work), "audit-work", "Work"),
];

/// How far back the log goes: the days before today, or all of it.
const SINCE: [(Option<i32>, &str); 5] = [
    (None, "Any time"),
    (Some(0), "Today"),
    (Some(6), "Last 7 days"),
    (Some(29), "Last 30 days"),
    (Some(89), "Last 90 days"),
];

const PERSON_MENU: &str = "audit-person";
const SINCE_MENU: &str = "audit-since";

/// How long typing rests before the log is searched.
const TYPING: Duration = Duration::from_millis(250);

/// The table's columns around what happened.
const SIGN: f32 = 42.;
const WHO: f32 = 180.;
const FROM: f32 = 170.;
const WHEN: f32 = 84.;
const FOLD: f32 = 20.;

/// The log as it was asked for, and how far back it is loaded.
pub(super) struct Log {
    pub(super) found: Asked<AuditPage>,
    kind: Option<AuditKind>,
    person: Option<UserId>,
    since: Option<i32>,
    ip: Option<String>,
    /// The entry whose details show.
    open: Option<Uuid>,
    tabs: [FocusHandle; KINDS.len()],
    menus: [FocusHandle; 2],
    find: Entity<InputState>,
    /// Older entries on their way.
    older: Option<Task<()>>,
    exporting: bool,
    _typed: Subscription,
}

impl Log {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Search the log"));
        let typed = cx.subscribe(&find, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.ask_log(TYPING, cx);
            }
        });
        Self {
            found: Asked::default(),
            kind: None,
            person: None,
            since: None,
            ip: None,
            open: None,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            menus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            find,
            older: None,
            exporting: false,
            _typed: typed,
        }
    }

    pub(super) fn query(&self, cx: &gpui_kit::App) -> AuditQuery {
        let typed = self.find.read(cx).value();
        let typed = typed.trim();
        AuditQuery {
            kind: self.kind,
            q: (!typed.is_empty()).then(|| typed.to_owned()),
            before: None,
            person: self.person,
            from_ms: self.since.and_then(|days| ms_at(today().plus(-days), 0)),
            until_ms: None,
            ip: self.ip.clone(),
        }
    }

    /// How many entries a tab has; `None` until the server said, which an older one never does.
    fn count(&self, kind: Option<AuditKind>) -> Option<i64> {
        let counts = &self.found.here()?.counts;
        let of = |kind: AuditKind| -> i64 {
            let same = counts.iter().filter(|count| count.kind == kind);
            same.map(|count| count.count).sum()
        };
        (!counts.is_empty()).then(|| match kind {
            None => counts.iter().map(|count| count.count).sum(),
            Some(AuditKind::Security) => of(AuditKind::Security) + of(AuditKind::SignIn),
            Some(kind) => of(kind),
        })
    }
}

/// "10:12 am" today, "Dec 10, 4:02 pm" before.
fn when(ms: i64) -> String {
    let (day, today) = (day_at(ms), today());
    let clock = clock_at(ms);
    if day == today {
        clock
    } else {
        format!("{}, {clock}", date_text(day, today))
    }
}

impl Workspace {
    /// Asks for the newest entries the filter and the search let through, `after` a while.
    pub(super) fn ask_log(&mut self, after: Duration, cx: &mut Context<Self>) {
        let Some(log) = self.people.as_mut().map(|people| &mut people.log) else {
            return;
        };
        // They would follow the entries about to go.
        log.older = None;
        let query = log.query(cx);
        self.fetch(
            |this| Some(&mut this.people.as_mut()?.log.found),
            after,
            async move |auth, token, workspace| auth.audit(&token, workspace, &query).await,
            cx,
        );
    }

    /// Changes what the log is asked for, and asks for it.
    fn filter_audit(&mut self, change: impl FnOnce(&mut Log), cx: &mut Context<Self>) {
        if let Some(people) = &mut self.people {
            change(&mut people.log);
            people.log.open = None;
            self.ask_log(Duration::ZERO, cx);
        }
    }

    /// Takes every filter off, the words searched for too.
    fn clear_audit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = self.people.as_ref().map(|people| people.log.find.clone()) else {
            return;
        };
        find.update(cx, |find, cx| find.set_value("", window, cx));
        self.filter_audit(
            |log| {
                log.kind = None;
                log.person = None;
                log.since = None;
                log.ip = None;
            },
            cx,
        );
    }

    fn unfold_audit(&mut self, entry: Uuid, cx: &mut Context<Self>) {
        if let Some(people) = &mut self.people {
            let open = &mut people.log.open;
            *open = (*open != Some(entry)).then_some(entry);
            cx.notify();
        }
    }

    fn ask_older(&mut self, cx: &mut Context<Self>) {
        let Some(log) = self.people.as_ref().map(|people| &people.log) else {
            return;
        };
        let last = (log.found.here()).and_then(|page| Some(page.entries.last()?.id));
        if last.is_none() || log.older.is_some() {
            return;
        }
        let query = AuditQuery {
            before: last,
            ..log.query(cx)
        };
        let asked = self.ask_once(
            "Loomis could not load older entries.",
            async move |auth, token, workspace| auth.audit(&token, workspace, &query).await,
            |this, page: Option<AuditPage>, _| {
                let Some(log) = this.people.as_mut().map(|people| &mut people.log) else {
                    return;
                };
                log.older = None;
                if let (Some(new), Some(shown)) = (page, log.found.here_mut()) {
                    shown.entries.extend(new.entries);
                    shown.more = new.more;
                }
            },
            cx,
        );
        if let Some(people) = &mut self.people {
            people.log.older = Some(asked);
        }
        cx.notify();
    }

    /// Asks for all the filters let through, not just the pages shown, and saves it where the
    /// person picks.
    fn export_log(&mut self, cx: &mut Context<Self>) {
        let Some(log) = self.people.as_mut().map(|people| &mut people.log) else {
            return;
        };
        if std::mem::replace(&mut log.exporting, true) {
            return;
        }
        let query = log.query(cx);
        self.ask_once(
            "The audit log was not exported.",
            async move |auth, token, workspace| auth.export_audit(&token, workspace, &query).await,
            |this, csv: Option<String>, cx| {
                if let Some(people) = &mut this.people {
                    people.log.exporting = false;
                }
                if let Some(csv) = csv {
                    let stem = format!("loomis-audit-log-{}", today());
                    Self::save_export(&stem, vec![("csv", csv.into_bytes())], cx);
                }
            },
            cx,
        )
        .detach();
        cx.notify();
    }
}

pub(super) fn render(
    this: &mut Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    // The columns need 760 px beside the section list; under that an entry is two lines.
    let width = this.page_width(window);
    let narrow = width <= 1050.;
    let size = if width <= 480. {
        Size::Small
    } else {
        Size::Large
    };
    let person = person_filter(this, p, cx);
    let since = since_filter(this, p, cx);
    let this = &*this;
    let log = &this.people.as_ref()?.log;
    let line = "Who did what, when and from where: access, sign-ins, private data and removals.";
    let export = kit::paged(p, |page| {
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            this.export_log(cx);
        };
        let name = if log.exporting {
            "Exporting…"
        } else {
            "Export"
        };
        div().child(
            kit::button("audit-export", "Export the audit log", page, press, cx)
                .child(ui::icon(Icon::Export, 15., page.tx))
                .child(name),
        )
    });
    let note = "Entries can’t be edited or deleted. They are kept for 2 years.";
    Some(
        kit::section("Audit log", line, Some(export.into_any_element()), p)
            .child(kit::paged(p, |page| {
                let filters = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(person)
                    .child(since)
                    .child(finder(log, page))
                    .children(chosen(log, page, cx));
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(12.))
                    .child(kinds(log, size, p, page, cx))
                    .child(filters.w_full())
            }))
            .child(kit::paged(p, |page| table(this, log, narrow, p, page, cx)))
            .child(kit::paged(p, |page| {
                foot(log, page, cx).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(ui::icon(Icon::Lock, 13., page.mu))
                        .child(note),
                )
            })),
    )
}

/// The kinds of entries, each with how many there are.
fn kinds(
    log: &Log,
    size: Size,
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let tabs = KINDS.into_iter().zip(&log.tabs);
    let tabs = tabs.map(|((kind, id, name), focus)| {
        let count = log.count(kind).map(|count| {
            div()
                .ml(px(6.))
                .text_size(px(11.5))
                .text_color(page.mu)
                .child(count.to_string())
        });
        segmented::tab(id.into(), name, kind == log.kind, focus, size, p.mode)
            .flex_none()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.filter_audit(|log| log.kind = kind, cx);
            }))
            .child(name)
            .children(count)
    });
    segmented::track("audit-kinds", "Entries shown", size, p.mode)
        .max_w_full()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .children(tabs)
}

fn finder(log: &Log, page: &PageColors) -> impl IntoElement + use<> {
    kit::field_box(page)
        .flex_1()
        .min_w(px(220.))
        .max_w(px(360.))
        .child(ui::icon(Icon::Search, 14., page.mu))
        .child(
            Input::new(&log.find)
                .aria_label("Search the log")
                .appearance(false)
                .p_0()
                .text_size(px(13.5)),
        )
}

/// The address the log is narrowed to, and what takes every filter off.
fn chosen(log: &Log, page: &PageColors, cx: &mut Context<Workspace>) -> Vec<AnyElement> {
    let mut shown = Vec::new();
    if let Some(ip) = &log.ip {
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            this.filter_audit(|log| log.ip = None, cx);
        };
        let names = (ip.as_str(), "the address");
        shown.push(kit::chip("audit-ip", names, page, press, cx).into_any_element());
    }
    if log.query(cx) != AuditQuery::default() {
        let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.clear_audit(window, cx);
        };
        let clear = kit::button("audit-clear", "Clear the filters", page, press, cx)
            .border_color(gpui_kit::transparent_black())
            .bg(gpui_kit::transparent_black())
            .text_color(page.tx2);
        shown.push(clear.child("Clear").into_any_element());
    }
    shown
}

/// A filter's button with its menu under it.
fn filter(
    this: &mut Workspace,
    (id, title): (&'static str, &'static str),
    (icon, name): (Icon, String),
    focus: &FocusHandle,
    rows: Vec<Row>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let look = Look {
        title: title.into(),
        width: 220.,
        right: false,
        under: 36.,
    };
    let menu = menu::under(this, id, &look, |_| rows, p, cx);
    let button = kit::paged(p, |page| {
        ui::outlined(id, title, focus, p)
            .px(px(12.))
            .rounded(px(10.))
            .border_color(page.b2)
            .gap(px(7.))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.press_menu(&id.into(), event, window, cx);
            }))
            .child(ui::icon(icon, 14., page.tx2))
            .child(ui::words(name))
            .child(ui::icon(Icon::ChevronDown, 11., page.mu))
    });
    div().relative().flex_none().child(button).children(menu)
}

fn person_filter(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let Some(log) = this.people.as_ref().map(|people| &people.log) else {
        return div();
    };
    let (chosen, focus) = (log.person, log.menus[0].clone());
    let mut people: Vec<Person> = {
        let model = this.engine.model();
        let slots = avatar_slots(&model);
        let person = |member: &MemberRow| Person {
            user: member.user,
            name: member.name.clone(),
            slot: slots.get(&member.user).copied(),
        };
        model.members().map(person).collect()
    };
    people.sort_by_cached_key(|person| person.name.to_lowercase());
    let name = chosen.map_or_else(
        || "Everyone".to_owned(),
        |user| {
            let found = people.iter().find(|person| person.user == user);
            found.map_or_else(|| "Former member".to_owned(), Person::first_name)
        },
    );
    let pick = |user: Option<UserId>| {
        move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.filter_audit(|log| log.person = user, cx);
        }
    };
    let everyone = Row::new("Everyone", pick(None))
        .mark(Mark::Icon(Icon::User))
        .on(chosen.is_none());
    let people = people.into_iter().map(|person| {
        Row::new(person.name.clone(), pick(Some(person.user)))
            .on(chosen == Some(person.user))
            .mark(Mark::Face(person))
    });
    let rows = std::iter::once(everyone).chain(people).collect();
    let about = (PERSON_MENU, "Whose entries show");
    filter(this, about, (Icon::User, name), &focus, rows, p, cx)
}

fn since_filter(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let Some(log) = this.people.as_ref().map(|people| &people.log) else {
        return div();
    };
    let (chosen, focus) = (log.since, log.menus[1].clone());
    let name = SINCE.iter().find(|(since, _)| *since == chosen);
    let name = name.map_or("Any time", |(_, name)| *name).to_owned();
    let rows = SINCE.into_iter().map(|(since, name)| {
        Row::new(name, move |this, _, cx| {
            this.filter_audit(|log| log.since = since, cx);
        })
        .on(since == chosen)
    });
    let about = (SINCE_MENU, "How far back");
    let rows = rows.collect();
    filter(this, about, (Icon::Calendar, name), &focus, rows, p, cx)
}

fn table(
    this: &Workspace,
    log: &Log,
    narrow: bool,
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.ask_log(Duration::ZERO, cx);
    };
    let about = ("audit-waiting", "the audit log");
    if let Some(waiting) = ask::waiting(&log.found, about, page, retry, cx) {
        return kit::card(page).child(waiting);
    }
    let entries = log.found.here().map_or(&[][..], |found| &found.entries);
    if entries.is_empty() {
        let (title, line) = if log.query(cx) == AuditQuery::default() {
            (
                "Nothing here yet",
                "Changes to roles, members and sign-in appear in this list.",
            )
        } else {
            ("Nothing found", "Try another word or filter.")
        };
        return kit::card(page).child(kit::nothing(title, line, page));
    }
    let head = kit::table_head(page)
        .when(!narrow, |head| {
            head.child(kit::column(SIGN))
                .child(kit::column(WHO).child("Who"))
        })
        .child(kit::wide().child("What happened"))
        .when(!narrow, |head| {
            head.child(kit::column(FROM).child("Device and address"))
                .child(kit::column(WHEN).child("Time"))
                .child(kit::column(FOLD))
        });
    let model = this.engine.model();
    let slots = avatar_slots(&model);
    let today = today();
    let (mut rows, mut day): (Vec<AnyElement>, _) = (Vec::new(), None);
    for (at, entry) in entries.iter().enumerate() {
        let on = day_at(entry.at_ms);
        if day.replace(on) != Some(on) {
            rows.push(heading(day_heading(on, today), at == 0, page));
        }
        let member = entry.actor.and_then(|user| model.member(user));
        let who = Who {
            name: match (member, entry.actor) {
                (Some(member), _) => &member.name,
                (None, Some(_)) => "Former member",
                (None, None) => "Not signed in",
            },
            email: member.map(|member| member.email.as_str()),
            slot: entry.actor.and_then(|user| slots.get(&user).copied()),
            known: entry.actor.is_some(),
        };
        let open = log.open == Some(entry.id);
        rows.push(row((at, entry), &who, (narrow, open), p, page, cx));
        if open {
            rows.push(details(entry, &who, narrow, page, cx));
        }
    }
    let width = if narrow { 0. } else { 760. };
    kit::table("audit", "Audit log", width, head, rows, page)
}

/// Who did it, as far as the workspace still knows.
struct Who<'a> {
    name: &'a str,
    email: Option<&'a str>,
    slot: Option<ui::Face>,
    known: bool,
}

/// The day the entries under it are of.
fn heading(day: String, first: bool, page: &PageColors) -> AnyElement {
    div()
        .id(SharedString::from(format!("audit-day-{day}")))
        .role(Role::Heading)
        .aria_label(day.clone())
        .h(px(32.))
        .px(px(16.))
        .flex()
        .items_center()
        .when(!first, Styled::border_t_1)
        .border_color(page.b1)
        .bg(page.bg)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx2)
        .child(day)
        .into_any_element()
}

/// A kind's icon, its colours, and what it is called.
fn sign(kind: AuditKind, page: &PageColors) -> (Icon, Rgba, Rgba, &'static str) {
    match kind {
        AuditKind::Role => (Icon::NavRoles, page.info_bg, page.info_fg, "Roles"),
        AuditKind::Member => (Icon::UserPlus, page.ok_bg, page.ok_fg, "Members"),
        AuditKind::Security => (Icon::Lock, page.bad_bg, page.bad_fg, "Security"),
        AuditKind::Private => (Icon::Eye, page.warn_bg, page.warn_fg, "Private data"),
        AuditKind::SignIn => (Icon::User, page.soft, page.tx2, "Sign-in"),
        AuditKind::Work => (Icon::Board, page.soft, page.acc_tx, "Work"),
        AuditKind::Unknown => (Icon::Dot, page.soft, page.mu, "Other"),
    }
}

fn row(
    (at, entry): (usize, &AuditEntry),
    who: &Who<'_>,
    (narrow, open): (bool, bool),
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    // Some entries come from the server itself, or from a device that gave no name.
    let device = &entry.device;
    let after = if device.is_empty() {
        String::new()
    } else {
        format!(", from {device}")
    };
    let label = format!("{}, {}: {}{after}", when(entry.at_ms), who.name, entry.what);
    let clock = clock_at(entry.at_ms);
    let cell = |text: String| div().min_w_0().truncate().child(text);
    let (hov, id) = (page.row_hov, entry.id);
    let what = div().min_w_0().child(entry.what.clone());
    let (icon, tint, ink, _) = sign(entry.kind, page);
    let mark = div()
        .size(px(28.))
        .flex_none()
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .bg(tint)
        .child(ui::icon(icon, 14., ink));
    let fold = if open {
        Icon::ChevronDown
    } else {
        Icon::Chevron
    };
    let fold = ui::icon(fold, 12., page.mu);
    let row = div()
        .id(SharedString::from(format!("audit-{}", entry.id)))
        .debug_selector(move || format!("audit-row-{at}"))
        .role(Role::ListItem)
        .aria_label(label)
        .aria_expanded(open)
        .tab_index(0)
        .min_h(px(52.))
        .px(px(16.))
        .py(px(8.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .text_size(px(13.5))
        .cursor_pointer()
        .when(open, |row| row.bg(page.row_sel))
        .when(!open, |row| row.hover(move |row| row.bg(hov)))
        .focus_visible(|row| row.border_color(ui::tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.unfold_audit(id, cx)));
    if narrow {
        let under = div()
            .text_size(px(12.5))
            .text_color(page.mu)
            .child(format!("{}, {clock}{after}", who.name));
        let lines = div().flex_1().min_w_0().child(what).child(under);
        return row
            .gap(px(12.))
            .child(mark)
            .child(lines)
            .child(fold)
            .into_any_element();
    }
    let face = who.known.then(|| ui::avatar(who.name, who.slot, 24., p));
    let from = if device.is_empty() { "–" } else { device };
    let from = cell(from.to_owned()).text_color(page.tx2);
    let address = entry.ip.clone();
    let address = address.map(|ip| cell(ip).text_size(px(12.)).text_color(page.mu));
    row.child(kit::column(SIGN).child(mark))
        .child(
            kit::column(WHO)
                .gap(px(9.))
                .pr(px(12.))
                .children(face)
                .child(
                    cell(who.name.to_owned())
                        .when(who.known, |who| who.font_weight(FontWeight::MEDIUM)),
                ),
        )
        .child(what.flex_1().pr(px(16.)))
        .child(
            kit::column(FROM)
                .pr(px(12.))
                .child(div().min_w_0().child(from).children(address)),
        )
        .child(kit::column(WHEN).text_color(page.mu).child(clock))
        .child(kit::column(FOLD).justify_end().child(fold))
        .into_any_element()
}

/// All that is known about an entry, under its row.
fn details(
    entry: &AuditEntry,
    who: &Who<'_>,
    narrow: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (_, _, _, kind) = sign(entry.kind, page);
    let known = |text: String| (!text.is_empty()).then_some(text);
    let provider = entry.provider.map(provider_name);
    let facts = [
        ("Time", Some(exact_moment(entry.at_ms))),
        ("Kind", Some(kind.to_owned())),
        ("Person", Some(who.name.to_owned())),
        ("Email", who.email.map(str::to_owned)),
        ("Device", known(entry.device.clone())),
        ("App", known(entry.app_text())),
        ("Address", entry.ip.clone()),
        ("Signed in with", provider.map(str::to_owned)),
        ("Sign-in ID", entry.session.map(|id| id.to_string())),
        ("Entry ID", Some(entry.id.to_string())),
    ];
    let facts = facts.into_iter().map(|(name, value)| {
        // What was not kept is said, so nobody takes it for a fault of the page.
        let ink = if value.is_some() { page.tx } else { page.mu };
        let value = value.unwrap_or_else(|| "Not recorded".to_owned());
        div()
            .id(name)
            .role(Role::Label)
            .aria_label(format!("{name}: {value}"))
            .w(gpui_kit::relative(if narrow { 1. } else { 0.5 }))
            .py(px(5.))
            .pr(px(16.))
            .flex()
            .gap(px(12.))
            .child(
                div()
                    .w(px(104.))
                    .flex_none()
                    .text_color(page.mu)
                    .child(name),
            )
            .child(div().flex_1().min_w_0().text_color(ink).child(value))
    });
    let person = entry.actor.map(|user| {
        let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            this.filter_audit(|log| (log.kind, log.person) = (None, Some(user)), cx);
        };
        let name = "Everything this person did";
        kit::button("audit-of-person", name, page, press, cx)
            .h(px(32.))
            .child(ui::icon(Icon::User, 13., page.tx2))
            .child(name)
    });
    let address = entry.ip.clone().map(|ip| {
        let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            let ip = Some(ip.clone());
            this.filter_audit(|log| (log.kind, log.ip) = (None, ip), cx);
        };
        let name = "Everything from this address";
        kit::button("audit-of-address", name, page, press, cx)
            .h(px(32.))
            .child(ui::icon(Icon::Search, 13., page.tx2))
            .child(name)
    });
    let more = div()
        .mt(px(10.))
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .children(person)
        .children(address);
    let inside = div()
        .id("audit-details")
        .debug_selector(|| "audit-details".to_owned())
        .role(Role::Group)
        .aria_label("Details of the entry")
        .pl(px(if narrow { 16. } else { 16. + SIGN }))
        .pr(px(16.))
        .pt(px(6.))
        .pb(px(16.))
        .bg(page.row_sel)
        .text_size(px(13.))
        .child(div().flex().flex_wrap().children(facts))
        .child(more);
    let id = SharedString::from(format!("audit-open-{}", entry.id));
    motion::fade(id, inside).into_any_element()
}

/// "Show older entries", while there are any.
fn foot(log: &Log, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let more = log.found.here().is_some_and(|found| found.more);
    let older = more.then(|| {
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            this.ask_older(cx);
        };
        let name = if log.older.is_some() {
            "Loading…"
        } else {
            "Show older entries"
        };
        kit::button("audit-older", "Show older entries", page, press, cx).child(name)
    });
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(16.))
        .children(older)
}
