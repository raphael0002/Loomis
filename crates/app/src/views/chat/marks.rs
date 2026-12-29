//! Marks round the text someone selected while writing: the small bar over it, and a key for
//! each. Pressing the same one again takes the marks off.
use crate::ui::Clickable as _;
use std::ops::Range;

use gpui_kit::{
    Anchor, AnyElement, App, Entity, Focusable, FontWeight, MouseButton, Role, SharedString,
    Window, anchored,
    component::{
        input::{Textarea, TextareaState},
        tooltip::Tooltip,
    },
    deferred, div, point,
    prelude::*,
    relative,
};

use super::Workspace;
use crate::{
    icons::Icon,
    keys::hint,
    motion,
    scale::px,
    theme::Palette,
    ui::{self, tokens},
};

/// Beside the text someone writes in the chat.
pub(super) const WRITES: &str = "ChatText";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Format {
    Bold,
    Italic,
    Struck,
    Code,
    Hidden,
    Link,
}

impl Format {
    const ALL: [Self; 6] = [
        Self::Bold,
        Self::Italic,
        Self::Struck,
        Self::Code,
        Self::Hidden,
        Self::Link,
    ];

    const fn mark(self) -> &'static str {
        match self {
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Struck => "~~",
            Self::Code => "`",
            Self::Hidden => "||",
            Self::Link => "",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Bold => hint("Bold, Ctrl+B"),
            Self::Italic => hint("Italic, Ctrl+I"),
            Self::Struck => hint("Strike through, Ctrl+Shift+X"),
            Self::Code => hint("Code, Ctrl+E"),
            Self::Hidden => hint("Hide until pressed, Ctrl+Shift+H"),
            Self::Link => hint("Link, Ctrl+Shift+K"),
        }
    }

    /// Whether `count` of its first letter side by side hold this mark: three stars are bold and
    /// italic at once, two are bold alone.
    const fn within(self, count: usize) -> bool {
        match self {
            Self::Italic => count == 1 || count >= 3,
            Self::Link => false,
            _ => count >= self.mark().len(),
        }
    }
}

/// How a text changes: `range` of it becomes `text`, and `selected` is selected after.
#[derive(Debug, PartialEq, Eq)]
struct Change {
    range: Range<usize>,
    text: String,
    selected: Range<usize>,
}

const FENCE: &str = "```";

/// Takes the marks off the block of code that `range` of `text` is, or is all of.
fn unfenced(text: &str, range: &Range<usize>) -> Option<Change> {
    let chosen = &text[range.clone()];
    let whole = chosen.strip_prefix(FENCE);
    let whole = whole.and_then(|block| block.strip_suffix(FENCE)?.strip_suffix('\n'));
    let whole = whole.and_then(|block| Some(block.split_once('\n')?.1));
    if let Some(code) = whole.filter(|code| !code.contains(FENCE)) {
        return Some(Change {
            range: range.clone(),
            text: code.to_owned(),
            selected: range.start..range.start + code.len(),
        });
    }
    // Spaces before the first word are the code's.
    let before = text[..range.start].trim_end_matches([' ', '\t']);
    let above = before.strip_suffix('\n')?;
    let first = above.rfind('\n').map_or(0, |at| at + 1);
    let fences = text[..first].lines().filter(|line| line.starts_with(FENCE));
    let opens = above[first..].starts_with(FENCE) && fences.count() % 2 == 0;
    let below = text[range.end..].strip_prefix('\n')?.strip_prefix(FENCE)?;
    if !opens || !(below.is_empty() || below.starts_with('\n')) {
        return None;
    }
    let code = &text[before.len()..range.end];
    Some(Change {
        range: first..text.len() - below.len(),
        text: code.to_owned(),
        selected: first..first + code.len(),
    })
}

/// Puts `format` round `range` of `text`, or takes it off.
fn change(text: &str, range: Range<usize>, format: Format) -> Change {
    let chosen = &text[range.clone()];
    let trimmed = chosen.trim();
    let start = range.start + (chosen.len() - chosen.trim_start().len());
    let range = if trimmed.is_empty() {
        range.start..range.start
    } else {
        start..start + trimmed.len()
    };
    if format == Format::Link {
        // What is missing is selected, to be written next.
        let (words, address) = if trimmed.starts_with("http") {
            ("words", trimmed)
        } else {
            (trimmed, "https://")
        };
        let at = range.start + 1;
        let selected = if words == trimmed {
            let from = at + words.len() + 2;
            from..from + address.len()
        } else {
            at..at + words.len()
        };
        return Change {
            range,
            text: format!("[{words}]({address})"),
            selected,
        };
    }
    if format == Format::Code
        && let Some(bare) = unfenced(text, &range)
    {
        return bare;
    }
    let mark = format.mark();
    let long = mark.len();
    let letter = |c: char| mark.starts_with(c);
    let leading = |text: &str| text.chars().take_while(|c| letter(*c)).count();
    let trailing = |text: &str| text.chars().rev().take_while(|c| letter(*c)).count();
    let inside = leading(trimmed).min(trailing(trimmed));
    if trimmed.len() > 2 * long && format.within(inside) {
        let bare = trimmed[long..trimmed.len() - long].to_owned();
        return Change {
            selected: range.start..range.start + bare.len(),
            range,
            text: bare,
        };
    }
    let outside = trailing(&text[..range.start]).min(leading(&text[range.end..]));
    if format.within(outside) {
        let from = range.start - long;
        return Change {
            range: from..range.end + long,
            text: trimmed.to_owned(),
            selected: from..from + trimmed.len(),
        };
    }
    let (open, close) = if format == Format::Code && trimmed.contains('\n') {
        ("```\n", "\n```")
    } else {
        (mark, mark)
    };
    let at = range.start + open.len();
    Change {
        range,
        text: format!("{open}{trimmed}{close}"),
        selected: at..at + trimmed.len(),
    }
}

impl Workspace {
    /// The field of the chat someone is writing in: a composer, or a message being changed.
    fn written_field(&self, window: &Window, cx: &App) -> Option<Entity<TextareaState>> {
        let chat = self.chat.as_ref()?;
        let composers = chat.composers.values().map(|composer| &composer.input);
        let mut fields = composers.chain(chat.editing.values().map(|edit| &edit.input));
        fields
            .find(|input| input.focus_handle(cx).is_focused(window))
            .cloned()
    }

    pub(super) fn format_text(
        &mut self,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.written_field(window, cx) else {
            return;
        };
        input.update(cx, |input, cx| {
            let change = change(&input.value(), input.selected_range(), format);
            input.set_selected_range(change.range, cx);
            input.replace(change.text, window, cx);
            input.set_selected_range(change.selected, cx);
        });
        cx.notify();
    }
}

/// The bar over the text selected in `input`, while it has the keyboard.
pub(super) fn bar(
    input: &Entity<TextareaState>,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let spot = {
        let state = input.read(cx);
        let range = state.selected_range();
        let blank = (state.value().get(range.clone())).is_none_or(|text| text.trim().is_empty());
        if blank || !input.focus_handle(cx).is_focused(window) {
            return None;
        }
        state.range_to_bounds(&(range.start..range.start))?
    };
    let page = tokens::page(p.mode);
    let parts = Format::ALL.map(|format| {
        let name = format.name();
        let hov = page.hov;
        let part = div()
            .id(SharedString::from(format!("chat-format-{format:?}")))
            .debug_selector(move || format!("chat-format-{format:?}").to_lowercase())
            .role(Role::Button)
            .aria_label(name)
            .size(px(28.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.5))
            .clickable()
            .hover(move |part| part.bg(hov))
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.format_text(format, window, cx);
            }));
        match format {
            Format::Bold => part.font_weight(FontWeight::BOLD).child("B"),
            Format::Italic => part.italic().child("I"),
            Format::Struck => part.line_through().child("S"),
            Format::Code => part.child(ui::icon(Icon::Code, 14., page.tx2)),
            Format::Hidden => part.child(ui::icon(Icon::Eye, 14., page.tx2)),
            Format::Link => part.child(ui::icon(Icon::Link, 14., page.tx2)),
        }
    });
    let bar = div()
        .id("chat-format")
        .debug_selector(|| "chat-format".to_owned())
        .role(Role::Toolbar)
        .aria_label("Format the selected text")
        .occlude()
        // The field keeps the keyboard and its selection.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .p(px(3.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.menu)
        .shadow(ui::hovered(p))
        .text_color(page.tx)
        .flex()
        .gap(px(1.))
        .children(parts);
    let bar = anchored()
        .anchor(Anchor::BottomLeft)
        .position(point(spot.left(), spot.top() - px(6.)))
        .snap_to_window_with_margin(px(8.))
        .child(motion::pop_in("chat-format-in", bar));
    Some(deferred(bar).with_priority(1).into_any_element())
}

/// A field for text with marks, whose keys work in it. The caller adds what it shows in.
pub(super) fn area(input: &Entity<TextareaState>, page: &tokens::PageColors) -> Textarea {
    use gpui_kit::component::Sizable as _;
    Textarea::new(input)
        .appearance(false)
        .xsmall()
        .p_0()
        .text_size(px(14.))
        .line_height(relative(1.5))
        .text_color(page.tx)
}

#[cfg(test)]
mod tests;
