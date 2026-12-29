//! Segmented tabs: a `seg` track holding tabs, the chosen one raised on `segOn` with `segSh`
//! (`Main.dc.html:84-86`, the `SEG` helper at `Backlog.dc.html:117`). The others are muted and
//! turn `tx` under the pointer. The raised background slides to the next tab chosen.
use std::{cell::Cell, rc::Rc, time::Instant};

use crate::scale::px;
use crate::ui::Clickable as _;
use gpui_kit::{
    Bounds, BoxShadow, Div, FocusHandle, FontWeight, Global, Pixels, Role, SharedString, Stateful,
    canvas, div, fill, point, prelude::*, transparent_black,
};

use crate::{
    motion,
    theme::Mode,
    ui::tokens::{self, FOCUS_RING},
};

/// Large is the page toolbar's (30 px tabs, 11 px track); small sits in panels and the sheet
/// (28 px tabs, 10 px track; `Main.dc.html:273-274`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Size {
    Large,
    Small,
}

/// The track: `padding: 3px; gap: 2px; background: seg; border: 1px solid b1`.
pub(crate) fn track(
    id: &'static str,
    label: &'static str,
    size: Size,
    mode: Mode,
) -> Stateful<Div> {
    let t = tokens::page(mode);
    div()
        .id(id)
        .role(Role::TabList)
        .aria_label(label)
        .flex()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(match size {
            Size::Large => 11.,
            Size::Small => 10.,
        }))
        .bg(t.seg)
        .border_1()
        .border_color(t.b1)
        .child(thumb(size, mode))
}

/// Where the track being laid out keeps the bounds of its selected tab.
struct Chosen(Rc<Cell<Option<Bounds<Pixels>>>>);

impl Global for Chosen {}

/// The raised background on its way to the tab last chosen. Places are from the track's corner,
/// so a page that scrolls moves nothing.
#[derive(Clone, Copy)]
struct Slide {
    from: Bounds<Pixels>,
    to: Bounds<Pixels>,
    /// How wide the track was: one that grows or shrinks takes the background along at once.
    track: Pixels,
    began: Instant,
}

impl Slide {
    /// Where the background is `t` of the way.
    fn at(&self, t: f32) -> Bounds<Pixels> {
        let between = |from: Pixels, to: Pixels| from + (to - from) * t;
        let (from, to) = (self.from, self.to);
        Bounds::new(
            point(
                between(from.origin.x, to.origin.x),
                between(from.origin.y, to.origin.y),
            ),
            gpui_kit::size(
                between(from.size.width, to.size.width),
                between(from.size.height, to.size.height),
            ),
        )
    }

    fn part(&self, now: Instant) -> f32 {
        let run = now.saturating_duration_since(self.began).as_secs_f32();
        (run / motion::SIDEBAR.as_secs_f32()).min(1.)
    }
}

/// Whether both are the same place, but for the rounding of a page that scrolls.
fn near(one: Bounds<Pixels>, other: Bounds<Pixels>) -> bool {
    let close = |a: Pixels, b: Pixels| f32::from(a - b).abs() < 0.5;
    close(one.origin.x, other.origin.x)
        && close(one.origin.y, other.origin.y)
        && close(one.size.width, other.size.width)
        && close(one.size.height, other.size.height)
}

/// The selected tab's raised background. It lies under every tab, and slides to the next one.
fn thumb(size: Size, mode: Mode) -> impl IntoElement {
    let radius = px(match size {
        Size::Large => 8.,
        Size::Small => 7.,
    });
    canvas(
        // The first child of the track: its tabs, laid out after it, tell where they are.
        |_, _, cx| {
            let chosen = Rc::new(Cell::new(None));
            cx.set_global(Chosen(Rc::clone(&chosen)));
            chosen
        },
        move |track, chosen, window, cx| {
            let Some(tab) = chosen.get() else {
                return;
            };
            let to = Bounds::new(tab.origin - track.origin, tab.size);
            let (now, still) = (cx.background_executor().now(), cx.reduce_motion());
            let slide = window.with_global_id("thumb".into(), |id, window| {
                window.with_element_state(id, |last: Option<Slide>, _| {
                    let rest = Slide {
                        from: to,
                        to,
                        track: track.size.width,
                        began: now,
                    };
                    let slide = match last {
                        Some(last) if last.track != track.size.width || still => rest,
                        Some(last) if near(last.to, to) => last,
                        Some(last) => Slide {
                            from: last.at(motion::ease_standard(last.part(now))),
                            ..rest
                        },
                        None => rest,
                    };
                    (slide, slide)
                })
            });
            let part = slide.part(now);
            let moving = part < 1. && slide.from != slide.to;
            let mut at = if moving {
                slide.at(motion::ease_standard(part))
            } else {
                to
            };
            at.origin += track.origin;
            window.paint_drop_shadows(at, radius.into(), &raised(mode));
            window.paint_quad(fill(at, tokens::page(mode).seg_on).corner_radii(radius));
            if moving {
                window.request_animation_frame();
            }
        },
    )
    .absolute()
    .inset_0()
}

/// One tab. The caller adds its text, any count, a `min_w` where the design sets one, and the
/// click.
pub(crate) fn tab(
    id: SharedString,
    label: impl Into<SharedString>,
    selected: bool,
    focus: &FocusHandle,
    size: Size,
    mode: Mode,
) -> Stateful<Div> {
    let t = tokens::page(mode);
    let selector = id.to_string();
    let (height, pad, radius, text) = match size {
        Size::Large => (30., 14., 8., 13.),
        Size::Small => (28., 12., 7., 12.5),
    };
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(selected)
        .track_focus(focus)
        .h(px(height))
        .px(px(pad))
        .rounded(px(radius))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .text_size(px(text))
        .font_weight(FontWeight::MEDIUM)
        .clickable()
        .text_color(if selected { t.tx } else { t.mu })
        // The chosen one too: it would otherwise still count as pointed at when another is chosen.
        .hover(move |tab| tab.text_color(t.tx))
        .children(selected.then(|| {
            // Over the tab's border too.
            canvas(
                |bounds, _, cx| {
                    if let Some(chosen) = cx.try_global::<Chosen>() {
                        chosen.0.set(Some(bounds));
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset(-gpui_kit::px(1.))
        }))
        .focus_visible(|style| style.border_color(FOCUS_RING))
}

/// `segSh`: `0 1px 2px rgba(16,16,20,.08), 0 0 0 1px #E7E7EA` in light, `0 0 0 1px #34343C` in
/// dark. The ring, not the fill, is what sets the raised tab apart from its track.
pub(crate) fn raised(mode: Mode) -> Vec<BoxShadow> {
    let t = tokens::page(mode);
    let ring = BoxShadow::new(px(0.), px(0.), t.seg_ring.into()).spread_radius(px(1.));
    match mode {
        Mode::Light => vec![
            BoxShadow::new(px(0.), px(1.), t.seg_drop.into()).blur_radius(px(2.)),
            ring,
        ],
        Mode::Dark => vec![ring],
    }
}

#[cfg(test)]
mod tests;
