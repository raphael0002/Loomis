use std::{cell::RefCell, rc::Rc, time::Duration};

use gpui::{TestAppContext, WindowHandle};
use gpui_kit::{
    Context, IntoElement, ParentElement, Render, Rgba, Window, div, point, prelude::*, px, size,
};

use super::{cubic_bezier, delayed, ease_standard, enter, hover, lerp, lerp_color, pulse};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn the_standard_easing_keeps_its_ends_and_leads_linear() {
    assert!(close(ease_standard(0.0), 0.0));
    assert!(close(ease_standard(1.0), 1.0));
    let mut previous = 0.0;
    for step in 1..=20_u8 {
        let t = f32::from(step) / 20.0;
        let value = ease_standard(t);
        assert!(value > previous, "rises at {t}: {value} after {previous}");
        assert!(value >= t, "ease-out never trails linear at {t}: {value}");
        previous = value;
    }
}

#[test]
fn a_bezier_through_the_diagonal_is_the_identity() {
    for step in 0..=10_u8 {
        let t = f32::from(step) / 10.0;
        assert!(close(
            cubic_bezier(1. / 3., 1. / 3., 2. / 3., 2. / 3., t),
            t
        ));
    }
}

#[test]
fn lerp_walks_from_one_end_to_the_other() {
    assert!(close(lerp(10., 20., 0.0), 10.));
    assert!(close(lerp(10., 20., 1.0), 20.));
    assert!(close(lerp(10., 20., 0.5), 15.));
    assert!(close(lerp(-4., 4., 0.25), -2.));
}

#[test]
fn a_colour_mix_keeps_its_ends_and_mixes_each_channel() {
    let from = Rgba {
        r: 0.0,
        g: 0.2,
        b: 0.4,
        a: 0.6,
    };
    let to = Rgba {
        r: 1.0,
        g: 0.8,
        b: 0.6,
        a: 1.0,
    };
    for (t, expected) in [
        (0.0, from),
        (1.0, to),
        (
            0.5,
            Rgba {
                r: 0.5,
                g: 0.5,
                b: 0.5,
                a: 0.8,
            },
        ),
    ] {
        let mixed = lerp_color(from, to, t);
        assert!(close(mixed.r, expected.r), "r at {t}");
        assert!(close(mixed.g, expected.g), "g at {t}");
        assert!(close(mixed.b, expected.b), "b at {t}");
        assert!(close(mixed.a, expected.a), "a at {t}");
    }
}

struct Probe {
    values: Rc<RefCell<Vec<f32>>>,
    enter: bool,
    covered: bool,
}

impl Render for Probe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let values = self.values.clone();
        let record = move |el: gpui_kit::Div, t: f32| {
            values.borrow_mut().push(t);
            el
        };
        let child = if self.enter {
            enter("enter", div(), record).into_any_element()
        } else {
            hover("probe", div().size(px(40.)), record).into_any_element()
        };
        div()
            .size_full()
            .relative()
            .child(child)
            .when(self.covered, |root| {
                root.child(div().absolute().top_0().left_0().size_full().occlude())
            })
    }
}

fn open(cx: &mut TestAppContext, enter: bool) -> (Rc<RefCell<Vec<f32>>>, WindowHandle<Probe>) {
    open_probe(cx, enter, false)
}

fn open_probe(
    cx: &mut TestAppContext,
    enter: bool,
    covered: bool,
) -> (Rc<RefCell<Vec<f32>>>, WindowHandle<Probe>) {
    let values = Rc::new(RefCell::new(Vec::new()));
    let window = cx.open_window(size(px(100.), px(100.)), {
        let values = values.clone();
        move |_, _| Probe {
            values,
            enter,
            covered,
        }
    });
    cx.run_until_parked();
    (values, window)
}

fn next_frame(window: &WindowHandle<Probe>, cx: &mut TestAppContext) -> usize {
    let count = window
        .update(cx, |_, window, cx| window.simulate_next_frame(cx))
        .unwrap();
    cx.run_until_parked();
    count
}

fn move_mouse(window: &WindowHandle<Probe>, cx: &mut TestAppContext, x: f32, y: f32) {
    window
        .update(cx, |_, window, cx| {
            window.simulate_mouse_move(point(px(x), px(y)), cx);
        })
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn hover_eases_in_under_the_pointer_and_out_mid_fade(cx: &mut TestAppContext) {
    let (values, window) = open(cx, false);
    assert!(close(values.borrow()[0], 0.0));

    move_mouse(&window, cx, 10., 10.);
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(60));
    assert_eq!(next_frame(&window, cx), 1);
    let rising = *values.borrow().last().unwrap();
    assert!(rising > 0.0 && rising < 1.0, "rising: {rising}");

    move_mouse(&window, cx, 90., 90.);
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(60));
    next_frame(&window, cx);
    let falling = *values.borrow().last().unwrap();
    assert!(falling < rising, "falling {falling} after rising {rising}");

    cx.executor().advance_clock(Duration::from_secs(1));
    while next_frame(&window, cx) > 0 {}
    assert!(close(*values.borrow().last().unwrap(), 0.0));
}

#[gpui::test]
fn hover_rests_at_one_while_the_pointer_stays(cx: &mut TestAppContext) {
    let (values, window) = open(cx, false);
    move_mouse(&window, cx, 10., 10.);
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    while next_frame(&window, cx) > 0 {}
    assert!(close(*values.borrow().last().unwrap(), 1.0));
}

#[gpui::test]
fn hover_jumps_when_motion_is_reduced(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (values, window) = open(cx, false);
    move_mouse(&window, cx, 10., 10.);
    cx.run_until_parked();
    assert!(close(*values.borrow().last().unwrap(), 1.0));
    assert_eq!(next_frame(&window, cx), 0);
}

#[gpui::test]
fn hover_stays_out_under_a_layer_that_covers_it(cx: &mut TestAppContext) {
    let (values, window) = open_probe(cx, false, true);
    move_mouse(&window, cx, 10., 10.);
    cx.executor().advance_clock(Duration::from_secs(1));
    while next_frame(&window, cx) > 0 {}
    assert!(close(*values.borrow().last().unwrap(), 0.0));
}

#[gpui::test]
fn a_one_shot_entrance_ends_at_one(cx: &mut TestAppContext) {
    let (values, window) = open(cx, true);
    assert!(close(values.borrow()[0], 0.0));
    cx.executor().advance_clock(Duration::from_millis(500));
    next_frame(&window, cx);
    assert!(close(*values.borrow().last().unwrap(), 1.0));
    assert_eq!(next_frame(&window, cx), 0);
}

struct PulseProbe {
    renders: Rc<RefCell<usize>>,
}

impl Render for PulseProbe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        *self.renders.borrow_mut() += 1;
        let (dot, halo) = (Rgba::default(), Rgba::default());
        div().size_full().child(pulse(8., dot, halo))
    }
}

#[gpui::test]
fn the_pulse_never_renders_its_view_again(cx: &mut TestAppContext) {
    let renders = Rc::new(RefCell::new(0));
    let window = cx.open_window(size(px(100.), px(100.)), {
        let renders = renders.clone();
        move |_, _| PulseProbe { renders }
    });
    cx.run_until_parked();
    let drawn = *renders.borrow();
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        window
            .update(cx, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(*renders.borrow(), drawn);
}

#[test]
fn a_delayed_easing_waits_then_runs_the_standard_curve() {
    // `.in` with a 100 ms delay: 500 ms in all, nothing for the first fifth.
    let eased = delayed(100, 400);
    assert!(close(eased(0.0), 0.0));
    assert!(close(eased(0.2), 0.0), "still waiting at 100 ms");
    assert!(
        close(eased(0.6), ease_standard(0.5)),
        "half way through the run"
    );
    assert!(close(eased(1.0), 1.0));
    let instant = delayed(0, 400);
    assert!(
        close(instant(0.3), ease_standard(0.3)),
        "no delay is the plain curve"
    );
}
