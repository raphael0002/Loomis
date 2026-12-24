//! A small line beside a figure: where it came from, without an axis (`spk`,
//! `Dashboard.dc.html:295`). Only a picture; the figure beside it says the value.
use std::{rc::Rc, time::Duration};

use gpui_kit::{
    Animation, AnimationExt, AnyElement, Bounds, Div, PathBuilder, Pixels, Rgba, SharedString,
    Window, canvas, div, linear_color_stop, linear_gradient, prelude::*,
};

use super::{across, pen, reveal, step, trace};
use crate::{motion, ui};

/// Each value's height in a `tall` px box, 3 px clear of its edges, over a floor a little under
/// the least of them.
fn heights(values: &[i64], tall: f32) -> Vec<f32> {
    let least = values.iter().min().copied().unwrap_or(0);
    let most = values.iter().max().copied().unwrap_or(0);
    let floor = least - least.abs() * 15 / 100;
    let room = (tall - 6.) / tall;
    values
        .iter()
        .map(|value| 3. / tall + ui::share(value - floor, (most - floor).max(1)) * room)
        .collect()
}

/// The trend of `values`, oldest first, as wide and tall as the box it is put in, `tall` px.
/// Drawn in when it first appears or when `id` changes; nothing with fewer than two values.
pub(crate) fn trend(id: String, values: &[i64], tall: f32, ink: Rgba) -> Option<AnyElement> {
    if values.len() < 2 {
        return None;
    }
    let count = values.len();
    let points: Rc<[(f32, f32)]> = heights(values, tall)
        .into_iter()
        .enumerate()
        .map(|(at, y)| (across(at, count), y))
        .collect();
    let paint = Rc::new(move |t: f32, bounds: Bounds<Pixels>, window: &mut Window| {
        let ms = t * 900.;
        let fill = motion::cubic_bezier(0., 0., 0.58, 1., step(ms, 250., 600.));
        let at = |xy| ui::plot_at(bounds, xy);
        let mut area = PathBuilder::fill();
        trace(&mut area, &points, Some(0.), at);
        if let Ok(area) = area.build() {
            let ink = ink.opacity(0.22 * fill);
            let fade = linear_gradient(
                180.,
                linear_color_stop(ink, 0.),
                linear_color_stop(ink.opacity(0.), 1.),
            );
            window.paint_path(area, fade);
        }
        window.with_content_mask(Some(reveal(bounds, 3., ms)), |window| {
            let mut line = pen(2.);
            trace(&mut line, &points, None, at);
            if let Ok(line) = line.build() {
                window.paint_path(line, ink);
            }
        });
    });
    Some(
        framed()
            .with_animation(
                SharedString::from(id),
                Animation::new(Duration::from_millis(900)),
                move |plot, t| {
                    let paint = paint.clone();
                    plot.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| paint(t, bounds, window),
                        )
                        .size_full(),
                    )
                },
            )
            .into_any_element(),
    )
}

fn framed() -> Div {
    div().size_full()
}
