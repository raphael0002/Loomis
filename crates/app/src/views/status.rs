//! A person's status in words, and where one sets their own: the card on their own picture, and
//! Ctrl+K.
use crate::ui::Clickable as _;
use std::rc::Rc;

use domain::{
    Choice as Chosen, ChosenStatus, Presence, QUICK_STATUS, Shown, day_clock_text, parse_clock,
};
use gpui_kit::{
    AnyElement, App, Div, Entity, FocusHandle, Focusable as _, FontWeight, KeyBinding, Pixels,
    Role, ScrollHandle, SharedString, Stateful, Subscription, Toggled, Window, actions,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};

use super::{
    NextIssue, OpenPeople, PreviousIssue, ToggleTheme, Workspace, menu,
    panel::Aim,
    picker::{Picker, Typed, Value},
    planning::{clock_at, day_at, day_text, morning_after, ms_at, plain, today},
    thread::ago,
    title_bar::{self, Menu},
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    keys::hint,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

actions!(
    status,
    [
        BeAutomatic,
        BeAway,
        QuietHalfHour,
        QuietHour,
        QuietTwoHours,
        QuietTomorrow,
        QuietUntil,
        AppearOffline,
        WriteStatus,
    ]
);

const CONTEXT: &str = "StatusCard";
const WIDTH: f32 = 344.;
/// What stays free over and under the card in a low window.
const MARGIN: f32 = 8.;
const HOUR_MS: i64 = 60 * 60 * 1000;

/// How many rows the arrows walk in the card, but for the text's field.
pub(super) const ROWS: usize = REST + 4;
/// Where each part's rows start.
const KEEP: usize = 0;
const QUICK: usize = 4;
const CHOICES: usize = 8;
const QUIET: usize = 11;
const HIDDEN: usize = 15;
const SEEN: usize = 16;
const REST: usize = 17;

pub(super) fn bindings() -> [KeyBinding; 4] {
    let within = Some("StatusCard > Input");
    [
        KeyBinding::new("down", NextIssue, within),
        KeyBinding::new("tab", NextIssue, within),
        KeyBinding::new("up", PreviousIssue, within),
        KeyBinding::new("shift-tab", PreviousIssue, within),
    ]
}

/// "Do not disturb until 3:00 pm", "Last seen 2h ago".
pub(super) fn words(shown: &Shown) -> String {
    match (shown.presence, shown.until_ms, shown.last_seen_ms) {
        (Presence::DoNotDisturb, Some(end), _) => {
            format!("Do not disturb until {}", until_text(end))
        }
        (Presence::Offline, _, Some(seen)) => format!("Last seen {}", ago(seen)),
        (presence, ..) => name(presence).to_owned(),
    }
}

/// [`words`] and what they wrote.
pub(super) fn line(shown: &Shown) -> String {
    if shown.text.is_empty() {
        words(shown)
    } else {
        format!("{} · {}", words(shown), shown.text)
    }
}

pub(super) const fn name(presence: Presence) -> &'static str {
    match presence {
        Presence::Online => "Online",
        Presence::Away => "Away",
        Presence::InCall => "In a call",
        Presence::DoNotDisturb => "Do not disturb",
        Presence::Offline => "Offline",
    }
}

/// When something ends: "10:50 am", or "tomorrow, 8:00 am".
pub(super) fn until_text(ms: i64) -> String {
    let (day, today, clock) = (day_at(ms), today(), clock_at(ms));
    if day == today {
        clock
    } else {
        format!("{}, {clock}", day_text(day, today))
    }
}

/// How long do not disturb stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Quiet {
    HalfHour,
    Hour,
    TwoHours,
    Tomorrow,
}

impl Quiet {
    const ALL: [Self; 4] = [Self::HalfHour, Self::Hour, Self::TwoHours, Self::Tomorrow];

    const fn name(self) -> &'static str {
        match self {
            Self::HalfHour => "30 min",
            Self::Hour => "1 h",
            Self::TwoHours => "2 h",
            Self::Tomorrow => "Until tomorrow",
        }
    }

    fn end(self, now_ms: i64) -> i64 {
        match self {
            Self::HalfHour => now_ms + HOUR_MS / 2,
            Self::Hour => now_ms + HOUR_MS,
            Self::TwoHours => now_ms + 2 * HOUR_MS,
            Self::Tomorrow => morning_after(now_ms),
        }
    }
}

/// How long a text stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    Always,
    Hours(i64),
    Today,
}

impl Keep {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Always, "Never"),
        (Self::Hours(1), "1 h"),
        (Self::Hours(4), "4 h"),
        (Self::Today, "Today"),
    ];

    fn end(self, now_ms: i64) -> Option<i64> {
        match self {
            Self::Always => None,
            Self::Hours(hours) => Some(now_ms + hours * HOUR_MS),
            Self::Today => ms_at(day_at(now_ms).plus(1), 0),
        }
    }
}

/// The next time a clock shows `minute`.
fn next_time(minute: u16, now_ms: i64) -> Option<i64> {
    let today = day_at(now_ms);
    ms_at(today, minute)
        .filter(|end| *end > now_ms)
        .or_else(|| ms_at(today.plus(1), minute))
}

/// The time a person typed for do not disturb, as the picker offers it.
fn offered(typed: &str) -> Option<String> {
    Some(format!("Until {}", day_clock_text(parse_clock(typed)?)))
}

/// The own status being set.
pub(super) struct Card {
    text: Entity<InputState>,
    /// When the text is to be cleared, once this person said.
    keep: Option<Keep>,
    /// Save, or the cross that clears the text.
    button: FocusHandle,
    scroll: ScrollHandle,
    /// The highest the card may be in this window.
    room: Pixels,
    /// The part of the card that has the focus.
    part: Option<usize>,
    _typed: Subscription,
}

impl Card {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let text = cx.new(|cx| InputState::new(window, cx).placeholder("What are you up to?"));
        let typed = cx.subscribe_in(&text, window, |this, _, event, _, cx| match event {
            InputEvent::PressEnter { .. } => this.save_status_text(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Self {
            text,
            keep: None,
            button: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            room: Pixels::ZERO,
            part: None,
            _typed: typed,
        }
    }
}

/// The row the card opens on: what stands now.
pub(super) fn first(this: &Workspace) -> usize {
    match this.engine.model().chosen_status().choice {
        Chosen::Automatic => CHOICES,
        Chosen::Away => CHOICES + 1,
        Chosen::DoNotDisturb => CHOICES + 2,
        Chosen::AppearOffline => HIDDEN,
    }
}

/// Whether the text's field holds something else than what stands, and whether anything stands.
fn text_state(this: &Workspace, cx: &App) -> (bool, bool) {
    let stands = this.engine.model().chosen_status().text;
    let typed = this.status.text.read(cx).value();
    (typed.trim() != stands, !stands.is_empty())
}

/// Which part of the card, from its top, the row at `row` is in.
fn part_of(row: usize) -> usize {
    match row {
        ..QUICK => 2,
        QUICK..CHOICES => 3,
        CHOICES..QUIET => 5 + row - CHOICES,
        QUIET..HIDDEN => 8,
        HIDDEN..SEEN => 9,
        SEEN..REST => 11,
        _ => 13 + row - REST,
    }
}

/// Down and Up through the text's field, its button and the rows.
pub(super) fn step(
    this: &Workspace,
    forward: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let text = this.status.text.focus_handle(cx);
    let (changed, stands) = text_state(this, cx);
    let written = changed || stands;
    let button = written.then_some(&this.status.button);
    let rows = this.title_menu.rows().iter();
    let rows = rows.skip(if written { KEEP } else { QUICK });
    let all = std::iter::once(&text).chain(button).chain(rows);
    menu::step(all, forward, window, cx);
}

impl Workspace {
    /// Before each draw: the open card is no higher than the window, and what the keys went to is
    /// in view.
    pub(super) fn fit_status(&mut self, window: &Window, cx: &App) {
        self.status.room = window.viewport_size().height - px(2. * MARGIN);
        let part = if !self.title_menu.is_open(Menu::Account) {
            None
        } else if self.status.text.focus_handle(cx).is_focused(window) {
            Some(0)
        } else if self.status.button.is_focused(window) {
            Some(1)
        } else {
            let mut rows = self.title_menu.rows().iter();
            rows.position(|row| row.is_focused(window)).map(part_of)
        };
        let moved = part != self.status.part && window.last_input_was_keyboard();
        self.status.part = part;
        if let Some(part) = part.filter(|_| moved) {
            self.status.scroll.scroll_to_item(part);
        }
    }

    /// The card shows what stands, not what was typed the last time.
    pub(super) fn fill_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.engine.model().chosen_status().text;
        self.status.keep = None;
        self.status.scroll.set_offset(gpui_kit::Point::default());
        self.status
            .text
            .update(cx, |field, cx| field.set_value(text, window, cx));
    }

    /// Asks for `change` of this person's status; false, and a word why, when it cannot be.
    fn change_status(
        &mut self,
        change: impl FnOnce(&mut ChosenStatus),
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.engine.model().keeps_status() {
            self.show_toast(
                "Your Loomis server is too old for statuses. Ask for an update.",
                cx,
            );
            return false;
        }
        let mut chosen = self.engine.model().chosen_status();
        change(&mut chosen);
        let kept = chosen.checked(client::now_ms());
        match kept {
            Ok(chosen) => self.engine.set_status(chosen),
            Err(domain::DomainError::NoteTooLong) => {
                self.show_toast("A status is up to 80 letters. Yours was not changed.", cx);
                return false;
            }
            Err(_) => {
                self.show_toast("That is not a status Loomis can keep.", cx);
                return false;
            }
        }
        cx.notify();
        true
    }

    fn choose_status(&mut self, choice: Chosen, until_ms: Option<i64>, cx: &mut Context<Self>) {
        self.change_status(
            |chosen| {
                chosen.choice = choice;
                chosen.until_ms = until_ms;
            },
            cx,
        );
    }

    /// From the keyboard, with no card open to show it: a toast says what others now see.
    fn choose_and_say(&mut self, choice: Chosen, until_ms: Option<i64>, cx: &mut Context<Self>) {
        self.choose_status(choice, until_ms, cx);
        let now = own_words(self);
        self.show_toast(format!("Your status: {now}"), cx);
    }

    fn quiet_for(&mut self, quiet: Quiet, cx: &mut Context<Self>) {
        let end = quiet.end(client::now_ms());
        self.choose_and_say(Chosen::DoNotDisturb, Some(end), cx);
    }

    pub(super) fn quiet_picked(&mut self, value: Value, cx: &mut Context<Self>) {
        if let Value::Quiet(quiet) = value {
            self.quiet_for(quiet, cx);
        }
    }

    pub(super) fn quiet_typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let minute = text.strip_prefix("Until ").and_then(parse_clock);
        let end = minute.and_then(|minute| next_time(minute, client::now_ms()));
        if end.is_some() {
            self.choose_and_say(Chosen::DoNotDisturb, end, cx);
        }
    }

    /// For how long do not disturb stands, or a time typed.
    fn pick_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = Quiet::ALL.map(|quiet| plain(quiet.name(), Value::Quiet(quiet)));
        let typed = Typed {
            offer: Rc::new(offered),
            hint: "Or type a time, such as 15:00.",
        };
        self.show_picker(Aim::Quiet, window, cx, |window, cx| {
            Picker::new("Do not disturb", choices.into(), None, window, cx).typed(typed)
        });
    }

    fn save_status_text(&mut self, cx: &mut Context<Self>) {
        let text = self.status.text.read(cx).value().trim().to_owned();
        let keep = self.status.keep;
        self.change_status(
            |chosen| {
                let changed = chosen.text != text;
                chosen.text = text;
                // A new text does not end when the one before it would have.
                if changed || keep.is_some() {
                    let keep = keep.unwrap_or(Keep::Always);
                    chosen.text_until_ms = keep.end(client::now_ms());
                }
            },
            cx,
        );
    }

    fn set_status_text(
        &mut self,
        text: &'static str,
        keep: Keep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status.keep = Some(keep);
        self.status
            .text
            .update(cx, |field, cx| field.set_value(text, window, cx));
        self.save_status_text(cx);
    }

    fn write_status(&mut self, _: &WriteStatus, window: &mut Window, cx: &mut Context<Self>) {
        self.open_title_menu(Menu::Account, window, cx);
        self.status.text.focus_handle(cx).focus(window, cx);
    }
}

/// What Ctrl+K and its keys do.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &BeAutomatic, _, cx| {
        this.choose_and_say(Chosen::Automatic, None, cx);
    }))
    .on_action(cx.listener(|this, _: &BeAway, _, cx| {
        this.choose_and_say(Chosen::Away, None, cx);
    }))
    .on_action(cx.listener(|this, _: &AppearOffline, _, cx| {
        this.choose_and_say(Chosen::AppearOffline, None, cx);
    }))
    .on_action(cx.listener(|this, _: &QuietHalfHour, _, cx| this.quiet_for(Quiet::HalfHour, cx)))
    .on_action(cx.listener(|this, _: &QuietHour, _, cx| this.quiet_for(Quiet::Hour, cx)))
    .on_action(cx.listener(|this, _: &QuietTwoHours, _, cx| this.quiet_for(Quiet::TwoHours, cx)))
    .on_action(cx.listener(|this, _: &QuietTomorrow, _, cx| this.quiet_for(Quiet::Tomorrow, cx)))
    .on_action(cx.listener(|this, _: &QuietUntil, window, cx| this.pick_quiet(window, cx)))
    .on_action(cx.listener(Workspace::write_status))
}

/// This person's status as they read it themselves.
pub(super) fn own_words(this: &Workspace) -> String {
    let model = this.engine.model();
    if model.chosen_status().choice == Chosen::AppearOffline {
        "You appear offline".to_owned()
    } else {
        words(&model.status(model.me()))
    }
}

/// The card over this person's own picture: their status, then Settings, the theme, updates and
/// Sign out.
/// The design does not draw it; it takes the title bar menus' look (UX-07 item 14).
pub(super) fn card(this: &Workspace, face: Div, p: &Palette, cx: &Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let chosen = this.engine.model().chosen_status();
    let (changed, stands) = text_state(this, cx);
    let (theme_icon, theme_name) = match p.mode {
        theme::Mode::Light => (Icon::Moon, "Dark theme"),
        theme::Mode::Dark => (Icon::Sun, "Light theme"),
    };
    let row = |at, what, key, action| title_bar::menu_row(this, at, what, key, p, action, cx);
    // `part_of` counts these.
    let panel = title_bar::surface("account-menu", "Account", WIDTH, p, cx)
        .debug_selector(|| "account-menu".to_owned())
        .key_context(CONTEXT)
        .max_h(this.status.room)
        .flex()
        .flex_col();
    let parts = Scroller::new("account-parts", Role::Group, "Account", page.menu)
        .track(&this.status.scroll)
        .child(who(this, face, &page))
        .child(field(this, &page, cx))
        .child(div().when(changed || stands, |part| {
            part.child(keeps(this, &chosen, &page, cx))
        }))
        .child(quick(this, &chosen, &page, cx))
        .child(title_bar::rule(p))
        .children(choices(this, &chosen, p, cx))
        .child(title_bar::rule(p))
        .child(last_seen(this, &chosen, &page, cx))
        .child(title_bar::rule(p))
        .child(row(
            REST,
            ("account-settings", Icon::Settings, "Settings"),
            hint("Ctrl+Shift+M"),
            Box::new(OpenPeople),
        ))
        .child(row(
            REST + 1,
            ("account-theme", theme_icon, theme_name),
            hint("Ctrl+Shift+L"),
            Box::new(ToggleTheme),
        ))
        .child(row(
            REST + 2,
            ("account-update", Icon::Download, "Check for updates"),
            hint("G then U"),
            Box::new(super::CheckForUpdates),
        ))
        .child(row(
            REST + 3,
            ("sign-out", Icon::LogOut, "Sign out"),
            "",
            Box::new(super::LogOut),
        ));
    menu::over(panel.child(parts))
}

fn who(this: &Workspace, face: Div, page: &PageColors) -> Div {
    let now = own_words(this);
    div()
        .flex()
        .items_center()
        .gap(px(11.))
        .px(px(8.))
        .pt(px(8.))
        .pb(px(10.))
        .child(face)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(this.user_name.clone()),
                )
                .child(
                    div()
                        .id("own-status")
                        .debug_selector(|| "own-status".to_owned())
                        .role(Role::Status)
                        .aria_label(now.clone())
                        .truncate()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(now),
                ),
        )
}

/// "What are you up to?", with Save while it differs from what stands, else a cross to clear it.
fn field(this: &Workspace, page: &PageColors, cx: &Context<Workspace>) -> Div {
    let (changed, stands) = text_state(this, cx);
    let button = |id: &'static str, label: &'static str| {
        let hov = page.hov;
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&this.status.button)
            .flex_none()
            .h(px(24.))
            .min_w(px(24.))
            .rounded(px(7.))
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
            .flex()
            .items_center()
            .justify_center()
            .clickable()
            .hover(move |button| button.bg(hov))
    };
    div()
        .mx(px(4.))
        .h(px(36.))
        .pl(px(11.))
        .pr(px(5.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(&this.status.text)
                    .aria_label("What are you up to?")
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.)),
            ),
        )
        .when(changed, |row| {
            row.child(
                button("status-save", "Save, Enter")
                    .px(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.acc)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_status_text(cx);
                        this.status.text.focus_handle(cx).focus(window, cx);
                    }))
                    .child("Save"),
            )
        })
        .when(!changed && stands, |row| {
            row.child(
                button("status-clear", "Clear your text")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_status_text("", Keep::Always, window, cx);
                        this.status.text.focus_handle(cx).focus(window, cx);
                    }))
                    .child(ui::icon(Icon::Remove, 13., page.mu)),
            )
        })
}

/// A small choice in the card.
fn chip(
    this: &Workspace,
    at: usize,
    id: impl Into<SharedString>,
    label: String,
    on: bool,
    page: &PageColors,
) -> Stateful<Div> {
    let id = id.into();
    let selector = id.to_string();
    let hov = page.hov;
    let focus: Option<&FocusHandle> = this.title_menu.rows().get(at);
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::MenuItemRadio)
        .aria_label(label)
        .aria_toggled(Toggled::from(on))
        .when_some(focus, InteractiveElement::track_focus)
        .h(px(26.))
        .px(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(if on { page.acc } else { page.b2 })
        .when(on, |chip| chip.bg(page.on))
        .flex()
        .items_center()
        .text_size(px(12.5))
        .text_color(if on { page.tx } else { page.tx2 })
        .clickable()
        .hover(move |chip| chip.bg(hov))
        .focus(move |chip| chip.bg(hov))
        .focus_visible(|chip| chip.border_color(FOCUS_RING))
}

/// When the text goes away.
fn keeps(
    this: &Workspace,
    chosen: &ChosenStatus,
    page: &PageColors,
    cx: &Context<Workspace>,
) -> Div {
    let says = match chosen.text_until_ms {
        Some(end) => format!("Clears {}", until_text(end)),
        None => "Clear after".to_owned(),
    };
    let stands = (chosen.text_until_ms.is_none()).then_some(Keep::Always);
    let now = this.status.keep.or(stands);
    let chips = Keep::ALL.into_iter().enumerate().map(|(at, (keep, name))| {
        let id = format!("status-keep-{at}");
        let label = match keep {
            Keep::Always => "Never clear the text".to_owned(),
            _ => format!("Clear the text after: {name}"),
        };
        chip(this, KEEP + at, id, label, now == Some(keep), page)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.status.keep = Some(keep);
                this.save_status_text(cx);
                cx.notify();
            }))
            .child(name)
    });
    let chips: Vec<_> = chips.collect();
    div()
        .px(px(8.))
        .pt(px(8.))
        .flex()
        .items_center()
        .gap(px(5.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(says),
        )
        .children(chips)
}

/// Texts to take instead of writing one.
fn quick(
    this: &Workspace,
    chosen: &ChosenStatus,
    page: &PageColors,
    cx: &Context<Workspace>,
) -> Div {
    let chips = QUICK_STATUS.into_iter().enumerate();
    let chips = chips.map(|(at, (text, minutes))| {
        let (keep, long) = match minutes {
            Some(minutes) => (Keep::Hours(i64::from(minutes) / 60), "for 1 hour"),
            None => (Keep::Today, "for today"),
        };
        let id = format!("status-quick-{at}");
        let label = format!("{text}, {long}");
        chip(this, QUICK + at, id, label, chosen.text == text, page)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_status_text(text, keep, window, cx);
            }))
            .child(text)
    });
    let chips: Vec<_> = chips.collect();
    div()
        .px(px(8.))
        .pt(px(8.))
        .pb(px(3.))
        .flex()
        .flex_wrap()
        .gap(px(5.))
        .children(chips)
}

/// Automatic, Away, Do not disturb with its times, and Appear offline.
fn choices(
    this: &Workspace,
    chosen: &ChosenStatus,
    p: &Palette,
    cx: &Context<Workspace>,
) -> [AnyElement; 5] {
    let page = tokens::page(p.mode);
    let row = |at: usize, choice: Chosen, presence, name: &'static str, sub: Option<String>| {
        let on = chosen.choice == choice;
        let focus = this.title_menu.rows().get(at);
        let label = match &sub {
            Some(sub) => format!("{name}, {sub}"),
            None => name.to_owned(),
        };
        let id = SharedString::from(format!("status-{}", name.to_lowercase().replace(' ', "-")));
        let selector = id.to_string();
        menu::row(id, move || selector, label, focus, &page)
            .role(Role::MenuItemRadio)
            .aria_toggled(Toggled::from(on))
            .child(ui::sign(presence, 11., p.mode))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(name))
                    .children(sub.map(|sub| {
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(page.mu)
                            .child(sub)
                    })),
            )
            .child(menu::tick(on, &page))
    };
    let set = |choice| {
        cx.listener(
            move |this: &mut Workspace, _: &gpui_kit::ClickEvent, _, cx| {
                this.choose_status(choice, None, cx);
            },
        )
    };
    let ends = (chosen.until_ms).filter(|_| chosen.choice == Chosen::DoNotDisturb);
    [
        row(
            CHOICES,
            Chosen::Automatic,
            Presence::Online,
            "Automatic",
            Some("As your computer and phone say".to_owned()),
        )
        .on_click(set(Chosen::Automatic))
        .into_any_element(),
        row(CHOICES + 1, Chosen::Away, Presence::Away, "Away", None)
            .on_click(set(Chosen::Away))
            .into_any_element(),
        row(
            CHOICES + 2,
            Chosen::DoNotDisturb,
            Presence::DoNotDisturb,
            "Do not disturb",
            Some(ends.map_or_else(
                || "No sounds, notices or calls".to_owned(),
                |end| format!("Until {}", until_text(end)),
            )),
        )
        .on_click(cx.listener(|this, _, window, cx| this.pick_quiet(window, cx)))
        .child(ui::icon(Icon::Chevron, 12., page.mu))
        .into_any_element(),
        quiet_times(this, &page, cx).into_any_element(),
        row(
            HIDDEN,
            Chosen::AppearOffline,
            Presence::Offline,
            "Appear offline",
            Some("Nobody sees you here, unless you join a call".to_owned()),
        )
        .on_click(set(Chosen::AppearOffline))
        .into_any_element(),
    ]
}

/// How long Do not disturb is to last, one press each.
fn quiet_times(this: &Workspace, page: &PageColors, cx: &Context<Workspace>) -> Div {
    let times = Quiet::ALL.into_iter().enumerate().map(|(at, quiet)| {
        let id = format!("status-quiet-{at}");
        let label = match quiet {
            Quiet::Tomorrow => "Do not disturb until tomorrow".to_owned(),
            _ => format!("Do not disturb for {}", quiet.name()),
        };
        chip(this, QUIET + at, id, label, false, page)
            .on_click(cx.listener(move |this, _, _, cx| {
                let end = quiet.end(client::now_ms());
                this.choose_status(Chosen::DoNotDisturb, Some(end), cx);
            }))
            .child(quiet.name())
            .into_any_element()
    });
    let times: Vec<AnyElement> = times.collect();
    div()
        .pl(px(28.))
        .pr(px(8.))
        .pt(px(2.))
        .pb(px(5.))
        .flex()
        .flex_wrap()
        .gap(px(5.))
        .children(times)
}

/// Whether others read when this person was last here.
fn last_seen(
    this: &Workspace,
    chosen: &ChosenStatus,
    page: &PageColors,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let shows = !chosen.hides_last_seen;
    let focus = this.title_menu.rows().get(SEEN);
    let id = "status-last-seen";
    menu::row(
        id,
        move || id.to_owned(),
        "Show when I was last here",
        focus,
        page,
    )
    .role(Role::MenuItemCheckBox)
    .aria_toggled(Toggled::from(shows))
    .border_color(transparent_black())
    .on_click(cx.listener(move |this, _, _, cx| {
        this.change_status(|chosen| chosen.hides_last_seen = shows, cx);
    }))
    .child(ui::icon(Icon::Clock, 15., page.mu))
    .child(div().flex_1().min_w_0().child("Show when I was last here"))
    .child(menu::tick(shows, page))
}

#[cfg(test)]
mod tests;
