//! The parts of the panel that fold: the description, sub-tasks, files, time, GitHub links and
//! the people in the thread. One with nothing in it and nothing to add is left out.
use domain::{IssueId, logged_text, seconds_clock_text};
use gpui_kit::{
    AnyElement, Context, Div, Entity, Focusable, FontWeight, ImageSource, Resource, Role,
    SharedString, Toggled, Window,
    component::{
        input::{Input, InputEvent, InputState},
        text::TextView,
    },
    div,
    prelude::*,
};
use protocol::{AttachTo, IssuePatch, Op, Set};

use super::{Details, Part, Speaker, Sub, Workspace, meter, part, pressable, quiet_button};
use crate::{
    icons::Icon,
    scale::px,
    shell, theme,
    ui::{self, tokens},
    views::{files, github, planning::today, thread::ago, time::Run},
};

/// The description's lines, and the files, shown before "Show more" and "Show all".
const LINES: usize = 6;
const FILES: usize = 4;
/// About how many letters fit on a line of the panel.
const LETTERS: usize = 38;
const LINE: f32 = 20.;

pub(super) fn all(
    this: &mut Workspace,
    details: Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    [
        description(this, &details, p, cx),
        subtasks(this, &details, p, cx),
        attached(this, &details, p, cx),
        time(this, &details, p, cx),
        links(this, details.links, p, cx),
        people(this, details.people, p, cx),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Whether `text` runs past the lines shown at first.
fn runs_on(text: &str) -> bool {
    let lines = text
        .lines()
        .map(|line| line.chars().count().div_ceil(LETTERS).max(1));
    lines.sum::<usize>() > LINES
}

fn description(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if details.description.is_empty() {
        return None;
    }
    let text = details.description.clone();
    let whole = is_whole(this, Part::Description);
    let long = runs_on(&text);
    let id = SharedString::from(format!("inbox-description-{}", details.issue));
    Some(part(
        this,
        Part::Description,
        (None, None),
        p,
        cx,
        |this, cx| {
            let page = tokens::page(p.mode);
            // Never fetch what a description points at: a `\\host\x.png` path would make Windows
            // connect to that host and offer the user's credentials.
            let none = |_: &_| ImageSource::Resource(Resource::Embedded(SharedString::default()));
            let text = TextView::markdown(id, text)
                .image_source(none)
                .selectable(true)
                .on_link_click(|url, _, _, cx| {
                    if shell::browsable(url) {
                        cx.open_url(url);
                    }
                });
            let text = div()
                .px(px(8.))
                .text_size(px(13.))
                .pb(px(4.))
                .line_height(px(LINE))
                .text_color(page.tx2)
                .when(long && !whole, |text| {
                    text.max_h(px(LINE * 6.)).overflow_hidden()
                })
                .child(text);
            div()
                .flex()
                .flex_col()
                .child(text)
                .children(long.then(|| show_more(this, Part::Description, whole, None, p, cx)))
                .into_any_element()
        },
    ))
}

fn is_whole(this: &Workspace, which: Part) -> bool {
    (this.inbox.as_ref()).is_some_and(|inbox| inbox.aside.whole.contains(&which))
}

/// Shows `which` at full length, and back. `count` is how many there are in all.
fn show_more(
    this: &mut Workspace,
    which: Part,
    whole: bool,
    count: Option<usize>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let text = match (whole, count) {
        (true, _) => "Show less".to_owned(),
        (false, Some(count)) => format!("Show all {count}"),
        (false, None) => "Show more".to_owned(),
    };
    let id = match which {
        Part::Files => "inbox-more-files",
        _ => "inbox-more-text",
    };
    let button = quiet_button(this, id, text, None, p, cx);
    let button = button.on_click(cx.listener(move |this, _, _, cx| {
        if let Some(inbox) = &mut this.inbox
            && !inbox.aside.whole.remove(&which)
        {
            inbox.aside.whole.insert(which);
        }
        cx.notify();
    }));
    div().flex().child(button).into_any_element()
}

fn subtasks(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if details.subs.is_empty() && !details.may.add {
        return None;
    }
    let (done, all) = details.counted;
    let figure = (all > 0).then(|| format!("{done} of {all} done"));
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let bar = (all > 0).then(|| {
            let share = ui::share(done.into(), all.into());
            meter("inbox-subs", &[(share, tokens::SUBTASKS_BAR)], p)
        });
        let rows: Vec<_> = (details.subs.iter())
            .map(|sub| subtask(this, sub, p, cx))
            .collect();
        let add = details
            .may
            .add
            .then(|| add_subtask(this, details.issue, p, cx));
        div()
            .flex()
            .flex_col()
            .children(bar)
            .children(rows)
            .children(add)
            .into_any_element()
    };
    Some(part(this, Part::Subtasks, (figure, None), p, cx, list))
}

/// Its box ticks it done or reopens it, its title opens it.
fn subtask(
    this: &mut Workspace,
    sub: &Sub,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let (id, done) = (sub.id, sub.done);
    let tick_id = SharedString::from(format!("inbox-sub-tick-{}", sub.label));
    let open_id = SharedString::from(format!("inbox-sub-{}", sub.label));
    let [tick, open] = [&tick_id, &open_id].map(|id| this.sidebar.keyed(id, cx));
    let edge = if done { page.check_on } else { page.b4 };
    let boxed = div()
        .size(px(16.))
        .rounded(px(5.))
        .border(px(1.5))
        .border_color(edge)
        .flex()
        .items_center()
        .justify_center()
        .when(done, |boxed| {
            boxed
                .bg(edge)
                .child(ui::icon(Icon::Tick, 10., tokens::WHITE))
        });
    let centred = |tick: gpui_kit::Stateful<Div>| {
        tick.flex_none()
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .child(boxed)
    };
    let tick = if sub.may_edit {
        let label = format!("{} done", sub.label);
        centred(pressable(tick_id, Role::CheckBox, label, &tick, page.seg))
            .aria_toggled(Toggled::from(done))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_done_of(id, cx)))
    } else {
        centred(div().id(tick_id))
    };
    let title = pressable(
        open_id,
        Role::Button,
        format!("Open {}", sub.label),
        &open,
        page.seg,
    )
    .flex_1()
    .min_w_0()
    .min_h(px(28.))
    .px(px(5.))
    .flex()
    .items_center()
    .text_size(px(13.))
    .text_color(if done { page.mu } else { page.tx })
    .on_click(cx.listener(move |this, _, window, cx| this.leave_inbox_for(id, window, cx)))
    .child(
        div()
            .min_w_0()
            .truncate()
            .when(done, Styled::line_through)
            .child(sub.title.clone()),
    );
    div()
        .pl(px(1.))
        .flex()
        .items_center()
        .gap(px(2.))
        .child(tick)
        .child(title)
}

/// The field for a new sub-task once it was asked for, else the button that asks.
fn add_subtask(
    this: &mut Workspace,
    parent: IssueId,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let field = (this.inbox.as_ref()).and_then(|inbox| inbox.aside.subtask.clone());
    let Some(field) = field else {
        return quiet_button(
            this,
            "inbox-sub-add",
            "Add sub-task",
            Some(Icon::PlusSmall),
            p,
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.start_subtask(parent, window, cx);
        }))
        .into_any_element();
    };
    div()
        .mt(px(4.))
        .px(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(tokens::FOCUS_RING)
        .bg(page.card)
        .debug_selector(|| "inbox-sub-new".to_owned())
        .child(
            Input::new(&field)
                .aria_label("New sub-task")
                .appearance(false)
                .h(px(30.))
                .text_size(px(13.))
                .text_color(page.tx),
        )
        .into_any_element()
}

fn attached(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let issue = details.issue;
    let sending = files::sending(this, AttachTo::Issue(issue), p, cx);
    if details.files.is_empty() && sending.is_empty() {
        return None;
    }
    let page = tokens::page(p.mode);
    let count = details.files.len();
    let whole = is_whole(this, Part::Files);
    let add = details.may.attach.then(|| {
        let focus = this.sidebar.keyed(&"inbox-file-add".into(), cx);
        ui::icon_button_sized("inbox-file-add", "Add a file", Icon::PlusSmall, 14., p)
            .debug_selector(|| "inbox-file-add".to_owned())
            .track_focus(&focus)
            .size(px(28.))
            .on_click(cx.listener(move |this, _, window, cx| this.attach_to(issue, window, cx)))
            .into_any_element()
    });
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let shown = if whole { count } else { FILES };
        let rows: Vec<_> = (details.files.iter().take(shown))
            .map(|item| files::row(this, item, &page, cx))
            .collect();
        let more = (count > FILES).then(|| show_more(this, Part::Files, whole, Some(count), p, cx));
        div()
            .flex()
            .flex_col()
            .children(sending)
            .children(rows)
            .children(more)
            .into_any_element()
    };
    let figure = (count > 0).then(|| count.to_string());
    Some(part(this, Part::Files, (figure, add), p, cx, list))
}

/// All the time on the task and this person's part of it, their timer and a quick entry. An
/// estimate is in points, so it is not a measure for the hours here.
fn time(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (all, mine) = (details.time.logged, details.time.mine);
    if all == 0 && !details.may.edit {
        return None;
    }
    let mine = mine.min(all);
    let text = match (all, mine) {
        (0, _) => "No time logged yet".to_owned(),
        (_, 0) => "All of it by others".to_owned(),
        _ if all == mine => "All of it by you".to_owned(),
        _ => format!("{} of it by you", logged_text(mine)),
    };
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let page = tokens::page(p.mode);
        let bar = (all > 0).then(|| {
            let share = ui::share(mine.into(), all.into());
            meter("inbox-time", &[(share, page.acc), (1. - share, page.b4)], p)
        });
        let note = div()
            .id("inbox-time-note")
            .role(Role::Label)
            .aria_label(text.clone())
            .px(px(8.))
            .text_size(px(12.5))
            .text_color(page.mu)
            .child(text);
        let buttons = details.may.edit.then(|| time_buttons(this, details, p, cx));
        div()
            .flex()
            .flex_col()
            .children(bar)
            .child(note)
            .children(buttons)
            .into_any_element()
    };
    let figure = Some(logged_text(all));
    Some(part(this, Part::Time, (figure, None), p, cx, list))
}

fn time_buttons(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let issue = details.issue;
    let [timer, log] = ["inbox-timer", "inbox-log"].map(|id| this.sidebar.keyed(&id.into(), cx));
    let (label, glyph) = match details.time.run {
        Run::On => ("Stop timer", Icon::Stop),
        Run::Paused => ("Resume timer", Icon::Play),
        Run::Off => ("Start timer", Icon::Play),
    };
    let on = details.time.run == Run::On;
    let clock = on.then(|| {
        div()
            .font_features(theme::tabular())
            .text_color(page.acc)
            .child(seconds_clock_text(details.time.seconds))
    });
    let shape = |button: ui::Button| {
        button
            .h(px(30.))
            .px(px(10.))
            .rounded(px(8.))
            .border_color(page.b2)
            .bg(page.card)
    };
    div()
        .px(px(8.))
        .pt(px(8.))
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(
            shape(ui::outlined("inbox-timer", label, &timer, p))
                .on_click(cx.listener(move |this, _, _, cx| this.press_timer_on(issue, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .child(ui::icon(glyph, 11., if on { page.acc } else { page.tx2 }))
                        .child(label)
                        .children(clock),
                ),
        )
        .child(
            shape(ui::outlined("inbox-log", "Log 15 minutes", &log, p))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.logged_preset(issue, today(), 15, cx);
                }))
                .child(div().text_size(px(12.5)).child("Log 15 minutes")),
        )
}

fn links(
    this: &mut Workspace,
    links: Vec<github::Line>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if links.is_empty() {
        return None;
    }
    let figure = Some(links.len().to_string());
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let rows = links.into_iter().map(|line| {
            let id = SharedString::from(format!("inbox-git-{}", line.id()));
            let focus = this.sidebar.keyed(&id, cx);
            github::link_row(line, &focus, p)
        });
        let rows: Vec<_> = rows.collect();
        div().flex().flex_col().children(rows).into_any_element()
    };
    Some(part(this, Part::Links, (figure, None), p, cx, list))
}

fn people(
    this: &mut Workspace,
    people: Vec<Speaker>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let count = match people.len() {
        0 => return None,
        1 => "1 person".to_owned(),
        count => format!("{count} people"),
    };
    let list = |this: &mut Workspace, cx: &mut Context<Workspace>| {
        let rows = people
            .into_iter()
            .map(|speaker| person(this, speaker, p, cx));
        let rows: Vec<_> = rows.collect();
        div()
            .id("inbox-speakers")
            .role(Role::List)
            .aria_label("People in this thread")
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    };
    Some(part(this, Part::People, (Some(count), None), p, cx, list))
}

/// Face and live status, name, role, and when they last wrote. A press opens the conversation
/// with them, where there can be one.
fn person(
    this: &mut Workspace,
    speaker: Speaker,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let user = speaker.user;
    let name = speaker.who.name.clone();
    let said = speaker.said.map(ago);
    let words = said.clone().unwrap_or_else(|| "No messages".to_owned());
    let said_all = [&name, &speaker.role, &speaker.status, &words];
    let said_all: Vec<_> = (said_all.into_iter())
        .filter(|part| !part.is_empty())
        .map(String::as_str)
        .collect();
    let item = div()
        .id(SharedString::from(format!("inbox-speaker-{user}")))
        .role(Role::ListItem)
        .aria_label(said_all.join(", "));
    let under = [speaker.role, speaker.status];
    let under: Vec<_> = under.into_iter().filter(|part| !part.is_empty()).collect();
    let shape = |row: gpui_kit::Stateful<Div>| {
        row.px(px(7.))
            .py(px(5.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(12.))
            .text_color(page.mu)
            .child(ui::avatar_on(&name, speaker.who.slot, 28., page.soft, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(page.tx)
                            .child(name.clone()),
                    )
                    .child(div().truncate().child(under.join(" · "))),
            )
            .children(said.map(|said| div().flex_none().child(said)))
    };
    if !speaker.writes {
        return item.child(shape(div().id("plain"))).into_any_element();
    }
    let id = SharedString::from(format!("inbox-message-{name}"));
    let focus = this.sidebar.keyed(&id, cx);
    let row = pressable(
        id,
        Role::Button,
        format!("Message {name}"),
        &focus,
        page.seg,
    );
    let row = shape(row).on_click(cx.listener(move |this, _, window, cx| {
        this.message_person(user, window, cx);
    }));
    item.child(row).into_any_element()
}

impl Workspace {
    /// Opens the field for a new sub-task of `parent`: Enter adds it and leaves the field for the
    /// next, Esc puts it away.
    fn start_subtask(&mut self, parent: IssueId, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Name it and press Enter"));
        cx.subscribe_in(&field, window, move |this, field, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.add_subtask_to(parent, field, window, cx);
            }
        })
        .detach();
        field.update(cx, |field, cx| field.focus(window, cx));
        if let Some(inbox) = &mut self.inbox {
            inbox.aside.subtask = Some(field);
        }
        cx.notify();
    }

    /// Esc in the new sub-task's field: true if it was open and held the keyboard.
    pub(in crate::views) fn leave_subtask(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(inbox) = &mut self.inbox else {
            return false;
        };
        let held = |field: &Entity<InputState>| {
            field.read(cx).focus_handle(cx).contains_focused(window, cx)
        };
        if !inbox.aside.subtask.as_ref().is_some_and(held) {
            return false;
        }
        inbox.aside.subtask = None;
        let back = self.sidebar.keyed(&"inbox-sub-add".into(), cx);
        back.focus(window, cx);
        cx.notify();
        true
    }

    /// Adds what `field` holds as a sub-task of `parent`, where its project's tasks start.
    fn add_subtask_to(
        &mut self,
        parent: IssueId,
        field: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = field.read(cx).value().to_string();
        let project = self.engine.model().issue(parent).map(|row| row.project);
        let Some(project) = project else {
            return;
        };
        let Some((id, _)) = self.new_task(&typed, (project, None), None, cx) else {
            return;
        };
        let patch = IssuePatch {
            parent: Some(Set::To(parent)),
            ..IssuePatch::default()
        };
        self.mutate(Op::UpdateIssue { id, patch }, cx);
        field.update(cx, |field, cx| field.set_value("", window, cx));
    }
}
