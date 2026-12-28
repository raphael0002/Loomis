//! A text file in the preview: its lines with their numbers, Markdown as it is meant, a CSV file
//! as a table. Nothing in it runs or loads anything: a web page and an SVG are shown as text.
use std::sync::Arc;

use domain::{csv_rows, file_text};
use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, App, FontWeight, ImageSource, ListHorizontalSizingBehavior, Resource, Role,
    SharedString, UniformListScrollHandle, div, prelude::*, uniform_list,
};

use crate::{scale::px, shell, theme, ui::tokens::PageColors};

/// A longer line goes on in the next row: one row is drawn whole, however little of it shows.
const LINE: usize = 400;
/// Longer Markdown is shown as plain lines: it is laid out in one piece.
const MARKDOWN_MAX: usize = 256 * 1024;
/// Columns and letters of a table's cell that are shown.
const COLUMNS_MAX: usize = 60;
const CELL: usize = 40;

/// What the preview knows of a text file, read off the window's thread.
pub(super) struct Text {
    body: Body,
    /// Only its beginning is here.
    cut: bool,
}

enum Body {
    Empty,
    Lines {
        rows: Arc<[Row]>,
        /// The row that is widest.
        widest: usize,
    },
    Markdown(SharedString),
    Table(Arc<Table>),
}

struct Row {
    /// None where a long line goes on.
    number: Option<usize>,
    text: SharedString,
}

struct Table {
    /// How many letters wide each column is.
    widths: Vec<u16>,
    rows: Vec<Vec<SharedString>>,
}

impl Text {
    /// Reads the first `bytes` of a file of `size` bytes.
    pub(super) fn read(name: &str, mime: &str, bytes: &[u8], size: u64) -> Self {
        let cut = size > bytes.len() as u64;
        let mut text = file_text(bytes);
        if let (true, Some(end)) = (cut, text.rfind('\n')) {
            text.truncate(end);
        }
        let ending = name.rsplit_once('.').map(|(_, ending)| ending);
        let is = |kinds: &[&str]| {
            ending.is_some_and(|ending| kinds.iter().any(|kind| ending.eq_ignore_ascii_case(kind)))
        };
        let body = if text.trim().is_empty() {
            Body::Empty
        } else if (is(&["md", "markdown"]) || mime == "text/markdown") && text.len() <= MARKDOWN_MAX
        {
            Body::Markdown(text.into())
        } else if is(&["csv", "tsv"]) || mime == "text/csv" {
            table(&text)
        } else {
            lines(&text)
        };
        Self { body, cut }
    }

    pub(super) fn is_cut(&self) -> bool {
        self.cut
    }

    pub(super) fn draw(
        &self,
        scroll: &UniformListScrollHandle,
        zoom: f32,
        page: &PageColors,
    ) -> AnyElement {
        match &self.body {
            Body::Empty => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.))
                .text_color(page.mu)
                .child("This file is empty")
                .into_any_element(),
            Body::Markdown(text) => {
                let handle = scroll.0.borrow().base_handle.clone();
                let shown = TextView::markdown("file-markdown", text.clone())
                    .selectable(true)
                    .on_link_click(|url, _, _, cx| {
                        if shell::browsable(url) {
                            cx.open_url(url);
                        }
                    })
                    // No address in it is opened by itself.
                    .image_source(|_| {
                        ImageSource::Resource(Resource::Embedded(SharedString::default()))
                    });
                div()
                    .id("file-text")
                    .role(Role::Document)
                    .aria_label(text.clone())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(780. * zoom))
                            .px(px(32.))
                            .py(px(28.))
                            .text_size(px(14. * zoom))
                            .line_height(gpui_kit::relative(1.6))
                            .text_color(page.tx)
                            .child(shown),
                    )
                    .into_any_element()
            }
            Body::Lines { rows, widest } => draw_lines(rows, *widest, scroll, zoom, page),
            Body::Table(table) => draw_table(table, scroll, zoom, page),
        }
    }
}

/// `text` as it can be drawn: tabs as wide as four letters, no other sign that is not one.
fn plain(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '\t' => shown.push_str("    "),
            letter if letter.is_control() => shown.push(' '),
            letter => shown.push(letter),
        }
    }
    shown
}

fn lines(text: &str) -> Body {
    let mut rows = Vec::new();
    let (mut widest, mut most) = (0, 0);
    for (number, line) in text.lines().enumerate() {
        let letters: Vec<char> = plain(line).chars().collect();
        let mut parts = letters.chunks(LINE);
        let first = parts.next().unwrap_or_default();
        for (at, part) in std::iter::once(first).chain(parts).enumerate() {
            if part.len() > most {
                (widest, most) = (rows.len(), part.len());
            }
            rows.push(Row {
                number: (at == 0).then_some(number + 1),
                text: part.iter().collect::<String>().into(),
            });
        }
    }
    Body::Lines {
        rows: rows.into(),
        widest,
    }
}

fn table(text: &str) -> Body {
    let mut widths: Vec<u16> = Vec::new();
    let mut rows = Vec::new();
    for row in csv_rows(text) {
        let cells = row.iter().take(COLUMNS_MAX).enumerate();
        let cells = cells.map(|(at, cell)| {
            let cell = plain(cell.trim());
            let long = cell.chars().count();
            let wide = u16::try_from(long.min(CELL)).unwrap_or(0);
            match widths.get_mut(at) {
                Some(known) => *known = (*known).max(wide),
                None => widths.push(wide),
            }
            if long > CELL {
                let start: String = cell.chars().take(CELL - 1).collect();
                format!("{start}…").into()
            } else {
                cell.into()
            }
        });
        rows.push(cells.collect());
    }
    Body::Table(Arc::new(Table { widths, rows }))
}

fn draw_lines(
    rows: &Arc<[Row]>,
    widest: usize,
    scroll: &UniformListScrollHandle,
    zoom: f32,
    page: &PageColors,
) -> AnyElement {
    let last = rows.iter().rev().find_map(|row| row.number).unwrap_or(1);
    let digits = u8::try_from(last.to_string().len()).unwrap_or(8);
    let gutter = f32::from(digits) * 8. + 28.;
    let (ink, quiet) = (page.tx, page.mu);
    let count = rows.len();
    let rows = Arc::clone(rows);
    let draw = move |range: std::ops::Range<usize>, _: &mut gpui_kit::Window, _: &mut App| {
        let shown = range.filter_map(|at| Some((at, rows.get(at)?)));
        shown
            .map(|(at, row)| {
                let number = row.number.map(|number| number.to_string());
                div()
                    .id(at)
                    .role(Role::Label)
                    .aria_label(row.text.clone())
                    .h(px(20. * zoom))
                    .pr(px(24.))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .flex_none()
                            .w(px(gutter * zoom))
                            .pr(px(16. * zoom))
                            .text_right()
                            .text_color(quiet)
                            .children(number),
                    )
                    .child(div().flex_none().text_color(ink).child(row.text.clone()))
            })
            .collect()
    };
    uniform_list("file-text", count, draw)
        .with_width_from_item(Some(widest))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(scroll)
        .size_full()
        .py(px(14.))
        .font_family(theme::MONO)
        .text_size(px(13. * zoom))
        .into_any_element()
}

fn draw_table(
    table: &Arc<Table>,
    scroll: &UniformListScrollHandle,
    zoom: f32,
    page: &PageColors,
) -> AnyElement {
    let (ink, quiet, line, head) = (page.tx, page.tx3, page.line, page.soft);
    let table = Arc::clone(table);
    let count = table.rows.len();
    let draw = move |range: std::ops::Range<usize>, _: &mut gpui_kit::Window, _: &mut App| {
        let shown = range.filter_map(|at| Some((at, table.rows.get(at)?)));
        shown
            .map(|(at, row)| {
                let cells = table.widths.iter().enumerate().map(|(column, wide)| {
                    div()
                        .flex_none()
                        .w(px((f32::from(*wide) * 8. + 28.) * zoom))
                        .px(px(12. * zoom))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .children(row.get(column).cloned())
                });
                let said = row.iter().map(SharedString::as_ref).collect::<Vec<_>>();
                div()
                    .id(at)
                    .role(Role::Row)
                    .aria_label(said.join(", "))
                    .h(px(30. * zoom))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(line)
                    .text_color(ink)
                    .when(at == 0, |row| {
                        row.bg(head)
                            .text_color(quiet)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .children(cells)
            })
            .collect()
    };
    uniform_list("file-text", count, draw)
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(scroll)
        .size_full()
        .text_size(px(13. * zoom))
        .into_any_element()
}

#[cfg(test)]
mod tests;
