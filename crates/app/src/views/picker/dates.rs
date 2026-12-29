//! The month beside a date picker's quick choices or under what is typed, and the time of the day
//! under both.
use std::rc::Rc;

use domain::{Day, day_clock_text, minute_of_day, parse_clock, parse_dates, parse_day};
use gpui_kit::{
    Div, Entity, FocusHandle, Focusable as _, Role, SharedString, Stateful, Subscription, Toggled,
    Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};

use super::{
    Picker, PickerEvent, Value,
    month::{self, Allowed, Month, Took},
    span::Span,
};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{
        FocusNext, FocusPrevious,
        people::kit::stay_inside,
        planning::{full_date, next_day_at, today},
    },
};

/// The picker's own key context and one more, so that Tab goes on from its fields.
pub(super) const KEYS: &str = "Picker Dates";

/// The quick choices, beside the month.
const LIST_WIDTH: f32 = 206.;
/// The space on each side of a month beside choices.
const EDGE: f32 = 12.;
/// The same of one on its own.
const ALONE: f32 = 20.;
/// Times one click gives, in minutes after midnight.
const TIMES: [u16; 3] = [9 * 60, 12 * 60, 17 * 60];

/// Puts a day into what is typed.
type Join = Rc<dyn Fn(&str, Day) -> String>;

pub(super) struct Dates {
    month: Entity<Month>,
    takes: Takes,
    all: FocusHandle,
    pub(super) time: Option<Time>,
    _took: Subscription,
}

/// What a day picked in the month does.
enum Takes {
    /// It is the answer.
    Answer {
        chosen: Option<Day>,
        value: fn(Option<Day>) -> Value,
    },
    /// It goes with what is typed, or picked in the list.
    With {
        day: Day,
        join: Join,
        /// The day alone is an answer too.
        bare: bool,
    },
    /// It is the first or the last of several days.
    Span(Span),
}

pub(super) struct Time {
    minute: Option<u16>,
    field: Entity<InputState>,
    /// The field's text, when that is no time.
    wrong: Option<SharedString>,
    _events: Subscription,
}

impl Picker {
    /// Shows a month beside the choices, `chosen` marked; a day picked there is `value`'s.
    pub(in crate::views) fn dated(
        self,
        chosen: Option<Day>,
        value: fn(Option<Day>) -> Value,
        cx: &mut Context<Self>,
    ) -> Self {
        let takes = Takes::Answer { chosen, value };
        self.with_month(chosen, Rc::new(|_| true), takes, cx)
    }

    /// Shows a month whose day, first `day`, goes with what is typed or picked: `join` puts the
    /// two together.
    pub(in crate::views) fn on_day(
        self,
        day: Day,
        allowed: Allowed,
        join: impl Fn(&str, Day) -> String + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let takes = Takes::With {
            day,
            join: Rc::new(join),
            bare: false,
        };
        self.with_month(Some(day), allowed, takes, cx)
    }

    /// As [`Self::on_day`], where the day answers with nothing typed too.
    pub(in crate::views) fn on_moment(
        self,
        day: Day,
        allowed: Allowed,
        join: impl Fn(&str, Day) -> String + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let takes = Takes::With {
            day,
            join: Rc::new(join),
            bare: true,
        };
        let mut picker = self.with_month(Some(day), allowed, takes, cx);
        picker.ask_again(cx);
        picker
    }

    /// Shows a month to pick a first and a last day on. They are answered as typed text, as
    /// [`parse_dates`] reads it.
    pub(in crate::views) fn spanned(self, span: Span, cx: &mut Context<Self>) -> Self {
        let (from, to, allowed) = (span.from, span.to, span.allowed());
        let picker = self.with_month(from.or(to), allowed, Takes::Span(span), cx);
        if let Some(dates) = &picker.dates {
            dates.month.update(cx, |month, cx| month.mark(from, to, cx));
        }
        picker
    }

    fn with_month(
        mut self,
        chosen: Option<Day>,
        allowed: Allowed,
        takes: Takes,
        cx: &mut Context<Self>,
    ) -> Self {
        let month = cx.new(|cx| Month::new(chosen, allowed, cx));
        let took = cx.subscribe(&month, |this, _, took: &Took, cx| this.take_day(took.0, cx));
        self.dates = Some(Dates {
            month,
            takes,
            all: cx.focus_handle(),
            time: None,
            _took: took,
        });
        self
    }

    /// Whether the month stands on its own, with nothing to list beside it.
    pub(super) fn alone(&self) -> bool {
        self.dates.is_some() && self.choices.is_empty()
    }

    pub(super) fn dated_width(&self) -> f32 {
        if self.alone() {
            month::WIDTH + 2. * (ALONE + 1.)
        } else {
            LIST_WIDTH + month::WIDTH + 2. * (EDGE + 1.)
        }
    }

    pub(super) fn span(&self) -> Option<&Span> {
        match &self.dates.as_ref()?.takes {
            Takes::Span(span) => Some(span),
            _ => None,
        }
    }

    pub(super) fn span_mut(&mut self) -> Option<&mut Span> {
        match &mut self.dates.as_mut()?.takes {
            Takes::Span(span) => Some(span),
            _ => None,
        }
    }

    /// Marks the span on the month, which turns to `shown`.
    pub(super) fn show_span(&mut self, shown: Option<Day>, cx: &mut Context<Self>) {
        let Some((dates, span)) = self.dates.as_ref().zip(self.span()) else {
            return;
        };
        dates.month.update(cx, |month, cx| {
            month.mark(span.from, span.to, cx);
            month.allow(span.allowed(), cx);
            if let Some(day) = shown {
                month.turn_to(day, cx);
            }
        });
        cx.notify();
    }

    /// What `text`, typed or picked, asks for together with the days of the month.
    pub(super) fn asked(&self, text: &str) -> String {
        let text = text.trim();
        match self.dates.as_ref().map(|dates| &dates.takes) {
            Some(Takes::Answer { .. }) => {
                parse_day(text, today()).map_or_else(|_| text.to_owned(), |day| day.to_string())
            }
            Some(Takes::With { day, join, bare }) if *bare || !text.is_empty() => join(text, *day),
            Some(Takes::Span(span)) if text.is_empty() => span.text().unwrap_or_default(),
            _ => text.to_owned(),
        }
    }

    /// A row of the list goes with the month's day: the two as typed text.
    pub(super) fn picked_with_day(&self, label: &str) -> Option<String> {
        match &self.dates.as_ref()?.takes {
            Takes::With { day, join, .. } => Some(join(label, *day)),
            _ => None,
        }
    }

    /// Shows typed days on the month.
    pub(super) fn follow_typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let Ok(days) = parse_dates(text, today()) else {
            return;
        };
        if let Some(span) = self.span_mut() {
            span.set(days.start, days.target);
            self.show_span(days.start.or(days.target), cx);
        }
    }

    /// Takes a time of the day too. The picker then stays open after a day, for the time.
    pub(in crate::views) fn timed(
        mut self,
        minute: Option<u16>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Add a time"));
        if let Some(minute) = minute {
            field.update(cx, |field, cx| {
                field.set_value(day_clock_text(minute), window, cx);
            });
        }
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } | InputEvent::Blur => {
                this.take_typed_time(window, cx);
            }
            // Enter sends one too, with the text as it was.
            InputEvent::Change => {
                if let Some(time) = this.time()
                    && let Some(wrong) = &time.wrong
                    && *wrong != time.field.read(cx).value()
                {
                    time.wrong = None;
                    cx.notify();
                }
            }
            InputEvent::Focus => {}
        });
        if let Some(dates) = &mut self.dates {
            dates.time = Some(Time {
                minute,
                field,
                wrong: None,
                _events: events,
            });
        }
        self
    }

    /// Tab goes round the picker's own controls: what lies behind it waits until it is closed.
    pub(super) fn go_round(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(dates) = &self.dates else {
            return root;
        };
        let forward = (dates.all.clone(), self.query.focus_handle(cx));
        let back = forward.clone();
        root.track_focus(&dates.all)
            .on_action(cx.listener(move |_, _: &FocusNext, window, cx| {
                window.focus_next(cx);
                stay_inside(&forward, window, cx);
            }))
            .on_action(cx.listener(move |_, _: &FocusPrevious, window, cx| {
                window.focus_prev(cx);
                stay_inside(&back, window, cx);
            }))
    }

    fn time(&mut self) -> Option<&mut Time> {
        self.dates.as_mut()?.time.as_mut()
    }

    fn take_day(&mut self, taken: Day, cx: &mut Context<Self>) {
        let Some(dates) = &mut self.dates else {
            return;
        };
        match &mut dates.takes {
            Takes::Answer { chosen, value } => {
                *chosen = Some(taken);
                let value = value(Some(taken));
                dates
                    .month
                    .update(cx, |month, cx| month.mark(Some(taken), Some(taken), cx));
                cx.emit(if dates.time.is_some() {
                    PickerEvent::Kept(value)
                } else {
                    PickerEvent::Picked(value)
                });
            }
            Takes::With { day, .. } => {
                *day = taken;
                dates
                    .month
                    .update(cx, |month, cx| month.mark(Some(taken), Some(taken), cx));
                self.ask_again(cx);
                self.type_on(cx);
            }
            Takes::Span(span) => {
                let whole = span.take(taken);
                self.show_span(None, cx);
                self.ask_again(cx);
                if whole {
                    self.type_on(cx);
                }
            }
        }
        cx.notify();
    }

    /// The days are picked: the keyboard is in the text again, where Enter answers.
    fn type_on(&self, cx: &mut Context<Self>) {
        let text = self.query.focus_handle(cx);
        cx.with_window(cx.entity_id(), |window, cx| text.focus(window, cx));
    }

    fn take_time(&mut self, minute: Option<u16>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dates) = &mut self.dates else {
            return;
        };
        let Some(time) = &mut dates.time else {
            return;
        };
        time.wrong = None;
        let text = minute.map_or_else(String::new, day_clock_text);
        time.field
            .update(cx, |field, cx| field.set_value(text, window, cx));
        time.minute = minute;
        // Whoever takes the value gives each task without a date this one, too.
        if let Some(minute) = minute
            && let Takes::Answer { chosen, .. } = &mut dates.takes
            && chosen.is_none()
        {
            let day = next_day_at(minute);
            *chosen = Some(day);
            dates.month.update(cx, |month, cx| {
                month.mark(Some(day), Some(day), cx);
                month.turn_to(day, cx);
            });
        }
        cx.emit(PickerEvent::Kept(Value::DueTime(minute)));
        cx.notify();
    }

    /// The time field's text as the time; false when it is none, which the field then says.
    pub(super) fn take_typed_time(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(time) = self.time() else {
            return true;
        };
        let text = time.field.read(cx).value().trim().to_owned();
        let minute = parse_clock(&text).and_then(minute_of_day);
        if minute.is_none() && !text.is_empty() {
            time.wrong = Some(time.field.read(cx).value());
            cx.notify();
            return false;
        }
        // Of several tasks the first one's is shown; untouched it must not reach the others.
        if time.minute != minute {
            self.take_time(minute, window, cx);
        }
        true
    }

    /// The month, and what stands over it: both ends of a span, or the day in words.
    pub(super) fn month(&self, cx: &mut Context<Self>) -> Option<Div> {
        let dates = self.dates.as_ref()?;
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let alone = self.alone();
        let day = match &dates.takes {
            Takes::With { day, .. } => Some(SharedString::from(full_date(*day))),
            _ => None,
        };
        let day = day.map(|day| {
            div()
                .id("month-day")
                .role(Role::Status)
                .aria_label(day.clone())
                .pl(px(8.))
                .pb(px(4.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(day)
        });
        Some(
            div()
                .flex_none()
                .p(px(if alone { ALONE } else { EDGE }))
                .pt(px(if alone { EDGE } else { 8. }))
                .pb(px(EDGE))
                .when(!alone, |month| month.border_l_1().border_color(p.border))
                .children(self.ends(&p, cx))
                .children(day)
                .child(dates.month.clone()),
        )
    }

    /// The time field, common times, and the way to take the time off again.
    pub(super) fn time_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let time = self.dates.as_ref()?.time.as_ref()?;
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let hov = page.hov;
        let chips = TIMES.map(|minute| {
            let on = time.minute == Some(minute);
            let label = day_clock_text(minute);
            div()
                .id(("time", u32::from(minute)))
                .debug_selector(move || format!("time-{minute}"))
                .role(Role::Button)
                .aria_label(SharedString::from(format!("Due at {label}")))
                .aria_toggled(Toggled::from(on))
                .tab_index(0)
                .h(px(30.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(p.border)
                .text_size(px(12.))
                .whitespace_nowrap()
                .cursor_pointer()
                .when(on, |chip| chip.bg(p.active))
                .when(!on, |chip| chip.hover(move |chip| chip.bg(hov)))
                .focus_visible(|chip| chip.border_color(tokens::FOCUS_RING))
                .active(|chip| chip.opacity(tokens::PRESSED))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_time(Some(minute), window, cx);
                }))
                .child(label)
        });
        let clear = time.minute.is_some().then(|| {
            ui::icon_button("time-clear", "Remove the time", Icon::X, &p)
                .debug_selector(|| "time-clear".to_owned())
                .on_click(cx.listener(|this, _, window, cx| this.take_time(None, window, cx)))
        });
        let wrong = time.wrong.is_some().then(|| {
            div()
                .id("time-wrong")
                .role(Role::Alert)
                .aria_label("Type a time such as 5pm or 17:30.")
                .text_size(px(12.))
                .text_color(page.bad_fg)
                .child("Type a time such as 5pm or 17:30.")
        });
        Some(
            div()
                .px(px(12.))
                .py(px(10.))
                .border_t_1()
                .border_color(p.border)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::icon(Icon::Clock, 15., page.mu))
                        .child(
                            div()
                                .debug_selector(|| "time-field".to_owned())
                                .w(px(122.))
                                .child(Input::new(&time.field).aria_label("Time it is due")),
                        )
                        .children(chips)
                        .children(clear),
                )
                .children(wrong),
        )
    }
}
