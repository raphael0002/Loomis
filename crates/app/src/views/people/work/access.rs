//! Who can see People, what it is made of and who looked lately (`People.dc.html`, the access
//! sheet).
use std::time::Duration;

use domain::{Level, Permission, UserId};
use gpui_kit::{
    AnyElement, BoxShadow, Div, FontWeight, Role, SharedString, Stateful, Window, anchored,
    deferred, div, point, prelude::*,
};
use protocol::{AuditEntry, AuditKind, AuditQuery, opened_page};

use super::{
    super::{
        super::{
            FocusNext, FocusPrevious, Workspace,
            planning::{clock_at, day_at, day_heading, today},
        },
        Section,
        ask::{self, Asked},
        kit,
    },
    Named,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    motion,
    scale::px,
    ui::{self, tokens::PageColors},
};

/// How many of the last views show.
const VIEWS: usize = 8;

impl Workspace {
    pub(super) fn open_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        let ends = kit::Ends::new(cx);
        if let Some(work) = &mut self.work {
            work.back = focused.or_else(|| Some(work.focus.clone()));
            ends.first.focus(window, cx);
            work.access = Some(ends);
            work.views = Asked::default();
        }
        cx.notify();
    }

    /// How the audit log names an opening of `user`'s page.
    pub(super) fn opened_page_of(&self, user: UserId) -> String {
        let model = self.engine.model();
        let member = model.member(user);
        member.map_or_else(String::new, |m| opened_page(&m.name, &m.email))
    }

    /// Asks the audit log who opened this page.
    pub(super) fn ask_views(&mut self, cx: &mut Context<Self>) {
        let person = self.work.as_ref().and_then(|work| work.person);
        let about = person.map_or_else(|| "People".to_owned(), |user| self.opened_page_of(user));
        self.fetch(
            |this| Some(&mut this.work.as_mut()?.views),
            Duration::ZERO,
            async move |auth, token, workspace| {
                let query = AuditQuery {
                    kind: Some(AuditKind::Private),
                    q: Some(about),
                    ..AuditQuery::default()
                };
                auth.audit(&token, workspace, &query).await
            },
            cx,
        );
    }
}

fn close(this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    this.close_work_popup(window, cx);
}

fn head(ends: &kit::Ends, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    div()
        .h(px(52.))
        .flex_none()
        .px(px(20.))
        .border_b_1()
        .border_color(page.line)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Who can see this"),
        )
        .child(
            kit::cell_button("work-access-close", "Close", page, close, cx)
                .track_focus(&ends.first)
                .mr(px(-8.))
                .child(ui::icon(Icon::Close, 14., page.tx3)),
        )
}

/// What the page is made of, and what it never is.
fn recorded(page: &PageColors) -> Div {
    part(
        "What is recorded",
        page,
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(page.tx2)
            .child(
                "Time entries, and who created, started, moved, reviewed and finished each task. \
                 Every number here is worked out from those.",
            )
            .child(
                "The app never records screens, keystrokes, or websites, and private messages are \
                 never used here.",
            )
            .child("Rates, costs and revenue are never on these pages."),
    )
}

/// The sheet over the whole window, while open.
pub(super) fn sheet(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let work = this.work.as_ref()?;
    let ends = work.access.as_ref()?;
    let view = window.viewport_size();
    let forward = (ends.all.clone(), ends.first.clone());
    let change = this.may_open(Section::Roles).then(|| {
        let change = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.open_people(window, cx);
            this.show_section(Section::Roles, window, cx);
        };
        kit::button("work-access-change", "Change access", page, change, cx)
            .track_focus(&ends.last)
            .child(ui::icon(Icon::NavRoles, 15., page.tx))
            .child("Change access")
    });
    let last = if change.is_some() {
        &ends.last
    } else {
        &ends.first
    };
    let back = (ends.all.clone(), last.clone());
    let body = Scroller::new("work-access-body", Role::Group, "Access", page.card)
        .fill()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(24.))
        .child(part("Access", page, access_list(this, page)))
        .child(recorded(page))
        .children(views(this, page, cx));
    let panel = div()
        .id("work-access-sheet")
        .debug_selector(|| "work-access-sheet".to_owned())
        .key_context("WorkAccess")
        .role(Role::Dialog)
        .aria_label("Who can see this")
        .track_focus(&ends.all)
        .on_action(cx.listener(move |_, _: &FocusNext, window, cx| {
            window.focus_next(cx);
            kit::stay_inside(&forward, window, cx);
        }))
        .on_action(cx.listener(move |_, _: &FocusPrevious, window, cx| {
            window.focus_prev(cx);
            kit::stay_inside(&back, window, cx);
        }))
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, window, cx| close(this, window, cx)))
        .w(px(440.))
        .max_w(view.width)
        .h(view.height)
        .flex()
        .flex_col()
        .bg(page.card)
        .text_color(page.tx)
        .shadow(vec![
            BoxShadow::new(px(-24.), px(0.), page.sheet_sh.into()).blur_radius(px(48.)),
        ])
        .child(head(ends, page, cx))
        .child(body)
        .children(change.map(|change| {
            div()
                .flex_none()
                .px(px(20.))
                .py(px(14.))
                .border_t_1()
                .border_color(page.line)
                .flex()
                .child(change)
        }));
    let scrim = div()
        .size_full()
        .bg(page.scrim)
        .flex()
        .justify_end()
        .child(motion::sheet_in("work-access-in", panel));
    let shown = div()
        .w(view.width)
        .h(view.height)
        .occlude()
        .child(motion::overlay_in("work-access-scrim", scrim));
    Some(
        deferred(anchored().position(point(px(0.), px(0.))).child(shown))
            .with_priority(2)
            .into_any_element(),
    )
}

fn part(title: &'static str, page: &PageColors, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .id(title)
                .role(Role::Heading)
                .aria_label(title)
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(title),
        )
        .child(body)
}

/// A bordered list's row: a line in medium weight and one under it.
fn line(at: usize, id: String, title: String, text: String, page: &PageColors) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .role(Role::ListItem)
        .aria_label(format!("{title}. {text}"))
        .px(px(14.))
        .py(px(12.))
        .when(at > 0, |row| row.border_t_1().border_color(page.line))
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.5))
                .line_height(px(18.5))
                .text_color(page.mu)
                .child(text),
        )
}

/// What each level of the right shows, for the roles that have it.
const LEVELS: [(Level, &str); 4] = [
    (Level::All, "See everyone."),
    (Level::Team, "See the people they lead, and their own page."),
    (
        Level::Own,
        "See only their own page, with the same numbers.",
    ),
    (Level::No, "Don’t see People."),
];

/// The workspace's roles by whose pages they show. Read from the roles, so a changed one is right
/// here too.
fn access_list(this: &Workspace, page: &PageColors) -> Stateful<Div> {
    let model = this.engine.model();
    let roles = model.roles();
    let rows = LEVELS.iter().filter_map(|(level, text)| {
        let names: Vec<&str> = roles
            .iter()
            .filter(|role| {
                let has = if role.kind.guest() {
                    Level::No
                } else {
                    role.rights.level(Permission::SeePeople)
                };
                has == *level
            })
            .map(|role| role.name.as_str())
            .collect();
        (!names.is_empty()).then(|| (names.join(", "), *text))
    });
    let rows: Vec<_> = rows
        .enumerate()
        .map(|(at, (names, text))| {
            line(
                at,
                format!("work-access-{at}"),
                names,
                text.to_owned(),
                page,
            )
        })
        .collect();
    // A server older than roles names none.
    let rows = if rows.is_empty() {
        let text = "Your role decides whose pages you see.".to_owned();
        let title = "Set by roles".to_owned();
        vec![line(0, "work-access-0".to_owned(), title, text, page)]
    } else {
        rows
    };
    kit::card(page)
        .overflow_hidden()
        .id("work-access-list")
        .role(Role::List)
        .aria_label("Access")
        .children(rows)
}

/// Who opened this page lately, for those who may read the audit log. Others learn that openings
/// are noted.
fn views(this: &Workspace, page: &PageColors, cx: &mut Context<Workspace>) -> Option<Div> {
    let work = this.work.as_ref()?;
    let title = "Recent views";
    let note = "Opening someone else’s page is noted in the audit log.";
    let note = div()
        .text_size(px(12.5))
        .line_height(px(18.5))
        .text_color(page.mu)
        .child(note);
    if !this.holds(Permission::ReadAudit) {
        return Some(part(title, page, note));
    }
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.ask_views(cx);
    let about = ("work-views-waiting", "recent views");
    if let Some(waiting) = ask::waiting(&work.views, about, page, retry, cx) {
        return Some(part(title, page, kit::card(page).child(waiting)));
    }
    let entries: &[AuditEntry] = work.views.here().map_or(&[], |found| &found.entries);
    if entries.is_empty() {
        return Some(part(
            title,
            page,
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(px(13.))
                .child(if work.person.is_some() {
                    "Nobody else opened this page yet. Openings of the People table, which shows the totals, are listed there."
                } else {
                    "Nobody else opened it yet."
                })
                .child(note),
        ));
    }
    let day = today();
    let rows = entries.iter().take(VIEWS).enumerate().map(|(at, entry)| {
        let who = entry
            .actor
            .map_or_else(|| "Someone".to_owned(), |user| Named::of(this, user).name);
        let when = format!(
            "{}, {}",
            day_heading(day_at(entry.at_ms), day),
            clock_at(entry.at_ms)
        );
        let text = format!("{} · {when}", entry.what);
        line(at, format!("work-view-{at}"), who, text, page)
    });
    let list = kit::card(page)
        .overflow_hidden()
        .id("work-views")
        .role(Role::List)
        .aria_label(title)
        .children(rows);
    Some(part(
        title,
        page,
        div().flex().flex_col().gap(px(8.)).child(list).child(note),
    ))
}
