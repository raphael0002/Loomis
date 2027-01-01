//! Every workspace action, registered once: its name in Ctrl+K, its shortcuts and where they
//! work. `bind_keys` and the palette both read this table.
use gpui_kit::{Action, KeyBinding};

use crate::keys;

use super::{
    AddExpense, AddRate, AddSubscription, ArchiveIssue, ArchivePerson, ArchiveProject,
    ArchiveSprint, AttachFile, ChangeCurrency, ChangeProjectColor, ChangeProjectRole, ChangeRole,
    ChangeTimeZone, CheckForUpdates, ChooseAll, ClearFilters, ColumnLeft, ColumnRight,
    CommentOnIssue, CompleteSprint, ConnectRepository, CopyBranch, CopyInvite, CreateIssue,
    CreateProject, DeleteComment, DeleteView, DisconnectRepository, Dismiss, EditComment,
    EditDescription, EditSprint, ExportProfit, FocusNext, FocusPrevious, FoldAll, FullCall, GoBack,
    GoForward, GroupBy, ImportTasks, InvitePeople, LogTime, MoveDown, MoveLeft, MoveRight, MoveUp,
    NewMilestone, NewRelease, NewSprint, NextIssue, NextProject, OpenBacklog, OpenBudget, OpenChat,
    OpenDocs, OpenFilter, OpenGithub, OpenHome, OpenInbox, OpenInsights, OpenMilestones,
    OpenMyIssues, OpenPalette, OpenPeople, OpenRates, OpenRepeat, OpenReports, OpenSprints,
    OpenSubscriptions, OpenTimeline, OpenTimesheet, OpenTriage, OpenWork, OrderBy, PageDown,
    PageEnd, PageStart, PageUp, PasteFiles, PickAssignee, PickCycle, PickDue, PickEstimate,
    PickLabels, PickMilestone, PickParent, PickPriority, PickRelease, PickStart, PickStatus,
    PreviousIssue, PreviousProject, Project1, Project2, Project3, Project4, Project5, Project6,
    Project7, Project8, Project9, PurgeIssue, ReactToComment, ReadAll, RemoveExpense, RemoveRate,
    RenameProject, ReplyToComment, RestoreProject, SaveAsTemplate, SaveView, SendToTriage,
    SetBilling, SetHoursBudget, SetMilestoneTarget, SetMoneyBudget, SetProjectDates,
    SetProjectHealth, SetProjectLead, StartSprint, ToggleArchived, ToggleAutoTimer, ToggleCall,
    ToggleChosen, ToggleDone, ToggleExpenseBillable, ToggleFinance, ToggleLayout, ToggleMicrophone,
    TogglePin, ToggleRead, ToggleSidebar, ToggleSound, ToggleTheme, ToggleTimer, TriageAccept,
    TriageDecline, Undo, WithdrawWeek, ZoomIn, ZoomOut, ZoomReset,
    chat::{
        self, CopyMessageLink, MakeTask, MarkDecision, MessageMenu, NewChannel, NewMessage,
        OpenDecisions, PinMessage, ReplyInThread, SaveMessage, SearchMessages, ShareMessage,
        ToggleDetails, UnreadFromHere, WriteMessage,
    },
    status::{
        AppearOffline, BeAutomatic, BeAway, QuietHalfHour, QuietHour, QuietTomorrow, QuietTwoHours,
        QuietUntil, WriteStatus,
    },
};

/// Where a command's keys work.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Scope {
    /// Anywhere in the workspace, text fields included.
    Anywhere,
    /// Outside text fields, as single keys must be.
    Free,
    /// In Settings, outside its fields.
    People,
    /// On the Inbox, outside its fields.
    Inbox,
    /// On Time & budget, outside its fields.
    Budget,
    /// On Insights, outside its fields.
    Insights,
    /// On GitHub, outside its fields.
    Github,
    /// On a focused comment in an issue's thread.
    Comment,
    /// On a message with the keyboard in the chat.
    Message,
    /// On a project's Triage page, outside its fields.
    Triage,
}

pub(super) struct Command {
    pub(super) name: &'static str,
    /// All are bound; the palette shows the first.
    pub(super) keys: &'static [&'static str],
    scope: Scope,
    /// Shown in Ctrl+K; keys that only move focus are not.
    pub(super) listed: bool,
    pub(super) action: fn() -> Box<dyn Action>,
    bind: fn(&'static str, Option<&str>) -> KeyBinding,
}

macro_rules! command {
    ($name:literal, $action:expr, [$($key:literal),*], scope: $scope:ident, listed: $listed:literal) => {
        Command {
            name: $name,
            keys: &[$($key),*],
            scope: Scope::$scope,
            listed: $listed,
            action: || Box::new($action),
            bind: |keys, context| keys::bind(keys, $action, context),
        }
    };
}

pub(super) static COMMANDS: [Command; 167] = [
    command!("Create task", CreateIssue, ["c"], scope: Free, listed: true),
    command!("Import tasks", ImportTasks, ["alt-i"], scope: Free, listed: true),
    command!("Create project", CreateProject, ["ctrl-shift-n"], scope: Anywhere, listed: true),
    command!("Change status", PickStatus, ["s"], scope: Free, listed: true),
    command!("Change priority", PickPriority, ["p"], scope: Free, listed: true),
    command!("Change assignee", PickAssignee, ["a"], scope: Free, listed: true),
    command!("Edit description", EditDescription, ["e"], scope: Free, listed: true),
    command!("Change labels", PickLabels, ["l"], scope: Free, listed: true),
    command!("Change start date", PickStart, ["alt-d"], scope: Free, listed: true),
    command!("Change due date", PickDue, ["d"], scope: Free, listed: true),
    command!("Change estimate", PickEstimate, ["shift-e"], scope: Free, listed: true),
    command!("Set parent task", PickParent, ["alt-p"], scope: Free, listed: true),
    command!("Set milestone", PickMilestone, ["shift-m"], scope: Free, listed: true),
    command!("Set release", PickRelease, ["shift-v"], scope: Free, listed: true),
    command!("Set sprint", PickCycle, ["shift-c"], scope: Free, listed: true),
    command!("Attach file", AttachFile, ["shift-a"], scope: Free, listed: true),
    command!("Paste files", PasteFiles, ["ctrl-v"], scope: Free, listed: true),
    command!("Delete or restore task", ArchiveIssue, ["ctrl-delete"], scope: Free, listed: true),
    command!("Delete task for good", PurgeIssue, ["shift-delete"], scope: Free, listed: true),
    command!("Mark done or reopen", ToggleDone, ["shift-d"], scope: Free, listed: true),
    command!("Show or hide archived tasks", ToggleArchived, ["alt-a"], scope: Free, listed: true),
    command!("Start or stop the timer", ToggleTimer, ["t"], scope: Free, listed: true),
    command!("Log time", LogTime, ["shift-t"], scope: Free, listed: true),
    command!("Turn auto timer on or off", ToggleAutoTimer, ["alt-t"], scope: Free, listed: true),
    command!("Comment", CommentOnIssue, ["m"], scope: Free, listed: true),
    command!("Select task", ToggleChosen, ["x"], scope: Free, listed: true),
    command!("Select all tasks", ChooseAll, ["ctrl-a"], scope: Free, listed: true),
    command!("Fold or unfold all groups", FoldAll, ["z"], scope: Free, listed: true),
    command!("Switch between list and board", ToggleLayout, ["ctrl-b"], scope: Free, listed: true),
    command!("Filter tasks", OpenFilter, ["f"], scope: Free, listed: true),
    command!("Clear filters", ClearFilters, ["shift-f"], scope: Free, listed: true),
    command!("Group tasks by", GroupBy, ["shift-g"], scope: Free, listed: true),
    command!("Order tasks by", OrderBy, ["shift-o"], scope: Free, listed: true),
    command!("Save view", SaveView, ["ctrl-shift-v"], scope: Free, listed: true),
    command!("Delete view", DeleteView, ["ctrl-shift-delete"], scope: Free, listed: true),
    command!("Undo", Undo, ["ctrl-z"], scope: Free, listed: true),
    command!("Next task", NextIssue, ["j", "down"], scope: Free, listed: true),
    command!("Previous task", PreviousIssue, ["k", "up"], scope: Free, listed: true),
    command!("Column to the left", ColumnLeft, ["left"], scope: Free, listed: false),
    command!("Column to the right", ColumnRight, ["right"], scope: Free, listed: false),
    command!("Page up", PageUp, ["pageup"], scope: Free, listed: false),
    command!("Page down", PageDown, ["pagedown"], scope: Free, listed: false),
    command!("Top of the page", PageStart, ["home"], scope: Free, listed: false),
    command!("End of the page", PageEnd, ["end"], scope: Free, listed: false),
    command!("Move task up", MoveUp, ["ctrl-up"], scope: Free, listed: true),
    command!("Move task down", MoveDown, ["ctrl-down"], scope: Free, listed: true),
    command!("Move task to the left column", MoveLeft, ["ctrl-left"], scope: Free, listed: true),
    command!("Move task to the right column", MoveRight, ["ctrl-right"], scope: Free, listed: true),
    command!("Close", Dismiss, ["escape"], scope: Anywhere, listed: false),
    command!("Next control", FocusNext, ["tab"], scope: Anywhere, listed: false),
    command!("Previous control", FocusPrevious, ["shift-tab"], scope: Anywhere, listed: false),
    command!("Open command palette", OpenPalette, ["ctrl-k"], scope: Anywhere, listed: false),
    command!("Go back", GoBack, ["alt-left"], scope: Anywhere, listed: true),
    command!("Go forward", GoForward, ["alt-right"], scope: Anywhere, listed: true),
    command!("Switch light or dark theme", ToggleTheme, ["ctrl-shift-l"], scope: Anywhere, listed: true),
    command!("Zoom in", ZoomIn, ["ctrl-="], scope: Anywhere, listed: true),
    command!("Zoom out", ZoomOut, ["ctrl--"], scope: Anywhere, listed: true),
    command!("Actual size", ZoomReset, ["ctrl-0"], scope: Anywhere, listed: true),
    command!("Full screen of the call", FullCall, ["f11"], scope: Anywhere, listed: true),
    command!("Pin or unpin", TogglePin, ["shift-p"], scope: Free, listed: true),
    command!("Show or hide the sidebar", ToggleSidebar, ["ctrl-\\"], scope: Anywhere, listed: true),
    command!("Next project", NextProject, ["ctrl-alt-right"], scope: Anywhere, listed: true),
    command!("Previous project", PreviousProject, ["ctrl-alt-left"], scope: Anywhere, listed: true),
    command!("Go to project 1", Project1, ["ctrl-1"], scope: Anywhere, listed: false),
    command!("Go to project 2", Project2, ["ctrl-2"], scope: Anywhere, listed: false),
    command!("Go to project 3", Project3, ["ctrl-3"], scope: Anywhere, listed: false),
    command!("Go to project 4", Project4, ["ctrl-4"], scope: Anywhere, listed: false),
    command!("Go to project 5", Project5, ["ctrl-5"], scope: Anywhere, listed: false),
    command!("Go to project 6", Project6, ["ctrl-6"], scope: Anywhere, listed: false),
    command!("Go to project 7", Project7, ["ctrl-7"], scope: Anywhere, listed: false),
    command!("Go to project 8", Project8, ["ctrl-8"], scope: Anywhere, listed: false),
    command!("Go to project 9", Project9, ["ctrl-9"], scope: Anywhere, listed: false),
    command!("Settings", OpenPeople, ["ctrl-shift-m"], scope: Anywhere, listed: true),
    command!("Check for updates", CheckForUpdates, ["g u"], scope: Free, listed: true),
    command!("Invite people", InvitePeople, ["i"], scope: People, listed: true),
    command!("Change role", ChangeRole, ["r"], scope: People, listed: false),
    command!("Change project role", ChangeProjectRole, ["shift-r"], scope: People, listed: true),
    command!("Archive or restore member", ArchivePerson, ["shift-delete"], scope: People, listed: false),
    command!("Copy invite", CopyInvite, ["shift-c"], scope: People, listed: false),
    command!("Give or take finance access", ToggleFinance, ["f"], scope: People, listed: false),
    command!("Change the workspace time zone", ChangeTimeZone, ["shift-z"], scope: People, listed: true),
    command!("Reply", ReplyToComment, ["r"], scope: Comment, listed: false),
    command!("React", ReactToComment, ["shift-r"], scope: Comment, listed: false),
    command!("Edit comment", EditComment, ["e"], scope: Comment, listed: false),
    command!("Delete comment", DeleteComment, ["shift-delete"], scope: Comment, listed: false),
    command!("Home", OpenHome, ["g h"], scope: Free, listed: true),
    command!("Notifications", OpenInbox, ["g i"], scope: Free, listed: true),
    command!("Chat", OpenChat, ["g c"], scope: Free, listed: true),
    command!("Decision log", OpenDecisions, ["g l"], scope: Free, listed: true),
    command!("My tasks", OpenMyIssues, ["g m"], scope: Free, listed: true),
    command!("Timesheet", OpenTimesheet, ["g t"], scope: Free, listed: true),
    command!("Withdraw the week sent for approval", WithdrawWeek, ["alt-w"], scope: Free, listed: true),
    command!("Reports", OpenReports, ["g r"], scope: Free, listed: true),
    command!("People", OpenWork, ["g p"], scope: Free, listed: true),
    command!("Mark read or unread", ToggleRead, ["u"], scope: Inbox, listed: false),
    command!("New message", NewMessage, ["n"], scope: Inbox, listed: true),
    command!("New channel", NewChannel, ["shift-n"], scope: Inbox, listed: true),
    command!("Join or leave the call", ToggleCall, ["ctrl-shift-j"], scope: Anywhere, listed: true),
    command!("Mute or unmute your microphone", ToggleMicrophone, ["ctrl-shift-u"], scope: Anywhere, listed: true),
    command!("Turn the sound of the call off or on", ToggleSound, ["ctrl-shift-d"], scope: Anywhere, listed: true),
    command!("Write a message", WriteMessage, ["m"], scope: Inbox, listed: true),
    command!("Search messages", SearchMessages, ["/"], scope: Inbox, listed: true),
    command!("Show or hide channel details", ToggleDetails, ["i"], scope: Inbox, listed: true),
    command!("Make a task from the message", MakeTask, ["t"], scope: Message, listed: false),
    command!("Save the message", SaveMessage, ["s"], scope: Message, listed: false),
    command!("Pin the message", PinMessage, ["p"], scope: Message, listed: false),
    command!("Mark as a decision", MarkDecision, ["d"], scope: Message, listed: false),
    command!("Reply in a thread", ReplyInThread, ["h"], scope: Message, listed: false),
    command!("Mark unread from the message", UnreadFromHere, ["u"], scope: Message, listed: false),
    command!("Forward the message", ShareMessage, ["shift-s"], scope: Message, listed: false),
    command!("Copy the message link", CopyMessageLink, ["ctrl-shift-c"], scope: Message, listed: false),
    command!("Message menu", MessageMenu, ["shift-f10"], scope: Message, listed: false),
    command!("Mark all notifications read", ReadAll, ["shift-u"], scope: Inbox, listed: true),
    command!("Time & budget", OpenBudget, ["ctrl-shift-b"], scope: Anywhere, listed: true),
    command!("Rates and budgets", OpenRates, ["g f"], scope: Free, listed: true),
    command!("Set the hours budget", SetHoursBudget, ["h"], scope: Budget, listed: true),
    command!("Set the money budget", SetMoneyBudget, ["m"], scope: Budget, listed: true),
    command!("Add a rate", AddRate, ["r"], scope: Budget, listed: true),
    command!("Remove rate", RemoveRate, ["shift-delete"], scope: Budget, listed: false),
    command!("Change the workspace currency", ChangeCurrency, ["shift-c"], scope: Budget, listed: true),
    command!("Add an expense", AddExpense, ["e"], scope: Budget, listed: true),
    command!("Remove expense", RemoveExpense, ["delete"], scope: Budget, listed: false),
    command!("Mark expense billable or not", ToggleExpenseBillable, ["shift-b"], scope: Budget, listed: false),
    command!("Set the project billing", SetBilling, ["b"], scope: Budget, listed: true),
    command!("Export profitability", ExportProfit, ["shift-x"], scope: Budget, listed: true),
    command!("Subscriptions", OpenSubscriptions, ["g n"], scope: Free, listed: true),
    command!("Add a subscription", AddSubscription, ["g shift-n"], scope: Free, listed: true),
    command!("Insights", OpenInsights, ["ctrl-shift-i"], scope: Anywhere, listed: true),
    command!("Rename project", RenameProject, ["alt-r"], scope: Free, listed: true),
    command!("Change project colour", ChangeProjectColor, ["alt-shift-c"], scope: Free, listed: true),
    command!("Set project lead", SetProjectLead, ["alt-l"], scope: Free, listed: true),
    command!("Set project health", SetProjectHealth, ["alt-h"], scope: Free, listed: true),
    command!("Archive project", ArchiveProject, ["alt-shift-delete"], scope: Free, listed: true),
    command!("Restore a project", RestoreProject, ["alt-shift-r"], scope: Free, listed: true),
    command!("Set the project dates", SetProjectDates, ["d"], scope: Insights, listed: true),
    command!("Set a milestone's target date", SetMilestoneTarget, ["alt-m"], scope: Free, listed: true),
    command!("GitHub", OpenGithub, ["ctrl-shift-g"], scope: Anywhere, listed: true),
    command!("Connect a GitHub repo", ConnectRepository, ["n"], scope: Github, listed: true),
    command!("Disconnect repo", DisconnectRepository, ["shift-delete"], scope: Github, listed: false),
    command!("Copy branch name", CopyBranch, ["ctrl-shift-.", "shift-b"], scope: Free, listed: true),
    command!("Triage", OpenTriage, ["g q"], scope: Free, listed: true),
    command!("Timeline", OpenTimeline, ["g a"], scope: Free, listed: true),
    command!("Milestones and releases", OpenMilestones, ["g e"], scope: Free, listed: true),
    command!("New milestone", NewMilestone, ["alt-shift-m"], scope: Free, listed: true),
    command!("New release", NewRelease, ["alt-shift-v"], scope: Free, listed: true),
    command!("Docs", OpenDocs, ["g d"], scope: Free, listed: true),
    command!("Sprints", OpenSprints, ["g s"], scope: Free, listed: true),
    command!("Create sprint", NewSprint, ["alt-shift-s"], scope: Free, listed: true),
    command!("Start sprint", StartSprint, ["alt-s"], scope: Free, listed: true),
    command!("Remove sprint", ArchiveSprint, ["alt-delete"], scope: Free, listed: true),
    command!("Edit sprint", EditSprint, ["alt-e"], scope: Free, listed: true),
    command!("Complete sprint", CompleteSprint, ["alt-c"], scope: Free, listed: true),
    command!("Backlog", OpenBacklog, ["g b"], scope: Free, listed: true),
    command!("Accept from Triage", TriageAccept, ["enter"], scope: Triage, listed: false),
    command!("Decline from Triage", TriageDecline, ["shift-delete"], scope: Triage, listed: false),
    command!("Repeat a template", OpenRepeat, ["r"], scope: Triage, listed: true),
    command!("Send to Triage", SendToTriage, ["ctrl-shift-t"], scope: Free, listed: true),
    command!("Save as template", SaveAsTemplate, ["ctrl-alt-t"], scope: Free, listed: true),
    command!("Do not disturb 30 min", QuietHalfHour, ["q 3"], scope: Free, listed: true),
    command!("Do not disturb 1 h", QuietHour, ["q 1"], scope: Free, listed: true),
    command!("Do not disturb 2 h", QuietTwoHours, ["q 2"], scope: Free, listed: true),
    command!("Do not disturb until tomorrow", QuietTomorrow, ["q t"], scope: Free, listed: true),
    command!("Do not disturb until…", QuietUntil, ["q u"], scope: Free, listed: true),
    command!("Set yourself as away", BeAway, ["q w"], scope: Free, listed: true),
    command!("Appear offline", AppearOffline, ["q o"], scope: Free, listed: true),
    command!("Set your status to automatic", BeAutomatic, ["q a"], scope: Free, listed: true),
    command!("Write what you are up to", WriteStatus, ["q s"], scope: Free, listed: true),
];

/// The commands Settings lists under each heading; every other listed one is under Tasks.
const HEADINGS: [(&str, &[&str]); 6] = [
    (
        "Your status",
        &[
            "Do not disturb 30 min",
            "Do not disturb 1 h",
            "Do not disturb 2 h",
            "Do not disturb until tomorrow",
            "Do not disturb until…",
            "Set yourself as away",
            "Appear offline",
            "Set your status to automatic",
            "Write what you are up to",
        ],
    ),
    (
        "Go to",
        &[
            "Home",
            "Notifications",
            "Chat",
            "My tasks",
            "Timesheet",
            "Reports",
            "Insights",
            "People",
            "Settings",
            "Check for updates",
            "Backlog",
            "Sprints",
            "Timeline",
            "Milestones and releases",
            "Docs",
            "Triage",
            "GitHub",
            "Time & budget",
            "Rates and budgets",
            "Subscriptions",
            "Go back",
            "Go forward",
            "Next project",
            "Previous project",
        ],
    ),
    (
        "View",
        &[
            "Switch between list and board",
            "Filter tasks",
            "Clear filters",
            "Group tasks by",
            "Order tasks by",
            "Save view",
            "Delete view",
            "Fold or unfold all groups",
            "Show or hide archived tasks",
            "Show or hide the sidebar",
            "Pin or unpin",
            "Switch light or dark theme",
            "Zoom in",
            "Zoom out",
            "Actual size",
        ],
    ),
    (
        "Calls",
        &[
            "Join or leave the call",
            "Mute or unmute your microphone",
            "Turn the sound of the call off or on",
        ],
    ),
    (
        "Projects and sprints",
        &[
            "Create project",
            "Rename project",
            "Change project colour",
            "Set project lead",
            "Set project health",
            "Set the project dates",
            "New milestone",
            "New release",
            "Set a milestone's target date",
            "Archive project",
            "Restore a project",
            "Create sprint",
            "Start sprint",
            "Edit sprint",
            "Complete sprint",
            "Remove sprint",
        ],
    ),
    (
        "Money and workspace",
        &[
            "Set the hours budget",
            "Set the money budget",
            "Add a rate",
            "Add an expense",
            "Add a subscription",
            "Set the project billing",
            "Export profitability",
            "Change the workspace currency",
            "Change the workspace time zone",
            "Invite people",
            "Change project role",
            "Connect a GitHub repo",
        ],
    ),
];

/// Every command Ctrl+K lists, under its heading.
pub(super) fn by_heading() -> Vec<(&'static str, Vec<&'static Command>)> {
    let listed = || COMMANDS.iter().filter(|command| command.listed);
    let named = |name: &str| HEADINGS.iter().any(|(_, names)| names.contains(&name));
    let tasks = listed().filter(|command| !named(command.name)).collect();
    let mut headings = vec![("Tasks", tasks)];
    headings.extend(HEADINGS.iter().map(|(heading, names)| {
        let commands = names
            .iter()
            .filter_map(|name| listed().find(|command| command.name == *name));
        (*heading, commands.collect())
    }));
    headings
}

impl Command {
    /// Whether it is only for people who may create projects.
    pub(super) fn creates_project(&self) -> bool {
        (self.action)().partial_eq(&CreateProject)
    }

    /// The one page its keys work on, or `None` for more than one.
    pub(super) const fn page(&self) -> Option<&'static str> {
        match self.scope {
            Scope::Anywhere | Scope::Free | Scope::Comment | Scope::Message => None,
            Scope::People => Some("In Settings"),
            Scope::Inbox => Some("In Notifications"),
            Scope::Budget => Some("In Time & budget"),
            Scope::Insights => Some("In Insights"),
            Scope::Github => Some("In GitHub"),
            Scope::Triage => Some("In Triage"),
        }
    }
}

/// Every binding in the table, each in the context its scope names: `anywhere` is the
/// workspace's, `comment` a focused comment's. Single keys never fire while typing.
pub(super) fn bindings(anywhere: &str, comment: &str) -> Vec<KeyBinding> {
    COMMANDS
        .iter()
        .flat_map(|command| {
            let context = match command.scope {
                Scope::Anywhere => anywhere,
                Scope::Comment => comment,
                Scope::Message => chat::MESSAGE,
                Scope::Free => "Workspace && !Input && !SettingsDialog",
                Scope::People => "People && !Input && !SettingsDialog",
                Scope::Inbox => "Inbox && !Input && !SettingsDialog",
                Scope::Budget => "Budget && !Input && !SettingsDialog",
                Scope::Insights => "(Insights || Reports) && !Input && !SettingsDialog",
                Scope::Github => "Github && !Input && !SettingsDialog",
                Scope::Triage => "Triage && !Input && !SettingsDialog",
            };
            command
                .keys
                .iter()
                .map(move |keys| (command.bind)(keys, Some(context)))
        })
        .collect()
}

#[cfg(test)]
mod tests;
