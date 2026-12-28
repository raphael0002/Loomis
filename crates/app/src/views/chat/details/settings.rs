//! A channel's settings, over the page: its name and who sees it, its people, what is heard of it,
//! its calls, and archiving or leaving it. What one may not change is only said.
use domain::{ChannelId, Writers};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
    relative,
};

use super::{
    super::create::{self, Dialog, field, foot, labelled, setting},
    Details, Workspace, known,
    parts::{self, Place},
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::{design, px},
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{aside, people::kit},
};

/// Narrower, and the pages stand in a row above what they show.
const ROOMY: f32 = 640.;
const HEIGHT: f32 = 480.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::views::chat) enum Page {
    Overview,
    People,
    Notifications,
    Voice,
    Danger,
}

impl Page {
    const ALL: [Self; 5] = [
        Self::Overview,
        Self::People,
        Self::Notifications,
        Self::Voice,
        Self::Danger,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::People => "People",
            Self::Notifications => "Notifications",
            Self::Voice => "Voice",
            Self::Danger => "Danger zone",
        }
    }

    const fn icon(self) -> Icon {
        match self {
            Self::Overview => Icon::Settings,
            Self::People => Icon::User,
            Self::Notifications => Icon::Bell,
            Self::Voice => Icon::Voice,
            Self::Danger => Icon::Bin,
        }
    }

    /// Whether this person finds something there.
    const fn there(self, details: &Details) -> bool {
        match self {
            Self::Overview | Self::People => true,
            Self::Notifications => details.heard.is_some(),
            Self::Voice => details.voice,
            Self::Danger => details.may.manage || details.may.leave,
        }
    }

    /// Whether what is typed there waits for Save.
    const fn saves(self) -> bool {
        matches!(self, Self::Overview | Self::Voice)
    }
}

impl Workspace {
    fn show_settings_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
            dialog.page = page;
            dialog.wrong = None;
            // Both lists of people look through the same field.
            let filter = dialog.filter.clone();
            filter.update(cx, |filter, cx| filter.set_value("", window, cx));
        }
        cx.notify();
    }
}

pub(in crate::views::chat) fn layer(
    this: &mut Workspace,
    channel: ChannelId,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let details = known(this, channel)?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let now = this.chat.as_ref()?.dialog.as_ref()?.page;
    let now = if now.there(&details) {
        now
    } else {
        Page::Overview
    };
    let place = Place {
        prefix: "settings",
        ground: page.menu,
    };
    // The lists need the workspace whole; the rest reads the dialog.
    let rows = match now {
        Page::People => people(this, channel, &details, place, &p, window, cx),
        Page::Notifications => {
            let mine = "Only for you. The others here choose for themselves.";
            let rows = details.heard.iter();
            let rows = rows.map(|heard| parts::heard_rows(this, channel, heard, place, &p, cx));
            let rows = rows.map(|rows| div().mx(px(-8.)).child(rows).into_any_element());
            let head = said("Notify me about", mine, &page);
            std::iter::once(head).chain(rows).collect()
        }
        Page::Danger => danger(channel, &details, &page, cx),
        Page::Overview | Page::Voice => Vec::new(),
    };
    let dialog = this.chat.as_ref()?.dialog.as_ref()?;
    let rows = match now {
        Page::Overview => overview(this, dialog, &details, &p, window, cx),
        Page::Voice => voice(dialog, &details, &p, window, cx),
        _ => rows,
    };
    let wide = design(window.viewport_size().width) >= ROOMY;
    let pages = pages(dialog, &details, now, wide, &page, cx);
    let shown = Scroller::new("settings-body", Role::TabPanel, now.name(), page.menu)
        .fill()
        .px(px(20.))
        .pt(px(4.))
        .pb(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .children(rows);
    let side = div().flex_1().min_w_0().min_h_0().flex().flex_col();
    let middle = div()
        .flex_1()
        .min_h_0()
        .flex()
        .when(!wide, Styled::flex_col)
        .child(pages)
        .child(side.child(shown));
    let saves = details.may.manage && now.saves();
    let body = div()
        .h(px(HEIGHT).min(window.viewport_size().height * 0.8))
        .min_h_0()
        // What scrolls ends above the round corners.
        .when(!saves, |body| body.pb(px(12.)))
        .flex()
        .flex_col()
        .child(head(&details.title, dialog, &p, cx))
        .child(middle)
        .when(saves, |body| {
            body.child(foot(dialog, "Save", &page, cx).flex_none())
        });
    let last = if saves {
        dialog.ends.last.clone()
    } else {
        dialog.pages[now as usize].clone()
    };
    let ends = kit::Ends {
        all: dialog.ends.all.clone(),
        first: dialog.ends.first.clone(),
        last,
    };
    let shown = kit::Dialog {
        id: "channel-settings",
        label: format!("Settings of {}", details.title).into(),
        width: 700.,
        top: 0.12,
        stays: true,
    };
    Some(shown.show_under(&ends, body, &page, window, cx))
}

fn head(name: &str, dialog: &Dialog, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let line = div()
        .truncate()
        .text_size(px(12.5))
        .line_height(relative(1.5))
        .text_color(page.mu)
        .child(name.to_owned());
    let words = div().flex_1().min_w_0();
    let words = words
        .child(aside::title("Channel settings", &page))
        .child(line);
    let close = "channel-settings-close";
    let close = aside::icon_button(close, "Close settings", Icon::X, &dialog.ends.first, p)
        .size(px(30.))
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_chat_popup(window, cx);
        }));
    div()
        .flex_none()
        .pl(px(20.))
        .pr(px(14.))
        .pt(px(16.))
        .pb(px(12.))
        .flex()
        .items_start()
        .gap(px(12.))
        .child(words)
        .child(close)
}

fn pages(
    dialog: &Dialog,
    details: &Details,
    now: Page,
    wide: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let there = Page::ALL.into_iter().zip(&dialog.pages);
    let there = there.filter(|(at, _)| at.there(details));
    let tabs = there.map(|(at, focus)| {
        let on = at == now;
        let id = format!("settings-page-{at:?}").to_lowercase();
        let ink = if on { page.tx } else { page.tx2 };
        aside::pressable(id, Role::Tab, at.name(), focus, page.hov)
            .aria_selected(on)
            .h(px(32.))
            .px(px(9.))
            .when(on, |tab| tab.bg(page.on).font_weight(FontWeight::MEDIUM))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(ink)
            .child(ui::icon(at.icon(), 14., if on { page.tx } else { page.mu }))
            .child(at.name())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_settings_page(at, window, cx);
            }))
    });
    let tabs: Vec<_> = tabs.collect();
    let track = div()
        .id("settings-pages")
        .role(Role::TabList)
        .aria_label("Settings pages")
        .flex_none()
        .px(px(12.))
        .flex()
        .gap(px(2.))
        .children(tabs);
    if wide {
        track.w(px(176.)).flex_col()
    } else {
        track.flex_wrap().pb(px(12.))
    }
}

/// A name and what is so, for what cannot be changed here.
fn said(name: &'static str, text: impl Into<SharedString>, page: &PageColors) -> AnyElement {
    let text = text.into();
    let line = div()
        .text_size(px(13.))
        .line_height(relative(1.5))
        .text_color(page.tx2)
        .child(text.clone());
    div()
        .id(name)
        .role(Role::Label)
        .aria_label(format!("{name}: {text}"))
        .child(labelled(name, line))
        .into_any_element()
}

fn overview(
    this: &Workspace,
    dialog: &Dialog,
    details: &Details,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let page = tokens::page(p.mode);
    let chosen = dialog.writers == Writers::Chosen;
    let sees = said("Who can see it", parts::readers(details.kind), &page);
    let made = parts::line(details.made.clone(), page.mu);
    let made = div().mx(px(-8.)).child(made).into_any_element();
    if !details.may.manage {
        let topic = if details.topic.is_empty() {
            "No topic yet.".to_owned()
        } else {
            details.topic.clone()
        };
        let writes = if chosen {
            "Only chosen people, whoever made the channel, owners and admins."
        } else {
            "Everyone in it."
        };
        let topic = said("Topic", topic, &page);
        return vec![topic, sees, said("Who can write", writes, &page), made];
    }
    let wrong = dialog.wrong.clone().map(|(_, wrong)| wrong);
    let name = field(&dialog.name, "Name", wrong.is_some(), &page, window, cx);
    let wrong = wrong.map(|wrong| ui::field_error("channel-wrong", wrong, p));
    let topic = field(&dialog.topic, "Topic, optional", false, &page, window, cx);
    let texts = (
        "Only chosen people can write",
        "Everyone else here reads. Whoever made the channel, owners and admins always write.",
    );
    let turn = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.turn_writers(cx);
    };
    let name = labelled("Name", name).children(wrong);
    let topic = labelled("Topic", topic);
    let writers = setting(("channel-writers", chosen), texts, &page, turn, cx);
    let mut rows = vec![
        name.into_any_element(),
        topic.into_any_element(),
        sees,
        writers.into_any_element(),
    ];
    if chosen {
        rows.push(create::people(this, dialog, p, window, cx).into_any_element());
    }
    rows.push(made);
    rows
}

/// How many fit in a call. Empty is as many as there can be.
fn voice(
    dialog: &Dialog,
    details: &Details,
    p: &Palette,
    window: &Window,
    cx: &Context<Workspace>,
) -> Vec<AnyElement> {
    let page = tokens::page(p.mode);
    let name = "Most people in the call";
    let all = domain::call_places(None);
    if !details.may.manage {
        let most = details.places.unwrap_or(all);
        return vec![said(name, format!("{most} people"), &page)];
    }
    let wrong = dialog.wrong.clone().map(|(_, wrong)| wrong);
    let places = field(&dialog.places, name, wrong.is_some(), &page, window, cx);
    let wrong = wrong.map(|wrong| ui::field_error("channel-wrong", wrong, p));
    let hint = format!("Without a limit, up to {all} people fit.");
    let hint = div().text_size(px(12.5)).text_color(page.mu).child(hint);
    let places = labelled(name, places).children(wrong).child(hint);
    vec![places.into_any_element()]
}

/// Everyone in the channel with their role; what can be done about someone is in their menu.
fn people(
    this: &mut Workspace,
    channel: ChannelId,
    details: &Details,
    place: Place,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let page = tokens::page(p.mode);
    let dialog = this.chat.as_ref().and_then(|chat| chat.dialog.as_ref());
    let Some(filter) = dialog.map(|dialog| dialog.filter.clone()) else {
        return Vec::new();
    };
    let query = filter.read(cx).value().trim().to_lowercase();
    let find = field(&filter, "Find people", false, &page, window, cx);
    let add = details.may.add.then(|| {
        let add = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.add_people(channel, window, cx);
        };
        kit::button("settings-add-people", "Add people", &page, add, cx)
            .h(px(38.))
            .child(ui::icon(Icon::UserPlus, 14., page.tx2))
            .child("Add people")
    });
    let find = find.flex_1().min_w_0();
    let find = div().flex().gap(px(8.)).child(find).children(add);
    let found = details.people.iter();
    let found = found.filter(|person| person.who.name.to_lowercase().contains(&query));
    let mut rows: Vec<_> = found
        .map(|person| parts::member(this, channel, person, place, p, cx))
        .collect();
    if rows.is_empty() {
        rows.push(parts::line("Nobody of that name.", page.mu));
    }
    let count = match details.people.len() {
        1 => "1 person".to_owned(),
        count => format!("{count} people"),
    };
    let mut all = vec![find.into_any_element(), list(count, rows)];
    if !details.banned.is_empty() {
        let rows = parts::banned_rows(channel, &details.banned, place, p, cx);
        all.push(list("Banned".to_owned(), rows));
    }
    all
}

fn list(name: String, rows: Vec<AnyElement>) -> AnyElement {
    let list = div()
        .id(SharedString::from(name.clone()))
        .role(Role::List)
        .aria_label(name.clone())
        .mx(px(-8.))
        .children(rows);
    let name = div()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(name);
    let list = div().flex().flex_col().gap(px(6.)).child(name).child(list);
    list.into_any_element()
}

/// What takes the channel away, from everyone or from this person. Each asks first.
fn danger(
    channel: ChannelId,
    details: &Details,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let archive = details.may.manage.then(|| {
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.ask_to_archive(channel, window, cx);
        };
        let button = kit::button("settings-archive", "Archive channel", page, press, cx);
        let texts = (
            "Archive this channel",
            "It leaves everyone's list and nobody can write in it. Its messages are kept.",
        );
        away(texts, button.child("Archive"), page)
    });
    let leave = details.may.leave.then(|| {
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.ask_to_leave(channel, window, cx);
        };
        let button = kit::button("settings-leave", "Leave channel", page, press, cx);
        let texts = (
            "Leave this channel",
            "It leaves your list. The others stay.",
        );
        away(texts, button.child("Leave"), page)
    });
    archive.into_iter().chain(leave).collect()
}

fn away(
    (name, text): (&'static str, &'static str),
    button: Stateful<Div>,
    page: &PageColors,
) -> AnyElement {
    let line = div().text_size(px(12.5)).text_color(page.mu).child(text);
    let words = labelled(name, line).flex_1().min_w(px(180.));
    let row = div().flex().flex_wrap().items_center().gap(px(12.));
    row.child(words)
        .child(button.text_color(page.bad_fg))
        .into_any_element()
}
