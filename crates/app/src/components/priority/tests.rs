#![allow(clippy::unreadable_literal)]

use domain::{Priority, Urgency};

use super::{bar_colours, frame, look, strength};
use crate::{
    theme::Mode,
    ui::tokens::{self, argb},
};

const LEVELS: [Priority; 4] = [
    Priority::Urgent,
    Priority::High,
    Priority::Medium,
    Priority::Low,
];

#[test]
fn bars_light_up_to_the_level_in_the_prioritys_colour() {
    let (off, orange) = (argb(0xD4D4D8FF), argb(0xEA580CFF));
    let (amber, blue) = (argb(0xCA8A04FF), argb(0x60A5FAFF));
    assert_eq!(bar_colours(Priority::High, Mode::Light), Some([orange; 3]));
    assert_eq!(
        bar_colours(Priority::Medium, Mode::Light),
        Some([amber, amber, off])
    );
    let dark = argb(0x3A3A42FF);
    assert_eq!(
        bar_colours(Priority::Low, Mode::Dark),
        Some([blue, dark, dark])
    );
    assert_eq!(bar_colours(Priority::None, Mode::Light), None);
}

/// Relative luminance, as WCAG has it.
fn light(colour: gpui_kit::Rgba) -> f32 {
    let part = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(colour.r) + 0.7152 * part(colour.g) + 0.0722 * part(colour.b)
}

#[test]
fn every_priority_has_its_own_colour_and_reads_on_its_tint() {
    for mode in [Mode::Light, Mode::Dark] {
        let card = tokens::page(mode).card;
        let looks = LEVELS.map(|level| look(level, mode).unwrap());
        for (at, (name, mark, words)) in looks.into_iter().enumerate() {
            assert!(looks[..at].iter().all(|other| other.1 != mark), "{name}");
            // The tag lies on the glow of a card that presses, which is a little weaker there.
            let level = LEVELS[at];
            let glow = strength(Urgency {
                level,
                pressing: true,
            }) * 0.9;
            let on = |by: f32, a: f32, b: f32| a * by + b * (1. - by);
            let mix = |by: f32, under: gpui_kit::Rgba| gpui_kit::Rgba {
                r: on(by, mark.r, under.r),
                g: on(by, mark.g, under.g),
                b: on(by, mark.b, under.b),
                a: 1.,
            };
            let ground = mix(glow, card);
            let number = light(tokens::page(mode).tx3) + 0.05;
            let under = light(ground) + 0.05;
            assert!(
                number.max(under) / number.min(under) >= 4.5,
                "{name}: number"
            );
            // Urgent is filled instead.
            if level == Priority::Urgent {
                continue;
            }
            let tint = mix(0.12, ground);
            let (a, b) = (light(words) + 0.05, light(tint) + 0.05);
            assert!(
                a.max(b) / a.min(b) >= 4.5,
                "{name}: {}",
                a.max(b) / a.min(b)
            );
        }
    }
}

#[test]
fn only_a_task_that_presses_has_a_frame() {
    let level = Priority::High;
    let calm = Urgency {
        level,
        pressing: false,
    };
    assert_eq!(frame(Some(calm), Mode::Light), None);
    assert_eq!(frame(None, Mode::Light), None);
    let pressing = Urgency {
        level,
        pressing: true,
    };
    assert!(frame(Some(pressing), Mode::Light).is_some());
}

#[test]
fn a_card_glows_the_more_the_more_it_matters() {
    let of = |level, pressing| strength(Urgency { level, pressing });
    let ranks = [
        of(Priority::Urgent, true),
        of(Priority::High, true),
        of(Priority::Medium, true),
        of(Priority::High, false),
        of(Priority::Medium, false),
    ];
    assert!(ranks.is_sorted_by(|a, b| a > b), "{ranks:?}");
    assert!(of(Priority::Low, false).abs() < f32::EPSILON);
}

#[test]
fn an_urgent_tag_reads_on_its_fill() {
    let (words, fill) = (light(tokens::ON_URGENT), light(tokens::URGENT));
    assert!((words + 0.05) / (fill + 0.05) >= 4.5);
}
