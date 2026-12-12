//! Every workspace action, registered once: its name in Ctrl+K, its shortcuts and where they
//! work. `bind_keys` and the palette both read this table.
use gpui_kit::{Action, KeyBinding};

use super::{
    ClearFilters, ColumnLeft, ColumnRight, CreateIssue, CreateProject, DeleteView, Dismiss,
    EditDescription, FilePin, FocusNext, FocusPrevious, GroupBy, MoveDown, MoveLeft, MoveRight,
    MoveUp, NextIssue, NextProject, OpenFilter, OpenPalette, OrderBy, PickAssignee, PickPriority,
    PickStatus, PinToSidebar, PreviousIssue, PreviousProject, Project1, Project2, Project3,
    Project4, Project5, Project6, Project7, Project8, Project9, SaveView, ToggleChosen,
    ToggleLayout, ToggleSidebar, Undo,
};

pub(super) struct Command {
    pub(super) name: &'static str,
    /// All are bound; the palette shows the first.
    pub(super) keys: &'static [&'static str],
    /// Bound only outside text fields, as single keys must be.
    free: bool,
    /// Shown in Ctrl+K; keys that only move focus are not.
    pub(super) listed: bool,
    pub(super) action: fn() -> Box<dyn Action>,
    bind: fn(&'static str, Option<&str>) -> KeyBinding,
}

macro_rules! command {
    ($name:literal, $action:expr, [$($key:literal),*], free: $free:literal, listed: $listed:literal) => {
        Command {
            name: $name,
            keys: &[$($key),*],
            free: $free,
            listed: $listed,
            action: || Box::new($action),
            bind: |keys, context| KeyBinding::new(keys, $action, context),
        }
    };
}

pub(super) static COMMANDS: [Command; 41] = [
    command!("Create issue", CreateIssue, ["c"], free: true, listed: true),
    command!("Create project", CreateProject, ["ctrl-shift-n"], free: false, listed: true),
    command!("Change status", PickStatus, ["s"], free: true, listed: true),
    command!("Change priority", PickPriority, ["p"], free: true, listed: true),
    command!("Change assignee", PickAssignee, ["a"], free: true, listed: true),
    command!("Edit description", EditDescription, ["e"], free: true, listed: true),
    command!("Select issue", ToggleChosen, ["x"], free: true, listed: true),
    command!("Switch between list and board", ToggleLayout, ["ctrl-b"], free: true, listed: true),
    command!("Filter issues", OpenFilter, ["f"], free: true, listed: true),
    command!("Clear filters", ClearFilters, ["shift-f"], free: true, listed: true),
    command!("Group issues by", GroupBy, ["shift-g"], free: true, listed: true),
    command!("Order issues by", OrderBy, ["shift-o"], free: true, listed: true),
    command!("Save view", SaveView, ["ctrl-shift-v"], free: true, listed: true),
    command!("Delete view", DeleteView, ["ctrl-shift-delete"], free: true, listed: true),
    command!("Undo", Undo, ["ctrl-z"], free: true, listed: true),
    command!("Next issue", NextIssue, ["j", "down"], free: true, listed: true),
    command!("Previous issue", PreviousIssue, ["k", "up"], free: true, listed: true),
    command!("Column to the left", ColumnLeft, ["h", "left"], free: true, listed: false),
    command!("Column to the right", ColumnRight, ["l", "right"], free: true, listed: false),
    command!("Move issue up", MoveUp, ["ctrl-up"], free: true, listed: true),
    command!("Move issue down", MoveDown, ["ctrl-down"], free: true, listed: true),
    command!("Move issue to the left column", MoveLeft, ["ctrl-left"], free: true, listed: true),
    command!("Move issue to the right column", MoveRight, ["ctrl-right"], free: true, listed: true),
    command!("Close", Dismiss, ["escape"], free: false, listed: false),
    command!("Next control", FocusNext, ["tab"], free: false, listed: false),
    command!("Previous control", FocusPrevious, ["shift-tab"], free: false, listed: false),
    command!("Open command palette", OpenPalette, ["ctrl-k"], free: false, listed: false),
    command!("Pin to the sidebar", PinToSidebar, ["shift-p"], free: true, listed: true),
    command!("Move pin to a folder", FilePin, ["ctrl-shift-p"], free: true, listed: true),
    command!("Show or hide the sidebar", ToggleSidebar, ["ctrl-\\"], free: false, listed: true),
    command!("Next project", NextProject, ["ctrl-alt-right"], free: false, listed: true),
    command!("Previous project", PreviousProject, ["ctrl-alt-left"], free: false, listed: true),
    command!("Go to project 1", Project1, ["ctrl-1"], free: false, listed: false),
    command!("Go to project 2", Project2, ["ctrl-2"], free: false, listed: false),
    command!("Go to project 3", Project3, ["ctrl-3"], free: false, listed: false),
    command!("Go to project 4", Project4, ["ctrl-4"], free: false, listed: false),
    command!("Go to project 5", Project5, ["ctrl-5"], free: false, listed: false),
    command!("Go to project 6", Project6, ["ctrl-6"], free: false, listed: false),
    command!("Go to project 7", Project7, ["ctrl-7"], free: false, listed: false),
    command!("Go to project 8", Project8, ["ctrl-8"], free: false, listed: false),
    command!("Go to project 9", Project9, ["ctrl-9"], free: false, listed: false),
];

/// Every binding in the table, in the workspace context.
pub(super) fn bindings(context: &str, free: &str) -> Vec<KeyBinding> {
    COMMANDS
        .iter()
        .flat_map(|command| {
            let context = if command.free { free } else { context };
            command
                .keys
                .iter()
                .map(move |keys| (command.bind)(keys, Some(context)))
        })
        .collect()
}

/// `ctrl-shift-n` → `Ctrl+Shift+N`, as the palette and accessible names show it.
pub(super) fn key_label(keys: &str) -> String {
    keys.split('-')
        .map(|part| match part {
            "ctrl" => "Ctrl".to_owned(),
            "shift" => "Shift".to_owned(),
            "alt" => "Alt".to_owned(),
            "escape" => "Esc".to_owned(),
            "delete" => "Delete".to_owned(),
            "up" => "↑".to_owned(),
            "down" => "↓".to_owned(),
            "left" => "←".to_owned(),
            "right" => "→".to_owned(),
            "tab" => "Tab".to_owned(),
            key => key.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests;
