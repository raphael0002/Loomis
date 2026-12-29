//! Favourites and the groups people sort their channels into, by dragging and from the menus.
use client::{Shelf, shelf_of, shelve};
use domain::{CHANNEL_GROUPS_MAX, ChannelId, channel_group_name};
use gpui_kit::{Context, Div, FontWeight, Render, SharedString, Stateful, Window, div, prelude::*};
use protocol::{ChannelGroup, ChannelLayout, Op};
use uuid::Uuid;

use super::{Workspace, create::Pick};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        panel::Aim,
        picker::{Picker, Typed, Value},
        planning::plain,
    },
};

/// A channel being dragged, drawn under the pointer.
#[derive(Clone)]
pub(super) struct Dragged {
    pub(super) id: ChannelId,
    pub(super) name: String,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        div()
            .h(px(34.))
            .px(px(12.))
            .rounded(px(9.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
            .shadow(ui::hovered(&p))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.tx)
            .child(ui::icon(Icon::Grip, 13., page.mu))
            .child(self.name.clone())
    }
}

/// Where a dragged channel may land: on a shelf, or among the others, over another channel or
/// last.
type Spot = (Option<Shelf>, Option<ChannelId>);

/// A part of the list that takes a dragged channel.
pub(super) fn takes(
    part: Div,
    key: String,
    to: Spot,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let lit = tokens::page(p.mode).hov;
    part.id(SharedString::from(format!("chat-part-{key}")))
        .rounded(px(9.))
        .drag_over::<Dragged>(move |part, _, _, _| part.bg(lit))
        .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
            this.drop_channel(dragged.id, to, cx);
        }))
}

/// A row that takes a dragged channel over itself.
pub(super) fn over(
    row: Stateful<Div>,
    (shelf, channel): (Shelf, ChannelId),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let edge = page.acc;
    row.drag_over::<Dragged>(move |row, dragged, _, _| {
        if dragged.id == channel {
            row
        } else {
            row.border_color(edge)
        }
    })
    .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
        cx.stop_propagation();
        this.drop_channel(dragged.id, (Some(shelf), Some(channel)), cx);
    }))
}

/// What an empty group says.
pub(super) fn hint(page: &PageColors) -> Div {
    div()
        .px(px(10.))
        .py(px(4.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child("Drag channels and people here.")
}

/// Which way "Move up" and "Move down" go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Way {
    Up,
    Down,
}

impl Workspace {
    fn sort_channels(
        &mut self,
        said: impl Into<SharedString>,
        change: impl FnOnce(&mut ChannelLayout),
        cx: &mut Context<Self>,
    ) {
        let now = self.engine.model().channel_layout().clone();
        let mut layout = now.clone();
        change(&mut layout);
        if layout == now {
            return;
        }
        if let Some(step) = self.edit(vec![Op::SortChannels { layout }], cx) {
            self.show_undo(said, step, cx);
        }
    }

    fn drop_channel(&mut self, channel: ChannelId, (to, before): Spot, cx: &mut Context<Self>) {
        self.sort_channels(
            "Channel moved",
            |layout| {
                // Dropped on the part it is in already, it stays where it is.
                if before.is_some() || shelf_of(layout, channel) != to {
                    shelve(layout, channel, to, before);
                }
            },
            cx,
        );
    }

    pub(super) fn turn_favourite(&mut self, channel: ChannelId, cx: &mut Context<Self>) {
        let on = !self.engine.model().is_favourite(channel);
        let (said, to) = if on {
            ("Added to favourites", Some(Shelf::Favourites))
        } else {
            ("Removed from favourites", None)
        };
        self.sort_channels(said, |layout| shelve(layout, channel, to, None), cx);
    }

    /// The channel's neighbour on its shelf that way, and the one it would then stand over.
    pub(super) fn beside_channel(
        &self,
        channel: ChannelId,
        way: Way,
    ) -> Option<(Shelf, Option<ChannelId>)> {
        let model = self.engine.model();
        let layout = model.channel_layout();
        let shelf = shelf_of(layout, channel)?;
        let channels = match shelf {
            Shelf::Favourites => &layout.favourites,
            Shelf::Group(id) => &layout.groups.iter().find(|g| g.id == id)?.channels,
        };
        let at = channels.iter().position(|other| *other == channel)?;
        match way {
            Way::Up => Some((shelf, Some(*channels.get(at.checked_sub(1)?)?))),
            Way::Down => {
                channels.get(at + 1)?;
                Some((shelf, channels.get(at + 2).copied()))
            }
        }
    }

    pub(super) fn move_beside(&mut self, channel: ChannelId, way: Way, cx: &mut Context<Self>) {
        if let Some((shelf, before)) = self.beside_channel(channel, way) {
            let to = Some(shelf);
            self.sort_channels(
                "Channel moved",
                |layout| shelve(layout, channel, to, before),
                cx,
            );
        }
    }

    /// Which group `channel` goes to; a typed name makes one.
    pub(super) fn ask_group(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut choices, now) = {
            let model = self.engine.model();
            let layout = model.channel_layout();
            let groups = layout.groups.iter();
            let choices: Vec<_> = groups
                .map(|group| plain(group.name.clone(), Value::Shelf(Some(group.id))))
                .collect();
            let now = match shelf_of(layout, channel) {
                Some(Shelf::Group(id)) => Some(id),
                _ => None,
            };
            (choices, now)
        };
        if now.is_some() {
            choices.push(plain("No group", Value::Shelf(None)));
        }
        let now = now.map(|id| Value::Shelf(Some(id)));
        let typed = new_group();
        self.show_picker(Aim::Chat(Pick::Shelf(channel)), window, cx, |window, cx| {
            Picker::new("Move to a group", choices, now, window, cx).typed(typed)
        });
    }

    pub(super) fn group_picked(
        &mut self,
        channel: ChannelId,
        group: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        let to = group.map(Shelf::Group);
        self.sort_channels(
            "Channel moved",
            |layout| shelve(layout, channel, to, None),
            cx,
        );
    }

    pub(super) fn ask_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_picker(Aim::Chat(Pick::NewGroup), window, cx, |window, cx| {
            Picker::new("Name of the group", Vec::new(), None, window, cx).typed(new_group())
        });
    }

    /// Makes a group called `name`, with `channel` in it if there is one.
    pub(super) fn make_group(
        &mut self,
        name: &str,
        channel: Option<ChannelId>,
        cx: &mut Context<Self>,
    ) {
        let Ok(name) = channel_group_name(name) else {
            return;
        };
        let groups = self.engine.model().channel_layout().groups.len();
        if groups >= CHANNEL_GROUPS_MAX {
            let text = format!("There can be at most {CHANNEL_GROUPS_MAX} groups.");
            return self.show_toast(text, cx);
        }
        let id = Uuid::now_v7();
        let make = |layout: &mut ChannelLayout| {
            layout.groups.push(ChannelGroup {
                id,
                name: name.to_owned(),
                channels: Vec::new(),
            });
            if let Some(channel) = channel {
                shelve(layout, channel, Some(Shelf::Group(id)), None);
            }
        };
        self.sort_channels(format!("{name} added"), make, cx);
    }

    fn group_name(&self, id: Uuid) -> Option<String> {
        let model = self.engine.model();
        let group = model.channel_layout().groups.iter().find(|g| g.id == id);
        group.map(|group| group.name.clone())
    }

    pub(super) fn ask_group_name(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.group_name(id) else {
            return;
        };
        let typed = Typed {
            offer: std::rc::Rc::new(|query| {
                let name = channel_group_name(query).ok()?;
                Some(format!("Call it \u{201c}{name}\u{201d}"))
            }),
            hint: "Type a name.",
        };
        self.show_picker(Aim::Chat(Pick::GroupName(id)), window, cx, |window, cx| {
            Picker::new("Name of the group", Vec::new(), None, window, cx)
                .typed(typed)
                .holding(name, window, cx)
        });
    }

    pub(super) fn name_group(&mut self, id: Uuid, name: &str, cx: &mut Context<Self>) {
        let Ok(name) = channel_group_name(name) else {
            return;
        };
        let rename = |layout: &mut ChannelLayout| {
            if let Some(group) = layout.groups.iter_mut().find(|group| group.id == id) {
                name.clone_into(&mut group.name);
            }
        };
        self.sort_channels("Group renamed", rename, cx);
    }

    /// Takes a group away; its channels go back among the others.
    pub(super) fn remove_group(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.group_name(id) else {
            return;
        };
        let remove = |layout: &mut ChannelLayout| layout.groups.retain(|group| group.id != id);
        self.sort_channels(format!("{name} removed. Its channels stay"), remove, cx);
        // The button that had the keyboard went with it.
        self.focus_chat(window, cx);
    }
}

fn new_group() -> Typed {
    Typed {
        offer: std::rc::Rc::new(|query| {
            let name = channel_group_name(query).ok()?;
            Some(format!("New group \u{201c}{name}\u{201d}"))
        }),
        hint: "Type a name to make a new group.",
    }
}
