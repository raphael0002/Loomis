//! A message's text as it is drawn: people, tasks, code and links stand out, and the last three
//! can be pressed; quotes, lists and code that stands by itself get a box or a place of their own.
use std::{ops::Range, rc::Rc};

use client::format::{self, Block, Span};
use domain::{IssueId, MessageId, PictureId, custom_emoji};
use gpui_kit::{
    AnyElement, App, Bounds, ClipboardItem, Corners, Div, ElementId, FontStyle, FontWeight,
    GlobalElementId, HighlightStyle, Hitbox, InspectorElementId, InteractiveText, LayoutId,
    MouseButton, Pixels, Role, SharedString, StrikethroughStyle, StyledText, TextLayout,
    UnderlineStyle, Window, accesskit, canvas, combine_highlights, component::tooltip::Tooltip,
    div, point, prelude::*, relative, size,
};

use super::{Workspace, tool};
use crate::{
    icons::Icon,
    scale::{design, px},
    shell,
    theme::{self, Palette},
    ui::{
        pictures,
        tokens::{self, PageColors},
    },
};

/// How much of a text gets a fill behind it, in bytes: placing one looks up every letter in it.
// ponytail: a longer span shows without its fill; look up only its lines' ends if that is missed.
const FILLED: usize = 1_000;

/// How many emoji of a text are drawn as pictures; the rest show their names. Each is looked up in
/// the text on every draw, as the fills are.
const FACES: usize = 100;

/// The longest address that becomes a link, in bytes. Each word that begins like one is read to
/// its end.
const LINK_MAX: usize = 2_048;

/// How Loomis writes a link to a message; pasted into a message it opens that one.
pub(super) const MESSAGE_LINK: &str = "loomis://message/";

/// The room at either end of a chip: it takes no line break.
const PAD: char = '\u{202f}';

/// What stands for text its author hid, wherever it cannot be shown on a press.
const HIDDEN: &str = "Hidden text";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Person {
        me: bool,
    },
    Task(IssueId),
    Code,
    Link(String),
    /// Words that lead somewhere else than they may say.
    Words(String),
    Message(MessageId),
    /// One of the workspace's own.
    Emoji {
        name: String,
        picture: PictureId,
    },
    /// Text its author hid, by its place among the hidden parts of the message.
    Hidden(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Look {
    bold: bool,
    italic: bool,
    struck: bool,
}

/// Text ready to draw, with what stands out in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Rich {
    pub(super) text: String,
    pub(super) marks: Vec<(Range<usize>, Mark)>,
    looks: Vec<(Range<usize>, Look)>,
    hidden: Vec<(Range<usize>, usize)>,
    faces: usize,
}

/// One part of a message that stands under the one before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Text(Rich),
    Quote(Rich),
    /// Each with its number or dot.
    List(Vec<(String, Rich)>),
    Code {
        language: String,
        text: String,
    },
}

/// A whole message, read once and drawn as often as needed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Said {
    pub(super) parts: Vec<Part>,
    /// Emoji and nothing else: they are drawn large.
    large: bool,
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

    /// The text without the room round its chips, and [`HIDDEN`] for what `open` does not show.
    fn plain(&self, open: &dyn Fn(usize) -> bool) -> String {
        let hidden = self.hidden.iter().filter(|(_, which)| !open(*which));
        let hidden = hidden.map(|(range, _)| (range.clone(), HIDDEN.to_owned()));
        self.swapped(hidden.chain(self.emoji()).collect())
    }

    /// The emoji that are pictures, as they are written.
    fn emoji(&self) -> impl Iterator<Item = (Range<usize>, String)> {
        let marks = self.marks.iter();
        marks.filter_map(|(range, mark)| match mark {
            Mark::Emoji { name, .. } => Some((range.clone(), format!(":{name}:"))),
            _ => None,
        })
    }

    /// The text with other words in the place of some, and without the room round its chips.
    fn swapped(&self, mut swaps: Vec<(Range<usize>, String)>) -> String {
        swaps.sort_by_key(|(range, _)| (range.start, range.end));
        let mut whole = String::with_capacity(self.text.len());
        let mut at = 0;
        for (range, words) in swaps {
            // An emoji in hidden text.
            if range.start >= at {
                whole.push_str(&self.text[at..range.start]);
                whole.push_str(&words);
                at = range.end;
            }
        }
        whole.push_str(&self.text[at..]);
        whole.retain(|c| c != PAD);
        whole
    }

    /// All of the text, each address after the words that lead to it.
    fn whole(&self) -> String {
        let marks = self.marks.iter().enumerate();
        let addresses = marks.filter_map(|(place, (range, mark))| {
            // Words that are bold in the middle are several marks.
            let goes_on = (self.marks.get(place + 1))
                .is_some_and(|(next, more)| next.start == range.end && more == mark);
            match mark {
                Mark::Words(url) if !goes_on => Some((range.end..range.end, format!(" ({url})"))),
                _ => None,
            }
        });
        self.swapped(addresses.chain(self.emoji()).collect())
    }
}

impl Said {
    pub(super) fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// All of it for one line or a screen reader; `open` says which hidden parts show.
    pub(super) fn plain(&self, open: impl Fn(usize) -> bool) -> String {
        self.lines(|rich| rich.plain(&open))
    }

    /// All of it for a copy: hidden parts too, and the addresses behind words.
    pub(super) fn whole(&self) -> String {
        self.lines(Rich::whole)
    }

    fn lines(&self, line: impl Fn(&Rich) -> String) -> String {
        let lines = self.parts.iter().map(|part| match part {
            Part::Text(rich) | Part::Quote(rich) => line(rich),
            Part::List(items) => {
                let items = items
                    .iter()
                    .map(|(sign, rich)| format!("{sign} {}", line(rich)));
                items.collect::<Vec<_>>().join("\n")
            }
            Part::Code { text, .. } => text.clone(),
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    fn riches(&self) -> impl Iterator<Item = &Rich> {
        self.parts.iter().flat_map(|part| match part {
            Part::Text(rich) | Part::Quote(rich) => vec![rich],
            Part::List(items) => items.iter().map(|(_, rich)| rich).collect(),
            Part::Code { .. } => Vec::new(),
        })
    }

    /// What stands out in it, in order.
    pub(super) fn marks(&self) -> impl Iterator<Item = &Mark> {
        self.riches()
            .flat_map(|rich| &rich.marks)
            .map(|(_, mark)| mark)
    }

    /// The first link that shows; `open` says which hidden parts do.
    pub(super) fn first_link(&self, open: impl Fn(usize) -> bool) -> Option<&Mark> {
        self.riches().find_map(|rich| {
            let shows = |at: usize| {
                let mut hidden = rich.hidden.iter();
                hidden.all(|(range, which)| open(*which) || !range.contains(&at))
            };
            let mut marks = rich.marks.iter();
            let found = marks.find(|(range, mark)| {
                matches!(mark, Mark::Link(_) | Mark::Words(_)) && shows(range.start)
            });
            found.map(|(_, mark)| mark)
        })
    }

    /// How many parts its author hid.
    pub(super) fn hidden(&self) -> usize {
        self.riches().map(|rich| rich.hidden.len()).sum()
    }
}

/// Reads `raw`. `person` gives the first name behind a handle this message mentions, and whether
/// it is this user; `task` the task behind a key they can see; `emoji` the picture of one of the
/// workspace's own, by its name.
pub(super) fn read(
    raw: &str,
    person: impl Fn(&str) -> Option<(String, bool)>,
    task: impl Fn(&str) -> Option<IssueId>,
    emoji: impl Fn(&str) -> Option<PictureId>,
) -> Said {
    let mut hidden = 0;
    let known = Known {
        person: &person,
        task: &task,
        emoji: &emoji,
    };
    let mut line = |spans: &[Span]| rich(spans, &mut hidden, &known);
    let parts = format::read(raw).into_iter().map(|block| match block {
        Block::Text(spans) => Part::Text(line(&spans)),
        Block::Quote(spans) => Part::Quote(line(&spans)),
        Block::List { from, items } => {
            let signs = (0..).map(|at| {
                from.map_or_else(
                    || "•".to_owned(),
                    |from| format!("{}.", from.saturating_add(at)),
                )
            });
            let items = signs.zip(&items).map(|(sign, spans)| (sign, line(spans)));
            Part::List(items.collect())
        }
        Block::Code { language, text } => Part::Code { language, text },
    });
    let parts: Vec<_> = parts.collect();
    let own = |part: &Part| matches!(part, Part::Text(rich) if rich.emoji().next().is_some());
    let large = if parts.iter().any(own) {
        // Any of the usual ones stands for them.
        let faces = parts.iter().map(|part| match part {
            Part::Text(rich) => {
                let faces = rich
                    .emoji()
                    .map(|(range, _)| (range, "\u{1f600}".to_owned()));
                rich.swapped(faces.collect())
            }
            _ => ".".to_owned(),
        });
        format::only_emoji(&faces.collect::<Vec<_>>().join(" "))
    } else {
        format::only_emoji(raw)
    };
    Said { parts, large }
}

/// What the names in a text stand for.
struct Known<'a> {
    person: &'a dyn Fn(&str) -> Option<(String, bool)>,
    task: &'a dyn Fn(&str) -> Option<IssueId>,
    emoji: &'a dyn Fn(&str) -> Option<PictureId>,
}

fn rich(spans: &[Span], hidden: &mut usize, known: &Known<'_>) -> Rich {
    let mut rich = Rich::default();
    let mut last: Option<char> = None;
    for (at, span) in spans.iter().enumerate() {
        let from = rich.text.len();
        let link = span.link.as_deref().filter(|url| shell::browsable(url));
        if span.code {
            rich.chip(&span.text, Mark::Code);
        } else if let Some(url) = link {
            rich.mark(&span.text, Mark::Words(url.to_owned()));
        } else {
            words(&span.text, last, known, &mut rich);
        }
        // An address that cannot be opened is still read and copied.
        let next = spans.get(at + 1).and_then(|next| next.link.as_ref());
        if let Some(url) = &span.link
            && link.is_none()
            && next != Some(url)
        {
            rich.text.extend([" (", url, ")"]);
        }
        last = span.text.chars().next_back().or(last);
        let range = from..rich.text.len();
        let look = Look {
            bold: span.bold,
            italic: span.italic,
            struck: span.struck,
        };
        if look != Look::default() {
            rich.looks.push((range.clone(), look));
        }
        if span.hidden {
            match rich.hidden.last_mut() {
                // One hidden part, bold in the middle.
                Some((before, _)) if before.end == from => before.end = range.end,
                _ => {
                    rich.hidden.push((range, *hidden));
                    *hidden += 1;
                }
            }
        }
    }
    rich
}

/// Adds `raw` with the people, tasks and links in it; `last` is the letter before it.
fn words(raw: &str, mut last: Option<char>, known: &Known<'_>, rich: &mut Rich) {
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let starts = last.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let taken = match c {
            '@' if starts => mention(rest, known.person, rich),
            ':' => own_emoji(rest, known.emoji, rich),
            'h' | 'l' if starts => link(rest, rich),
            'A'..='Z' if starts => key(rest, known.task, rich),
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
}

fn own_emoji(rest: &str, emoji: &dyn Fn(&str) -> Option<PictureId>, rich: &mut Rich) -> usize {
    if rich.faces >= FACES {
        return 0;
    }
    let end = rest[1..].find(':').map_or(0, |at| at + 2);
    let name = custom_emoji(&rest[..end]);
    match name.and_then(|name| Some((name.to_owned(), emoji(name)?))) {
        Some((name, picture)) => {
            // The room its picture is painted in.
            rich.chip("\u{2003}", Mark::Emoji { name, picture });
            rich.faces += 1;
            end
        }
        None => 0,
    }
}

fn mention(rest: &str, person: &dyn Fn(&str) -> Option<(String, bool)>, rich: &mut Rich) -> usize {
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
    let web = rest.starts_with("https://") || rest.starts_with("http://");
    if !web && !rest.starts_with(MESSAGE_LINK) {
        return 0;
    }
    // A character has up to four bytes, so what is cut here is seen to be too long below.
    let rest = &rest[..rest.floor_char_boundary(LINK_MAX + 4)];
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
    if end > LINK_MAX || !shell::browsable(url) {
        return 0;
    }
    rich.mark(url, Mark::Link(url.to_owned()));
    url.len()
}

fn key(rest: &str, task: &dyn Fn(&str) -> Option<IssueId>, rich: &mut Rich) -> usize {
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

/// How a text is drawn: `shown` says which of its hidden parts were opened.
pub(super) struct Drawn<'a> {
    pub(super) page: &'a PageColors,
    pub(super) shown: &'a dyn Fn(usize) -> bool,
    pub(super) open: Open,
}

/// Draws the parts of `said` under each other; the box takes the text's size, colour and line
/// height.
pub(super) fn draw(
    id: &SharedString,
    said: &Said,
    drawn: &Drawn<'_>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = drawn.page;
    let mut at = 0;
    let mut line = |rich: &Rich| {
        at += 1;
        draw_line(SharedString::from(format!("{id}-{at}")), rich, drawn)
    };
    let mut codes = 0;
    let parts = said.parts.iter().map(|part| match part {
        Part::Text(rich) if said.large => line(rich)
            .debug_selector(|| "chat-large-emoji".to_owned())
            .text_size(px(34.))
            .line_height(relative(1.3))
            .into_any_element(),
        Part::Text(rich) => line(rich).into_any_element(),
        Part::Quote(rich) => div()
            .pl(px(10.))
            .border_l_3()
            .border_color(page.b4)
            .text_color(page.tx2)
            .child(line(rich))
            .into_any_element(),
        Part::List(items) => {
            let wide = if items.iter().any(|(sign, _)| sign.len() > 3) {
                34.
            } else {
                20.
            };
            let items = items.iter().map(|(sign, rich)| {
                let sign = div()
                    .w(px(wide))
                    .flex_none()
                    .text_color(page.mu)
                    .font_features(theme::tabular())
                    .child(sign.clone());
                div()
                    .flex()
                    .child(sign)
                    .child(line(rich).flex_1().min_w_0())
            });
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(items.collect::<Vec<_>>())
                .into_any_element()
        }
        Part::Code { language, text } => {
            codes += 1;
            code_box(&format!("{id}-code-{codes}"), language, text, p, cx)
        }
    });
    let parts: Vec<_> = parts.collect();
    div().flex().flex_col().gap(px(6.)).children(parts)
}

/// Code that stands by itself, with a button that copies it.
fn code_box(
    id: &str,
    language: &str,
    text: &str,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let copied = text.to_owned();
    let copy = tool(
        SharedString::from(format!("{id}-copy")),
        "Copy code",
        (Icon::Copy, 14.),
        p,
        move |this, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            this.show_toast("Code copied", cx);
        },
        cx,
    )
    .size(px(26.));
    let name = if language.is_empty() {
        "Code".to_owned()
    } else {
        language.to_owned()
    };
    div()
        .debug_selector(|| "chat-code".to_owned())
        .max_w(px(720.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b1)
        .bg(page.soft)
        .child(
            div()
                .h(px(32.))
                .pl(px(12.))
                .pr(px(4.))
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(page.b1)
                .text_size(px(11.5))
                .text_color(page.mu)
                .child(name)
                .child(copy),
        )
        .child(
            div()
                .px(px(12.))
                .py(px(9.))
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .line_height(relative(1.55))
                .text_color(page.tx)
                .child(SharedString::from(text.to_owned())),
        )
        .into_any_element()
}

fn mark_style(mark: &Mark, page: &PageColors) -> HighlightStyle {
    let (ink, weight, line) = match mark {
        Mark::Person { me: true } => (page.warn_fg, Some(FontWeight::MEDIUM), false),
        Mark::Person { me: false } | Mark::Task(_) => {
            (page.info_fg, Some(FontWeight::MEDIUM), false)
        }
        Mark::Code | Mark::Emoji { .. } | Mark::Hidden(_) => (page.tx, None, false),
        Mark::Link(_) | Mark::Words(_) | Mark::Message(_) => (page.info_fg, None, true),
    };
    HighlightStyle {
        color: Some(ink.into()),
        font_weight: weight,
        underline: line.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(ink.into()),
            wavy: false,
        }),
        ..HighlightStyle::default()
    }
}

fn look_style(look: Look) -> HighlightStyle {
    HighlightStyle {
        font_weight: look.bold.then_some(FontWeight::BOLD),
        font_style: look.italic.then_some(FontStyle::Italic),
        strikethrough: look.struck.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: None,
        }),
        ..HighlightStyle::default()
    }
}

/// Paints `chips` where `layout` put them.
fn fills(
    layout: TextLayout,
    chips: Vec<(Range<usize>, gpui_kit::Rgba)>,
) -> impl IntoElement + use<> {
    canvas(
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
    .size_full()
}

/// Paints emoji that are pictures in the room `layout` kept for them.
fn faces(layout: TextLayout, faces: Vec<(Range<usize>, PictureId)>) -> impl IntoElement + use<> {
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            for (range, picture) in &faces {
                let Some(room) = boxes(&layout, range).into_iter().next() else {
                    continue;
                };
                let side = room.size.width;
                let Some(image) = pictures::image(*picture, design(side)) else {
                    continue;
                };
                let top = room.top() + (room.size.height - side) / 2.;
                let bounds = Bounds::new(point(room.left(), top), size(side, side));
                // One that cannot be drawn leaves its room empty.
                let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
            }
        },
    )
    .absolute()
    .size_full()
}

/// A line that can be pressed. A screen reader hears what shows of it, not what stands covered.
struct Line {
    text: InteractiveText,
    heard: String,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        self.text.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.text.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.text.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_value(self.heard.clone());
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.text.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.text
            .prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text
            .paint(id, inspector, bounds, layout, hitbox, window, cx);
    }
}

/// What the pointer learns over the parts that answer a press.
fn told(pressed: &[(Range<usize>, Mark)]) -> Vec<(Range<usize>, SharedString)> {
    let told = pressed.iter().filter_map(|(range, mark)| match mark {
        Mark::Words(url) => Some((range.clone(), url.clone().into())),
        Mark::Hidden(_) => Some((range.clone(), "Click to show".into())),
        _ => None,
    });
    told.collect()
}

fn draw_line(id: impl Into<ElementId>, rich: &Rich, drawn: &Drawn<'_>) -> Div {
    let page = drawn.page;
    let closed: Vec<&(Range<usize>, usize)> = rich
        .hidden
        .iter()
        .filter(|(_, which)| !(drawn.shown)(*which))
        .collect();
    let covered = |range: &Range<usize>| {
        closed
            .iter()
            .any(|(closed, _)| closed.start <= range.start && range.end <= closed.end)
    };
    let marks: Vec<(Range<usize>, Mark)> = rich
        .marks
        .iter()
        .filter(|(range, _)| !covered(range))
        .cloned()
        .collect();
    let styles = marks
        .iter()
        .map(|(range, mark)| (range.clone(), mark_style(mark, page)));
    // The cover painted over it is for its look; the ink alone already hides it.
    let hiding = closed.iter().map(|(range, _)| {
        let style = HighlightStyle {
            color: Some(page.tx3.into()),
            background_color: Some(page.tx3.into()),
            ..HighlightStyle::default()
        };
        (range.clone(), style)
    });
    let mut styles: Vec<_> = styles.chain(hiding).collect();
    styles.sort_by_key(|(range, _)| range.start);
    let looks = rich.looks.iter();
    let looks = looks.map(|(range, look)| (range.clone(), look_style(*look)));
    let mono = marks.iter().filter(|(_, mark)| *mark == Mark::Code);
    let mono: Vec<_> = mono
        .map(|(range, _)| (range.clone(), SharedString::from(theme::MONO)))
        .collect();
    let text = StyledText::new(rich.text.clone())
        .with_highlights(combine_highlights(styles, looks))
        .with_font_family_overrides(mono);
    let chips = filled(&marks).filter_map(|(range, mark)| {
        let fill = match mark {
            Mark::Person { me: true } => page.warn_bg,
            Mark::Person { me: false } | Mark::Task(_) => page.info_bg,
            Mark::Code => page.hov,
            _ => return None,
        };
        Some((range.clone(), fill))
    });
    let opened = rich.hidden.iter().filter(|(_, at)| (drawn.shown)(*at));
    let opened = opened.map(|(range, _)| (range.clone(), page.hov));
    let behind = within(opened).into_iter().chain(chips).collect();
    let covers = closed.iter().map(|(range, _)| (range.clone(), page.tx3));
    let covers = within(covers);
    let layout = text.layout().clone();
    let behind = fills(layout.clone(), behind);
    let covers = (!covers.is_empty()).then(|| fills(layout.clone(), covers));
    let shown = marks.iter().filter_map(|(range, mark)| match mark {
        Mark::Emoji { picture, .. } => Some((range.clone(), *picture)),
        _ => None,
    });
    let shown: Vec<_> = shown.collect();
    let shown = (!shown.is_empty()).then(|| faces(layout.clone(), shown));
    let mut pressed: Vec<(Range<usize>, Mark)> = marks
        .into_iter()
        .filter(|(_, mark)| !matches!(mark, Mark::Code | Mark::Person { .. } | Mark::Emoji { .. }))
        .collect();
    let hidden = closed
        .iter()
        .map(|(at, which)| (at.clone(), Mark::Hidden(*which)));
    pressed.extend(hidden);
    let ranges = pressed.iter().map(|(range, _)| range.clone()).collect();
    let told = told(&pressed);
    let open = Rc::clone(&drawn.open);
    let mut text = InteractiveText::new(id, text).on_click(ranges, move |at, window, cx| {
        if let Some((_, mark)) = pressed.get(at) {
            open(mark, window, cx);
        }
    });
    if !told.is_empty() {
        text = text.tooltip(move |at, window, cx| {
            let (_, words) = told.iter().find(|(range, _)| range.contains(&at))?;
            Some(Tooltip::new(words.clone()).build(window, cx))
        });
    }
    div()
        .relative()
        // Two clicks on a word are about the word; beside it they answer the message.
        .on_mouse_up(MouseButton::Left, move |event, _, cx| {
            if event.click_count > 1 && layout.index_for_position(event.position).is_ok() {
                cx.stop_propagation();
            }
        })
        .child(behind)
        .child(Line {
            text,
            heard: rich.plain(drawn.shown),
        })
        .children(shown)
        .children(covers)
}

/// Those of `fills` that together cover at most [`FILLED`] bytes.
fn within(
    fills: impl Iterator<Item = (Range<usize>, gpui_kit::Rgba)>,
) -> Vec<(Range<usize>, gpui_kit::Rgba)> {
    let mut left = FILLED;
    let fits = fills.filter(|(range, _)| {
        let fits = range.len() <= left;
        left -= if fits { range.len() } else { 0 };
        fits
    });
    fits.collect()
}

/// The marks short enough to get a fill, up to [`FILLED`] together.
fn filled(marks: &[(Range<usize>, Mark)]) -> impl Iterator<Item = &(Range<usize>, Mark)> {
    let mut left = FILLED;
    marks.iter().filter(move |(range, mark)| {
        let chip = matches!(mark, Mark::Person { .. } | Mark::Task(_) | Mark::Code);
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
    let place = |at| layout.position_for_index(range.start + at);
    let mut boxes = laid(part, layout.bounds().left(), layout.line_height(), place);
    let inset = px(1.);
    for bounds in &mut boxes {
        bounds.origin = point(bounds.origin.x, bounds.origin.y + inset);
        bounds.size.height -= inset * 2.;
    }
    boxes
}

/// A box for each line `part` is on, `tall` high; lines begin at `left`, and `place` says where a
/// byte of it stands. The first letter after a wrap counts there as the end of the line before.
fn laid(
    part: &str,
    left: gpui_kit::Pixels,
    tall: gpui_kit::Pixels,
    place: impl Fn(usize) -> Option<gpui_kit::Point<gpui_kit::Pixels>>,
) -> Vec<Bounds<gpui_kit::Pixels>> {
    let mut boxes: Vec<Bounds<gpui_kit::Pixels>> = Vec::new();
    // Whether the last box holds more than the room round a chip.
    let mut full = false;
    for (at, c) in part.char_indices() {
        let (Some(start), Some(end)) = (place(at), place(at + c.len_utf8())) else {
            continue;
        };
        let from = if end.y == start.y { start.x } else { left };
        match boxes.last_mut() {
            Some(last) if last.top() == end.y => last.size.width = end.x - last.left(),
            // Only the room at the end moved to the next line.
            Some(_) if c == PAD && full => {}
            last => {
                let next = Bounds::new(point(from, end.y), size(end.x - from, tall));
                match last {
                    // Only the room in front stayed on the line before.
                    Some(last) if !full => *last = next,
                    _ => boxes.push(next),
                }
                full = false;
            }
        }
        full |= c != PAD;
    }
    boxes
}

#[cfg(test)]
mod tests;
