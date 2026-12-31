//! Settings' Profile (`Settings.dc.html:119`): this person's name, what they do and when they
//! work. The name and job title are saved when their field is left.
use std::rc::Rc;

use domain::{
    WEEK_MINUTES_MAX, can_set_week_hours, day_clock_text, duration_text, job_title, member_name,
    parse_clock, parse_hours, valid_usual_day,
};
use gpui_kit::{
    Div, Entity, Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    prelude::*,
};
use protocol::{MemberRow, Op, SecondStep};

use super::{
    super::{
        Dismiss, Workspace,
        panel::Aim,
        picker::{Picker, Typed, Value},
        planning::plain,
        portraits,
    },
    kit,
};
use crate::{scale::px, theme::Palette, ui::tokens::PageColors};

/// The hours a week offered first, in minutes.
const WEEKS: [u16; 5] = [2400, 2250, 2100, 1920, 1200];
/// The design's usual days: start and finish, in minutes after midnight.
const DAYS: [(u16, u16); 3] = [(480, 990), (540, 1080), (600, 1140)];

/// The fields of Profile.
pub(super) struct Profile {
    name: Entity<InputState>,
    title: Entity<InputState>,
    /// Something was typed and is not saved yet.
    typed: bool,
    _events: [Subscription; 2],
}

impl Profile {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Your name"));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("What you do"));
        let events = [&name, &title].map(|field| {
            cx.subscribe(field, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    if let Some(people) = &mut this.people {
                        people.profile.typed = true;
                    }
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_profile(cx),
                InputEvent::Focus => {}
            })
        });
        Self {
            name,
            title,
            typed: false,
            _events: events,
        }
    }
}

/// "40 hours", or "37h 20m" when it is no half hour.
fn week_text(minutes: u16) -> String {
    if minutes > 60 && minutes.is_multiple_of(30) {
        format!("{} hours", f32::from(minutes) / 60.)
    } else {
        duration_text(minutes.into())
    }
}

/// The hours a week typed, when a week can hold them.
fn parse_week(text: &str) -> Option<u16> {
    let minutes = u16::try_from(parse_hours(text).ok()?).ok()?;
    (minutes <= WEEK_MINUTES_MAX).then_some(minutes)
}

fn day_text(day: Option<(u16, u16)>) -> String {
    day.map_or_else(
        || "Not set".to_owned(),
        |(starts, ends)| format!("{} – {}", day_clock_text(starts), day_clock_text(ends)),
    )
}

/// A usual day typed as "9:30 - 17:00".
fn parse_day(text: &str) -> Option<(u16, u16)> {
    let (starts, ends) = text.split_once(['-', '–'])?;
    let (starts, ends) = (parse_clock(starts)?, parse_clock(ends)?);
    valid_usual_day(Some(starts), Some(ends)).then_some((starts, ends))
}

fn usual_day(me: &MemberRow) -> Option<(u16, u16)> {
    me.starts.zip(me.ends)
}

impl Workspace {
    fn my_row(&self) -> Option<MemberRow> {
        let model = self.engine.model();
        model.member(model.me()).cloned()
    }

    fn may_set_own_week(&self) -> bool {
        let model = self.engine.model();
        let me = model.me();
        (model.actor(None).zip(model.member(me)))
            .is_some_and(|(actor, member)| can_set_week_hours(&actor, &model.held(member), me))
    }

    /// Saves the name and job title typed, or says what is wrong with them; the fields then show
    /// what is stored.
    pub(super) fn save_profile(&mut self, cx: &mut Context<Self>) {
        let Some(people) = &mut self.people else {
            return;
        };
        if !std::mem::take(&mut people.profile.typed) {
            return;
        }
        let name = people.profile.name.read(cx).value();
        let title = people.profile.title.read(cx).value();
        cx.notify();
        let Some(me) = self.my_row() else {
            return;
        };
        let Ok(name) = member_name(&name) else {
            return self.show_toast("A name is 1 to 100 characters. Yours was not changed.", cx);
        };
        let Ok(title) = job_title(&title) else {
            return self.show_toast(
                "A job title is up to 60 characters. Yours was not changed.",
                cx,
            );
        };
        if name == me.name && title == me.title {
            return;
        }
        let op = Op::SetProfile {
            name: name.to_owned(),
            title: title.to_owned(),
            starts: me.starts,
            ends: me.ends,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo("Profile saved", step, cx);
        }
    }

    /// Shows what is stored in the fields nobody is typing in: it changes by Undo, a refusal or
    /// on another device.
    pub(super) fn refresh_profile(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.people.as_ref().map(|people| &people.profile) else {
            return;
        };
        let Some(me) = self.my_row().filter(|_| !profile.typed) else {
            return;
        };
        for (field, stored) in [(&profile.name, me.name), (&profile.title, me.title)] {
            if field.read(cx).value() != stored {
                field.update(cx, |field, cx| field.set_value(stored, window, cx));
            }
        }
    }

    /// Esc in a field: what was typed goes, and the keyboard goes back to the page.
    fn leave_profile(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(people) = &mut self.people {
            people.profile.typed = false;
            people.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn open_week_hours(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.my_row().map(|me| Value::Minutes(me.week_minutes));
        let choices = WEEKS
            .iter()
            .map(|minutes| plain(week_text(*minutes), Value::Minutes(*minutes)))
            .collect();
        let typed = Typed {
            offer: Rc::new(|query| Some(week_text(parse_week(query)?))),
            hint: "Or type the hours, such as 36.",
        };
        self.show_picker(Aim::WeekHours, window, cx, |window, cx| {
            Picker::new("Agreed hours a week", choices, now, window, cx).typed(typed)
        });
    }

    pub(in super::super) fn set_week_hours(&mut self, value: Value, cx: &mut Context<Self>) {
        let (Value::Minutes(minutes), Some(me)) = (value, self.my_row()) else {
            return;
        };
        if me.week_minutes == minutes {
            return;
        }
        let user = me.user;
        if let Some(step) = self.edit(vec![Op::SetWeekHours { user, minutes }], cx) {
            self.show_undo(format!("Your week is now {}", week_text(minutes)), step, cx);
        }
    }

    pub(in super::super) fn typed_week_hours(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(minutes) = parse_week(text) {
            self.set_week_hours(Value::Minutes(minutes), cx);
        }
    }

    fn open_usual_day(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.my_row().and_then(|me| usual_day(&me));
        let choices = (DAYS.into_iter().map(Some).chain([None]))
            .map(|day| plain(day_text(day), Value::UsualDay(day)))
            .collect();
        let typed = Typed {
            offer: Rc::new(|query| Some(day_text(Some(parse_day(query)?)))),
            hint: "Or type both times, such as 9:30 - 17:00.",
        };
        self.show_picker(Aim::UsualDay, window, cx, |window, cx| {
            let now = Value::UsualDay(now);
            Picker::new("Usual start and finish", choices, now, window, cx).typed(typed)
        });
    }

    pub(in super::super) fn set_usual_day(&mut self, value: Value, cx: &mut Context<Self>) {
        let (Value::UsualDay(day), Some(me)) = (value, self.my_row()) else {
            return;
        };
        if usual_day(&me) == day {
            return;
        }
        let op = Op::SetProfile {
            name: me.name,
            title: me.title,
            starts: day.map(|day| day.0),
            ends: day.map(|day| day.1),
        };
        if let Some(step) = self.edit(vec![op], cx) {
            let done = match day {
                Some(_) => format!("Your usual day is {}", day_text(day)),
                None => "Your usual day is not set".to_owned(),
            };
            self.show_undo(done, step, cx);
        }
    }

    pub(in super::super) fn typed_usual_day(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(day) = parse_day(text) {
            self.set_usual_day(Value::UsualDay(Some(day)), cx);
        }
    }
}

pub(super) fn render(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let me = this.my_row()?;
    let profile = &this.people.as_ref()?.profile;
    let line = format!("How you appear to everyone in {}.", this.title);
    let about = kit::paged(p, |page| {
        kit::part("About you", about(profile, &me, page, cx))
    });
    let hours = kit::paged(p, |page| {
        kit::part("Working hours", hours(this, &me, page, cx))
    });
    let second = this.people.as_ref()?.second_step.here().copied();
    let second = second.filter(|step| step.offered).map(|step| {
        kit::paged(p, |page| {
            kit::part("Signing in", second_step(step, page, cx))
        })
    });
    let left = [Some(about), second].into_iter().flatten();
    Some(kit::section("Profile", line, None, p).child(kit::columns(left, [hours])))
}

fn about(profile: &Profile, me: &MemberRow, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let field = |input: &Entity<InputState>, label: &'static str| {
        kit::field_box(page).w(px(240.)).h(px(34.)).child(
            Input::new(input)
                .aria_label(label)
                .appearance(false)
                .p_0()
                .text_size(px(13.5)),
        )
    };
    let line = "A PNG, JPEG or WebP. You choose the part that is shown";
    let picture = kit::setting("Picture", line, true, page).child(portraits::mine(me, page, cx));
    let name = kit::setting("Name", "Shown on tasks, chat and reports", false, page);
    let line = "Helps new people know who does what";
    let title = kit::setting("Job title", line, false, page);
    let email = kit::setting("Email", "Used to sign in", false, page);
    kit::card(page)
        .key_context("SettingsFields")
        .on_action(cx.listener(Workspace::leave_profile))
        .child(picture)
        .child(name.child(field(&profile.name, "Name")))
        .child(title.child(field(&profile.title, "Job title")))
        .child(email.child(kit::plain(me.email.clone(), page)))
}

fn second_step(step: SecondStep, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let line = match (step.on, step.spare) {
        (false, _) => "A six-digit code from your phone, beside your sign-in".to_owned(),
        (true, 0) => "On, with no spare codes left. Turn it off and on to get new ones".to_owned(),
        (true, 1) => "On, with 1 spare code left".to_owned(),
        (true, spare) => format!("On, with {spare} spare codes left"),
    };
    let button = if step.on && step.passed {
        let press = Workspace::turn_second_step_off;
        kit::button("second-step", "Turn off your second step", page, press, cx).child("Turn off")
    } else {
        let name = if step.on { "Enter code" } else { "Set up" };
        kit::button("second-step", name, page, Workspace::open_second_step, cx).child(name)
    };
    kit::card(page).child(kit::setting("Second step", line, true, page).child(button))
}

fn hours(this: &Workspace, me: &MemberRow, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let title = "Agreed hours a week";
    let line = "Used for your timesheet and planned work";
    let agreed = week_text(me.week_minutes);
    let week = kit::setting(title, line, true, page);
    let week = if this.may_set_own_week() {
        let press = Workspace::open_week_hours;
        week.child(kit::select("week-hours", title, agreed, page, press, cx))
    } else {
        week.child(kit::plain(agreed, page))
    };
    let title = "Usual start and finish";
    let line = "Teammates see this before they message you";
    let usual = day_text(usual_day(me));
    let press = Workspace::open_usual_day;
    let day = kit::setting(title, line, false, page).child(kit::select(
        "usual-day",
        title,
        usual,
        page,
        press,
        cx,
    ));
    let zone = this.engine.model().time_zone().to_owned();
    let line = "Dates and times are shown in this zone, the same for the whole workspace";
    let zone = kit::setting("Time zone", line, false, page).child(kit::plain(zone, page));
    kit::card(page).child(week).child(day).child(zone)
}

#[cfg(test)]
mod tests;
