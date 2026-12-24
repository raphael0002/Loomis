//! Settings' Audit log (`Settings.dc.html:136`): who changed access and who took private data
//! out, newest first, for people who may read it.
use std::time::Duration;

use gpui_kit::{
    AnyElement, Div, Entity, FocusHandle, FontWeight, Role, SharedString, Subscription, Task,
    Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{AuditEntry, AuditKind, AuditPage, AuditQuery};

use super::{
    super::{
        Workspace,
        conversation::initials,
        planning::{chat_clock_at, date_text, day_at, today},
        project_header::avatar_slots,
    },
    ask::{self, Asked},
    kit,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{self, tokens::PageColors},
};

/// The filters, each with its tab's id.
const KINDS: [(Option<AuditKind>, &str, &str); 5] = [
    (None, "audit-all", "Everything"),
    (Some(AuditKind::Private), "audit-private", "Private data"),
    (Some(AuditKind::Role), "audit-roles", "Roles"),
    (Some(AuditKind::Member), "audit-members", "Members"),
    (Some(AuditKind::Security), "audit-security", "Security"),
];

/// How long typing rests before the log is searched.
const TYPING: Duration = Duration::from_millis(250);

/// The table's columns around what happened.
const WHEN: f32 = 150.;
const WHO: f32 = 180.;
const FROM: f32 = 150.;

/// The log as it was asked for, and how far back it is loaded.
pub(super) struct Log {
    pub(super) found: Asked<AuditPage>,
    kind: Option<AuditKind>,
    tabs: [FocusHandle; KINDS.len()],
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
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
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
        }
    }
}

/// "10:12 am" today, "Dec 10, 4:02 pm" before.
fn when(ms: i64) -> String {
    let (day, today) = (day_at(ms), today());
    let clock = chat_clock_at(ms);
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

    fn show_audit(&mut self, kind: Option<AuditKind>, cx: &mut Context<Self>) {
        if let Some(people) = &mut self.people {
            people.log.kind = kind;
            self.ask_log(Duration::ZERO, cx);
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

    /// Asks for the whole log and saves it where the person picks.
    fn export_log(&mut self, cx: &mut Context<Self>) {
        let Some(log) = self.people.as_mut().map(|people| &mut people.log) else {
            return;
        };
        if std::mem::replace(&mut log.exporting, true) {
            return;
        }
        self.ask_once(
            "The audit log was not exported.",
            async move |auth, token, workspace| auth.export_audit(&token, workspace).await,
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
    this: &Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let log = &this.people.as_ref()?.log;
    // The four columns need 760 px beside the section list; under that an entry is two lines.
    let width = this.page_width(window);
    let narrow = width <= 1050.;
    let size = if width <= 480. {
        Size::Small
    } else {
        Size::Large
    };
    let line = "Who changed what, and who opened private data.";
    let export = kit::zone("audit-export-zone", p, |_, page| {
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
            .child(kit::zone("audit-toolbar", p, |p, page| {
                toolbar(log, size, p, page, cx)
            }))
            .child(kit::zone("audit-log", p, |p, page| {
                table(this, log, narrow, p, page, cx)
            }))
            .child(kit::zone("audit-note", p, |_, page| {
                foot(log, page, cx).child(div().text_size(px(12.5)).text_color(page.mu).child(note))
            })),
    )
}

/// The filters and the search.
fn toolbar(
    log: &Log,
    size: Size,
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let tabs = KINDS.into_iter().zip(&log.tabs);
    let tabs = tabs.map(|((kind, id, name), focus)| {
        segmented::tab(id.into(), name, kind == log.kind, focus, size, p.mode)
            .flex_none()
            .on_click(cx.listener(move |this, _, _, cx| this.show_audit(kind, cx)))
            .child(name)
    });
    let tabs = segmented::track("audit-kinds", "Entries shown", size, p.mode)
        .max_w_full()
        .overflow_x_scroll()
        .children(tabs);
    let find = kit::field_box(page)
        .w(px(220.))
        .child(ui::icon(Icon::Search, 14., page.mu))
        .child(
            Input::new(&log.find)
                .aria_label("Search the log")
                .appearance(false)
                .p_0()
                .text_size(px(13.5)),
        );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(tabs)
        .child(find)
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
            head.child(kit::column(WHEN).child("When"))
                .child(kit::column(WHO).child("Who"))
        })
        .child(kit::wide().child("What happened"))
        .when(!narrow, |head| head.child(kit::column(FROM).child("From")));
    let model = this.engine.model();
    let slots = avatar_slots(&model);
    let rows = entries.iter().enumerate().map(|(at, entry)| {
        let actor = entry.actor;
        let slot = actor.and_then(|user| slots.get(&user).copied());
        let name = actor.map(|user| {
            let member = model.member(user);
            member.map_or("Former member", |member| member.name.as_str())
        });
        row(at, entry, (name, slot), narrow, p, page)
    });
    let rows: Vec<AnyElement> = rows.collect();
    let width = if narrow { 0. } else { 760. };
    kit::table("audit", "Audit log", width, head, rows, page)
}

fn row(
    at: usize,
    entry: &AuditEntry,
    (name, slot): (Option<&str>, Option<usize>),
    narrow: bool,
    p: &Palette,
    page: &PageColors,
) -> AnyElement {
    let when = when(entry.at_ms);
    let who = name.unwrap_or("Not signed in");
    // Some entries come from the server itself, or from a device that gave no name.
    let device = &entry.device;
    let (from, after) = if device.is_empty() {
        ("–".to_owned(), String::new())
    } else {
        (device.clone(), format!(", from {device}"))
    };
    let label = format!("{when}, {who}: {}{after}", entry.what);
    let cell = |text: String| div().min_w_0().truncate().child(text);
    let hov = page.row_hov;
    let face = name.map(|name| initials(name, slot, 24., 9., p));
    let what = div().min_w_0().child(entry.what.clone());
    let row = div()
        .id(SharedString::from(format!("audit-{}", entry.id)))
        .debug_selector(move || format!("audit-row-{at}"))
        .role(Role::ListItem)
        .aria_label(label)
        .min_h(px(46.))
        .px(px(16.))
        .py(px(8.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .text_size(px(13.5))
        .hover(move |row| row.bg(hov));
    if narrow {
        let under = div()
            .text_size(px(12.5))
            .text_color(page.mu)
            .child(format!("{who}, {when}{after}"));
        let lines = div().flex_1().min_w_0().child(what).child(under);
        return row
            .gap(px(12.))
            .children(face)
            .child(lines)
            .into_any_element();
    }
    row.child(kit::column(WHEN).text_color(page.mu).child(when))
        .child(
            kit::column(WHO)
                .gap(px(9.))
                .pr(px(12.))
                .children(face)
                .child(
                    cell(who.to_owned())
                        .when(name.is_some(), |who| who.font_weight(FontWeight::MEDIUM)),
                ),
        )
        .child(what.flex_1().pr(px(16.)))
        .child(kit::column(FROM).text_color(page.mu).child(cell(from)))
        .into_any_element()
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
