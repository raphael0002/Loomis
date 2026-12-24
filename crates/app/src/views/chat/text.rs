//! A message's text as it is drawn: people, tasks, code and links stand out, and the last three
//! can be pressed.
use std::{ops::Range, rc::Rc};

use domain::{IssueId, MessageId};
use gpui_kit::{
    App, Bounds, Div, ElementId, FontWeight, HighlightStyle, InteractiveText, SharedString,
    StyledText, TextLayout, UnderlineStyle, Window, canvas, div, point, prelude::*, size,
};

use crate::{scale::px, shell, theme, ui::tokens::PageColors};

/// How much of a text gets a fill behind it, in bytes: placing one looks up every letter in it.
// ponytail: a longer span shows without its fill; look up only its lines' ends if that is missed.
const FILLED: usize = 1_000;

/// How Loomis writes a link to a message; pasted into a message it opens that one.
pub(super) const MESSAGE_LINK: &str = "loomis://message/";

/// The room at either end of a chip: it takes no line break.
const PAD: char = '\u{202f}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Person { me: bool },
    Task(IssueId),
    Code,
    Link(String),
    Message(MessageId),
}

/// Text ready to draw, with what stands out in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Rich {
    pub(super) text: String,
    pub(super) marks: Vec<(Range<usize>, Mark)>,
}

impl Rich {
    fn chip(&mut self, text: &str, mark: Mark) {
        let from = self.text.len();
        self.text.push(PAD);
        self.text.push_str(text);
        self.text.push(PAD);
        self.marks.push((from..self.text.len(), mark));
    }

    fn mark(&mut self, text: &str, mark: Mark) {
        let from = self.text.len();
        self.text.push_str(text);
        self.marks.push((from..self.text.len(), mark));
    }

    /// The text without the room round its chips, for one line and for screen readers.
    pub(super) fn plain(&self) -> String {
        self.text.replace(PAD, "")
    }
}

/// Reads `raw`. `person` gives the first name behind a handle this message mentions, and whether
/// it is this user; `task` the task behind a key they can see.
pub(super) fn read(
    raw: &str,
    person: impl Fn(&str) -> Option<(String, bool)>,
    task: impl Fn(&str) -> Option<IssueId>,
) -> Rich {
    let mut rich = Rich::default();
    let mut rest = raw;
    let mut last: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let starts = last.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let taken = match c {
            '`' => code(rest, &mut rich),
            '@' if starts => mention(rest, &person, &mut rich),
            'h' | 'l' if starts => link(rest, &mut rich),
            'A'..='Z' if starts => key(rest, &task, &mut rich),
            _ => 0,
        };
        let taken = if taken == 0 {
            rich.text.push(c);
            c.len_utf8()
        } else {
            taken
        };
        last = rest[..taken].chars().next_back();
        rest = &rest[taken..];
    }
    rich
}

fn code(rest: &str, rich: &mut Rich) -> usize {
    let line = rest.split('\n').next().unwrap_or(rest);
    match line[1..].find('`') {
        Some(end) if end > 0 => {
            rich.chip(&line[1..=end], Mark::Code);
            end + 2
        }
        _ => 0,
    }
}

fn mention(rest: &str, person: &impl Fn(&str) -> Option<(String, bool)>, rich: &mut Rich) -> usize {
    let handle = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let end = rest[1..]
        .find(|c| !handle(c))
        .map_or(rest.len(), |at| at + 1);
    let written = rest[1..end].trim_end_matches('.');
    match person(&written.to_ascii_lowercase()) {
        Some((name, me)) => {
            rich.chip(&format!("@{name}"), Mark::Person { me });
            written.len() + 1
        }
        None => 0,
    }
}

fn link(rest: &str, rich: &mut Rich) -> usize {
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    // Marks at the end belong to the sentence.
    let url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"', '\'']);
    if let Some(id) = url.strip_prefix(MESSAGE_LINK) {
        let Ok(id) = id.parse() else {
            return 0;
        };
        rich.mark("a message", Mark::Message(id));
        return url.len();
    }
    let web = url.starts_with("https://") || url.starts_with("http://");
    if !web || !shell::browsable(url) {
        return 0;
    }
    rich.mark(url, Mark::Link(url.to_owned()));
    url.len()
}

fn key(rest: &str, task: &impl Fn(&str) -> Option<IssueId>, rich: &mut Rich) -> usize {
    let head = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
    let Some(dash) = rest
        .find(|c| !head(c))
        .filter(|at| rest[*at..].starts_with('-'))
    else {
        return 0;
    };
    let digits = rest[dash + 1..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    let end = dash + 1 + digits;
    let whole = rest[end..]
        .chars()
        .next()
        .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
    match task(&rest[..end]).filter(|_| digits > 0 && whole) {
        Some(id) => {
            rich.chip(&rest[..end], Mark::Task(id));
            end
        }
        None => 0,
    }
}

/// What a press on a part of the text does.
pub(super) type Open = Rc<dyn Fn(&Mark, &mut Window, &mut App)>;

/// Draws `rich`; the box takes the text's size, colour and line height.
pub(super) fn draw(id: impl Into<ElementId>, rich: &Rich, page: &PageColors, open: Open) -> Div {
    let styles = rich.marks.iter().map(|(range, mark)| {
        let (ink, weight, line) = match mark {
            Mark::Person { me: true } => (page.warn_fg, Some(FontWeight::MEDIUM), false),
            Mark::Person { me: false } | Mark::Task(_) => {
                (page.info_fg, Some(FontWeight::MEDIUM), false)
            }
            Mark::Code => (page.tx, None, false),
            Mark::Link(_) | Mark::Message(_) => (page.info_fg, None, true),
        };
        let style = HighlightStyle {
            color: Some(ink.into()),
            font_weight: weight,
            underline: line.then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(ink.into()),
                wavy: false,
            }),
            ..HighlightStyle::default()
        };
        (range.clone(), style)
    });
    let mono = rich.marks.iter().filter(|(_, mark)| *mark == Mark::Code);
    let mono: Vec<_> = mono
        .map(|(range, _)| (range.clone(), SharedString::from(theme::MONO)))
        .collect();
    let text = StyledText::new(rich.text.clone())
        .with_highlights(styles)
        .with_font_family_overrides(mono);
    let chips: Vec<_> = filled(&rich.marks)
        .filter_map(|(range, mark)| {
            let fill = match mark {
                Mark::Person { me: true } => page.warn_bg,
                Mark::Person { me: false } | Mark::Task(_) => page.info_bg,
                Mark::Code => page.hov,
                Mark::Link(_) | Mark::Message(_) => return None,
            };
            Some((range.clone(), fill))
        })
        .collect();
    let layout = text.layout().clone();
    let behind = canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            for (range, fill) in &chips {
                for bounds in boxes(&layout, range) {
                    window.paint_quad(gpui_kit::fill(bounds, *fill).corner_radii(px(5.)));
                }
            }
        },
    )
    .absolute()
    .size_full();
    let pressed: Vec<(Range<usize>, Mark)> = rich
        .marks
        .iter()
        .filter(|(_, mark)| !matches!(mark, Mark::Code | Mark::Person { .. }))
        .cloned()
        .collect();
    let ranges = pressed.iter().map(|(range, _)| range.clone()).collect();
    let text = InteractiveText::new(id, text).on_click(ranges, move |at, window, cx| {
        if let Some((_, mark)) = pressed.get(at) {
            open(mark, window, cx);
        }
    });
    div().relative().child(behind).child(text)
}

/// The marks short enough to get a fill, up to [`FILLED`] together.
fn filled(marks: &[(Range<usize>, Mark)]) -> impl Iterator<Item = &(Range<usize>, Mark)> {
    let mut left = FILLED;
    marks.iter().filter(move |(range, mark)| {
        let chip = !matches!(mark, Mark::Link(_) | Mark::Message(_));
        let fits = chip && range.len() <= left;
        if fits {
            left -= range.len();
        }
        fits
    })
}

/// Where `range` was laid out: a box for each line it is on.
fn boxes(layout: &TextLayout, range: &Range<usize>) -> Vec<Bounds<gpui_kit::Pixels>> {
    let text = layout.text();
    let Some(part) = text.get(range.clone()) else {
        return Vec::new();
    };
    let tall = layout.line_height();
    let mut boxes: Vec<Bounds<gpui_kit::Pixels>> = Vec::new();
    for (at, c) in part.char_indices() {
        let from = range.start + at;
        let (Some(start), Some(end)) = (
            layout.position_for_index(from),
            layout.position_for_index(from + c.len_utf8()),
        ) else {
            continue;
        };
        // The line breaks after this character: its end is on the next line.
        let wide = if end.y == start.y {
            end.x - start.x
        } else {
            px(7.)
        };
        match boxes.last_mut() {
            Some(last) if last.top() == start.y => last.size.width = start.x + wide - last.left(),
            // Only the room at the end moved to the next line.
            Some(_) if c == PAD => {}
            _ => boxes.push(Bounds::new(start, size(wide, tall))),
        }
    }
    let inset = px(1.);
    for bounds in &mut boxes {
        bounds.origin = point(bounds.origin.x, bounds.origin.y + inset);
        bounds.size.height -= inset * 2.;
    }
    boxes
}

#[cfg(test)]
mod tests;
