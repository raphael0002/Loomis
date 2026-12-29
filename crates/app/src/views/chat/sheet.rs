//! Every file of a conversation over the page: found by name or person, by kind, opened, saved, or
//! shown in the message it came with.
use domain::{ChannelId, FileKind, MessageId, UserId};
use gpui_kit::{
    AnyElement, Div, Entity, FocusHandle, Role, SharedString, Stateful, Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
    relative,
};

use super::{Workspace, details::date, place_name, search_field, tool, who};
use crate::{
    components::{
        scroller::Scroller,
        segmented::{self, Size},
    },
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
    views::{
        aside::{faced, pressable, quiet_button, title},
        files::{From, Item, file_keys, more, tile},
        people::kit,
        planning::size_text,
    },
};

/// Rows drawn before "Show more", and how many more that brings: each may have a picture.
const PAGE: usize = 60;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sort {
    All,
    Pictures,
    Documents,
    Other,
}

impl Sort {
    const ALL: [Self; 4] = [Self::All, Self::Pictures, Self::Documents, Self::Other];

    const fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Pictures => "Pictures",
            Self::Documents => "Documents",
            Self::Other => "Other",
        }
    }

    fn holds(self, kind: FileKind) -> bool {
        let of = match kind {
            FileKind::Picture => Self::Pictures,
            FileKind::Pdf
            | FileKind::Text
            | FileKind::Word
            | FileKind::Excel
            | FileKind::PowerPoint => Self::Documents,
            FileKind::Video | FileKind::Sound | FileKind::Other => Self::Other,
        };
        self == Self::All || self == of
    }
}

pub(super) struct Sheet {
    channel: ChannelId,
    all: FocusHandle,
    close: FocusHandle,
    search: Entity<InputState>,
    sorts: [FocusHandle; 4],
    sort: Sort,
    shown: usize,
    back: Option<FocusHandle>,
    _typed: Subscription,
}

/// A file, the message it came with, who sent it and when.
struct Row {
    item: Item,
    message: MessageId,
    line: String,
}

impl Workspace {
    pub(super) fn open_files(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search files"));
        let typed = cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(sheet) = this.files_sheet() {
                    sheet.shown = PAGE;
                }
                cx.notify();
            }
        });
        let back = window.focused(cx);
        search.update(cx, |search, cx| search.focus(window, cx));
        if let Some(chat) = &mut self.chat {
            chat.sheet = Some(Sheet {
                channel,
                all: cx.focus_handle(),
                close: cx.focus_handle().tab_stop(true),
                search,
                sorts: [(); 4].map(|()| cx.focus_handle().tab_stop(true)),
                sort: Sort::All,
                shown: PAGE,
                back,
                _typed: typed,
            });
        }
        cx.notify();
    }

    fn files_sheet(&mut self) -> Option<&mut Sheet> {
        self.chat.as_mut()?.sheet.as_mut()
    }

    pub(super) fn close_files(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(sheet) = self.chat.as_mut().and_then(|chat| chat.sheet.take()) else {
            return false;
        };
        if let Some(back) = sheet.back {
            back.focus(window, cx);
        }
        cx.notify();
        true
    }
}

/// The files of `channel` that `sort` and `query` leave, the newest first, and how many there are.
fn rows(
    this: &Workspace,
    channel: ChannelId,
    sort: Sort,
    query: &str,
) -> Option<(Vec<Row>, usize)> {
    let model = this.engine.model();
    let name = |user: UserId| model.member(user).map_or("", |member| member.name.as_str());
    let files = model.channel_files(channel);
    let count = files.len();
    let found = files.into_iter().filter(|(message, file)| {
        let said = [file.name.as_str(), name(message.author)];
        sort.holds(FileKind::of_type(&file.mime))
            && said.iter().any(|text| text.to_lowercase().contains(query))
    });
    let slots = &this.chat.as_ref()?.slots;
    let rows = found.map(|(message, file)| Row {
        item: Item::said(file, message.id, message.author, Some(message.created_ms)),
        message: message.id,
        line: format!(
            "{} · {} · {}",
            who(&model, slots, message.author).name,
            date(message.created_ms),
            size_text(file.size)
        ),
    });
    Some((rows.collect(), count))
}

pub(super) fn layer(
    this: &mut Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let sheet = this.chat.as_ref()?.sheet.as_ref()?;
    let (channel, sort, shown) = (sheet.channel, sheet.sort, sheet.shown);
    let (search, stay, first) = (sheet.search.clone(), sheet.all.clone(), sheet.close.clone());
    let query = search.read(cx).value().trim().to_lowercase();
    let (rows, count) = rows(this, channel, sort, &query)?;
    let place = place_name(&this.engine.model(), channel);
    let sorts = sorts(sheet, &p, cx);
    let all: Vec<Item> = rows.iter().map(|row| row.item.clone()).collect();
    // Shift+Tab before the first control goes to the last file.
    let last = match rows.iter().take(shown).next_back() {
        Some(row) => this.sidebar.keyed(&row_name(&row.item), cx),
        None => first.clone(),
    };
    let ends = kit::Ends {
        all: stay,
        first,
        last,
    };
    let more = rows.len() > shown;
    let drawn = rows.iter().take(shown);
    let mut drawn: Vec<_> = drawn.map(|row| file(this, row, &all, &p, cx)).collect();
    if more {
        drawn.push(further(this, &p, cx));
    }
    let nothing = drawn.is_empty().then(|| {
        let text = if count == 0 {
            "Files sent in a message show here."
        } else {
            "No file here is like that."
        };
        div()
            .id("chat-files-none")
            .role(Role::Label)
            .aria_label(text)
            .py(px(40.))
            .flex()
            .justify_center()
            .text_size(px(13.))
            .text_color(page.mu)
            .child(text)
    });
    let counted = match count {
        1 => format!("1 file {place}"),
        count => format!("{count} files {place}"),
    };
    let head = head(counted, &ends.first, &p, cx);
    let find = div()
        .flex_none()
        .px(px(20.))
        .pb(px(12.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(search_field(
            &search,
            "chat-files-search",
            "Search files",
            &page,
        ))
        .child(sorts);
    let found = Scroller::new("chat-files-list", Role::List, "Files", page.menu)
        .fill()
        .px(px(12.))
        .children(drawn)
        .children(nothing);
    let body = div()
        .h(window.viewport_size().height * 0.72)
        .min_h_0()
        // The soft edge of the list ends above the round corners.
        .pb(px(12.))
        .flex()
        .flex_col()
        .child(head)
        .child(find)
        .child(found);
    let shown = kit::Dialog {
        id: "chat-files-sheet",
        label: "Files".into(),
        width: 620.,
        top: 0.12,
        stays: this.files.over_page().is_some(),
    };
    Some(shown.show_under(&ends, body, &page, window, cx))
}

fn head(line: String, close: &FocusHandle, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let words = div().flex_1().min_w_0().child(title("Files", &page)).child(
        div()
            .truncate()
            .text_size(px(12.5))
            .line_height(relative(1.5))
            .text_color(page.mu)
            .child(line),
    );
    let close = ui::icon_button_sized("chat-files-close", "Close files", Icon::X, 15., p)
        .debug_selector(|| "chat-files-close".to_owned())
        .track_focus(close)
        .size(px(30.))
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_files(window, cx);
        }));
    div()
        .flex_none()
        .pl(px(20.))
        .pr(px(14.))
        .pt(px(16.))
        .pb(px(12.))
        .flex()
        .items_start()
        .gap(px(12.))
        .child(words)
        .child(close)
}

fn sorts(sheet: &Sheet, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let tabs = Sort::ALL.into_iter().zip(&sheet.sorts);
    let tabs = tabs.map(|(sort, focus)| {
        let name = sort.name();
        let id = SharedString::from(format!("chat-files-{}", name.to_lowercase()));
        segmented::tab(id, name, sort == sheet.sort, focus, Size::Large, p.mode)
            .flex_1()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(sheet) = this.files_sheet() {
                    (sheet.sort, sheet.shown) = (sort, PAGE);
                }
                cx.notify();
            }))
            .child(name)
    });
    let tabs: Vec<_> = tabs.collect();
    segmented::track("chat-files-kinds", "Kind", Size::Large, p.mode).children(tabs)
}

fn row_name(item: &Item) -> SharedString {
    format!("chat-file-{}", item.id).into()
}

fn file(
    this: &mut Workspace,
    row: &Row,
    all: &[Item],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let (item, message) = (row.item.clone(), row.message);
    let art = tile(this, &item, (36., 8.), &page, cx);
    let key = row_name(&item);
    let focus = this.sidebar.keyed(&key, cx);
    let label = format!("Open {}, {}", item.name, row.line);
    let frame = pressable(key, Role::Button, label, &focus, page.hov);
    let words = (item.name.to_string(), row.line.clone());
    let (open, others, saved) = (item.clone(), all.to_vec(), item.clone());
    let frame = faced(frame, art, words, &page)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.preview_among(&open, From::Chat(others.clone()), window, cx);
        }))
        .child(
            tool(
                SharedString::from(format!("chat-file-show-{}", item.id)),
                format!("Show {} in chat", item.name),
                (Icon::Chat, 14.),
                p,
                move |this, window, cx| {
                    this.close_files(window, cx);
                    this.go_to_message(message, window, cx);
                },
                cx,
            )
            .size(px(28.)),
        )
        .child(
            tool(
                SharedString::from(format!("chat-file-save-{}", item.id)),
                format!("Save {}", item.name),
                (Icon::Download, 14.),
                p,
                move |_, _, cx| Workspace::download(&saved, cx),
                cx,
            )
            .size(px(28.)),
        )
        .child(more(&item, &page, cx));
    file_keys(frame, &item, cx).into_any_element()
}

fn further(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let button = quiet_button(this, "chat-files-more", "Show more", None, p, cx);
    let button = button.on_click(cx.listener(|this, _, _, cx| {
        if let Some(sheet) = this.files_sheet() {
            sheet.shown += PAGE;
        }
        cx.notify();
    }));
    div()
        .flex()
        .justify_center()
        .child(button)
        .into_any_element()
}
