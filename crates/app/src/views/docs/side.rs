//! What is picked, at the right of the list: how it looks and what is known of it.
use std::rc::Rc;

use gpui_kit::{AnyElement, Div, FontWeight, Role, SharedString, div, prelude::*};

use super::{
    super::{
        Workspace,
        files::{art_or_tile, folder_facts},
        planning::size_text,
        sprints::kit,
    },
    Entry, Thing, rows,
};
use crate::{
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

pub(super) const WIDTH: f32 = 264.;
/// The narrowest page it stands on.
pub(super) const FROM: f32 = 1000.;

fn facts(lines: Vec<(&'static str, String)>, page: &PageColors) -> Div {
    let line = |(label, value): (&'static str, String)| {
        div()
            .id(label)
            .role(Role::Label)
            .aria_label(format!("{label}: {value}"))
            .flex()
            .gap(px(12.))
            .text_size(px(12.5))
            .line_height(px(18.))
            .child(
                div()
                    .w(px(58.))
                    .flex_none()
                    .text_color(page.mu)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().text_color(page.tx2).child(value))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .children(lines.into_iter().map(line))
}

fn title(name: SharedString, sub: String, page: &PageColors) -> Div {
    div()
        .child(
            div()
                .text_size(px(15.))
                .line_height(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .mt(px(2.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(sub),
        )
}

pub(super) fn render(
    this: &mut Workspace,
    entries: &[Rc<Entry>],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref()?;
    let scroll = screen.side.clone();
    let is_picked = |entry: &&Rc<Entry>| screen.walk.picked.contains(&entry.thing);
    let picked: Vec<_> = entries.iter().filter(is_picked).cloned().collect();
    let inside = match picked.as_slice() {
        [] => title(
            "Nothing selected".into(),
            "Select a file or folder to see what it is.".to_owned(),
            &page,
        ),
        [entry] => one(this, entry, p, cx),
        many => {
            let files = many.iter().filter(|entry| entry.item.is_some()).count();
            let bytes: u64 = (many.iter())
                .filter(|entry| entry.item.is_some())
                .map(|entry| entry.size)
                .sum();
            let lines = vec![
                ("Files", format!("{files}, {}", size_text(bytes))),
                ("Folders", (many.len() - files).to_string()),
            ];
            title(
                format!("{} items", many.len()).into(),
                "Selected together".to_owned(),
                &page,
            )
            .flex()
            .flex_col()
            .child(facts(lines, &page).mt(px(16.)))
        }
    };
    Some(
        div()
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(page.line)
            .child(kit::scrolled(
                &scroll,
                div()
                    .id("docs-side")
                    .role(Role::Group)
                    .aria_label("Details")
                    .child(div().p(px(18.)).child(inside)),
            ))
            .into_any_element(),
    )
}

fn one(this: &mut Workspace, entry: &Entry, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let art = match &entry.item {
        Some(item) => div()
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(page.b1)
            .child(art_or_tile(this, item, (150., 9.), &page, cx)),
        None => div()
            .h(px(150.))
            .flex()
            .items_center()
            .justify_center()
            .child(rows::folder(112.)),
    };
    let lines = match entry.thing {
        Thing::Folder(id) => {
            folder_facts(this, id).map_or_else(Vec::new, |(_, lines)| lines.into())
        }
        Thing::File(_) => {
            let mut lines = vec![
                ("Size", entry.size_text()),
                ("Owner", entry.owner_name().to_owned()),
                ("Added", entry.added()),
            ];
            lines.extend(
                (entry.within.clone())
                    .filter(|path| !path.is_empty())
                    .map(|path| ("In", path)),
            );
            lines
        }
    };
    let kind = match &entry.item {
        Some(_) => format!("{} file", entry.kind),
        None => "Folder".to_owned(),
    };
    let thing = entry.thing;
    let opens = !this.in_docs_trash();
    let open = opens.then(|| {
        ui::text_button("docs-side-open", "Open")
            .debug_selector(|| "docs-side-open".to_owned())
            .outline()
            .w_full()
            .h(px(34.))
            .rounded(px(9.))
            .on_click(cx.listener(move |this, _, window, cx| this.open_doc(thing, window, cx)))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(art)
        .child(title(entry.name.clone(), kind, &page))
        .children(open)
        .child(facts(lines, &page))
}
