//! Two days picked on one month: the first press is the first day, the second the last.
use crate::ui::Clickable as _;
use std::rc::Rc;

use domain::Day;
use gpui_kit::{Div, FontWeight, Role, SharedString, Toggled, div, prelude::*};

use super::{Picker, month::Allowed};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{self, tokens},
    views::planning::{date_text, today},
};

/// Why two days cannot be taken together, in a few words.
pub(in crate::views) type Refuse = Rc<dyn Fn(Day, Day) -> Option<String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    First,
    Last,
}

pub(in crate::views) struct Span {
    /// What the two ends are called.
    names: [&'static str; 2],
    pub(super) from: Option<Day>,
    pub(super) to: Option<Day>,
    /// The two as they stand now, which is nothing to save.
    was: (Option<Day>, Option<Day>),
    /// The end the next press gives.
    next: End,
    /// Either end may be left out.
    open: bool,
    refuse: Refuse,
}

impl Span {
    pub(in crate::views) fn new(
        names: [&'static str; 2],
        (from, to): (Option<Day>, Option<Day>),
        refuse: Refuse,
    ) -> Self {
        Self {
            names,
            from,
            to,
            was: (from, to),
            next: End::First,
            open: false,
            refuse,
        }
    }

    /// Either end may be left out.
    pub(in crate::views) fn open(mut self) -> Self {
        self.open = true;
        self
    }

    fn fits(&self, from: Day, to: Day) -> bool {
        (self.refuse)(from, to).is_none()
    }

    /// A press on `day`. True once both ends stand.
    pub(super) fn take(&mut self, day: Day) -> bool {
        if self.next == End::Last && self.from.is_none_or(|from| from <= day) {
            self.to = Some(day);
            self.next = End::First;
            return true;
        }
        self.from = Some(day);
        self.to = None;
        self.next = End::Last;
        false
    }

    /// Both ends as typed.
    pub(super) fn set(&mut self, from: Option<Day>, to: Option<Day>) {
        (self.from, self.to) = (from, to);
    }

    /// Which days the next press may give.
    pub(super) fn allowed(&self) -> Allowed {
        let (next, from, refuse) = (self.next, self.from, Rc::clone(&self.refuse));
        Rc::new(move |day| {
            let first = from.filter(|from| next == End::Last && *from <= day);
            refuse(first.unwrap_or(day), day).is_none()
        })
    }

    /// The two as [`domain::parse_dates`] reads them, once there is something to save.
    pub(super) fn text(&self) -> Option<String> {
        if (self.from, self.to) == self.was {
            return None;
        }
        match (self.from, self.to) {
            (Some(from), Some(to)) => self.fits(from, to).then(|| format!("{from} to {to}")),
            _ if !self.open => None,
            (Some(from), None) => Some(format!("{from} to")),
            (None, Some(to)) => Some(format!("to {to}")),
            (None, None) => Some("clear".to_owned()),
        }
    }

    /// What to do next, how long it is, or why the two do not go together; and whether that is
    /// a refusal.
    fn note(&self) -> (String, bool) {
        let name = |at: usize| self.names[at].to_lowercase();
        match (self.from, self.to) {
            (Some(from), Some(to)) => match (self.refuse)(from, to) {
                Some(why) => (why, true),
                None if from == to => ("1 day".to_owned(), false),
                None => (format!("{} days", to.days() - from.days() + 1), false),
            },
            _ if self.next == End::Last => (format!("Now pick the {}.", name(1)), false),
            _ => (format!("Pick the {}.", name(0)), false),
        }
    }
}

impl Picker {
    fn aim_at(&mut self, end: End, cx: &mut Context<Self>) {
        if let Some(span) = self.span_mut() {
            span.next = end;
            let shown = if end == End::First {
                span.from
            } else {
                span.to
            };
            self.show_span(shown, cx);
        }
    }

    fn clear_end(&mut self, end: End, cx: &mut Context<Self>) {
        if let Some(span) = self.span_mut() {
            match end {
                End::First => span.from = None,
                End::Last => span.to = None,
            }
            span.next = end;
            self.show_span(None, cx);
            self.ask_again(cx);
        }
    }

    /// The two ends over the month, the one the next press gives in the accent.
    pub(super) fn ends(&self, p: &Palette, cx: &mut Context<Self>) -> Option<Div> {
        let span = self.span()?;
        let page = tokens::page(p.mode);
        let (note, bad) = span.note();
        let mut boxes = Vec::with_capacity(2);
        for (end, day) in [(End::First, span.from), (End::Last, span.to)] {
            let name = span.names[end as usize];
            let id = ["span-first", "span-last"][end as usize];
            let on = span.next == end;
            let text = day.map_or_else(|| "Not set".to_owned(), |day| date_text(day, today()));
            let clear = (span.open && day.is_some()).then(|| {
                let id = ["span-first-clear", "span-last-clear"][end as usize];
                let label = format!("Clear the {}", name.to_lowercase());
                ui::icon_button(id, label, Icon::X, p)
                    .debug_selector(move || id.to_owned())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.clear_end(end, cx);
                    }))
            });
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().text_size(px(11.)).text_color(page.mu).child(name))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if day.is_some() { page.tx } else { page.mu })
                        .child(text.clone()),
                );
            boxes.push(
                div()
                    .id(id)
                    .debug_selector(move || id.to_owned())
                    .role(Role::Button)
                    .aria_label(format!("{name}, {text}"))
                    .aria_toggled(Toggled::from(on))
                    .tab_index(0)
                    .flex_1()
                    .min_w_0()
                    .h(px(46.))
                    .pl(px(9.))
                    .pr(px(3.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.border })
                    .clickable()
                    .focus_visible(|end| end.border_color(tokens::FOCUS_RING))
                    .on_click(cx.listener(move |this, _, _, cx| this.aim_at(end, cx)))
                    .child(words)
                    .children(clear),
            );
        }
        let note = SharedString::from(note);
        Some(
            div()
                .pb(px(8.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().flex().gap(px(6.)).children(boxes))
                .child(
                    div()
                        .id("span-note")
                        .role(if bad { Role::Alert } else { Role::Status })
                        .aria_label(note.clone())
                        .text_size(px(12.))
                        .text_color(if bad { page.bad_fg } else { page.mu })
                        .child(note),
                ),
        )
    }
}

#[cfg(test)]
mod tests;
