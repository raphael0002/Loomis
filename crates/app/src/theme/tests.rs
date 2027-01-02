use domain::StatusCategory;
use gpui_kit::Rgba;

use super::{Mode, Palette, hex_const};
use crate::ui::tokens;

/// WCAG 2 contrast ratio, 1 to 21.
fn contrast(a: Rgba, b: Rgba) -> f32 {
    // Screens show 8-bit colour: judge the rounded value, not the f32.
    let luminance = |c: Rgba| {
        let [r, g, b] = bytes(c).map(|byte| f32::from(byte) / 255.0);
        let linear = |x: f32| {
            if x <= 0.040_45 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "channels are clamped to 0..=1, so the product is 0..=255"
)]
fn bytes(color: Rgba) -> [u8; 3] {
    [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as u8)
}

/// `top` drawn over `under`, as the screen shows a translucent fill.
fn opaque(top: Rgba, under: Rgba) -> Rgba {
    let mix = |a: f32, b: f32| a * top.a + b * (1.0 - top.a);
    Rgba {
        r: mix(top.r, under.r),
        g: mix(top.g, under.g),
        b: mix(top.b, under.b),
        a: 1.0,
    }
}

#[test]
fn contrast_is_the_wcag_ratio() {
    let white = hex_const(0xff_ff_ff);
    let black = hex_const(0x00_00_00);
    assert!((contrast(white, black) - 21.0).abs() < 0.01);
    assert!((contrast(black, white) - 21.0).abs() < 0.01);
    assert!((contrast(white, white) - 1.0).abs() < 0.001);
}

#[test]
fn the_sign_of_every_status_shows_on_what_it_stands_on() {
    for mode in [Mode::Dark, Mode::Light] {
        let (page, bar) = (tokens::page(mode), tokens::sidebar(mode));
        for presence in domain::Presence::ALL {
            for behind in [page.card, page.bg, page.menu, bar.bg, bar.hov] {
                let on = contrast(tokens::presence(presence, mode), behind);
                assert!(on >= 3., "{presence:?} in {mode:?}: {on}");
            }
        }
    }
}

#[test]
fn every_pair_meets_contrast() {
    for mode in [Mode::Dark, Mode::Light] {
        let p = Palette::new(mode);
        let bar = crate::ui::tokens::title_bar(p.mode);
        let side = crate::ui::tokens::sidebar(p.mode);
        let mut pairs = vec![
            ("text on canvas", p.text, p.canvas, 4.5),
            ("text on surface", p.text, p.surface, 4.5),
            ("text on raised", p.text, p.raised, 4.5),
            ("text-2 on canvas", p.text_muted, p.canvas, 4.5),
            ("text-2 on surface", p.text_muted, p.surface, 4.5),
            ("text-2 on raised", p.text_muted, p.raised, 4.5),
            ("text-3 on canvas", p.text_faint, p.canvas, 3.0),
            ("text-3 on surface", p.text_faint, p.surface, 3.0),
            ("text-3 on raised", p.text_faint, p.raised, 3.0),
            ("accent text on canvas", p.accent_text, p.canvas, 4.5),
            ("accent text on surface", p.accent_text, p.surface, 4.5),
            ("accent text on raised", p.accent_text, p.raised, 4.5),
            ("on-accent on accent fill", p.on_accent, p.accent, 4.6),
            (
                "toast Undo on its hover tint",
                p.on_primary,
                opaque(
                    Rgba {
                        a: 0.12,
                        ..p.on_primary
                    },
                    p.primary,
                ),
                4.5,
            ),
            (
                "toast Undo on its pressed tint",
                p.on_primary,
                opaque(
                    Rgba {
                        a: 0.2,
                        ..p.on_primary
                    },
                    p.primary,
                ),
                4.5,
            ),
            ("danger on surface", p.danger, p.surface, 4.5),
            ("danger on canvas", p.danger, p.canvas, 4.5),
            ("text on title bar", p.text, p.bar, 4.5),
            ("muted on field", bar.mu, bar.field, 4.5),
            ("on-primary on primary", p.on_primary, p.primary, 4.5),
            (
                "warn on its pill",
                p.warn,
                opaque(p.warn_bg, p.surface),
                4.5,
            ),
            ("bad on its pill", p.bad, opaque(p.bad_bg, p.surface), 4.5),
            ("text on the open row", p.text, p.active, 4.5),
            ("muted on a hovered row", p.text_muted, p.hover, 4.5),
            ("text-2 on a hovered row", p.text_2, p.hover, 4.5),
            ("count on a hovered row", p.text_faint, p.hover, 3.0),
            ("text-2 on the grey badge", p.text_2, p.border_strong, 4.5),
            ("initials on an avatar", p.avatar_text, p.avatar, 4.5),
            ("stop glyph on its button", side.stop_fg, side.stop_bg, 3.0),
            (
                "selected segment label",
                crate::ui::tokens::page(p.mode).tx,
                crate::ui::tokens::page(p.mode).seg_on,
                4.5,
            ),
            ("text-2 on the timer card", p.text_2, p.card, 4.5),
            (
                "white on the unread badge",
                gpui::white().into(),
                crate::theme::UNREAD_FILL,
                4.5,
            ),
        ];
        for category in [
            StatusCategory::Backlog,
            StatusCategory::Todo,
            StatusCategory::InProgress,
            StatusCategory::Done,
            StatusCategory::Canceled,
        ] {
            pairs.push(("status icon on surface", p.status(category), p.surface, 3.0));
            pairs.push(("status icon on canvas", p.status(category), p.canvas, 3.0));
            pairs.push(("status icon on raised", p.status(category), p.raised, 3.0));
        }
        let failures: Vec<String> = pairs
            .into_iter()
            .filter_map(|(name, fg, bg, min)| {
                let ratio = contrast(fg, bg);
                (ratio < min).then(|| format!("{mode:?} {name}: {ratio:.2} < {min}"))
            })
            .collect();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}

#[test]
fn the_two_modes_differ() {
    assert_ne!(
        bytes(Palette::new(Mode::Dark).canvas),
        bytes(Palette::new(Mode::Light).canvas)
    );
}

#[test]
fn the_palette_follows_the_window_unless_forced() {
    let mut app = crate::tests::app();
    let window = app.add_empty_window();
    window.update(|window, cx| {
        super::follow(window, cx);
        let want = match window.appearance() {
            gpui_kit::WindowAppearance::Dark | gpui_kit::WindowAppearance::VibrantDark => {
                Mode::Dark
            }
            gpui_kit::WindowAppearance::Light | gpui_kit::WindowAppearance::VibrantLight => {
                Mode::Light
            }
        };
        assert_eq!(super::palette(cx).mode, want);
        let other = if want == Mode::Dark {
            Mode::Light
        } else {
            Mode::Dark
        };
        cx.set_global(super::Forced(other));
        super::sync(window, cx);
        assert_eq!(super::palette(cx).mode, other);
        assert_eq!(
            gpui_kit::component::Theme::global(cx).is_dark(),
            other == Mode::Dark,
            "text inputs follow too"
        );
    });
}

#[test]
fn every_weight_declares_the_font_family() {
    // A misspelt family silently falls back to Segoe UI, so read the names each file declares.
    for font in super::FONT_FILES {
        assert!(
            families(font)
                .iter()
                .any(|family| family == super::FONT || family == super::MONO),
            "neither {} nor {} in {:?}",
            super::FONT,
            super::MONO,
            families(font)
        );
    }
}

/// Family names (ids 1 and 16, Windows platform) in a TrueType `name` table.
fn families(font: &[u8]) -> Vec<String> {
    let be16 = |at: usize| usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
    let be32 = |at: usize| {
        usize::try_from(u32::from_be_bytes([
            font[at],
            font[at + 1],
            font[at + 2],
            font[at + 3],
        ]))
        .unwrap()
    };
    let table = (0..be16(4))
        .map(|index| 12 + 16 * index)
        .find(|&record| &font[record..record + 4] == b"name")
        .map(|record| be32(record + 8))
        .unwrap();
    let strings = table + be16(table + 4);
    (0..be16(table + 2))
        .map(|index| table + 6 + 12 * index)
        .filter(|&record| be16(record) == 3 && matches!(be16(record + 6), 1 | 16))
        .map(|record| {
            let start = strings + be16(record + 10);
            let units: Vec<u16> = font[start..start + be16(record + 8)]
                .chunks(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        })
        .collect()
}

#[test]
fn project_colours_must_be_six_hex_digits() {
    let fallback = hex_const(0x80_80_80);
    assert_eq!(bytes(super::hex("#5E6AD2", fallback)), [0x5e, 0x6a, 0xd2]);
    for bad in ["#+12345", "5E6AD2", "#5E6AD", "#5E6AD2F", "#GGGGGG", ""] {
        assert_eq!(bytes(super::hex(bad, fallback)), bytes(fallback), "{bad}");
    }
}

/// Kit buttons and fields take the design's rules: the primary fill has no hover or press
/// shade (`Main.dc.html` has no hover rule for it), fields and small buttons are 8 px round,
/// menus and dialogs 12 px.
#[test]
fn kit_controls_follow_the_design() {
    let mut app = crate::tests::app();
    let window = app.add_empty_window();
    window.update(|window, cx| {
        for mode in [Mode::Light, Mode::Dark] {
            cx.set_global(super::Forced(mode));
            super::sync(window, cx);
            let page = crate::ui::tokens::page(mode);
            let theme = gpui_kit::component::Theme::global(cx);
            let pri: gpui_kit::Hsla = page.pri.into();
            assert_eq!(theme.button_primary, pri);
            assert_eq!(theme.button_primary_hover, pri);
            assert_eq!(theme.button_primary_active, pri);
            assert_eq!(theme.radius, gpui_kit::px(8.));
            assert_eq!(theme.radius_lg, gpui_kit::px(12.));
            let focus: gpui_kit::Hsla = crate::ui::tokens::FOCUS_RING.into();
            assert_eq!(theme.ring, focus, "fields focus in #6366F1 (`.fld:focus`)");
        }
    });
}

#[test]
fn health_pills_and_design_avatars_meet_contrast() {
    for mode in [Mode::Dark, Mode::Light] {
        let page = crate::ui::tokens::page(mode);
        let mut pairs = vec![
            ("on track", page.ok_fg, opaque(page.ok_bg, page.bg)),
            ("at risk", page.warn_fg, opaque(page.warn_bg, page.bg)),
            ("off track", page.bad_fg, opaque(page.bad_bg, page.bg)),
        ];
        for slot in 0..4 {
            let (bg, fg) = crate::ui::tokens::avatar(slot, mode);
            pairs.push(("design avatar initials", fg, bg));
        }
        for (name, fg, bg) in pairs {
            let ratio = contrast(fg, bg);
            assert!(ratio >= 4.5, "{mode:?} {name}: {ratio:.2}");
        }
    }
}

/// `theme::init` names the fonts first only to save a lookup: the theme comes out the same.
#[test]
fn naming_the_fonts_first_changes_nothing_else() {
    let theme_of = |start: fn(&mut gpui_kit::App), mode| {
        let mut app = gpui::TestAppContext::single();
        app.update(start);
        let window = app.add_empty_window();
        window.update(|window, cx| {
            cx.set_global(super::Forced(mode));
            super::sync(window, cx);
            format!("{:?}", gpui_kit::component::Theme::global(cx))
        })
    };
    for mode in [Mode::Light, Mode::Dark] {
        assert_eq!(theme_of(super::init, mode), theme_of(gpui_kit::init, mode));
    }
    let app = gpui::TestAppContext::single();
    app.update(|cx| {
        super::init(cx);
        let theme = gpui_kit::component::Theme::global(cx);
        assert_eq!(theme.mono_font_family, super::MONO, "never probed for");
        assert_eq!(theme.font_family, super::FONT);
    });
}

#[test]
fn the_mark_shows_on_all_of_its_tile() {
    for end in super::BRAND {
        assert!(contrast(crate::ui::tokens::WHITE, end) >= 3.0);
    }
}
