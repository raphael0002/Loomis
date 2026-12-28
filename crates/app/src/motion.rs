//! Motion in the reference's rhythm (docs/milestones/UX-01.md): quick hover fades, entrances
//! that rise a few pixels, and the sidebar folding at .2 s. Durations and the easing come from
//! the reference; GPUI skips every animation when Windows asks for reduced motion.
use std::{cell::Cell, rc::Rc, time::Duration};

use crate::icons::Icon;

use crate::scale::px;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Bounds, DispatchPhase, Div, Easing, Element,
    ElementId, GlobalElementId, Hitbox, HitboxBehavior, IntoElement, LayoutId, MouseExitEvent,
    MouseMoveEvent, Pixels, Rgba, SpringAnimation, SpringConfig, TimedTransformation,
    Transformation, Window, div, prelude::*, radians, size, svg,
};

/// A screen or section arriving. Shorter than the design's .35 s, which made every change of page
/// feel slow.
pub(crate) const ENTER: Duration = Duration::from_millis(220);
/// How long a card of a page rises, in milliseconds, after its delay.
pub(crate) const RISE: u16 = 200;
/// Popovers, the palette and pickers.
pub(crate) const POPOVER: Duration = Duration::from_millis(150);
/// Chevrons turning and other small state changes: the reference's .15 s.
pub(crate) const QUICK: Duration = Duration::from_millis(150);
/// The details sheet sliding in (`.sheet{animation:slide .22s}`, `Main.dc.html:32`).
pub(crate) const SHEET: Duration = Duration::from_millis(220);
/// The sidebar folding to its rail, the reference's .2 s.
pub(crate) const SIDEBAR: Duration = Duration::from_millis(200);
/// One breath of the running timer's ring.
pub(crate) const PULSE: Duration = Duration::from_millis(1600);

/// A snappy hover spring: critically damped (no bounce), settled in about .15 s.
pub(crate) const HOVER_SPRING: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);

/// The sidebar timer card opening on hover: CSS `max-height .25s cubic-bezier(.2,.7,.2,1)` as a
/// critically damped spring that settles in about .25 s and turns around mid-way.
pub(crate) const EXPAND_SPRING: SpringConfig = SpringConfig::new(529.0, 46.0, 1.0);

/// Progress bars easing to a new share, the reference's width .2 s.
pub(crate) const METER_SPRING: SpringConfig = SpringConfig::new(600.0, 48.0, 1.0);

/// cubic-bezier(.2,.7,.2,1), the reference's easing: a quick start and a soft landing.
pub(crate) fn ease_standard(t: f32) -> f32 {
    cubic_bezier(0.2, 0.7, 0.2, 1.0, t)
}

/// `from` at t = 0, `to` at t = 1.
pub(crate) fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// Each channel of `from` toward `to`, alpha included.
pub(crate) fn lerp_color(from: Rgba, to: Rgba, t: f32) -> Rgba {
    Rgba {
        r: lerp(from.r, to.r, t),
        g: lerp(from.g, to.g, t),
        b: lerp(from.b, to.b, t),
        a: lerp(from.a, to.a, t),
    }
}

/// The y of the cubic Bézier with control points (x1, y1) and (x2, y2) at time `t`, solving
/// x(s) = t for the curve parameter s first, as CSS does.
pub(crate) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let curve = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    // x(s) rises from 0 to 1 for x1, x2 in 0..=1: bisection always converges.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let middle = f32::midpoint(low, high);
        if curve(x1, x2, middle) < t {
            low = middle;
        } else {
            high = middle;
        }
    }
    curve(y1, y2, f32::midpoint(low, high))
}

/// An element that eases in once, when it first appears under `id`.
pub(crate) fn enter<E: IntoElement + 'static>(
    id: impl Into<ElementId>,
    child: E,
    style: impl Fn(E, f32) -> E + 'static,
) -> gpui_kit::AnimationElement<E> {
    child.with_animation(id, Animation::new(ENTER).with_easing(ease_standard), style)
}

/// Fades in once, where nothing may move: a window that is no larger than what it shows.
pub(crate) fn fade(
    id: impl Into<ElementId>,
    child: impl IntoElement + 'static,
) -> gpui_kit::AnimationElement<gpui_kit::Div> {
    enter(id, div().child(child), Styled::opacity)
}

/// A screen arriving: fades in from 70 % while rising `rise` pixels.
pub(crate) fn fade_rise(
    id: impl Into<ElementId>,
    child: impl IntoElement + 'static,
    rise: f32,
) -> gpui_kit::AnimationElement<gpui_kit::Div> {
    div()
        .with_animation(
            id,
            Animation::new(ENTER).with_easing(ease_standard),
            move |el, t| el.opacity(t).relative().top(px(rise * (1.0 - t))),
        )
        .child(child)
}

/// The standard curve held at 0 for `delay_ms`, then run over `run_ms`: one animation of
/// `delay_ms + run_ms` that starts late, as CSS `animation-delay` with `backwards` fill does.
pub(crate) fn delayed(delay_ms: u16, run_ms: u16) -> impl Fn(f32) -> f32 + 'static {
    let total = f32::from(delay_ms) + f32::from(run_ms);
    let start = if total > 0.0 {
        f32::from(delay_ms) / total
    } else {
        0.0
    };
    move |t| ease_standard(((t - start) / (1.0 - start)).clamp(0.0, 1.0))
}

/// The Dashboard's `.in` (`Dashboard.dc.html:24-26`): a card fades in while rising 6 px over
/// `run_ms` (.4 s there, .3 s on newer pages), `delay_ms` after it appears.
pub(crate) fn rise_over(
    id: impl Into<ElementId>,
    child: impl IntoElement + 'static,
    delay_ms: u16,
    run_ms: u16,
) -> gpui_kit::AnimationElement<gpui_kit::Div> {
    div()
        .min_w_0()
        .with_animation(
            id,
            Animation::new(Duration::from_millis(
                u64::from(delay_ms) + u64::from(run_ms),
            ))
            .with_easing(delayed(delay_ms, run_ms)),
            |el, t| el.opacity(t).relative().top(px(6.0 * (1.0 - t))),
        )
        .child(child)
}

/// A popover arriving: fades in while dropping a few pixels into place.
pub(crate) fn pop_in(
    id: impl Into<ElementId>,
    child: impl IntoElement + 'static,
) -> gpui_kit::AnimationElement<gpui_kit::Div> {
    div()
        .with_animation(
            id,
            Animation::new(POPOVER).with_easing(ease_standard),
            |el, t| el.opacity(t).relative().top(px(-6.0 * (1.0 - t))),
        )
        .child(child)
}

/// A dialog's panel, which rises a little while [`overlay_in`] fades its scrim in.
pub(crate) fn panel_in(
    child: impl IntoElement + 'static,
) -> gpui_kit::AnimationElement<gpui_kit::Div> {
    enter("panel-in", div().max_w_full().child(child), |panel, t| {
        panel.relative().top(px(14.0 * (1.0 - t)))
    })
}

/// A dialog with its scrim arriving: the whole window fades in, so nothing shifts under it.
pub(crate) fn overlay_in(
    id: impl Into<ElementId>,
    child: impl IntoElement + 'static,
) -> gpui_kit::AnimationElement<gpui_kit::Div> {
    div()
        .absolute()
        .inset_0()
        .with_animation(
            id,
            Animation::new(POPOVER).with_easing(ease_standard),
            Div::opacity,
        )
        .child(child)
}

/// The details sheet arriving from 24 px right of its place, fading in
/// (`@keyframes slide`, `Main.dc.html:31`).
pub(crate) fn sheet_in(
    id: impl Into<ElementId>,
    child: impl IntoElement + 'static,
) -> gpui_kit::AnimationElement<gpui_kit::Div> {
    div()
        .h_full()
        .with_animation(
            id,
            Animation::new(SHEET).with_easing(ease_standard),
            |el, t| el.opacity(t).relative().left(px(24.0 * (1.0 - t))),
        )
        .child(child)
}

/// `child`, with a hover fill (or any style) that eases in under the pointer and out again.
/// `style` gets the element and a 0..1 hover value.
pub(crate) fn hover<E: IntoElement + 'static>(
    id: impl Into<ElementId>,
    child: E,
    style: impl FnMut(E, f32) -> E + 'static,
) -> Hover<E> {
    Hover {
        id: id.into(),
        config: HOVER_SPRING,
        child: Some(child),
        style: Some(Box::new(style)),
    }
}

/// A group's chevron: down while open, turned left while folded (`transition: transform .15s`).
pub(crate) fn fold(
    id: impl Into<ElementId>,
    open: bool,
    side: f32,
    color: Rgba,
) -> impl IntoElement {
    let turned = SpringAnimation::new(HOVER_SPRING)
        .to(if open { 0.0 } else { 1.0 })
        .with_epsilon(0.01);
    svg()
        .path(Icon::Fold.path())
        .size(px(side))
        .text_color(color)
        .with_spring(id, turned, |chevron, t| {
            let turn = radians(-std::f32::consts::FRAC_PI_2 * t);
            chevron.with_transformation(Transformation::rotate(turn))
        })
}

/// `child` with its background easing from `from` to `to` while hovered.
pub(crate) fn hover_bg<E: IntoElement + gpui_kit::Styled + 'static>(
    id: impl Into<ElementId>,
    child: E,
    from: Rgba,
    to: Rgba,
) -> Hover<E> {
    hover(id, child, move |el, t| el.bg(lerp_color(from, to, t)))
}

/// An element whose surroundings ease a 0..1 hover value, tracked from the pointer over its
/// bounds and stepped by a spring, so leaving mid-fade turns around smoothly.
pub(crate) struct Hover<E> {
    id: ElementId,
    config: SpringConfig,
    child: Option<E>,
    style: Option<Box<dyn FnMut(E, f32) -> E>>,
}

impl<E> Hover<E> {
    /// Steps the hover value with `config` instead of the quick hover spring.
    pub(crate) fn spring(mut self, config: SpringConfig) -> Self {
        self.config = config;
        self
    }
}

impl<E: IntoElement + 'static> Element for Hover<E> {
    type RequestLayoutState = (AnyElement, Rc<Cell<bool>>);
    type PrepaintState = (Rc<Cell<bool>>, Hitbox);

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let (Some(first), Some(style), Some(global_id)) =
            (self.child.take(), self.style.take(), id)
        else {
            // Laid out twice, or without an id: nothing left to animate, so draw nothing.
            let mut empty = div().into_any_element();
            let layout = empty.request_layout(window, cx);
            return (layout, (empty, Rc::default()));
        };
        let spring = (self.id.clone(), "hover");
        let config = self.config;
        window.with_element_state(global_id, |state: Option<Rc<Cell<bool>>>, window| {
            let hovered = state.unwrap_or_default();
            let target = if hovered.get() { 1.0 } else { 0.0 };
            let animation = SpringAnimation::new(config)
                .to(target)
                .from(0.0)
                .with_epsilon(0.01);
            let mut element = first
                .with_spring(spring, animation, style)
                .into_any_element();
            let layout = element.request_layout(window, cx);
            ((layout, (element, hovered.clone())), hovered)
        })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Its own hitbox, so a popover or dialog over the element keeps the hover out. Inserted
        // before the child: inserted after, it hid a Windows caption button from the system's hit
        // test, and Maximize stopped working (found with a real mouse; tests run no OS frame).
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        element.0.prepaint(window, cx);
        (element.1.clone(), hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        element.0.paint(window, cx);
        let view = window.current_view();
        let (hovered, hitbox) = state.clone();
        let moved = hovered.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let over = hitbox.is_hovered(window);
            if moved.get() != over {
                moved.set(over);
                cx.notify(view);
            }
        });
        let left = hovered;
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && left.get() {
                left.set(false);
                cx.notify(view);
            }
        });
    }
}

/// The running timer's dot: a soft ring breathing around it. Laid out at the dot's size, as the
/// design's `box-shadow: 0 0 0 3px` ring takes no room.
pub(crate) fn pulse(dot: f32, color: Rgba, halo: Rgba) -> Div {
    div()
        .flex_none()
        .relative()
        .size(px(dot + 6.))
        .m(px(-3.))
        .flex()
        .items_center()
        .justify_center()
        // An SVG on a timed transformation: the window moves the painted ring in its scene, so
        // the view is not rendered again while the timer runs.
        .child(
            svg()
                .path(Icon::Dot.path())
                .absolute()
                .top_0()
                .left_0()
                .size(px(dot + 6.))
                .text_color(halo)
                .with_timed_transformation(
                    TimedTransformation::new(PULSE)
                        .from(Transformation::scale(size(0.6, 0.6)))
                        .to(Transformation::scale(size(1., 1.)).with_alpha(0.35))
                        .with_easing(Easing::EaseInOut)
                        .alternate()
                        .with_max_fps(30.),
                ),
        )
        .child(div().size(px(dot)).rounded_full().bg(color))
}

/// `face`, `size` px wide, in the middle of two soft rings that go out from it, one after the
/// other; `still` keeps one of them around it. It takes the room of the face alone.
pub(crate) fn ripples(face: impl IntoElement, size: f32, ink: Rgba, still: bool) -> Div {
    let wave = |grown: f32, seen: f32, to: f32| {
        let ring = svg()
            .path(Icon::Dot.path())
            .absolute()
            .top_0()
            .left_0()
            .size(px(size))
            .text_color(ink);
        if still {
            return ring
                .with_transformation(Transformation::scale(gpui_kit::size(1.16, 1.16)))
                .opacity(0.25)
                .into_any_element();
        }
        ring.with_timed_transformation(
            TimedTransformation::new(PULSE)
                .from(Transformation::scale(gpui_kit::size(grown, grown)).with_alpha(seen))
                .to(Transformation::scale(gpui_kit::size(to, to)).with_alpha(0.))
                .with_easing(Easing::EaseInOut)
                .with_max_fps(30.),
        )
        .into_any_element()
    };
    div()
        .flex_none()
        .relative()
        .size(px(size))
        .child(wave(1., 0.4, 1.42))
        .when(!still, |rings| rings.child(wave(1., 0.3, 1.22)))
        .child(div().absolute().top_0().left_0().child(face))
}

#[cfg(test)]
mod tests;
