//! The decision log: every message marked as a decision, in every channel this person sees, in one
//! list with its own search. It stands in the conversation's place.
use client::Connection;
use domain::MessageId;
use gpui_kit::{
    AnyElement, Div, Entity, Focusable as _, FontWeight, ListAlignment, ListState, Role,
    SharedString, Stateful, Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};

use super::{Room, Tab, Who, Workspace, message, place_name, read, search_field, talk, who};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        people::kit,
        planning::{date_text, day_at, today},
    },
};

/// The log while it is open.
pub(super) struct DecisionLog {
    search: Entity<InputState>,
    query: String,
    _typed: Subscription,
    /// The model and the words the list was made from.
    made_of: Option<(u64, String)>,
    ids: Vec<MessageId>,
    /// How many there are without the search.
    all: usize,
    pub(super) scroll: ListState,
}

impl DecisionLog {
    fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search decisions"));
        let typed = cx.subscribe(&search, |this, search, event, cx| {
            if let InputEvent::Change = event
                && let Some(log) = this.decision_log()
            {
                log.query = search.read(cx).value().trim().to_lowercase();
                cx.notify();
            }
        });
        Self {
            search,
            query: String::new(),
            _typed: typed,
            made_of: None,
            ids: Vec::new(),
            all: 0,
            scroll: ListState::new(0, ListAlignment::Top, px(400.)),
        }
    }
}

fn row_name(id: MessageId) -> SharedString {
    format!("decision-{id}").into()
}

impl Workspace {
    fn decision_log(&mut self) -> Option<&mut DecisionLog> {
        self.chat.as_mut()?.decisions.as_mut()
    }

    /// Shows the log; the keyboard is on the last decision.
    pub(in crate::views) fn open_decision_log(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inbox.is_none() {
            self.open_inbox(window, cx);
        }
        self.show_chat_tab(Tab::Messages, window, cx);
        let Some(chat) = &mut self.chat else {
            return;
        };
        if chat.decisions.is_none() {
            chat.decisions = Some(DecisionLog::new(window, cx));
        }
        chat.open = None;
        chat.thread = None;
        chat.hovered = None;
        chat.seek = None;
        chat.reading = true;
        self.engine.open_decisions();
        self.follow_chat(window, cx);
        self.focus_decisions(window, cx);
    }

    /// The list is what the model has and the search finds. When it changes by itself it stays
    /// where it was scrolled to, and the keyboard goes to the next decision if its own is gone.
    pub(super) fn follow_decisions(
        &mut self,
        version: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(log) = self.decision_log() else {
            return;
        };
        let now = Some((version, log.query.clone()));
        if log.made_of == now {
            return;
        }
        let query = log.query.clone();
        let (all, ids) = {
            let model = self.engine.model();
            let decided = model.decisions();
            let holds = |message: &&protocol::MessageRow| {
                let author = model.member(message.author);
                query.is_empty()
                    || [
                        message::summary(&model, message),
                        place_name(&model, message.channel),
                        author.map_or_else(String::new, |member| member.name.clone()),
                    ]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&query))
            };
            let all = decided.len();
            let ids: Vec<MessageId> = decided.into_iter().filter(holds).map(|m| m.id).collect();
            (all, ids)
        };
        let on = self.focused_decision(window);
        let Some(log) = self.decision_log() else {
            return;
        };
        let searched = (log.made_of.as_ref()).is_none_or(|(_, was)| *was != query);
        if searched {
            log.scroll.reset(ids.len());
        } else if let Some((gone, count)) = read::changed(&log.ids, &ids) {
            log.scroll.splice(gone, count);
        }
        let lost = on.filter(|at| !ids.contains(&log.ids[*at]));
        log.made_of = now;
        log.ids = ids;
        log.all = all;
        if let Some(at) = lost {
            self.focus_decision(at, window, cx);
        }
    }

    pub(super) fn focus_decisions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.step_decision(0, window, cx)
            && let Some(inbox) = &self.inbox
        {
            inbox.focus.focus(window, cx);
        }
    }

    fn focused_decision(&self, window: &Window) -> Option<usize> {
        let chat = self.chat.as_ref()?;
        let log = chat.decisions.as_ref()?;
        log.ids.iter().position(|id| {
            let row = chat.places.get(&row_name(*id));
            row.is_some_and(|row| row.is_focused(window))
        })
    }

    /// J and K, the arrows: `rows` further from the decision with the keyboard, or onto the first.
    /// False when the log is closed or empty.
    pub(super) fn step_decision(
        &mut self,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let on = self.focused_decision(window);
        let next = on.map_or(0, |at| at.saturating_add_signed(rows));
        self.focus_decision(next, window, cx)
    }

    /// The keyboard goes to the decision at `at`, or to the last one.
    fn focus_decision(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(chat) = &mut self.chat else {
            return false;
        };
        let Some(log) = &chat.decisions else {
            return false;
        };
        let next = at.min(log.ids.len().saturating_sub(1));
        let Some(id) = log.ids.get(next).copied() else {
            return false;
        };
        // In view first, so the row is drawn when it takes the keyboard.
        log.scroll.scroll_to_reveal_item(next);
        chat.place(row_name(id), cx).focus(window, cx);
        cx.notify();
        true
    }

    /// `/` in the log. False when it is not open.
    pub(super) fn search_decisions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(search) = self.decision_log().map(|log| log.search.clone()) else {
            return false;
        };
        search.update(cx, |search, cx| search.focus(window, cx));
        true
    }

    /// Esc in the log's search empties it. False when there was nothing to leave.
    pub(super) fn dismiss_decision_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(log) = self.decision_log() else {
            return false;
        };
        let search = log.search.clone();
        if log.query.is_empty() && !search.focus_handle(cx).is_focused(window) {
            return false;
        }
        log.query.clear();
        search.update(cx, |search, cx| search.set_value("", window, cx));
        if let Some(inbox) = &self.inbox {
            inbox.focus.focus(window, cx);
        }
        cx.notify();
        true
    }
}

/// The log's row over the channels.
pub(super) fn entry(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let chat = this.chat.as_mut()?;
    let on = chat.decisions.is_some();
    let focus = chat.place("decisions", cx).tab_stop(true);
    Some(
        div()
            .id("chat-decisions")
            .debug_selector(|| "chat-decisions".to_owned())
            .role(Role::ListItem)
            .aria_label("Decision log")
            .aria_selected(on)
            .track_focus(&focus)
            .h(px(34.))
            .mb(px(10.))
            .pl(px(9.))
            .pr(px(7.))
            .rounded(px(9.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .gap(px(9.))
            .cursor_pointer()
            .when(on, |row| row.bg(page.on))
            .when(!on, |row| row.hover(move |row| row.bg(page.hov)))
            .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(|this, _, window, cx| this.open_decision_log(window, cx)))
            .child(ui::icon(Icon::Check, 15., page.mu))
            .child(
                div()
                    .text_size(px(13.5))
                    .when(on, |name| name.font_weight(FontWeight::MEDIUM))
                    .text_color(if on { page.tx } else { page.tx3 })
                    .child("Decision log"),
            ),
    )
}

/// What the list leaves out, if anything.
fn left_out(complete: bool, cut: bool, online: bool, all: usize) -> Option<String> {
    match (complete, online) {
        (true, _) => cut.then(|| format!("These are the latest {all} decisions.")),
        (false, true) => Some("Older decisions are on their way.".to_owned()),
        (false, false) => {
            Some("You’re offline. Only the decisions already on this computer are here.".to_owned())
        }
    }
}

/// Why the list is empty.
fn nothing(log: &DecisionLog, complete: bool, online: bool) -> (&'static str, &'static str) {
    if !log.query.is_empty() {
        ("Nothing found", "No decision says that.")
    } else if complete {
        (
            "No decisions yet",
            "Mark a message as a decision, and everyone in its channel finds it here.",
        )
    } else if online {
        ("Loading…", "The decisions are on their way.")
    } else {
        (
            "You’re offline",
            "The decisions load once there is a connection.",
        )
    }
}

/// The log, in the conversation's place.
pub(super) fn pane(
    this: &mut Workspace,
    room: Room,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    // The sample workspace has all it will ever have.
    let complete = cfg!(feature = "demo") || this.engine.model().has_decisions();
    let cut = this.engine.model().has_more_decisions();
    let online = this.engine.watch().borrow().connection == Connection::Online;
    let log = this.chat.as_ref()?.decisions.as_ref()?;
    let (search, scroll) = (log.search.clone(), log.scroll.clone());
    let nothing = (log.ids.is_empty()).then(|| nothing(log, complete, online));
    let note = left_out(complete, cut, online, log.all).filter(|_| nothing.is_none());
    let list = match nothing {
        Some((title, line)) => kit::nothing(title, line, &page).into_any_element(),
        None => gpui_kit::list(
            scroll,
            cx.processor(|this, at: usize, _, cx| {
                row(this, at, cx).unwrap_or_else(|| div().into_any_element())
            }),
        )
        .size_full()
        .pb(px(16.))
        .into_any_element(),
    };
    let top = div()
        .flex_none()
        .px(px(16.))
        .pt(px(16.))
        .pb(px(8.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(search_field(
            &search,
            "decision-search",
            "Search decisions",
            &page,
        ))
        .children(note.map(|note| {
            div()
                .id("decision-note")
                .role(Role::Label)
                .aria_label(note.clone())
                .text_size(px(12.))
                .text_color(page.mu)
                .child(note)
        }));
    Some(
        div()
            .id("chat-decision-log")
            .debug_selector(|| "chat-decision-log".to_owned())
            .role(Role::Group)
            .aria_label("Decision log")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(head(room, p, cx))
            .child(top)
            .child(
                div()
                    .id("decision-list")
                    .role(Role::List)
                    .aria_label("Decisions, the latest first")
                    .flex_1()
                    .min_h_0()
                    .px(px(6.))
                    .child(list),
            )
            .into_any_element(),
    )
}

fn head(room: Room, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let title = div()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(ui::icon(Icon::Check, 17., page.mu))
        .child(
            div()
                .id("decision-title")
                .role(Role::Heading)
                .aria_label("Decision log")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Decision log"),
        );
    div()
        .flex_none()
        .min_h(px(68.))
        .pl(px(24.))
        .pr(px(16.))
        .flex()
        .items_center()
        .gap(px(12.))
        .border_b_1()
        .border_color(page.b1)
        .when(room.single, |row| row.child(talk::back(p, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(title)
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child("What was decided, from every channel you can see"),
                ),
        )
}

/// A decision: who wrote it where, what it says, and who decided it when.
struct Decision {
    who: Who,
    place: String,
    written: String,
    text: String,
    decided: String,
}

fn read(this: &Workspace, id: MessageId) -> Option<Decision> {
    let model = this.engine.model();
    let message = model.message(id)?;
    let mark = message.decided.as_ref()?;
    let slots = &this.chat.as_ref()?.slots;
    let date = |ms| date_text(day_at(ms), today());
    let by = who(&model, slots, mark.by);
    Some(Decision {
        who: who(&model, slots, message.author),
        place: place_name(&model, message.channel),
        written: date(message.created_ms),
        text: message::summary(&model, message),
        decided: format!("Decided by {}, {}", by.name, date(mark.at_ms)),
    })
}

fn row(this: &mut Workspace, at: usize, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let id = *this.chat.as_ref()?.decisions.as_ref()?.ids.get(at)?;
    let decision = read(this, id)?;
    let focus = this.chat.as_mut()?.place(row_name(id), cx).tab_stop(true);
    let label = format!(
        "{} {}, {}: {}. {}",
        decision.who.name, decision.place, decision.written, decision.text, decision.decided
    );
    let face = decision.who.face(32., 11., &p);
    let row = div()
        .id(row_name(id))
        .debug_selector(|| "decision".to_owned())
        .role(Role::ListItem)
        .aria_label(label)
        .track_focus(&focus)
        .p(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .gap(px(12.))
        .cursor_pointer()
        .hover(move |row| row.bg(page.hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| this.go_to_message(id, window, cx)))
        .child(face)
        .child(words(decision, &page));
    Some(div().pb(px(4.)).child(row).into_any_element())
}

fn words(decision: Decision, page: &PageColors) -> Div {
    let quiet = |text: String| div().text_size(px(12.)).text_color(page.mu).child(text);
    let source = div()
        .flex()
        .items_baseline()
        .gap(px(6.))
        .child(
            div()
                .flex_none()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(decision.who.first().to_owned()),
        )
        .child(quiet(decision.place).flex_1().min_w_0().truncate())
        .child(quiet(decision.written).flex_none());
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(source)
        .child(
            div()
                .max_w(px(760.))
                .text_size(px(14.))
                .line_height(gpui_kit::relative(1.5))
                .line_clamp(4)
                .text_ellipsis()
                .text_color(page.tx)
                .child(decision.text),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(ui::icon(Icon::Check, 12., page.ok_fg))
                .child(quiet(decision.decided).min_w_0().truncate()),
        )
}
