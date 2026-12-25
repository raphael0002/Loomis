//! The film beside the sign-in form: one task from an idea to paid work, across the design's wall
//! of windows (docs/LOGIN-FILM.md). Drawn live from its timeline, so it is sharp at every size
//! and follows the theme; it holds still while the window is not in front, while someone types,
//! and always when Windows asks for less motion.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    Bounds, Context, IntoElement, PathBuilder, Pixels, Rgba, SharedString, Window, canvas, point,
    prelude::*, px,
};

use crate::{scale, ui::tokens::PageColors};

mod letters;
mod score;
mod stage;
mod wall;

/// A hundred and twenty frames a second at most: every one of the monitor's up to there, every
/// second one of a faster one's. A little under the 8.3 ms, so that a frame a moment early counts.
const FRAME: Duration = Duration::from_micros(7_500);
/// A frame that came late moves the film on by no more than this.
const LATE: f32 = 0.05;
/// How long it takes to stop for someone typing, and to go on after them.
const SETTLE: f32 = 0.6;

/// What the film should be doing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Play {
    /// The poster: less motion wished for, or no room.
    Still,
    /// Held where it is: the window is not in front.
    Held,
    /// Slowing to a stop, or stopped.
    Rest,
    Run,
}

#[derive(Default)]
pub(super) struct Reel {
    at: f32,
    speed: f32,
    drawn: Option<Instant>,
    /// A frame is on its way: other draws of the page (a key, the pointer) ask for no second one.
    waiting: Rc<Cell<bool>>,
}

impl Reel {
    /// Moves on to `now` and returns the second to draw, and whether another frame should follow.
    fn turn(&mut self, now: Instant, play: Play) -> (f32, bool) {
        let since = self
            .drawn
            .map_or(0., |drawn| (now - drawn).as_secs_f32().min(LATE));
        let goal = match play {
            Play::Still => {
                *self = Self {
                    waiting: self.waiting.clone(),
                    ..Self::default()
                };
                return (score::POSTER, false);
            }
            Play::Held => {
                self.drawn = None;
                return (self.at, false);
            }
            Play::Rest => 0.,
            Play::Run => 1.,
        };
        let most = since / SETTLE;
        self.speed += (goal - self.speed).clamp(-most, most);
        self.at = (self.at + since * self.speed) % score::LENGTH;
        let more = play == Play::Run || self.speed > 0.;
        self.drawn = more.then_some(now);
        (self.at, more)
    }

    /// The second to draw in this frame; asks for the next one while the film runs.
    pub(super) fn frame<T: 'static>(
        &mut self,
        play: Play,
        window: &Window,
        cx: &Context<T>,
    ) -> f32 {
        let now = cx.background_executor().now();
        let (at, more) = self.turn(now, play);
        if more && !self.waiting.replace(true) {
            next(now, self.waiting.clone(), cx.entity_id(), window);
        }
        at
    }
}

fn next(drawn: Instant, waiting: Rc<Cell<bool>>, view: gpui_kit::EntityId, window: &Window) {
    window.on_next_frame(move |window, cx| {
        if cx.background_executor().now() - drawn >= FRAME {
            waiting.set(false);
            cx.notify(view);
        } else {
            next(drawn, waiting, view, window);
        }
    });
}

/// `mask-image: radial-gradient(120% 90% at 60% 40%, #000 55%, transparent 100%)`
/// (`SignIn.dc.html:28`), as the panel's own colour over the wall.
const EDGES: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate(60 40) scale(120 90)"><stop offset=".55" stop-opacity="0"/><stop offset="1"/></radialGradient><rect width="100" height="100" fill="url(#g)"/></svg>"#;

/// The wall at second `t`, filling its parent, whose colour is `ground`.
pub(super) fn wall(t: f32, page: &PageColors, ground: Rgba) -> impl IntoElement + use<> {
    let page = *page;
    canvas(
        |_, _, _| (),
        move |panel, (), window, cx| {
            let lens = stage::Lens::new(score::camera(t), panel, scale::get());
            let mask = gpui_kit::ContentMask { bounds: panel };
            window.with_content_mask(Some(mask), |window| {
                let mut stage = stage::Stage::new(lens, panel, window, cx);
                wall::draw(&mut stage, &page, t);
                stage.cover(&SharedString::from("film/edges"), EDGES, 100., ground);
            });
        },
    )
    .absolute()
    .inset_0()
}

/// The page's colour outside the panel's round corners: a picture is only ever cut square.
pub(super) fn corners(radius: f32, around: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |panel, (), window, _| cut(panel, scale::px(radius), around, window),
    )
    .absolute()
    .inset_0()
}

fn cut(panel: Bounds<Pixels>, radius: Pixels, around: Rgba, window: &mut Window) {
    let (left, top) = (panel.left(), panel.top());
    let (right, bottom) = (panel.right(), panel.bottom());
    // Past the panel's edge, whose thickness is not always a whole pixel; the panel cuts it off.
    let past = px(3.);
    let mut path = PathBuilder::fill();
    for (x, y, right, down) in [
        (left, top, 1., 1.),
        (right, top, -1., 1.),
        (right, bottom, -1., -1.),
        (left, bottom, 1., -1.),
    ] {
        let at = |across: Pixels, along: Pixels| point(x + across * right, y + along * down);
        path.move_to(at(-past, -past));
        path.line_to(at(radius, -past));
        path.line_to(at(radius, px(0.)));
        path.cubic_bezier_to(
            at(px(0.), radius),
            at(radius * 0.4477, px(0.)),
            at(px(0.), radius * 0.4477),
        );
        path.line_to(at(-past, radius));
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, around);
    }
}

#[cfg(test)]
mod tests;
