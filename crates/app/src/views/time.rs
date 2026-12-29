//! Timers and worklogs: T, Shift+T, the panel's Time section, the sidebar chip and the auto
//! timer. Views and view state only: the rules come from `domain`, every write goes through the
//! engine.
use crate::keys::hint;
use crate::ui::Clickable as _;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use crate::scale::px;
use client::{TimerCarry, now_ms};
use domain::{
    Action, AutoTimer, Day, IssueId, Target, TimeEntryId, Worklog, auto_timer, can, clock_text,
    duration_text, elapsed_minutes, loggable, logged_text, parse_worklog, parse_worklog_on,
    paused_seconds, seconds_clock_text, timer_totals, total_text, week_start,
};
use gpui_kit::{
    AnyElement, BoxShadow, Div, Entity, FocusHandle, FontWeight, Rgba, Role, SharedString, Window,
    component::input::{Input, InputState},
    div,
    prelude::*,
};
use protocol::{IssueRow, Op, TimeSource};
use uuid::Uuid;

use super::{
    OpenTimesheet, Workspace,
    panel::Aim,
    picker::{Picker, Typed, Value},
    planning::{date_text, issue_key, plain, today},
    sidebar::control,
};
use crate::{icons::Icon, motion, theme, tray, ui, ui::tokens};

/// Presets in the Log time picker, in minutes.
const PRESETS: [u16; 4] = [15, 30, 60, 120];
/// How many weeks back the Log time picker looks for ones already sent: the year time may go to.
const LOG_WEEKS: i32 = 53;
const MINUTE_MS: i64 = 60_000;
const SECOND_MS: i64 = 1_000;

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

/// A worklog with the day it falls on, unless it names one itself.
fn worklog_on(text: &str, day: Day) -> String {
    parse_worklog_on(text, today(), day).map_or_else(
        |_| text.to_owned(),
        |log| {
            let text = format!("{}m {} {}", log.minutes, log.day, log.note);
            text.trim_end().to_owned()
        },
    )
}

/// "Change to 2h". An entry's day and note cannot change, so typing them says so.
fn offer_change(query: &str) -> Option<String> {
    let today = today();
    let log = parse_worklog(query, today).ok()?;
    let text = format!("Change to {}", duration_text(log.minutes.into()));
    Some(if log.note.is_empty() && log.day == today {
        text
    } else {
        format!("{text}. The day and note stay as they are")
    })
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

/// Whole seconds a timer started at `started_ms` has run.
fn running_seconds(started_ms: Option<i64>, now: i64) -> u64 {
    started_ms.map_or(0, |start| {
        u64::try_from((now - start).max(0) / SECOND_MS).unwrap_or(0)
    })
}

/// Whether `issue` is still there to time: known, and neither it nor its project archived.
fn live_issue(model: &client::Model, issue: IssueId) -> bool {
    model
        .issue(issue)
        .is_some_and(|row| !row.archived && model.is_open(row.project))
}

/// The sidebar timer card's state (`run` in `Sidebar.dc.html`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Run {
    On,
    Paused,
    Off,
}

/// What the sidebar timer card shows.
pub(super) struct TimerCard {
    pub(super) run: Run,
    pub(super) issue: Option<IssueId>,
    /// The clock: carried time plus this run, in seconds.
    pub(super) seconds: u64,
    /// Minutes logged today and this week, the running timer included.
    pub(super) today: u32,
    pub(super) week: u32,
}

impl Workspace {
    /// T: starts your timer on the target issue, moves it there, or stops it when it runs there.
    pub(super) fn toggle_timer(&mut self, cx: &mut Context<Self>) {
        if let Some(issue) = self.target() {
            self.press_timer_on(issue, cx);
        }
    }

    /// T on `issue`, whatever the target is.
    pub(super) fn press_timer_on(&mut self, issue: IssueId, cx: &mut Context<Self>) {
        let running = self.engine.model().running_timer().map(|e| (e.id, e.issue));
        match running {
            Some((id, on)) if on == issue => {
                self.stop_timer(id, cx);
            }
            // T on the paused task resumes it, as the card's Resume does.
            None if self
                .prefs
                .timer_carry()
                .is_some_and(|carry| carry.paused && carry.issue == issue) =>
            {
                self.timer_pause(cx);
            }
            _ => {
                self.start_timer(issue, cx);
            }
        }
    }

    /// Starts your timer on `issue`; false when it could not.
    fn start_timer(&mut self, issue: IssueId, cx: &mut Context<Self>) -> bool {
        if !self.may(issue, Action::EditIssue) {
            self.show_toast("You can view this issue but not log time on it.", cx);
            return false;
        }
        if !self.can_write(cx) {
            return false;
        }
        let (key, before) = {
            let model = self.engine.model();
            let Some(row) = model.issue(issue) else {
                return false;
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
        if !self.mutate(op, cx) {
            return false;
        }
        let text = match before {
            Some(before) => format!("Switched the timer from {before} to {key}."),
            None => format!("Timer started on {key}."),
        };
        self.show_toast(text, cx);
        self.timer_changed(cx);
        true
    }

    /// Stops your running timer `id`, giving the minutes it logged (0 under a minute); `None`
    /// when it could not stop.
    fn stop_timer(&mut self, id: TimeEntryId, cx: &mut Context<Self>) -> Option<u16> {
        if !self.can_write(cx) {
            return None;
        }
        let (key, minutes) = {
            let model = self.engine.model();
            let entry = model.running_timer().filter(|entry| entry.id == id)?;
            let key = model
                .issue(entry.issue)
                .map_or_else(String::new, |row| issue_key(&model, row));
            let minutes = entry
                .started_ms
                .and_then(|start| elapsed_minutes(start, now_ms()));
            (key, minutes)
        };
        if !self.mutate(Op::StopTimer { id }, cx) {
            return None;
        }
        let text = match minutes {
            Some(minutes) => format!(
                "Stopped the timer on {key}: {} logged.",
                duration_text(minutes.into())
            ),
            None => {
                format!("Stopped the timer on {key}. It ran under a minute, so nothing was logged.")
            }
        };
        self.show_toast(text, cx);
        self.timer_changed(cx);
        Some(minutes.unwrap_or(0))
    }

    /// The tray menu and the Timesheet's Stop: stops whatever timer runs, giving what
    /// `stop_timer` gives.
    pub(crate) fn stop_running_timer(&mut self, cx: &mut Context<Self>) -> Option<u16> {
        let running = self.engine.model().running_timer().map(|entry| entry.id);
        running.and_then(|id| self.stop_timer(id, cx))
    }

    /// What the sidebar timer card shows: on, paused or off, its task, clock and totals.
    pub(super) fn timer_card(&self) -> TimerCard {
        let model = self.engine.model();
        let now = now_ms();
        let carry = self.prefs.timer_carry();
        let (run, issue, seconds, running) = match model.running_timer() {
            Some(entry) => {
                let carried = carry
                    .filter(|c| c.issue == entry.issue && !c.paused)
                    .map_or(0, |c| u64::from(c.seconds));
                (
                    Run::On,
                    Some(entry.issue),
                    carried + running_seconds(entry.started_ms, now),
                    Some((entry.day, running_minutes(entry.started_ms, now))),
                )
            }
            // A pause whose task is gone (deleted or archived) shows as off.
            None => match carry.filter(|c| c.paused && live_issue(&model, c.issue)) {
                Some(c) => (Run::Paused, Some(c.issue), u64::from(c.seconds), None),
                None => (Run::Off, None, 0, None),
            },
        };
        let logged = model
            .my_entries()
            .map(|entry| (entry.day, u32::from(entry.minutes)));
        let (day, week) = timer_totals(logged.chain(running), today());
        TimerCard {
            run,
            issue,
            seconds,
            today: day,
            week,
        }
    }

    /// The card's main button: Start on the selected task, or Stop (logging the time).
    fn timer_main(&mut self, cx: &mut Context<Self>) {
        match self.timer_card().run {
            Run::Off => match self.target() {
                Some(issue) => {
                    self.start_timer(issue, cx);
                }
                None => self.show_toast("Select a task, then start its timer.", cx),
            },
            Run::On => {
                if self.stop_running_timer(cx).is_some() {
                    self.set_carry(None, cx);
                }
            }
            Run::Paused => {
                self.set_carry(None, cx);
                cx.notify();
            }
        }
    }

    /// Pause stops the timer and logs its time; Resume starts a new one on the same task.
    fn timer_pause(&mut self, cx: &mut Context<Self>) {
        let card = self.timer_card();
        let Some(issue) = card.issue else {
            return;
        };
        // The clock carries only what was logged, so it always agrees with the Timesheet.
        let carried = self.prefs.timer_carry().map_or(0, |carry| carry.seconds);
        let carry = match card.run {
            Run::On => self.stop_running_timer(cx).map(|logged| TimerCarry {
                issue,
                seconds: paused_seconds(carried, logged),
                paused: true,
            }),
            Run::Paused => self.start_timer(issue, cx).then_some(TimerCarry {
                issue,
                seconds: carried,
                paused: false,
            }),
            Run::Off => None,
        };
        if carry.is_some() {
            self.set_carry(carry, cx);
            cx.notify();
        }
    }

    fn set_carry(&mut self, carry: Option<TimerCarry>, cx: &mut Context<Self>) {
        cx.notify();
        if let Err(error) = self.prefs.set_timer_carry(carry) {
            self.show_toast(
                format!("Loomis could not save the paused timer: {error}"),
                cx,
            );
        }
    }

    /// A pause no longer in play: a timer runs while paused, or the resumed task stopped
    /// or changed elsewhere (T, the tray, the auto timer).
    fn drop_stale_carry(&mut self, cx: &mut Context<Self>) {
        let Some(carry) = self.prefs.timer_carry() else {
            return;
        };
        let stale = {
            let model = self.engine.model();
            let running = model.running_timer().map(|entry| entry.issue);
            !live_issue(&model, carry.issue)
                || if carry.paused {
                    running.is_some()
                } else {
                    running != Some(carry.issue)
                }
        };
        if stale {
            self.set_carry(None, cx);
        }
    }

    /// Keeps the card and the tray in step with your timer: the card redraws each second
    /// while one runs (the tray only when its minute turns), nothing at all while none does.
    pub(super) fn timer_changed(&mut self, cx: &mut Context<Self>) {
        self.drop_stale_carry(cx);
        self.show_tray(cx);
        if self.engine.model().running_timer().is_none() {
            self.timer_tick = None;
            return;
        }
        if self.timer_tick.is_some() {
            return;
        }
        self.timer_tick = Some(cx.spawn(async move |this, cx| {
            loop {
                // With no timer left the tick ends and frees its slot, so the next start spawns
                // a fresh one.
                let next = this.update(cx, |this, _| {
                    let wait = this.until_next_second();
                    if wait.is_none() {
                        this.timer_tick = None;
                    }
                    wait
                });
                let Ok(Some(wait)) = next else {
                    break;
                };
                cx.background_executor().timer(wait).await;
                let ticked = this.update(cx, |this, cx| {
                    this.show_tray(cx);
                    cx.notify();
                });
                if ticked.is_err() {
                    break;
                }
            }
        }));
    }

    /// The tray's tooltip, set again only when its text changes.
    fn show_tray(&mut self, cx: &mut Context<Self>) {
        let running = (self.timer_text()).map(|(key, title, clock)| tray::Running {
            #[cfg(target_os = "macos")]
            brief: format!("{key} {clock}"),
            full: format!("{key} {title}, {clock}"),
        });
        let shown = running
            .as_ref()
            .map_or_else(String::new, |r| r.full.clone());
        if self.tray_tooltip.as_ref() == Some(&shown) {
            return;
        }
        let workspace = cx.entity().downgrade();
        match tray::show(running.as_ref(), workspace, self.window, cx) {
            Ok(()) => self.tray_tooltip = Some(shown),
            Err(error) => {
                self.show_toast(format!("Loomis could not show its tray icon: {error}"), cx);
            }
        }
    }

    /// How long until the running timer's shown second turns; `None` when none runs. A timer
    /// with no start time yet looks again in a second.
    fn until_next_second(&self) -> Option<Duration> {
        let model = self.engine.model();
        let Some(started) = model.running_timer()?.started_ms else {
            return Some(Duration::from_secs(1));
        };
        let into = (now_ms() - started).rem_euclid(SECOND_MS);
        // A little past the turn, so an early wake never redraws the old second.
        Some(Duration::from_millis(
            u64::try_from(SECOND_MS - into + 20).unwrap_or(1),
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
        let locked: HashSet<Day> = {
            let model = self.engine.model();
            let days = (-LOG_WEEKS * 7..=7).step_by(7).map(|by| today.plus(by));
            days.map(week_start)
                .filter(|monday| model.week_locked(*monday))
                .collect()
        };
        let free = move |day| loggable(day, today) && !locked.contains(&week_start(day));
        self.show_picker(Aim::Log(issue, day), window, cx, |window, cx| {
            Picker::new(title, choices, None, window, cx)
                .typed(Typed {
                    offer: Rc::new(move |query| offer_worklog(query, day)),
                    hint: "Or type a time such as 1h 30m, then a note.",
                })
                .on_day(day, Rc::new(free), worklog_on, cx)
        });
    }

    /// Logs `log` on `issue`, by hand; false when nothing was sent.
    pub(super) fn log_time(
        &mut self,
        issue: IssueId,
        log: Worklog,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.may(issue, Action::EditIssue) {
            self.show_toast("You can view this issue but not log time on it.", cx);
            return false;
        }
        let key = {
            let model = self.engine.model();
            model.issue(issue).map(|row| issue_key(&model, row))
        };
        let Some(key) = key else {
            return false;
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
            started_ms: None,
        };
        let sent = self.send(vec![op], cx);
        if sent {
            self.show_toast(text, cx);
        }
        sent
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

    /// Enter or a click on an entry: change its duration, bill it or not, or remove it.
    pub(super) fn open_entry(
        &mut self,
        id: TimeEntryId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (billable, locked) = {
            let model = self.engine.model();
            let Some(entry) = model.time_entry(id) else {
                return;
            };
            (entry.billable, model.week_locked(entry.day))
        };
        if locked {
            return self.show_toast("That week was sent for approval, so its time stands.", cx);
        }
        let bill = if billable {
            "Mark as not billable"
        } else {
            "Mark as billable"
        };
        let choices = vec![
            plain(bill, Value::EntryBillable(!billable)),
            plain("Delete entry", Value::RemoveEntry),
        ];
        self.show_picker(Aim::Entry(id), window, cx, |window, cx| {
            Picker::new("Time entry", choices, None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(offer_change),
                hint: "Type a new duration, such as 2h.",
            })
        });
    }

    /// Gives entry `id` `minutes`, or removes it with `None`; Ctrl+Z takes either back.
    pub(super) fn change_entry(&mut self, id: TimeEntryId, minutes: u16, cx: &mut Context<Self>) {
        let was = self
            .engine
            .model()
            .time_entry(id)
            .map(|entry| entry.minutes);
        if was.is_none_or(|was| was == minutes) {
            return;
        }
        let op = Op::UpdateTimeEntry {
            id,
            billable: None,
            minutes: Some(minutes),
            archived: None,
            note: None,
            day: None,
            started_ms: None,
        };
        self.edit(vec![op], cx);
    }

    /// Marks your entries billable or not; Undo takes it back.
    pub(super) fn bill_entries(
        &mut self,
        entries: impl IntoIterator<Item = TimeEntryId>,
        billable: bool,
        cx: &mut Context<Self>,
    ) {
        let ops = entries
            .into_iter()
            .map(|id| Op::UpdateTimeEntry {
                id,
                billable: Some(billable),
                minutes: None,
                archived: None,
                note: None,
                day: None,
                started_ms: None,
            })
            .collect();
        if let Some(step) = self.edit(ops, cx) {
            let text = if billable {
                "The time is now billable."
            } else {
                "The time is no longer billable."
            };
            self.show_undo(text, step, cx);
        }
    }

    /// A typed duration in an entry's picker.
    pub(super) fn typed_entry(&mut self, id: TimeEntryId, text: &str, cx: &mut Context<Self>) {
        if let Ok(log) = parse_worklog(text, today()) {
            self.change_entry(id, log.minutes, cx);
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
            AutoTimer::Start => {
                self.start_timer(issue, cx);
            }
            AutoTimer::Stop => {
                self.stop_running_timer(cx);
            }
        }
    }
}

/// "3h 05m" over "logged on this task".
fn logged_block(logged: String, page: &tokens::PageColors) -> Div {
    div()
        .min_w(px(120.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .id("time-total")
                .role(Role::Label)
                .aria_label(format!("{logged} logged on this task"))
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(logged),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(page.mu)
                .child("logged on this task"),
        )
}

/// The Time card's field, Log and Start or Stop timer (`Main.dc.html:263-266`).
fn time_controls(
    running: bool,
    field: &Entity<InputState>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> [AnyElement; 3] {
    let page = tokens::page(p.mode);
    let label = if running { "Stop timer" } else { "Start timer" };
    let glyph = if running { Icon::Stop } else { Icon::Play };
    let log = ui::sheet_button("time-log", hint("Log, Shift+T"), false, p)
        .text_size(px(12.5))
        .child(ui::words("Log"))
        .on_click(cx.listener(|this, _, window, cx| this.log_typed(window, cx)));
    let timer = ui::sheet_button("timer-toggle", label, true, p)
        .text_size(px(12.5))
        .gap(px(6.))
        .child(ui::icon(glyph, 11., page.onpri))
        .child(ui::words(label))
        .on_click(cx.listener(|this, _, _, cx| this.toggle_timer(cx)));
    let input = div()
        .debug_selector(|| "time-field".to_owned())
        .w(px(84.))
        .h(px(34.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .child(
            Input::new(field)
                .aria_label("Time to log")
                .appearance(false)
                .text_size(px(13.))
                .font_family(theme::MONO)
                .text_color(page.tx),
        );
    [
        input.into_any_element(),
        log.into_any_element(),
        timer.into_any_element(),
    ]
}

/// The panel's Time section, read from the model.
pub(super) struct Section {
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
            let mut label = format!("{day}, {duration}, {how}");
            let mut shown = format!("{day} · {duration}");
            if !entry.billable {
                label.push_str(", not billable");
                shown.push_str(" · Not billable");
            }
            if !entry.note.is_empty() {
                shown = format!("{shown} · {}", entry.note);
            }
            (entry.id, label.into(), shown.into())
        })
        .collect();
    Section {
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
    field: &Entity<InputState>,
    focus: &mut HashMap<Uuid, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let mut handle = |id: Uuid, cx: &mut Context<Workspace>| {
        focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    };
    let logged = logged_text(section.total);
    let controls = section
        .may_log
        .then(|| time_controls(section.running_here, field, p, cx));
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
                .px(px(8.))
                .flex()
                .items_center()
                .text_size(px(12.5))
                .text_color(page.tx2)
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
        .gap(px(8.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Time"),
        )
        .child(
            div()
                .p(px(12.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .border_1()
                .border_color(page.b1)
                .rounded(px(12.))
                .child(logged_block(logged, &page))
                .child(div().flex_1())
                .children(controls.into_iter().flatten()),
        )
        .children(entries)
        .into_any_element()
}

/// The timer card's dot (8 px) with its 3 px ring outside the box, as the design's
/// `box-shadow: 0 0 0 3px`; it breathes while the timer runs.
fn timer_dot(run: Run, t: &tokens::Sidebar) -> Div {
    match run {
        Run::On => motion::pulse(8., t.live, t.live_halo),
        Run::Paused | Run::Off => {
            let halo = if run == Run::Paused {
                t.paused_halo
            } else {
                t.bg.opacity(0.)
            };
            let dot = if run == Run::Paused { t.paused } else { t.idle };
            div()
                .flex_none()
                .size(px(14.))
                .m(px(-3.))
                .rounded_full()
                .bg(halo)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(8.)).rounded_full().bg(dot))
        }
    }
}

/// "WEB-101 Pricing page": the ID in Geist Mono (`mu`), a space and the title in Geist (`tx2`),
/// one line that truncates as one.
fn task_line(key: &str, title: &str, t: &tokens::Sidebar) -> gpui_kit::StyledText {
    let run = |len, family, color: Rgba| gpui_kit::TextRun {
        len,
        font: gpui_kit::font(family),
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    if key.is_empty() {
        return gpui_kit::StyledText::new(title.to_owned()).with_runs(vec![run(
            title.len(),
            theme::FONT,
            t.tx2,
        )]);
    }
    gpui_kit::StyledText::new(format!("{key} {title}")).with_runs(vec![
        run(key.len(), theme::MONO, t.mu),
        run(1 + title.len(), theme::FONT, t.tx2),
    ])
}

/// One of the card's Today and This week tiles.
fn total_tile(name: &'static str, minutes: u32, t: &tokens::Sidebar) -> impl IntoElement {
    let total = total_text(minutes);
    div()
        .id(name)
        .role(Role::Label)
        .aria_label(format!("{name}, {total}"))
        .flex_1()
        .min_w_0()
        .py(px(7.))
        .px(px(9.))
        .rounded(px(8.))
        .bg(t.soft)
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(11.)).text_color(t.mu).child(name))
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .font_features(theme::tabular())
                .child(total),
        )
}

/// The text a timer card shows for its task.
struct CardTask {
    key: String,
    title: String,
    /// Project name and colour.
    project: Option<(String, Rgba)>,
    billable: bool,
}

impl CardTask {
    fn read(this: &Workspace, card: &TimerCard, t: &tokens::Sidebar) -> Self {
        let model = this.engine.model();
        let issue = card.issue.and_then(|id| model.issue(id));
        let project = issue
            .and_then(|issue| model.project(issue.project))
            .map(|project| (project.name.clone(), theme::hex(&project.color, t.accent)));
        let billable = model.running_timer().is_none_or(|entry| entry.billable);
        match issue {
            Some(issue) => Self {
                key: issue_key(&model, issue),
                title: issue.title.clone(),
                project,
                billable,
            },
            None => Self {
                key: String::new(),
                title: "No timer running".to_owned(),
                project: None,
                billable: true,
            },
        }
    }
}

/// The card's 40 px row: dot, task, clock, and Start or Stop.
fn card_row(
    this: &Workspace,
    card: &TimerCard,
    task: &CardTask,
    t: &tokens::Sidebar,
    cx: &mut Context<Workspace>,
) -> Div {
    let ring = tokens::FOCUS_RING;
    let (label, icon, fill, ink) = if card.run == Run::Off {
        ("Start timer", Icon::Play, t.pri, t.on_pri)
    } else {
        ("Stop timer and log time", Icon::Stop, t.stop_bg, t.stop_fg)
    };
    let button = div()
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
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .focus_visible(move |style| style.border_color(ring))
        .on_click(cx.listener(|this, _, _, cx| this.timer_main(cx)))
        .child(ui::icon(icon, 12., ink));
    let name = if task.key.is_empty() {
        task.title.clone()
    } else {
        format!("{} {}", task.key, task.title)
    };
    div()
        .flex_none()
        .h(px(40.))
        .pl(px(12.))
        .pr(px(6.))
        .flex()
        .items_center()
        .gap(px(9.))
        .child(timer_dot(card.run, t))
        .child(
            div()
                .id("timer-task")
                .role(Role::Label)
                .aria_label(name)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .child(task_line(&task.key, &task.title, t)),
        )
        .child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .text_size(px(13.))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .font_features(theme::tabular())
                .text_color(if card.run == Run::On { t.tx } else { t.mu })
                .child(seconds_clock_text(card.seconds)),
        )
        .child(button)
}

/// What the card opens to: the task and its project, Today and This week, Pause or Resume and
/// the Timesheet.
fn card_details(
    this: &Workspace,
    card: &TimerCard,
    task: CardTask,
    t: &tokens::Sidebar,
    cx: &mut Context<Workspace>,
) -> Div {
    let ring = tokens::FOCUS_RING;
    let (dot, meta) = task
        .project
        .map_or((t.accent, String::new()), |(name, color)| {
            let kind = if task.billable {
                "Billable"
            } else {
                "Not billable"
            };
            (color, format!("{name} · {kind}"))
        });
    let button = |id: &'static str, focus: &FocusHandle| {
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .track_focus(focus)
            .flex_1()
            .h(px(30.))
            .rounded(px(8.))
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .clickable()
            .focus_visible(move |style| style.border_color(ring))
    };
    let pause = if card.run == Run::On {
        "Pause"
    } else {
        "Resume"
    };
    let heading = div()
        .pt(px(10.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .line_height(gpui_kit::relative(1.35))
                .line_clamp(2)
                .text_ellipsis()
                .child(task.title),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(t.mu)
                .child(div().flex_none().size(px(7.)).rounded_full().bg(dot))
                .child(meta),
        );
    let actions = div()
        .flex()
        .gap(px(6.))
        .child(
            button("timer-pause", &this.sidebar.timer_pause)
                .aria_label(pause)
                .border_color(t.ctl_bd)
                .bg(t.ctl)
                .text_color(t.tx)
                .on_click(cx.listener(|this, _, _, cx| this.timer_pause(cx)))
                .child(pause),
        )
        .child(
            button("timer-timesheet", &this.sidebar.timer_timesheet)
                .aria_label("Timesheet")
                .border_color(gpui_kit::transparent_black())
                .bg(t.pri)
                .text_color(t.on_pri)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenTimesheet), cx))
                .child("Timesheet"),
        );
    div()
        .flex_none()
        .px(px(12.))
        .pb(px(12.))
        .border_t_1()
        .border_color(t.bd)
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(heading)
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(total_tile("Today", card.today, t))
                .child(total_tile("This week", card.week, t)),
        )
        .child(actions)
}

/// The sidebar's timer card (`Sidebar.dc.html` "Time tracking"): a 40 px row with the dot,
/// the task, the clock and Start or Stop; under the pointer (or with focus inside) it opens to
/// its details. Off, it stays closed.
pub(super) fn chip(
    this: &Workspace,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let t = tokens::sidebar(p.mode);
    let card = this.timer_card();
    let task = CardTask::read(this, &card, &t);
    let open = card.run != Run::Off;
    let row = card_row(this, &card, &task, &t, cx);
    let details = open.then(|| card_details(this, &card, task, &t, cx));
    let focus = &this.sidebar;
    let focused = [&focus.timer, &focus.timer_pause, &focus.timer_timesheet]
        .iter()
        .any(|handle| handle.is_focused(window));
    let body = div()
        .id("timer-card")
        .debug_selector(|| "timer-card".to_owned())
        .role(Role::Group)
        .aria_label("Time tracking")
        .mx(px(12.))
        .rounded(px(12.))
        .bg(t.card)
        .border_1()
        .border_color(t.card_bd)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(row)
        .children(details);
    motion::hover("timer-card-hover", body, move |el, amount| {
        // Focus inside keeps it open for the keyboard.
        let amount = match (open, focused) {
            (false, _) => 0.,
            (true, true) => 1.,
            (true, false) => amount,
        };
        el.max_h(px(42. + 220. * amount))
            .border_color(motion::lerp_color(t.card_bd, t.card_bd_h, amount))
            .shadow(vec![
                BoxShadow::new(px(0.), px(10.), t.sh.opacity(t.sh.a * amount).into())
                    .blur_radius(px(28.)),
            ])
    })
    .spring(motion::EXPAND_SPRING)
    .into_any_element()
}

#[cfg(test)]
mod tests;
