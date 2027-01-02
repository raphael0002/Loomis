use super::*;

#[test]
fn big_monitors_scale_up_and_laptops_stay_at_one() {
    assert_eq!(auto(1920., 1080.), 1.);
    assert_eq!(auto(1536., 864.), 1., "a laptop at 125 %");
    let qhd = auto(2560., 1440.);
    assert!((qhd - 1.183).abs() < 0.01, "27-inch at 100 %: {qhd}");
    assert_eq!(auto(3840., 2160.), 1.35, "capped");
    assert_eq!(auto(3440., 1440.), qhd, "an ultrawide scales by its height");
}

#[test]
fn zoom_walks_its_steps_and_stops_at_the_ends() {
    assert_eq!(zoomed(1., 1), 1.1);
    assert_eq!(zoomed(1., -1), 0.9);
    assert_eq!(zoomed(1.6, 1), 1.6);
    assert_eq!(zoomed(0.8, -1), 0.8);
    assert_eq!(zoomed(1.33, 1), 1.1, "an unknown zoom starts from 1");
}

#[test]
fn the_kits_sizes_follow_the_scale_past_the_first_draw() {
    use gpui::AppContext as _;
    let mut app = crate::tests::app();
    let window = app.add_window(|window, cx| {
        let view = cx.new(|_| gpui::EmptyView);
        gpui_kit::base::Root::new(view, window, cx)
    });
    app.update(|cx| tell_kit(1.5, cx));
    window.update(&mut app, |_, _, cx| cx.notify()).unwrap();
    app.run_until_parked();
    let rem = window
        .update(&mut app, |_, window, _| window.rem_size())
        .unwrap();
    assert_eq!(rem, gpui::px(24.));
}

#[test]
fn the_kits_inner_theme_gets_our_sizes_and_colours() {
    use gpui_kit::{base, component};
    let mut app = crate::tests::app();
    let window = app.add_window(|_, _| gpui::EmptyView);
    window
        .update(&mut app, |_, window, cx| {
            crate::theme::sync(window, cx);
            tell_kit(1.5, cx);
            let (outer, inner) = (component::Theme::global(cx), base::Theme::global(cx));
            assert_eq!(inner.tokens.typography.mono_md.size, gpui::px(19.5));
            assert_eq!(inner.tokens.radius.md, gpui::px(12.));
            assert_eq!(inner.tokens.colors.border, outer.border);
            let p = crate::theme::palette(cx);
            assert_eq!(inner.tokens.colors.border, p.border_strong.into());
        })
        .unwrap();
}
