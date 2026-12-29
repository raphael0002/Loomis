//! A slider with its value beside it, which is also the way back to the usual one.
use crate::ui::Clickable as _;
use gpui_kit::{
    App, Context, Div, Entity, Role, SharedString, Subscription,
    component::slider::{Slider, SliderEvent, SliderState},
    div,
    prelude::*,
};

use super::tokens::PageColors;
use crate::scale::px;

pub(crate) struct Level {
    state: Entity<SliderState>,
    /// What it stands at until somebody moves it.
    usual: u16,
    _moved: Subscription,
}

impl Level {
    /// From 0 to `most` in steps of `step`; `set` is told every value it is moved to.
    pub(crate) fn new<T: 'static>(
        (now, most, step): (u16, u16, u16),
        usual: u16,
        set: impl Fn(&mut T, u16, &mut Context<T>) + 'static,
        cx: &mut Context<T>,
    ) -> Self {
        let state = cx.new(|_| {
            SliderState::new()
                .max(most.into())
                .step(step.into())
                .default_value(f32::from(now))
        });
        let moved = cx.subscribe(&state, move |this, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(value) = event {
                set(this, whole(value.end()), cx);
                cx.notify();
            }
        });
        Self {
            state,
            usual,
            _moved: moved,
        }
    }

    pub(crate) fn draw(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        unit: &'static str,
        page: &PageColors,
        cx: &App,
    ) -> Div {
        let label = label.into();
        let now = whole(self.state.read(cx).value().end());
        let (state, usual) = (self.state.clone(), self.usual);
        let shown = format!("{now}\u{a0}{unit}");
        let back = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(format!("{label}, {shown}. Back to {usual} {unit}"))
            .tab_index(0)
            .flex_none()
            .w(px(62.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(12.5))
            .text_color(page.tx2)
            .flex()
            .justify_end()
            .clickable()
            .hover(|back| back.text_color(page.tx))
            .on_click(move |_, window, cx| {
                state.update(cx, |state, cx| {
                    state.set_value(f32::from(usual), window, cx);
                    cx.emit(SliderEvent::Change(f32::from(usual).into()));
                });
            })
            .child(shown);
        let slider = Slider::new(&self.state)
            .accessibility_label(label)
            .bg(page.acc_fill)
            .text_color(gpui_kit::white());
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w(px(230.))
            .child(div().flex_1().min_w_0().child(slider))
            .child(back)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "kept between nothing and the largest"
)]
fn whole(value: f32) -> u16 {
    value.round().clamp(0., f32::from(u16::MAX)) as u16
}
