//! Timers and worklogs: T, Shift+T, the panel's Time section, the sidebar chip and the auto
//! timer. Views and view state only: the rules come from `domain`, every write goes through the
//! engine.
use std::{collections::HashMap, time::Duration};

use crate::scale::px;
use domain::{
    Action, AutoTimer, Day, IssueId, Target, TimeEntryId, Worklog, auto_timer, can, clock_text,
    duration_text, elapsed_minutes, parse_worklog, parse_worklog_on,
};
use gpui_kit::{AnyElement, FocusHandle, Role, SharedString, Window, div, prelude::*};
use protocol::{IssueRow, Op, TimeSource};
use uuid::Uuid;

use super::{
    LogTime, Workspace,
    panel::Aim,
    picker::{Picker, Typed, Value},
    planning::{date_text, issue_key, plain, today},
    sidebar::control,
    thread::now_ms,
};
use crate::{icons::Icon, motion, theme, tray, ui};
use gpui_kit::component::button::ButtonVariants as _;

/// Presets in the Log time picker, in minutes.
const PRESETS: [u16; 4] = [15, 30, 60, 120];
const MINUTE_MS: i64 = 60_000;

/// "Log 1h 30m today: fixed the redirect", the day `on` unless the query names one.
fn offer_worklog(query: &str, on: Day) -> Option<String> {
    let today = today();
    let log = parse_worklog_on(query, today, on).ok()?;
    let mut text = format!(
        "Log {} {}",
        duration_text(log.minutes.into()),
        day_text(log.day, today)
    );
    if !log.note.is_empty() {
        text = format!("{text}: {}", log.note);
    }
    Some(text)
}

/// "Change to 2h".
fn offer_change(query: &str) -> Option<String> {
    let log = parse_worklog(query, today()).ok()?;
    Some(format!("Change to {}", duration_text(log.minutes.into())))
}

/// "today", "yesterday" or "on Jan 15".
fn day_text(day: Day, today: Day) -> String {
    if day == today {
        "today".to_owned()
    } else if day == today.plus(-1) {
        "yesterday".to_owned()
    } else {
        format!("on {}", date_text(day, today))
    }
}

/// Whole minutes a timer started at `started_ms` has run, as the chip and tray show it.
fn running_minutes(started_ms: Option<i64>, now: i64) -> u32 {
    started_ms.map_or(0, |start| {
        u32::try_from((now - start).max(0) / MINUTE_MS).unwrap_or(u32::MAX)
    })
}

impl Workspace {
    /// T: starts your timer on the target issue, moves it there, or stops it when it runs there.
    pub(super) fn toggle_timer(&mut self, cx: &mut Context<Self>) {
        let Some(issue) = self.target() else {
            return;
        };
        let running = self.engine.model().running_timer().map(|e| (e.id, e.issue));
        match running {
            Some((id, on)) if on == issue => self.stop_timer(id, cx),
            _ => self.start_timer(issue, cx),
        }
    }

    fn start_timer(&mut self, issue: IssueId, cx: &mut Context<Self>) {
        if !self.may(issue, Action::EditIssue) {
            return self.show_toast("You can view this issue but not log time on it.", cx);
        }
        if !self.can_write(cx) {
            return;
        }
        let (key, before) = {
            let model = self.engine.model();
            let Some(row) = model.issue(issue) else {
                return;
            };
            let before = model
                .running_timer()
                .and_then(|entry| model.issue(entry.issue))
                .map(|row| issue_key(&model, row));
            (issue_key(&model, row), before)
        };
        let op = Op::StartTimer {
            id: TimeEntryId::from_uuid(Uuid::now_v7()),
            issue,
            day: today(),
        };
        if self.mutate(op, cx) {
            let text = match before {
                Some(before) => format!("Switched the timer from {before} to {key}."),
                None => format!("Timer started on {key}."),
            };
            self.show_toast(text, cx);
            self.timer_changed(cx);
        }
    }

    fn stop_timer(&mut self, id: TimeEntryId, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        let (key, minutes) = {
            let model = self.engine.model();
            let Some(entry) = model.running_timer().filter(|entry| entry.id == id) else {
                return;
            };
            let key = model
                .issue(entry.issue)
                .map_or_else(String::new, |row| issue_key(&model, row));
            let minutes = entry
                .started_ms
                .and_then(|start| elapsed_minutes(start, now_ms()));
            (key, minutes)
        };
        if self.mutate(Op::StopTimer { id }, cx) {
            let text = match minutes {
                Some(minutes) => format!(
                    "Stopped the timer on {key}: {} logged.",
                    duration_text(minutes.into())
                ),
                None => format!(
                    "Stopped the timer on {key}. It ran under a minute, so nothing was logged."
                ),
            };
            self.show_toast(text, cx);
            self.timer_changed(cx);
        }
    }

    /// The sidebar chip and the tray menu: stops whatever timer runs.
    pub(crate) fn stop_running_timer(&mut self, cx: &mut Context<Self>) {
        let running = self.engine.model().running_timer().map(|entry| entry.id);
        if let Some(id) = running {
            self.stop_timer(id, cx);
        }
    }

    /// Keeps the chip and the tray in step with your timer: a wake-up each time the shown
    /// minute turns while one runs, nothing at all while none does.
    pub(super) fn timer_changed(&mut self, cx: &mut Context<Self>) {
        let shown = self.timer_text();
        let tooltip = shown
            .as_ref()
            .map(|(key, title, clock)| format!("{key} {title}, {clock}"));
        let workspace = cx.entity().downgrade();
        if let Err(error) = tray::show(tooltip, workspace, self.window, cx) {
            self.show_toast(format!("Loomis could not show its tray icon: {error}"), cx);
        }
        if shown.is_none() {
            self.timer_tick = None;
            return;
        }
        if self.timer_tick.is_some() {
            return;
        }
        self.timer_tick = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(wait)) = this.update(cx, |this, _| this.until_next_minute()) else {
                    break;
                };
                cx.background_executor().timer(wait).await;
                let ticked = this.update(cx, |this, cx| {
                    this.timer_changed(cx);
                    cx.notify();
                });
                if ticked.is_err() {
                    break;
                }
            }
        }));
    }

    /// How long until the running timer's shown minute turns; `None` when none runs.
    fn until_next_minute(&self) -> Option<Duration> {
        let model = self.engine.model();
        let started = model.running_timer()?.started_ms?;
        let into = (now_ms() - started).rem_euclid(MINUTE_MS);
        // A little past the turn, so an early wake never redraws the old minute.
        Some(Duration::from_millis(
            u64::try_from(MINUTE_MS - into + 50).unwrap_or(1),
        ))
    }

    /// The running timer's issue key, title and "h:mm".
    pub(super) fn timer_text(&self) -> Option<(String, String, String)> {
        let model = self.engine.model();
        let entry = model.running_timer()?;
        let issue = model.issue(entry.issue)?;
        let clock = clock_text(running_minutes(entry.started_ms, now_ms()));
        Some((issue_key(&model, issue), issue.title.clone(), clock))
    }

    /// Shift+T: the Log time picker for the target issue.
    pub(super) fn open_log_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(issue) = self.target() {
            self.log_time_on(issue, today(), window, cx);
        }
    }

    /// The Log time picker for `issue`, logging on `day` unless the text names another.
    pub(super) fn log_time_on(
        &mut self,
        issue: IssueId,
        day: Day,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may(issue, Action::EditIssue) {
            return self.show_toast("You can view this issue but not log time on it.", cx);
        }
        let key = {
            let model = self.engine.model();
            model.issue(issue).map(|row| issue_key(&model, row))
        };
        let Some(key) = key else {
            return;
        };
        let choices = PRESETS
            .map(|minutes| plain(duration_text(minutes.into()), Value::Minutes(minutes)))
            .into();
        let today = today();
        let title = if day == today {
            format!("Log time on {key}")
        } else {
            format!("Log time on {key} {}", day_text(day, today))
        };
        self.show_picker(Aim::Log(issue, day), window, cx, |window, cx| {
            Picker::new(title, choices, None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(move |query| offer_worklog(query, day)),
                hint: "Or type a time such as 1h 30m, then yesterday or a date, then a note.",
            })
        });
    }

    /// Logs `log` on `issue`, by hand.
    fn log_time(&mut self, issue: IssueId, log: Worklog, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        let key = {
            let model = self.engine.model();
            model.issue(issue).map(|row| issue_key(&model, row))
        };
        let Some(key) = key else {
            return;
        };
        let today = today();
        let when = if log.day == today {
            String::new()
        } else {
            format!(" {}", day_text(log.day, today))
        };
        let text = format!(
            "Logged {} on {key}{when}.",
            duration_text(log.minutes.into())
        );
        let op = Op::LogTime {
            id: TimeEntryId::from_uuid(Uuid::now_v7()),
            issue,
            day: log.day,
            minutes: log.minutes,
            note: log.note,
            billable: true,
        };
        if self.mutate(op, cx) {
            self.show_toast(text, cx);
        }
    }

    /// A typed worklog in the Log time picker; text that is not one does nothing.
    pub(super) fn typed_worklog(
        &mut self,
        issue: IssueId,
        on: Day,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if let Ok(log) = parse_worklog_on(text, today(), on) {
            self.log_time(issue, log, cx);
        }
    }

    /// A preset in the Log time picker: that long, on the picker's day, no note.
    pub(super) fn logged_preset(
        &mut self,
        issue: IssueId,
        day: Day,
        minutes: u16,
        cx: &mut Context<Self>,
    ) {
        let log = Worklog {
            minutes,
            day,
            note: String::new(),
        };
        self.log_time(issue, log, cx);
    }

    /// Enter or a click on an entry: change its duration or remove it.
    pub(super) fn open_entry(
        &mut self,
        id: TimeEntryId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choices = vec![plain("Remove entry", Value::RemoveEntry)];
        self.show_picker(Aim::Entry(id), window, cx, |window, cx| {
            Picker::new("Time entry", choices, None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(offer_change),
                hint: "Type a new duration, such as 2h.",
            })
        });
    }

    /// Gives entry `id` `minutes`, or removes it with `None`; Ctrl+Z takes either back.
    pub(super) fn change_entry(
        &mut self,
        id: TimeEntryId,
        minutes: Option<u16>,
        cx: &mut Context<Self>,
    ) {
        let found = {
            let model = self.engine.model();
            model.time_entry(id).map(|entry| {
                let key = model
                    .issue(entry.issue)
                    .map_or_else(String::new, |row| issue_key(&model, row));
                (entry.minutes, key)
            })
        };
        let Some((was, key)) = found else {
            return;
        };
        if minutes == Some(was) {
            return;
        }
        let op = Op::UpdateTimeEntry {
            id,
            minutes,
            archived: minutes.is_none().then_some(true),
        };
        if let Some(step) = self.edit(vec![op], cx)
            && minutes.is_none()
        {
            let text = format!("Removed {} from {key}.", duration_text(was.into()));
            self.show_undo(text, step, cx);
        }
    }

    /// A typed duration in an entry's picker.
    pub(super) fn typed_entry(&mut self, id: TimeEntryId, text: &str, cx: &mut Context<Self>) {
        if let Ok(log) = parse_worklog(text, today()) {
            self.change_entry(id, Some(log.minutes), cx);
        }
    }

    /// Ctrl+K "Turn auto timer on or off", kept on this device.
    pub(super) fn toggle_auto_timer(&mut self, cx: &mut Context<Self>) {
        let on = !self.prefs.auto_timer();
        if let Err(error) = self.prefs.set_auto_timer(on) {
            return self.show_toast(format!("Loomis could not save that: {error}"), cx);
        }
        self.show_toast(
            if on {
                "Auto timer on. Moving your issue to a started status starts your timer; \
                 moving it out stops it."
            } else {
                "Auto timer off."
            },
            cx,
        );
    }

    /// What the auto timer does about `ops`, a move you are about to send: one issue moved
    /// into a started status starts your timer on it; out of one stops the timer running on it.
    pub(super) fn auto_timer_for(&self, ops: &[Op]) -> Option<(AutoTimer, IssueId)> {
        if !self.prefs.auto_timer() {
            return None;
        }
        let [Op::MoveIssue { id, state, .. }] = ops else {
            return None;
        };
        let model = self.engine.model();
        let issue = model.issue(*id)?;
        let category = |state| model.states().find(|s| s.id == state).map(|s| s.category);
        let here = model
            .running_timer()
            .is_some_and(|entry| entry.issue == *id);
        let todo = auto_timer(category(issue.state)?, category(*state)?, here)?;
        Some((todo, *id))
    }

    /// Carries out `todo` from `auto_timer_for` once the move is sent.
    pub(super) fn run_auto_timer(
        &mut self,
        todo: AutoTimer,
        issue: IssueId,
        cx: &mut Context<Self>,
    ) {
        match todo {
            AutoTimer::Start => self.start_timer(issue, cx),
            AutoTimer::Stop => self.stop_running_timer(cx),
        }
    }
}

/// The panel's Time section, read from the model.
pub(super) struct Section {
    issue: IssueId,
    total: u32,
    running_here: bool,
    may_log: bool,
    /// Id, accessible label and shown text of each of your entries, newest first.
    entries: Vec<(TimeEntryId, SharedString, SharedString)>,
}

pub(super) fn section(model: &client::Model, issue: &IssueRow) -> Section {
    let may_log = model
        .project(issue.project)
        .zip(model.actor(Some(issue.project)))
        .is_some_and(|(project, actor)| {
            let target = Target {
                visibility: project.visibility,
                assignee: issue.assignee,
            };
            can(&actor, Action::EditIssue, &target)
        });
    let today = today();
    let entries = model
        .time_entries(issue.id)
        .into_iter()
        .map(|entry| {
            let day = if entry.day == today {
                "Today".to_owned()
            } else if entry.day == today.plus(-1) {
                "Yesterday".to_owned()
            } else {
                date_text(entry.day, today)
            };
            let how = match entry.source {
                TimeSource::Timer => "timer",
                TimeSource::Manual | TimeSource::Unknown => "by hand",
            };
            let duration = duration_text(entry.minutes.into());
            let label = format!("{day}, {duration}, {how}");
            let shown = if entry.note.is_empty() {
                format!("{day} · {duration}")
            } else {
                format!("{day} · {duration} · {}", entry.note)
            };
            (entry.id, label.into(), shown.into())
        })
        .collect();
    Section {
        issue: issue.id,
        total: issue.logged_minutes,
        running_here: model
            .running_timer()
            .is_some_and(|entry| entry.issue == issue.id),
        may_log,
        entries,
    }
}

/// Total logged, the Start/Stop timer button and your entries; `focus` keeps their Tab stops.
pub(super) fn render_section(
    section: Section,
    focus: &mut HashMap<Uuid, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let mut handle = |id: Uuid, cx: &mut Context<Workspace>| {
        focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    };
    let total = if section.total == 0 {
        "No time logged".to_owned()
    } else {
        format!("{} logged", duration_text(section.total))
    };
    let timer = section.may_log.then(|| {
        let label = if section.running_here {
            "Stop timer"
        } else {
            "Start timer"
        };
        let focus = handle(section.issue.as_uuid(), cx);
        control("timer-toggle", Role::Button, label, &focus, p)
            .aria_keyshortcuts("T")
            .px_2()
            .py_0p5()
            .text_color(p.accent_text)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_timer(cx)))
            .child(label)
    });
    let entries: Vec<_> = section
        .entries
        .into_iter()
        .enumerate()
        .map(|(at, (id, label, shown))| {
            let focus = handle(id.as_uuid(), cx);
            let element = SharedString::from(format!("entry-{id}"));
            control(element, Role::Button, label, &focus, p)
                .debug_selector(move || format!("time-entry-{at}"))
                .h(px(28.))
                .px_2()
                .flex()
                .items_center()
                .on_click(cx.listener(move |this, _, window, cx| this.open_entry(id, window, cx)))
                .child(div().truncate().child(shown))
        })
        .collect();
    div()
        .id("time")
        .role(Role::List)
        .aria_label("Time")
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_color(p.text_muted).child("Time"))
                .children(timer),
        )
        .child(
            div()
                .id("time-total")
                .role(Role::Label)
                .aria_label(total.clone())
                .font_features(theme::tabular())
                .child(total),
        )
        .children(entries)
        .child(
            div()
                .flex()
                .text_color(p.text_faint)
                .text_size(px(12.))
                .child(ui::action_button("log-time", "Log time", "Shift+T", LogTime).ghost()),
        )
        .into_any_element()
}

/// The running timer in the sidebar footer; clicking it stops the timer.
pub(super) fn chip(
    this: &Workspace,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (key, title, clock) = this.timer_text()?;
    let label = format!("Stop timer on {key}, {clock}");
    let p = *p;
    let t = crate::ui::tokens::sidebar(p.mode);
    let (over, ring) = (t.card_bd_h, crate::ui::tokens::FOCUS_RING);
    let stop = div()
        .id("timer-chip")
        .debug_selector(|| "timer-chip".to_owned())
        .role(Role::Button)
        .aria_label(label)
        .track_focus(&this.sidebar.timer)
        .flex_none()
        .size(px(28.))
        .rounded(px(7.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .bg(t.stop_bg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .focus_visible(move |style| style.border_color(ring))
        .on_click(cx.listener(|this, _, _, cx| this.stop_running_timer(cx)))
        .child(ui::icon(Icon::Stop, 11., t.stop_fg));
    let card = div()
        .id("timer-card")
        .role(Role::Group)
        .aria_label("Time tracking")
        .mx(px(12.))
        .h(px(40.))
        .pl(px(12.))
        .pr(px(6.))
        .rounded(px(12.))
        .bg(t.card)
        .border_1()
        .border_color(t.card_bd)
        .flex()
        .items_center()
        .gap(px(9.))
        .child(motion::pulse(8., t.live, t.live_halo))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .gap(px(5.))
                .text_size(px(12.5))
                .text_color(t.tx2)
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_color(t.mu)
                        .child(key),
                )
                .child(div().min_w_0().truncate().child(title)),
        )
        .child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .text_size(px(13.))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .font_features(theme::tabular())
                .child(clock),
        )
        .child(stop);
    Some(
        motion::hover("timer-card-hover", card, move |el, amount| {
            el.border_color(motion::lerp_color(t.card_bd, over, amount))
        })
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests;
