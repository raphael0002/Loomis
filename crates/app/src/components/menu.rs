//! Rows of a right-click menu: what it does with its picture in front; its key stands at the end.
use gpui_kit::{
    Action, SharedString,
    component::{Icon as Picture, menu::PopupMenuItem},
};

use crate::icons::Icon;

pub(crate) fn row(
    icon: Icon,
    label: impl Into<SharedString>,
    action: impl Action,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(Picture::empty().path(icon.path()))
        .action(Box::new(action))
}
