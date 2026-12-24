//! The film's words as shapes. GPUI draws text upright only; a drawing may lie at any angle, so
//! the wall's labels are drawings of the app's own letters (`assets/film/letters.txt`: face and
//! letter, advance, outline, in thousandths of the size).
use std::{cell::RefCell, collections::HashMap, fmt::Write as _, rc::Rc};

use gpui_kit::SharedString;

const FILE: &str = include_str!("../../../assets/film/letters.txt");

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Face {
    Regular,
    Medium,
    SemiBold,
    Mono,
}

/// Room left of the first letter, over the line and under it, in thousandths of the size.
const LEFT: f32 = 50.;
pub(super) const RISE: f32 = 1100.;
pub(super) const TALL: f32 = 1500.;

/// One label at size 1.
pub(super) struct Label {
    /// How far the words reach, and how wide the drawing is.
    pub(super) advance: f32,
    pub(super) wide: f32,
    pub(super) name: SharedString,
    pub(super) drawing: String,
}

impl Label {
    pub(super) const LEFT: f32 = LEFT / 1000.;
}

type Letters = HashMap<(char, char), (f32, &'static str)>;

fn letters() -> Letters {
    FILE.lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let mut key = parts.next()?.chars();
            let key = (key.next()?, key.next()?);
            Some((key, (parts.next()?.parse().ok()?, parts.next()?)))
        })
        .collect()
}

thread_local! {
    // The app draws on one thread.
    static LETTERS: Letters = letters();
    static LABELS: RefCell<HashMap<(Face, &'static str), Rc<Label>>> = RefCell::default();
}

pub(super) fn label(face: Face, words: &'static str) -> Rc<Label> {
    LABELS.with_borrow_mut(|labels| {
        labels
            .entry((face, words))
            .or_insert_with(|| Rc::new(draw(face, words)))
            .clone()
    })
}

fn draw(face: Face, words: &str) -> Label {
    let code = match face {
        Face::Regular => '0',
        Face::Medium => '1',
        Face::SemiBold => '2',
        Face::Mono => '3',
    };
    let mut x = 0.;
    let mut shapes = String::new();
    LETTERS.with(|letters| {
        for letter in words.chars() {
            let Some((advance, shape)) = letters.get(&(code, letter)) else {
                continue;
            };
            // Writing to a String cannot fail.
            let _ = write!(shapes, r#"<path transform="translate({x})" d="{shape}"/>"#);
            x += advance;
        }
    });
    // Whole eighths of the size, so the drawing has whole pixels at every size it is made in.
    let wide = ((x + 2. * LEFT) / 125.).ceil() * 125.;
    Label {
        advance: x / 1000.,
        wide: wide / 1000.,
        name: format!("film/{code}/{words}").into(),
        drawing: format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{TALL}" viewBox="-{LEFT} -{RISE} {wide} {TALL}">{shapes}</svg>"#
        ),
    }
}

#[cfg(test)]
mod tests;
