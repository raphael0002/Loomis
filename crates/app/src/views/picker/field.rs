//! A day in a form: the date in words, a month under it to pick another, and typing still works.
use domain::{Day, parse_day};
use gpui_kit::{
    App, BoxShadow, Entity, EventEmitter, FocusHandle, Focusable, Role, SharedString, Subscription,
    Window, actions, anchored,
    component::input::{Input, InputEvent, InputState},
    deferred, div,
    prelude::*,
};

use super::month::{self, Allowed, Month, Took};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{
        Dismiss,
        people::kit,
        planning::{field_date, today},
    },
};

actions!(day_field, [OpenMonth]);

/// Where Down opens the month: bound as `DayField > Input`.
const CONTEXT: &str = "DayField";

pub(in crate::views) enum DayEvent {
    /// Another day was picked.
    Picked,
    /// Enter after typing a day.
    Enter,
}

pub(in crate::views) struct DayField {
    id: &'static str,
    label: &'static str,
    input: Entity<InputState>,
    allowed: Allowed,
    month: Option<(Entity<Month>, Subscription)>,
    /// What is in the field was typed, and not put in words yet.
    typed: bool,
    /// The text as it last was: Enter says that it changed, too.
    text: SharedString,
    /// It may be empty.
    clearable: bool,
    /// The field's text is refused.
    wrong: bool,
    all: FocusHandle,
    _events: [Subscription; 2],
}

impl EventEmitter<DayEvent> for DayField {}

impl Focusable for DayField {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl DayField {
    /// The field named `label` around `input`; `id` is its test selector.
    pub(in crate::views) fn new(
        (id, label): (&'static str, &'static str),
        input: Entity<InputState>,
        allowed: Allowed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let typing = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => this.follow(cx),
            InputEvent::PressEnter { .. } if this.typed => {
                this.settle(window, cx);
                cx.emit(DayEvent::Enter);
            }
            InputEvent::PressEnter { .. } => this.open(true, window, cx),
            InputEvent::Blur => this.settle(window, cx),
            InputEvent::Focus => cx.notify(),
        });
        let all = cx.focus_handle();
        let text = input.read(cx).value();
        let left = cx.on_focus_out(&all, window, |this, _, _, cx| {
            this.month = None;
            cx.notify();
        });
        Self {
            id,
            label,
            input,
            allowed,
            month: None,
            typed: false,
            text,
            clearable: false,
            wrong: false,
            all,
            _events: [typing, left],
        }
    }

    /// The date may be left out: an x empties the field.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "for a form whose date may be empty")
    )]
    pub(in crate::views) fn clearable(mut self) -> Self {
        self.clearable = true;
        self
    }

    pub(in crate::views) fn is_open(&self) -> bool {
        self.month.is_some()
    }

    pub(in crate::views) fn mark_wrong(&mut self, wrong: bool, cx: &mut Context<Self>) {
        self.wrong = wrong;
        cx.notify();
    }

    fn day(&self, cx: &App) -> Option<Day> {
        parse_day(&self.input.read(cx).value(), today()).ok()
    }

    /// The month follows what is typed.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        if self.text == text {
            return;
        }
        self.text = text;
        self.typed = true;
        self.wrong = false;
        if let Some((month, day)) = self.month.as_ref().zip(self.day(cx)) {
            month.0.update(cx, |month, cx| {
                month.mark(Some(day), Some(day), cx);
                month.turn_to(day, cx);
            });
        }
        cx.notify();
    }

    /// Puts a typed day in words; other text stays, to be put right.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.typed)
            && let Some(day) = self.day(cx)
        {
            self.put(field_date(day), window, cx);
        }
        cx.notify();
    }

    fn put(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.text = text.into();
        let text = self.text.clone();
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    /// Another day, or none, from the mouse or the month: the keyboard is in the field again.
    fn pick(&mut self, day: Option<Day>, window: &mut Window, cx: &mut Context<Self>) {
        self.typed = false;
        self.wrong = false;
        self.put(day.map_or_else(String::new, field_date), window, cx);
        self.close(window, cx);
        cx.emit(DayEvent::Picked);
    }

    /// Shows the month, with the keyboard on its days when `walk`.
    fn open(&mut self, walk: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.month.is_none() {
            let (day, allowed) = (self.day(cx), self.allowed.clone());
            let month = cx.new(|cx| Month::new(day, allowed, cx));
            let took = cx.subscribe_in(&month, window, |this, _, took: &Took, window, cx| {
                this.pick(Some(took.0), window, cx);
            });
            self.month = Some((month, took));
        }
        if walk && let Some((month, _)) = &self.month {
            month.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Hides the month; the keyboard is in the field again.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.month = None;
        self.input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn popup(&self, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        let (month, _) = self.month.as_ref()?;
        let page = tokens::page(theme::palette(cx).mode);
        let panel = div()
            .id("day-field-month")
            .role(Role::Group)
            .aria_label(SharedString::from(self.label))
            .occlude()
            .w(px(month::WIDTH + 26.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(page.menu)
            .border_1()
            .border_color(page.b2)
            .shadow(vec![
                BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
            ])
            // What is pressed beside it still gets the press, so the x and Cancel need only one.
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(month.clone());
        let under = anchored()
            .snap_to_window_with_margin(px(8.))
            .child(motion::pop_in("day-field-in", panel));
        Some(
            div()
                .absolute()
                .left_0()
                .bottom(px(-4.))
                // Over the dialog its form is in.
                .child(deferred(under).with_priority(3)),
        )
    }
}

impl Render for DayField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = tokens::page(theme::palette(cx).mode);
        let id = self.id;
        let edge = if self.wrong {
            page.bad_fg
        } else if self.input.focus_handle(cx).is_focused(window) || self.is_open() {
            tokens::FOCUS_RING
        } else {
            page.b2
        };
        let clear = (self.clearable && !self.input.read(cx).value().is_empty()).then(|| {
            ui::icon_button_sized("day-clear", "Clear date", Icon::X, 13., &theme::palette(cx))
                .debug_selector(move || format!("{id}-clear"))
                .size(px(28.))
                .tab_stop(false)
                .on_click(cx.listener(|this, _, window, cx| {
                    // The field under it would open the month.
                    cx.stop_propagation();
                    this.pick(None, window, cx);
                }))
        });
        let input = Input::new(&self.input)
            .aria_label(self.label)
            .appearance(false)
            .px_0()
            .py_0()
            .text_size(px(13.5));
        let shown = kit::field_box(&page)
            .id(id)
            .debug_selector(move || id.to_owned())
            .border_color(edge)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.input.update(cx, |input, cx| input.focus(window, cx));
                this.open(false, window, cx);
            }))
            .child(div().flex_1().min_w_0().child(input))
            .children(clear)
            .child(ui::icon(Icon::Calendar, 15., page.mu));
        div()
            .relative()
            .key_context(CONTEXT)
            .track_focus(&self.all)
            .on_action(cx.listener(|this, _: &OpenMonth, window, cx| this.open(true, window, cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.is_open() {
                    this.close(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .child(shown)
            .children(self.popup(cx))
    }
}

#[cfg(test)]
mod tests;
