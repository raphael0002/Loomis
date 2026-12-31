//! Text that other people wrote in Markdown, as descriptions, comments and files show it.
use gpui_kit::{
    ElementId, ImageSource, InteractiveElement as _, ParentElement as _, Resource, SharedString,
    Styled as _,
    component::{text::TextView, tooltip::Tooltip},
    div,
};

use crate::{scale::px, shell};

/// `text` drawn with its marks.
pub(crate) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    let text = text.into();
    let text = if too_deep(&text) {
        as_written(&text)
    } else {
        text
    };
    TextView::markdown(id, text)
        // Never fetch what it points at: a `\\host\x.png` path would make Windows connect to that
        // host and offer the user's credentials.
        .image_source(|_| ImageSource::Resource(Resource::Embedded(SharedString::default())))
        .selectable(true)
        .on_link_click(|url, _, _, cx| {
            if shell::browsable(url) {
                cx.open_url(url);
            }
        })
        // The words of a link need not say where it goes.
        .link_tooltip(|url, window, cx| {
            let url = url.clone();
            let address = move |_: &mut _, _: &mut _| {
                div()
                    .debug_selector(|| "link-address".to_owned())
                    .max_w(px(480.))
                    .child(url.clone())
            };
            Tooltip::element(address).build(window, cx)
        })
}

/// Lists and quotes in one another. Each level takes its part of the stack while it is drawn.
const LEVELS: usize = 32;
/// Marks and tags that are open at once. A list or quote takes as much of the stack as four.
const OPEN: usize = 300;

/// Whether the parts of `text` lie deeper in one another than anybody writes them. It never says
/// no wrongly; it says yes too for a paragraph with that many marks beside each other.
// ponytail: read again on every draw, a millisecond for the longest file shown; keep the answer
// beside the text if that ever counts.
fn too_deep(text: &str) -> bool {
    let lines = text.split('\n');
    let lines = lines.flat_map(|line| line.strip_suffix('\r').unwrap_or(line).split('\r'));
    let (mut marks, mut tags) = (0, 0);
    // A comment or a script in HTML goes on after an empty line.
    let mut goes_on = false;
    for line in lines.map(str::as_bytes) {
        if line.trim_ascii().is_empty() {
            marks = 0;
            tags = if goes_on { tags } else { 0 };
            continue;
        }
        if starts_item(line) {
            marks = 0;
        }
        marks += opening_marks(line);
        for tag in tags_in(line) {
            tags += usize::from(!NEVER_OPEN.iter().any(|name| tag.eq_ignore_ascii_case(name)));
            goes_on |= LONG.iter().any(|name| tag.eq_ignore_ascii_case(name));
        }
        let levels = levels(line);
        if levels > LEVELS || 4 * levels + marks + tags > OPEN {
            return true;
        }
    }
    false
}

/// Tags that hold nothing.
const NEVER_OPEN: [&[u8]; 6] = [b"br", b"hr", b"img", b"input", b"source", b"wbr"];
/// What an empty line does not end; the first two stand for comments and declarations.
const LONG: [&[u8]; 6] = [b"!", b"?", b"pre", b"script", b"style", b"textarea"];

/// How many lists and quotes `line` may lie in, by what it starts with.
fn levels(line: &[u8]) -> usize {
    let (mut found, mut blank, mut at) = (0, 0, 0);
    let ends = |at: usize| line.get(at).is_none_or(u8::is_ascii_whitespace);
    while let Some(&byte) = line.get(at) {
        let rest = &line[at..];
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let size = match byte {
            b' ' | b'\t' => {
                blank += if byte == b' ' { 1 } else { 4 };
                at += 1;
                continue;
            }
            b'>' => 1,
            b'-' | b'+' | b'*' if ends(at + 1) => 1,
            b'0'..=b'9'
                if matches!(rest.get(digits), Some(b'.' | b')')) && ends(at + digits + 1) =>
            {
                digits + 1
            }
            b'[' if rest.get(1) == Some(&b'^') => {
                match rest.windows(2).position(|pair| pair == b"]:") {
                    Some(end) => end + 2,
                    None => break,
                }
            }
            _ => break,
        };
        found += 1;
        at += size;
    }
    // The items a line goes on in show only by how far it stands in, two places each at least.
    if found == 0 {
        (blank / 2).min(LEVELS)
    } else {
        found + blank / 2
    }
}

/// Whether `line` starts an item of a list, which ends the paragraph before it.
fn starts_item(line: &[u8]) -> bool {
    let inner = line.trim_ascii_start();
    let near = line.len() - inner.len() <= 3 && !line.starts_with(b"\t");
    near && matches!(inner, [b'-' | b'+' | b'*', b' ', next, ..] if !next.is_ascii_whitespace())
}

/// How many emphases may start in `line`.
fn opening_marks(line: &[u8]) -> usize {
    let (mut found, mut at) = (0, 0);
    while let Some(&mark) = line.get(at) {
        if !matches!(mark, b'*' | b'_' | b'~') {
            at += 1;
            continue;
        }
        let run = line[at..].iter().take_while(|&&byte| byte == mark).count();
        let in_word = at > 0 && line[at - 1].is_ascii_alphanumeric();
        // At the end of a word it only closes.
        let closes = line.get(at + run).is_none_or(|next| {
            next.is_ascii_whitespace()
                || in_word && mark == b'_'
                || in_word && next.is_ascii_punctuation() && !matches!(next, b'*' | b'_' | b'~')
        });
        if !closes {
            found += run;
        }
        at += run;
    }
    found
}

/// The names of the tags that open in `line`; `!` and `?` for what is no element.
fn tags_in(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    let starts = line.iter().enumerate().filter(|(_, byte)| **byte == b'<');
    starts.filter_map(|(at, _)| {
        let rest = &line[at + 1..];
        let name = rest.iter().take_while(|byte| byte.is_ascii_alphanumeric());
        match rest.first()? {
            b'!' | b'?' => Some(&rest[..1]),
            first if first.is_ascii_alphabetic() => Some(&rest[..name.count()]),
            _ => None,
        }
    })
}

/// `text` with all its marks to be seen, as code is shown.
fn as_written(text: &str) -> SharedString {
    let longest = text.split(|letter| letter != '~').map(str::len).max();
    let fence = "~".repeat(longest.unwrap_or_default().max(2) + 1);
    format!("{fence}\n{text}\n{fence}").into()
}

#[cfg(test)]
mod tests;
