//! The signed-in window: sidebar, issue list, offline banner and toasts. Views and view state
//! only; rules come from `domain`, every write goes through the engine.
mod aside;
mod backlog;
mod board;
mod budget;
mod call;
mod chat;
mod commands;
mod confirm;
mod conversation;
mod crop;
mod docs;
mod emoji;
mod files;
mod github;
mod history;
mod home;
mod import;
mod inbox;
mod insights;
mod list;
mod mention;
mod menu;
mod milestones;
mod mine;
mod new_emoji;
mod new_issue;
mod new_project;
mod pager;
mod palette;
mod panel;
mod people;
mod picker;
use picker::{field, month};
mod pins;
mod planning;
pub(crate) use planning::moment;
mod portraits;
mod project_header;
mod project_menu;
mod prompt;
mod reports;
mod scroll;
mod second_step;
mod shapes;
mod sidebar;
mod sprints;
mod status;
mod subscriptions;
mod team;
mod thread;
mod time;
mod time_zone;
mod timeline;
mod timesheet;
mod title_bar;
mod triage;
mod unsaved;
mod updates;
mod view_bar;
mod workspaces;

use crate::keys::{self, hint};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::Duration,
};

use crate::scale::px;
use client::{Connection, Engine, EngineError, Prefs, Status, Trouble};
use domain::{
    Action, IssueId, Layout, Level, MilestoneKind, Permission, PlanItem, ProjectId, RepoId, Target,
    TemplateId, can, loggable,
};
use gpui_kit::component::{
    Sizable as _,
    button::{ButtonCustomVariant, ButtonVariants as _},
};
use gpui_kit::{
    AnyView, AnyWindowHandle, App, ClickEvent, ElementId, Entity, EventEmitter, FocusHandle,
    KeyBinding, MouseButton, MouseMoveEvent, Role, SharedString, Task, Window, actions, div,
    prelude::*,
};
use protocol::{
    InvitationState, IssuePatch, LinkState, MyWorkspace, Needs, Op, PlanDates, RejectCode, Set,
};

use crate::{icons::Icon, motion, spots, theme, tray, ui, ui::pictures, ui::tokens};
use list::IssueList;
use new_project::{NewProject, Submitted};

actions!(
    loomis,
    [
        CreateProject,
        CreateWorkspace,
        CreateIssue,
        Dismiss,
        NextIssue,
        PreviousIssue,
        PageUp,
        PageDown,
        PageStart,
        PageEnd,
        FocusNext,
        FocusPrevious,
        PickStatus,
        PickPriority,
        PickAssignee,
        EditDescription,
        ToggleLayout,
        ColumnLeft,
        ColumnRight,
        MoveUp,
        MoveDown,
        MoveLeft,
        MoveRight,
        OpenFilter,
        ClearFilters,
        ToggleChosen,
        ChooseAll,
        FoldAll,
        Undo,
        GroupBy,
        OrderBy,
        SaveView,
        DeleteView,
        OpenPalette,
        LogOut,
        ToggleSidebar,
        TogglePin,
        NextProject,
        PreviousProject,
        Project1,
        Project2,
        Project3,
        Project4,
        Project5,
        Project6,
        Project7,
        Project8,
        Project9,
        OpenPeople,
        CheckForUpdates,
        OpenRates,
        OpenWork,
        InvitePeople,
        ChangeRole,
        ChangeProjectRole,
        ArchivePerson,
        CopyInvite,
        CommentOnIssue,
        ReplyToComment,
        ReactToComment,
        EditComment,
        DeleteComment,
        OpenInbox,
        OpenChat,
        ToggleRead,
        ReadAll,
        PickLabels,
        PickDue,
        PickStart,
        PickEstimate,
        PickParent,
        PickMilestone,
        PickRelease,
        OpenMilestones,
        NewMilestone,
        NewRelease,
        PickCycle,
        AttachFile,
        PasteFiles,
        NextFile,
        PreviousFile,
        ZoomFileIn,
        ZoomFileOut,
        FitFile,
        FileDetailsKey,
        FileMenuKey,
        SaveFile,
        DeleteFile,
        ArchiveIssue,
        ToggleDone,
        PurgeIssue,
        ToggleArchived,
        ToggleTimer,
        LogTime,
        ToggleAutoTimer,
        OpenBudget,
        SetHoursBudget,
        SetMoneyBudget,
        AddRate,
        RemoveRate,
        ChangeCurrency,
        AddExpense,
        RemoveExpense,
        ToggleExpenseBillable,
        SetBilling,
        ExportProfit,
        OpenSubscriptions,
        AddSubscription,
        ToggleFinance,
        ChangeTimeZone,
        OpenInsights,
        SetProjectDates,
        SetMilestoneTarget,
        OpenHome,
        OpenMyIssues,
        OpenReports,
        OpenTimesheet,
        WithdrawWeek,
        OpenGithub,
        ConnectRepository,
        DisconnectRepository,
        CopyBranch,
        OpenTriage,
        TriageAccept,
        TriageDecline,
        OpenRepeat,
        SendToTriage,
        SaveAsTemplate,
        OpenTimeline,
        OpenDocs,
        OpenSprints,
        NewSprint,
        StartSprint,
        ArchiveSprint,
        EditSprint,
        CompleteSprint,
        OpenBacklog,
        FullCall,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        GoBack,
        GoForward,
        ToggleTheme,
        RenameProject,
        ChangeProjectColor,
        SetProjectLead,
        SetProjectHealth,
        ArchiveProject,
        RestoreProject,
        ImportTasks,
        ToggleCall,
        ToggleMicrophone,
        ToggleSound
    ]
);

const CONTEXT: &str = "Workspace";
/// The design's toast stays 2400 ms (`Main.dc.html:372`).
const TOAST_FOR: Duration = Duration::from_millis(2400);
/// A longer text stays this long for each letter, up to [`TOAST_MOST`], so that it can be read.
const TOAST_LETTER: Duration = Duration::from_millis(60);
const TOAST_MOST: Duration = Duration::from_secs(8);

/// How long a toast that says `text` stays.
fn toast_time(text: &str) -> Duration {
    let letters = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    let read = TOAST_LETTER.saturating_mul(letters);
    read.clamp(TOAST_FOR, TOAST_MOST)
}

pub(crate) fn bind_keys(cx: &mut App) {
    // Not while a message is being changed: its field is inside its row.
    cx.bind_keys(commands::bindings(CONTEXT, "Comment && !Input"));
    cx.bind_keys(chat::bindings());
    cx.bind_keys(status::bindings());
    // A filter field would otherwise take the arrows for its own cursor.
    cx.bind_keys([
        keys::bind("ctrl-enter", new_issue::SubmitIssue, Some("NewIssue")),
        keys::bind("ctrl-enter", new_project::SubmitProject, Some("NewProject")),
        keys::bind("ctrl-enter", import::SubmitImport, Some("ImportTasks")),
        KeyBinding::new("tab", FocusNext, Some("NewProject > Input")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("NewProject > Input")),
        keys::bind(
            "ctrl-enter",
            workspaces::SubmitWorkspace,
            Some("NewWorkspace"),
        ),
        keys::bind("ctrl-enter", crop::SaveCrop, Some("Crop")),
        keys::bind("ctrl-enter", shapes::SaveShape, Some("Shapes")),
        keys::bind("ctrl-enter", new_emoji::SaveEmoji, Some("NewEmoji")),
        keys::bind("ctrl-enter", prompt::SubmitPrompt, Some("Prompt")),
        KeyBinding::new("tab", FocusNext, Some("Prompt > Input")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("Prompt > Input")),
        KeyBinding::new("tab", FocusNext, Some("NewEmoji > Input")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("NewEmoji > Input")),
        KeyBinding::new("tab", FocusNext, Some("NewWorkspace > Input")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("NewWorkspace > Input")),
        // The description would otherwise indent on Tab and trap the keyboard in the dialog.
        KeyBinding::new("tab", FocusNext, Some("NewIssue > Input")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("NewIssue > Input")),
        KeyBinding::new("tab", FocusNext, Some("SettingsDialog > Input")),
        KeyBinding::new("down", NextIssue, Some("SettingsDialog > Choices")),
        KeyBinding::new("up", PreviousIssue, Some("SettingsDialog > Choices")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("SettingsDialog > Input")),
        KeyBinding::new("up", picker::Up, Some("Picker > Input")),
        KeyBinding::new("down", picker::Down, Some("Picker > Input")),
        KeyBinding::new("tab", FocusNext, Some("Dates > Input")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("Dates > Input")),
        KeyBinding::new("down", field::OpenMonth, Some("DayField > Input")),
        KeyBinding::new("left", month::DayBefore, Some(month::DAYS)),
        KeyBinding::new("right", month::DayAfter, Some(month::DAYS)),
        KeyBinding::new("up", month::WeekBefore, Some(month::DAYS)),
        KeyBinding::new("down", month::WeekAfter, Some(month::DAYS)),
        KeyBinding::new("pageup", month::MonthBefore, Some(month::DAYS)),
        KeyBinding::new("pagedown", month::MonthAfter, Some(month::DAYS)),
        KeyBinding::new("enter", month::TakeDay, Some(month::DAYS)),
        KeyBinding::new("space", month::TakeDay, Some(month::DAYS)),
        KeyBinding::new("up", mention::Up, Some("Mention > Input")),
        KeyBinding::new("down", mention::Down, Some("Mention > Input")),
        KeyBinding::new("enter", mention::Choose, Some("Mention > Input")),
        KeyBinding::new("tab", mention::Choose, Some("Mention > Input")),
        KeyBinding::new("escape", mention::Close, Some("Mention > Input")),
        KeyBinding::new("right", NextFile, Some(files::CONTEXT)),
        KeyBinding::new("left", PreviousFile, Some(files::CONTEXT)),
        KeyBinding::new("=", ZoomFileIn, Some(files::CONTEXT)),
        KeyBinding::new("shift-=", ZoomFileIn, Some(files::CONTEXT)),
        KeyBinding::new("+", ZoomFileIn, Some(files::CONTEXT)),
        KeyBinding::new("-", ZoomFileOut, Some(files::CONTEXT)),
        KeyBinding::new("0", FitFile, Some(files::CONTEXT)),
        KeyBinding::new("i", FileDetailsKey, Some(files::CONTEXT)),
        KeyBinding::new("up", PreviousIssue, Some(files::CONTEXT)),
        KeyBinding::new("down", NextIssue, Some(files::CONTEXT)),
        KeyBinding::new("pageup", PageUp, Some(files::CONTEXT)),
        KeyBinding::new("pagedown", PageDown, Some(files::CONTEXT)),
        KeyBinding::new("home", PageStart, Some(files::CONTEXT)),
        KeyBinding::new("end", PageEnd, Some(files::CONTEXT)),
        keys::bind("ctrl-z", Undo, Some(files::CONTEXT)),
        KeyBinding::new("delete", DeleteFile, Some(files::ON_FILE)),
        KeyBinding::new("shift-f10", FileMenuKey, Some(files::ON_FILE)),
        keys::bind("ctrl-s", SaveFile, Some(files::ON_FILE)),
        KeyBinding::new("up", sidebar::Up, Some(sidebar::CONTEXT)),
        KeyBinding::new("down", sidebar::Down, Some(sidebar::CONTEXT)),
        // Before sign-in there is no workspace, so the sign-in screen takes these keys itself.
        keys::bind("ctrl-shift-l", ToggleTheme, Some("SignIn")),
        KeyBinding::new("escape", Dismiss, Some("SignIn")),
        KeyBinding::new("tab", FocusNext, Some("SignIn")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("SignIn")),
    ]);
}

pub(crate) enum WorkspaceEvent {
    SignOut,
    /// The workspace wants another sign-in than this one. What waits for the server stays.
    SignInAgain(Needs),
    /// The server refused the access token; the shell refreshes it at once.
    NeedsAuth,
    /// The person goes to another of their workspaces.
    Open(MyWorkspace),
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent state of the window"
)]
pub(crate) struct Workspace {
    engine: Engine,
    /// The server reports the open page draws from.
    watched: Vec<client::InsightsOf>,
    title: SharedString,
    user_name: SharedString,
    focus: FocusHandle,
    selected: Option<ProjectId>,
    sidebar: sidebar::Focus,
    dialog: Option<AnyView>,
    /// Whether the workspace waited for the second step when last looked at.
    asks_code: bool,
    /// Every workspace this person is in, once the server has said.
    workspaces: Vec<MyWorkspace>,
    issue_dialog: Option<Entity<new_issue::NewIssue>>,
    list: IssueList,
    board: board::Board,
    layout: Layout,
    view: view_bar::ViewState,
    bar: view_bar::Bar,
    /// Board and List in the toolbar.
    layout_tabs: [FocusHandle; 2],
    /// The menus of the pages that keep none of their own: the board, the list and Documents.
    page_menu: sprints::menu::Menus,
    panel: Option<panel::Panel>,
    /// Comments half written, by their task.
    comments: HashMap<IssueId, thread::Written>,
    picker: Option<panel::OpenPicker>,
    /// The `@` being completed in a comment or message.
    mention: Option<mention::Mention>,
    palette: Option<palette::Shown>,
    /// The app's updates; none in tests and in builds that no release matches.
    updates: Option<updates::Following>,
    /// This device's sidebar width, hidden state, pins and recent issues.
    prefs: Prefs,
    /// The sidebar width now, kept in `prefs` when a drag ends.
    width: f32,
    /// The sidebar folding to or from its rail after Ctrl+\, drawn for a moment.
    fold: Option<sidebar::Fold>,
    /// The right edge is being dragged.
    resizing: bool,
    /// The hidden sidebar shows over the content while the pointer is near it.
    peek: bool,
    /// The window is too narrow for the whole sidebar: its rail shows, whatever the setting.
    narrow: bool,
    /// The People screen, shown instead of the issues while open.
    people: Option<people::People>,
    /// Email choices on their way to the server; they outlive the page they were made on.
    saving_email: usize,
    /// People, what they logged and finished, shown instead of the issues while open.
    work: Option<people::work::Screen>,
    /// Settings' Roles, with the changes not saved yet.
    roles: people::Roles,
    /// The Inbox, shown instead of the issues while open.
    inbox: Option<inbox::Inbox>,
    /// The folded parts of the details in the Inbox; they stay folded when it closes.
    details_folded: HashSet<aside::Fold>,
    /// The chat on the Inbox: kept while the Inbox is closed, with every draft.
    chat: Option<chat::Chat>,
    chat_counts: chat::Counted,
    /// Waits for the first mute to run out, planned for one state of the model.
    mutes: Option<(u64, Option<Task<()>>)>,
    /// The call of a voice channel this person is in, on every page.
    calls: call::Calls,
    /// Time & budget, shown instead of the issues while open.
    budget: Option<budget::Budget>,
    /// What the project pays for again and again, shown instead of the issues while open.
    subscriptions: Option<subscriptions::Screen>,
    /// The open rate, budget or expense form, over any page.
    form: Option<people::forms::Form>,
    /// Insights, shown instead of the issues while open.
    insights: Option<insights::Screen>,
    /// Home or My tasks, shown instead of the issues while open.
    mine: Option<mine::Screen>,
    /// Reports across projects, shown instead of the issues while open.
    reports: Option<reports::Screen>,
    /// Your week, shown instead of the issues while open.
    timesheet: Option<timesheet::Screen>,
    /// A project's connected GitHub repos, shown instead of its issues while open.
    github: Option<github::Screen>,
    /// The project's documents, shown instead of the issues while open.
    docs: Option<docs::Screen>,
    files: files::Files,
    /// This device's GitHub sign-in and the repos it reaches.
    github_connect: Option<github::Connect>,
    /// The backlog beside the sprints, for planning, shown instead of the issues while open.
    backlog: Option<backlog::Screen>,
    /// The current sprint's progress, the next one and the ended ones, shown instead of the
    /// issues while open.
    sprints: Option<sprints::Screen>,
    /// The sprints as last read, and from what.
    sprints_read: sprints::Kept,
    /// The dialogs that start and complete a sprint, over any page.
    starting: Option<sprints::start::Starting>,
    closing: Option<sprints::change::Closing>,
    /// How the sprint that was just completed went.
    finished: Option<sprints::finished::Finished>,
    /// The milestones and releases, shown instead of the issues while open.
    milestones: Option<milestones::Screen>,
    /// A project's Triage queue, shown instead of its issues while open.
    triage: Option<triage::Triage>,
    /// A project's timeline, shown instead of its issues while open.
    timeline: Option<timeline::Timeline>,
    /// The places behind and ahead of this one, for Back and Forward.
    history: history::History,
    title_focus: title_bar::Focus,
    /// The title bar's menus and the sidebar's account menu.
    title_menu: menu::Menu<title_bar::Menu>,
    /// Newest last; Ctrl+Z takes back the newest.
    undo: VecDeque<Step>,
    next_step: u64,
    /// At most `TOASTS` show at once: the design shows one, and a new one replaces it.
    toasts: VecDeque<Toast>,
    next_toast: u64,
    /// The question open before something risky.
    confirming: Option<confirm::Confirm>,
    /// This window, for the tray menu.
    window: AnyWindowHandle,
    /// Redraws the timer chip each time its minute turns; `None` while no timer runs.
    timer_tick: Option<Task<()>>,
    /// The tray tooltip last set, empty with no timer; `None` before the tray is first set up.
    tray_tooltip: Option<String>,
    /// The engine's state as last drawn, so its echo of an edit already on screen draws nothing.
    drawn: Option<Status>,
    /// Writes kept from the last run could not be read back, and nobody has said "Got it" yet.
    lost: bool,
    /// Last connection state seen, so `NeedsAuth` is reported once per refusal.
    connection: Connection,
    /// The card on this person's own picture.
    status: status::Card,
    _bridge: Task<()>,
}

struct Toast {
    id: u64,
    text: SharedString,
    /// The undo step its Undo button takes back.
    undo: Option<u64>,
    _expire: Task<()>,
}

const TOASTS: usize = 1;
const UNDO_STEPS: usize = 50;

/// The ops that take back one edit, which may have changed several issues.
struct Step {
    id: u64,
    ops: Vec<Op>,
}

impl Workspace {
    fn follow_window(window: &mut Window, cx: &mut Context<Self>) {
        // Messages count as read only in front.
        cx.observe_window_activation(window, |this, window, cx| {
            this.offer_update_between(window, cx);
            if window.is_window_active() {
                this.ready_to_hear();
            }
            cx.notify();
        })
        .detach();
        // A call goes on in its small window while this one is minimised.
        cx.observe_window_visibility(window, |this, seen, window, cx| {
            this.minimised(!seen.is_visible(), window, cx);
        })
        .detach();
        let this = cx.weak_entity();
        cx.on_release(move |_, cx| tray::forget(&this, cx)).detach();
        // What is due gets late, and a day ends, also while nothing else happens.
        cx.spawn(async move |this, cx| {
            loop {
                let into = client::now_ms().rem_euclid(60_000);
                let left = Duration::from_millis(u64::try_from(60_020 - into).unwrap_or(60_000));
                cx.background_executor().timer(left).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Someone closes the window; whether Loomis goes on without it. A call then moves to its small
    /// window.
    pub(crate) fn closed(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.prefs.stays() {
            return false;
        }
        self.close_showing(cx);
        self.minimised(true, window, cx);
        // It is told again if it could not be kept.
        if self.prefs.tell_stays().unwrap_or(true) {
            let place = if crate::keys::MAC {
                "Dock"
            } else {
                "system tray"
            };
            let text = format!(
                "Loomis keeps running, so calls and messages still reach you. Open it or quit it \
                 from the {place}."
            );
            inbox::notify((text.clone(), text), inbox::Told::Loomis, window, cx);
        }
        true
    }

    pub(in crate::views) fn toggle_stays(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.prefs.set_stays(!self.prefs.stays()) {
            self.show_toast(format!("Loomis could not save that: {error}"), cx);
        }
        cx.notify();
    }

    pub(crate) fn new(
        mut engine: Engine,
        prefs: Prefs,
        title: SharedString,
        user_name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let lost = engine.take_lost();
        let mut status = engine.watch();
        // Wakes only when the engine changes something: no polling, no idle timers.
        let bridge = cx.spawn_in(window, async move |this, cx| {
            while status.changed().await.is_ok() {
                if this.update_in(cx, Workspace::synced).is_err() {
                    break;
                }
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self::keep_focus(window, cx);
        cx.on_release(Self::let_go_of_pictures).detach();
        Self::follow_window(window, cx);
        Self::follow_here(cx);
        // The cache is loaded already: show it now, not on the first network event.
        let selected = (engine.model().projects().filter(|p| !p.archived))
            .map(|p| p.id)
            .min();
        let connection = engine.watch().borrow().connection;
        let title = (engine.model().workspace()).map_or(title, |row| row.name.clone().into());
        planning::follow_zone(engine.model().time_zone());
        Self::follow_prefs(&prefs, cx);
        Self {
            engine,
            watched: Vec::new(),
            title,
            user_name,
            focus,
            selected,
            sidebar: sidebar::Focus::new(cx),
            dialog: None,
            asks_code: false,
            workspaces: Vec::new(),
            issue_dialog: None,
            list: IssueList::new(cx),
            board: board::Board::new(),
            layout: Layout::List,
            view: view_bar::ViewState::default(),
            bar: view_bar::Bar::new(cx),
            layout_tabs: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            page_menu: sprints::menu::Menus::default(),
            panel: None,
            comments: HashMap::new(),
            picker: None,
            mention: None,
            palette: None,
            updates: None,
            width: prefs.width().map_or(sidebar::WIDTH, sidebar::clamp),
            fold: None,
            prefs,
            resizing: false,
            peek: false,
            narrow: false,
            people: None,
            saving_email: 0,
            work: None,
            roles: people::Roles::default(),
            inbox: None,
            details_folded: HashSet::new(),
            chat: None,
            chat_counts: chat::Counted::default(),
            mutes: None,
            calls: call::Calls::new(),
            budget: None,
            subscriptions: None,
            form: None,
            insights: None,
            mine: None,
            reports: None,
            timesheet: None,
            github: None,
            docs: None,
            files: files::Files::default(),
            github_connect: None,
            backlog: None,
            sprints: None,
            sprints_read: sprints::Kept::default(),
            starting: None,
            closing: None,
            finished: None,
            milestones: None,
            triage: None,
            timeline: None,
            history: history::History::default(),
            title_focus: title_bar::Focus::new(cx),
            title_menu: menu::Menu::new(),
            undo: VecDeque::new(),
            next_step: 0,
            toasts: VecDeque::new(),
            next_toast: 0,
            confirming: None,
            window: window.window_handle(),
            timer_tick: None,
            tray_tooltip: None,
            drawn: None,
            lost,
            connection,
            status: status::Card::new(window, cx),
            _bridge: bridge,
        }
    }

    pub(crate) fn engine(&self) -> &Engine {
        &self.engine
    }

    /// A focused row can scroll out of the list; the keyboard must keep working.
    fn keep_focus(window: &mut Window, cx: &mut Context<Self>) {
        cx.on_focus_lost(window, |this, window, cx| {
            this.files
                .over_page()
                .unwrap_or_else(|| this.page_focus())
                .clone()
                .focus(window, cx);
        })
        .detach();
    }

    /// Tells the server whether this person is at the computer.
    fn follow_here(cx: &Context<Self>) {
        let Some(mut here) = crate::idle::watch() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            loop {
                let now = *here.borrow_and_update();
                if this
                    .update(cx, |this, cx| {
                        this.engine.set_here(now);
                        this.follow_place(now, cx);
                    })
                    .is_err()
                    || here.changed().await.is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// The button of `menu`: opens it on its first row, or closes it, unless this same press
    /// already closed it.
    fn press_title_menu(
        &mut self,
        menu: title_bar::Menu,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.title_menu.just_closed(event) == Some(menu) {
            return;
        }
        if self.title_menu.is_open(menu) {
            self.close_title_menu(window, cx);
            return;
        }
        self.open_title_menu(menu, window, cx);
    }

    fn open_title_menu(
        &mut self,
        menu: title_bar::Menu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menus(window, cx);
        let (rows, first) = title_bar::rows(self, menu);
        self.title_menu.open(menu, rows, first, window, cx);
        match menu {
            title_bar::Menu::Workspace => self.load_workspaces(window, cx),
            title_bar::Menu::Account => self.fill_status(window, cx),
            title_bar::Menu::Sync => {}
        }
        cx.notify();
    }

    /// The workspace menu while open gets a row for each workspace the server just named.
    fn renew_workspace_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let menu = title_bar::Menu::Workspace;
        let (rows, first) = title_bar::rows(self, menu);
        if self.title_menu.is_open(menu) && self.title_menu.rows().len() != rows {
            self.title_menu.open(menu, rows, first, window, cx);
            cx.notify();
        }
    }

    /// True if one of the title bar's menus was open; focus goes back to its button.
    fn close_title_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.title_menu.close() else {
            return false;
        };
        title_bar::button_of(self, menu).focus(window, cx);
        cx.notify();
        true
    }

    /// Something else opens over the page: whatever menu is open closes first.
    fn close_menus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bar.drop_menu();
        self.close_title_menu(window, cx);
        self.close_insights_menu(window, cx);
        self.close_reports_menu(window, cx);
        self.close_work_popup(window, cx);
        self.close_timesheet_menu(window, cx);
        self.close_page_menu(window, cx);
        self.close_work_menu(window, cx);
        self.close_chat_popup(window, cx);
    }

    /// Asks before signing out, which also deletes writes the server has not got yet.
    fn ask_sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut text = match self.engine.model().waiting() {
            0 => "You need to sign in again to use Loomis on this computer.".to_owned(),
            1 => "1 change has not reached the server yet. Signing out deletes it.".to_owned(),
            waiting => {
                format!(
                    "{waiting} changes have not reached the server yet. Signing out deletes them."
                )
            }
        };
        if let Some(files) = self.files_on_the_way() {
            text.extend([" ", &files]);
        }
        let question = confirm::Question {
            title: "Sign out of Loomis?".to_owned(),
            text,
            verb: "Sign out",
            icon: Icon::LogOut,
        };
        let yes = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            cx.emit(WorkspaceEvent::SignOut);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Writes are kept while offline; only a full outbox stops new ones.
    fn can_write(&mut self, cx: &mut Context<Self>) -> bool {
        if self.engine.model().waiting() < client::OUTBOX_MAX {
            return true;
        }
        let text = if self.engine.watch().borrow().connection == Connection::Online {
            "Loomis is catching up with the server. Try again in a moment.".to_owned()
        } else {
            format!(
                "{} changes are waiting for the server. Reconnect to keep working.",
                client::OUTBOX_MAX
            )
        };
        self.show_toast(text, cx);
        false
    }

    /// The engine changed the model or the connection.
    fn synced(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut refused = Vec::new();
        while let Ok(rejection) = self.engine.rejections().try_recv() {
            refused.push(rejection);
        }
        let text = refusals(&refused, |op| subject(op, &self.engine.model()));
        if let Some(text) = text {
            self.show_toast(text, cx);
        }
        self.put_back(&refused, window, cx);
        self.follow_wanted(window, cx);
        self.follow_name(window, cx);
        self.fetch_pictures(cx);
        self.run_hook_jobs(cx);
        self.announce_arrivals(window, cx);
        self.leave_archived(window, cx);
        self.drop_vanished_issue(cx);
        self.refresh_palette(cx);
        let status = *self.engine.watch().borrow();
        let connection = status.connection;
        if connection == Connection::NeedsAuth && self.connection != Connection::NeedsAuth {
            cx.emit(WorkspaceEvent::NeedsAuth);
        }
        let code = Some(Trouble::Needs(Needs::SecondStep));
        if status.trouble == code && !self.asks_code {
            self.open_second_step(window, cx);
        }
        // Trying again says nothing for a moment: only once it is open, a closed door is news.
        self.asks_code =
            connection != Connection::Online && (self.asks_code || status.trouble == code);
        if connection == Connection::Online && self.connection != Connection::Online {
            self.retry_missing_art();
            pictures::want_again();
            self.fetch_pictures(cx);
            self.load_workspaces(window, cx);
        }
        self.connection = connection;
        self.follow_link(window, cx);
        let model = self.engine.model();
        if let Some(me) = model.member(model.me()) {
            self.user_name = me.name.clone().into();
        }
        drop(model);
        self.timer_changed(cx);
        self.follow_stored_files(cx);
        self.follow_calls(window, cx);
        if self.drawn != Some(status) {
            cx.notify();
        }
    }

    pub(crate) fn show_toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.push_toast(text.into(), None, cx);
    }

    /// A toast whose Undo button takes back `step`, as Ctrl+Z does while it is the newest.
    fn show_undo(&mut self, text: impl Into<SharedString>, step: u64, cx: &mut Context<Self>) {
        self.push_toast(text.into(), Some(step), cx);
    }

    /// `ops` without the issue edits this user may not make, saying why once.
    fn permitted(&mut self, ops: Vec<Op>, cx: &mut Context<Self>) -> Vec<Op> {
        let mut refusal = None;
        let kept = {
            let model = self.engine.model();
            ops.into_iter()
                .filter(|op| {
                    let why = refused(&model, op);
                    refusal = refusal.or(why);
                    why.is_none()
                })
                .collect()
        };
        if let Some(why) = refusal {
            self.show_toast(why, cx);
        }
        kept
    }

    /// Sends `ops` as one step that Ctrl+Z takes back. `None` when nothing could be sent, or
    /// nothing of it can be taken back: see `send`.
    fn edit(&mut self, ops: Vec<Op>, cx: &mut Context<Self>) -> Option<u64> {
        self.apply(ops, cx).1
    }

    /// As `edit`, for changes that may have no way back. True when something was sent.
    fn send(&mut self, ops: Vec<Op>, cx: &mut Context<Self>) -> bool {
        self.apply(ops, cx).0
    }

    /// Whether anything was sent, and the step that takes it back.
    fn apply(&mut self, ops: Vec<Op>, cx: &mut Context<Self>) -> (bool, Option<u64>) {
        if ops.is_empty() || !self.can_write(cx) {
            return (false, None);
        }
        let ops = self.permitted(ops, cx);
        let auto = self.auto_timer_for(&ops);
        // Read before applying: the inverse puts back what the rows show now.
        let paired: Vec<(Op, Option<Op>)> = {
            let model = self.engine.model();
            ops.into_iter()
                .map(|op| {
                    let inverse = model.inverse(&op);
                    (op, inverse)
                })
                .collect()
        };
        // Only what was sent can be taken back.
        let mut undo = Vec::new();
        let mut sent = false;
        for (op, inverse) in paired {
            if self.mutate(op, cx) {
                sent = true;
                undo.extend(inverse);
            }
        }
        if let Some((todo, issue)) = auto.filter(|_| !undo.is_empty()) {
            self.run_auto_timer(todo, issue, cx);
        }
        if undo.is_empty() {
            return (sent, None);
        }
        undo.reverse();
        (sent, Some(self.push_undo(undo)))
    }

    /// Remembers `ops` as the newest step Ctrl+Z takes back.
    fn push_undo(&mut self, ops: Vec<Op>) -> u64 {
        let id = self.next_step;
        self.next_step += 1;
        if self.undo.len() == UNDO_STEPS {
            self.undo.pop_front();
        }
        self.undo.push_back(Step { id, ops });
        id
    }

    /// Ctrl+Z: takes back the newest edit.
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        match self.undo.back().map(|step| step.id) {
            Some(id) => self.take_back(id, cx),
            None => self.show_toast("Nothing to undo.", cx),
        }
    }

    /// Sends `step`'s ops; its toast goes too. Last writer wins, so this also reverts fields
    /// someone else changed since, but only the fields the edit changed.
    fn take_back(&mut self, step: u64, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        if self.restore_refused(step) {
            return self.show_toast(view_bar::views_full_text(), cx);
        }
        let Some(Step { ops, .. }) = self
            .undo
            .iter()
            .position(|s| s.id == step)
            .and_then(|at| self.undo.remove(at))
        else {
            return;
        };
        self.toasts.retain(|toast| toast.undo != Some(step));
        let mut live: Vec<Op> = {
            let model = self.engine.model();
            ops.into_iter()
                .filter(|op| still_there(&model, op))
                .collect()
        };
        if live.is_empty() {
            return self.show_toast(
                "That item is no longer available, so there is nothing to undo.",
                cx,
            );
        }
        // Removed time comes back last: a day it overfills could not take the other changes.
        live.sort_by_key(|op| {
            matches!(
                op,
                Op::UpdateTimeEntry {
                    archived: Some(false),
                    ..
                }
            )
        });
        for op in self.permitted(live, cx) {
            self.mutate(op, cx);
        }
    }

    /// True when `step` brings back a deleted view into a project already at the limit; the
    /// step stays, so deleting another view and undoing again works.
    fn restore_refused(&self, step: u64) -> bool {
        let model = self.engine.model();
        self.undo
            .iter()
            .filter(|s| s.id == step)
            .flat_map(|s| &s.ops)
            .any(|op| match op {
                Op::ArchiveView {
                    id,
                    archived: false,
                } => model
                    .view(*id)
                    .is_some_and(|v| v.archived && model.views_full(v.project)),
                _ => false,
            })
    }

    /// The Undo button: by toast id, since the toast may have moved or expired since drawn.
    fn undo_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(step) = self.toasts.iter().find(|t| t.id == id).and_then(|t| t.undo) {
            self.take_back(step, cx);
        }
    }

    fn push_toast(&mut self, text: SharedString, undo: Option<u64>, cx: &mut Context<Self>) {
        // A repeat moves to the end with a fresh timer instead of stacking.
        self.toasts.retain(|toast| toast.text != text);
        let id = self.next_toast;
        self.next_toast += 1;
        let stays = toast_time(&text);
        let expire = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(stays).await;
            // The window may be gone; nothing to clear then.
            let _ = this.update(cx, |this, cx| {
                this.toasts.retain(|toast| toast.id != id);
                cx.notify();
            });
        });
        if self.toasts.len() == TOASTS {
            self.toasts.pop_front();
        }
        self.toasts.push_back(Toast {
            id,
            text,
            undo,
            _expire: expire,
        });
        cx.notify();
    }

    /// Asks where to save an export, starting in Documents, and writes it off the window's thread.
    /// Then says where it is, or why not.
    fn save_export(stem: &str, files: Vec<(&'static str, Vec<u8>)>, cx: &mut Context<Self>) {
        let ending = files.first().map_or("", |(ending, _)| ending);
        let name = format!("{stem}.{ending}");
        let asked = cx.prompt_for_new_path(&crate::paths::documents(), Some(&name));
        cx.spawn(async move |this, cx| {
            let chosen = match asked.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let text = format!("Could not ask where to save, so nothing was: {error}");
                    // The window closing is one reason; then nobody is left to tell.
                    let _ = this.update(cx, |this, cx| this.show_toast(text, cx));
                    return;
                }
            };
            let folder = chosen.parent().unwrap_or(&chosen);
            let shown = folder.display().to_string();
            let saved = cx
                .background_executor()
                .spawn(async move { crate::export::save_as(&chosen, &files) })
                .await;
            let text = match saved {
                Ok(name) => format!("Exported {name} to {shown}"),
                Err(error) => format!("Could not export to {shown}: {error}"),
            };
            // The window may be gone; the file is there all the same.
            let _ = this.update(cx, |this, cx| this.show_toast(text, cx));
        })
        .detach();
    }

    /// Shows `op` at once and sends it, or keeps it until Loomis reconnects.
    fn mutate(&mut self, op: Op, cx: &mut Context<Self>) -> bool {
        let repo = match &op {
            Op::ArchiveRepo { id, archived } => Some((*id, !archived)),
            _ => None,
        };
        match self.engine.mutate(op) {
            Ok(_) => {
                if let Some((repo, connected)) = repo {
                    self.switch_hook(repo, connected);
                }
                cx.notify();
                true
            }
            Err(EngineError::Offline) => {
                // The sync thread is gone: nothing can keep the write.
                self.show_toast(
                    "Loomis stopped syncing. Restart it to save this change.",
                    cx,
                );
                false
            }
            Err(EngineError::TooLarge) => {
                self.show_toast("That text is too long to save. Shorten it first.", cx);
                false
            }
            Err(error) => {
                self.show_toast(error.to_string(), cx);
                false
            }
        }
    }

    /// Yes while the people are still on their way; the server asks again.
    fn may_create_project(&self) -> bool {
        let actor = self.engine.model().actor(None);
        actor.is_none_or(|actor| domain::can_create_project(&actor))
    }

    /// What to do about there being no project.
    fn no_project_yet(&self) -> &'static str {
        if self.may_create_project() {
            hint("Create a project first: press Ctrl+Shift+N.")
        } else {
            "No projects yet. Ask an admin to add you to one."
        }
    }

    fn create_project(&mut self, _: &CreateProject, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        if !self.may_create_project() {
            return self.show_toast("Your role can't create projects.", cx);
        }
        self.close_menus(window, cx);
        let taken = self.engine.model().projects().count();
        let dialog = cx.new(|cx| NewProject::new(taken, window, cx));
        cx.subscribe_in(&dialog, window, |this, _, Submitted(op), window, cx| {
            this.dialog = None;
            if let Op::CreateProject { id, .. } = op {
                this.select_project(*id, window, cx);
            }
            this.mutate(op.clone(), cx);
            this.focus.focus(window, cx);
        })
        .detach();
        self.dialog = Some(dialog.into());
        cx.notify();
    }

    /// The open dialog over its scrim, if any: one at a time.
    fn dialog_layer(&self) -> Option<gpui_kit::AnyElement> {
        let issue = self.issue_dialog.clone().map(AnyView::from);
        let dialog = issue.or_else(|| self.dialog.clone())?;
        Some(motion::overlay_in("dialog-in", dialog).into_any_element())
    }

    /// Opens the New issue dialog with `title` typed in. False while the project has no state to
    /// put issues in yet (its states are syncing).
    pub(super) fn open_new_issue(
        &mut self,
        title: &str,
        state: Option<domain::WorkflowStateId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(project), Some(start)) = (self.selected, state.or(self.list.start_state()))
        else {
            return false;
        };
        let (name, offer, me) = {
            let model = self.engine.model();
            let name = model
                .project(project)
                .map_or_else(SharedString::default, |p| p.name.clone().into());
            let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
            states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
            let statuses: Vec<_> = states
                .into_iter()
                .map(|state| new_issue::Status {
                    id: state.id,
                    name: state.name.clone().into(),
                    look: theme::StatusLook::of(state),
                })
                .collect();
            let slots = project_header::avatar_slots(&model);
            let mut people: Vec<_> = model
                .project(project)
                .into_iter()
                .flat_map(|project| model.readers(project))
                .map(|member| new_issue::Person {
                    user: member.user,
                    name: member.name.clone().into(),
                    slot: slots.get(&member.user).copied().unwrap_or_default(),
                })
                .collect();
            people.sort_by_key(|person| person.slot);
            let plans = [MilestoneKind::Goal, MilestoneKind::Release];
            let plans = plans
                .into_iter()
                .flat_map(|kind| model.planned(project, kind));
            let offer = new_issue::Offer {
                dates: self.may_set_dates(project),
                start: statuses.iter().position(|s| s.id == start).unwrap_or(0),
                statuses,
                people,
                plans: plans
                    .filter(|row| row.released.is_none())
                    .map(|row| new_issue::Plan {
                        id: row.id,
                        kind: row.kind,
                        name: row.name.clone().into(),
                    })
                    .collect(),
            };
            (name, offer, model.me())
        };
        let dialog = cx.new(|cx| new_issue::NewIssue::new(name, title, offer, me, window, cx));
        cx.subscribe_in(&dialog, window, move |this, _, made, window, cx| {
            // Enter and Ctrl+Enter can both arrive for one press; the first one closes it. A
            // task that could not be made keeps the modal and its title.
            if this.issue_dialog.is_some() && this.make_issue(project, made, cx) {
                this.issue_dialog = None;
                // Back to the page it was opened from, so its keys still work.
                this.page_focus().focus(window, cx);
            }
        })
        .detach();
        self.issue_dialog = Some(dialog);
        cx.notify();
        true
    }

    /// Adds the modal's task at the end of the status it starts in and says where it went;
    /// false when it could not be made (the reason is on screen).
    fn make_issue(
        &mut self,
        project: ProjectId,
        made: &new_issue::Submitted,
        cx: &mut Context<Self>,
    ) -> bool {
        let sort_key = self.end_of(project, made.state);
        let id = IssueId::from_uuid(uuid::Uuid::now_v7());
        if self.mutate(
            Op::CreateIssue {
                id,
                project,
                title: made.title.clone(),
                description_md: String::new(),
                state: made.state,
                issue_type: domain::IssueType::Task,
                priority: domain::Priority::None,
                assignee: made.assignee,
                sort_key,
            },
            cx,
        ) {
            // Each on its own: one that is refused, like a milestone just removed, leaves the rest.
            let patches = [
                IssuePatch {
                    due: made.due.map(Set::To),
                    ..IssuePatch::default()
                },
                IssuePatch {
                    milestone: made.milestone.map(Set::To),
                    ..IssuePatch::default()
                },
                IssuePatch {
                    release: made.release.map(Set::To),
                    ..IssuePatch::default()
                },
            ];
            for patch in patches {
                if patch != IssuePatch::default() {
                    self.mutate(Op::UpdateIssue { id, patch }, cx);
                }
            }
            let status = self
                .engine
                .model()
                .states()
                .find(|state| state.id == made.state)
                .map_or_else(String::new, |state| state.name.clone());
            self.show_toast(format!("“{}” created in {status}.", made.title), cx);
            return true;
        }
        false
    }

    /// A sort key after every issue in `state` of `project`: where a new issue goes.
    pub(super) fn end_of(
        &self,
        project: ProjectId,
        state: domain::WorkflowStateId,
    ) -> domain::SortKey {
        let last = self
            .engine
            .model()
            .issues()
            .filter(|i| i.project == project && i.state == state)
            .map(|i| i.sort_key.clone())
            .max();
        domain::SortKey::after(last.as_ref())
    }

    fn create_issue(&mut self, _: &CreateIssue, window: &mut Window, cx: &mut Context<Self>) {
        // Checked first, so a screen the issue can't be made from stays open.
        if !self.can_write(cx) {
            return;
        }
        let Some(project) = self.selected else {
            self.show_toast(self.no_project_yet(), cx);
            return;
        };
        self.close_menus(window, cx);
        self.close_people(window, cx);
        self.close_work(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_subscriptions(window, cx);
        self.close_insights(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_milestones(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        // A project with templates offers them first; the empty issue is one option.
        let templates: Vec<(TemplateId, String)> = self
            .engine
            .model()
            .templates(project)
            .into_iter()
            .map(|template| (template.id, template.name.clone()))
            .collect();
        if !templates.is_empty() {
            let choices = templates
                .into_iter()
                .map(|(id, name)| planning::plain(name, picker::Value::Template(id)))
                .chain([planning::plain("Empty task", picker::Value::NewIssue)])
                .collect();
            return self.show_picker(panel::Aim::NewIssue, window, cx, |window, cx| {
                picker::Picker::new("New task from", choices, None, window, cx)
            });
        }
        if !self.open_new_issue("", None, window, cx) {
            self.show_toast(
                "This project is still being set up. Try again in a moment.",
                cx,
            );
        }
    }

    /// How the issues on screen are laid out: the project's, or My tasks' own while it is open.
    /// `None` under any other page.
    fn shown_layout(&self) -> Option<Layout> {
        self.work_layout()
            .or_else(|| (!self.screen_open()).then_some(self.layout))
    }

    /// The selected issue in the current layout, if it is shown.
    fn selection(&self) -> Option<domain::IssueId> {
        match self.shown_layout()? {
            Layout::List => self.list.active(),
            Layout::Board => self.board.active(),
        }
    }

    /// The screen shown instead of the issues, if one is open. It eases in when the screen
    /// changes, not on every redraw of the same one. A page of the project does not: its tabs
    /// stay where they are, and only what is under them comes in.
    fn screen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let (id, shown) = if let Some(shown) = people::render(self, window, cx) {
            ("people", shown)
        } else if let Some(shown) = people::work::render(self, window, cx) {
            ("work", shown)
        } else if let Some(shown) = inbox::render(self, window, cx) {
            ("inbox", shown)
        } else if let Some(shown) = budget::render(self, window, cx) {
            ("budget", shown)
        } else if let Some(shown) = subscriptions::render(self, window, cx) {
            ("subscriptions", shown)
        } else if let Some(shown) = insights::render(self, window, cx) {
            ("insights", shown)
        } else if let Some(shown) = mine::render(self, window, cx) {
            ("mine", shown)
        } else if let Some(shown) = reports::render(self, window, cx) {
            ("reports", shown)
        } else if let Some(shown) = timesheet::render(self, window, cx) {
            ("timesheet", shown)
        } else if let Some(shown) = triage::render(self, window, cx) {
            ("triage", shown)
        } else {
            return self.project_page(window, cx);
        };
        Some(
            motion::fade_rise((ElementId::from("screen"), id), shown, 4.)
                .map_element(|el| el.flex_1().min_w_0().h_full())
                .into_any_element(),
        )
    }

    /// The open project's page under one of its tabs, other than its board and list.
    fn project_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        github::render(self, window, cx)
            .or_else(|| docs::render(self, window, cx))
            .or_else(|| backlog::render(self, window, cx))
            .or_else(|| sprints::render(self, window, cx))
            .or_else(|| milestones::render(self, window, cx))
            .or_else(|| timeline::render(self, window, cx))
    }

    /// The open screen, or the issues.
    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let main = div().flex_1().min_h_0().min_w_0().flex();
        match self.screen(window, cx) {
            Some(screen) => main.child(screen),
            None => main.child(list::render(self, window, cx)),
        }
    }

    /// Whether the details sheet can show over what is open.
    fn sheet_fits(&self) -> bool {
        !self.screen_open()
            || self.backlog.is_some()
            || self.sprints.is_some()
            || self.milestones.is_some()
            || self.github.is_some()
            || self.insights.is_some()
            || self.timeline.is_some()
            || self.chat_shown()
    }

    /// The details sheet over everything under the title bar, on a scrim that closes it
    /// (`Main.dc.html:199-201`). Pages whose rows are issues open it too.
    fn sheet_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if !self.sheet_fits() {
            return None;
        }
        let sheet = panel::render(self, window, cx)?;
        let page = tokens::page(theme::palette(cx).mode);
        Some(
            div()
                .absolute()
                .top(px(title_bar::HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .child(
                    div()
                        .id("sheet-scrim")
                        .absolute()
                        .size_full()
                        .bg(page.scrim)
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.close_sheet(window, cx);
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .child(motion::sheet_in("sheet-in", sheet)),
                )
                .into_any_element(),
        )
    }

    /// People, the Inbox, Time & budget, Insights, Home or My tasks is shown instead of the issues.
    pub(super) fn screen_open(&self) -> bool {
        self.people.is_some()
            || self.work.is_some()
            || self.inbox.is_some()
            || self.budget.is_some()
            || self.subscriptions.is_some()
            || self.insights.is_some()
            || self.mine.is_some()
            || self.reports.is_some()
            || self.timesheet.is_some()
            || self.github.is_some()
            || self.insights.is_some()
            || self.docs.is_some()
            || self.backlog.is_some()
            || self.sprints.is_some()
            || self.milestones.is_some()
            || self.triage.is_some()
            || self.timeline.is_some()
    }

    /// The open page's own handle: its keys work from there when no control on it has focus.
    fn page_focus(&self) -> &FocusHandle {
        let pages = [
            self.people.as_ref().map(|page| &page.focus),
            self.work.as_ref().map(|page| &page.focus),
            self.inbox.as_ref().map(|page| &page.focus),
            self.budget.as_ref().map(|page| &page.focus),
            self.subscriptions.as_ref().map(|page| &page.focus),
            self.insights.as_ref().map(|page| &page.focus),
            self.mine.as_ref().map(|page| &page.focus),
            self.reports.as_ref().map(|page| &page.focus),
            self.timesheet.as_ref().map(|page| &page.focus),
            self.github.as_ref().map(|page| &page.focus),
            self.docs.as_ref().map(|page| &page.focus),
            self.backlog.as_ref().map(|page| &page.focus),
            self.sprints.as_ref().map(|page| &page.focus),
            self.milestones.as_ref().map(|page| &page.focus),
            self.triage.as_ref().map(|page| &page.focus),
            self.timeline.as_ref().map(|page| &page.focus),
        ];
        pages.into_iter().flatten().next().unwrap_or(&self.focus)
    }

    /// Selects and focuses `id` in the current layout.
    fn focus_issue(&mut self, id: domain::IssueId, window: &mut Window, cx: &mut Context<Self>) {
        match self.layout {
            Layout::List => self.list.focus_row(id, window, cx),
            Layout::Board => self.board.focus_card(id, window, cx),
        }
    }

    /// J/K, H/L and the arrows; the list has rows only, so sideways does nothing there.
    fn step(&mut self, rows: isize, columns: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.people.is_some() {
            return self.step_person(rows, window, cx);
        }
        if self.work.is_some() {
            return self.step_work(rows, window, cx);
        }
        if self.chat_shown() {
            return self.step_chat((rows, columns), window, cx);
        }
        if self.inbox.is_some() {
            return self.step_notification(rows, window, cx);
        }
        if self.budget.is_some() {
            return self.step_budget(rows, window, cx);
        }
        if self.subscriptions.is_some() {
            return self.step_subscriptions(rows, window, cx);
        }
        if self.insights.is_some() {
            return;
        }
        if self.showing(mine::Kind::Home) {
            return self.step_mine(rows, window, cx);
        }
        if self.reports.is_some() {
            return;
        }
        if self.timesheet.is_some() {
            return self.enter_calendar(window, cx);
        }
        if self.docs.is_some() {
            return self.step_docs(rows, window, cx);
        }
        if self.sprints.is_some() {
            return self.step_sprints(rows, window, cx);
        }
        if self.milestones.is_some() {
            return self.step_milestones(rows, window, cx);
        }
        if self.backlog.is_some() {
            return self.step_backlog(rows, window, cx);
        }
        if self.github.is_some() {
            return self.step_github(rows, window, cx);
        }
        if self.triage.is_some() {
            return self.step_triage(rows, window, cx);
        }
        if self.timeline.is_some() {
            if columns == 0 {
                return self.step_timeline(rows, window, cx);
            }
            return self.shift_bar(i32::try_from(columns).unwrap_or(0), window, cx);
        }
        match self.shown_layout() {
            Some(Layout::List) if columns == 0 => self.list.step(rows, window, cx),
            Some(Layout::Board) if columns == 0 => self.board.step_row(rows, window, cx),
            Some(Layout::Board) => self.board.step_column(columns, window, cx),
            Some(Layout::List) | None => return,
        }
        self.follow_selection(window, cx);
    }

    /// Switches layout and carries the selection over.
    fn set_layout(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout == layout {
            return;
        }
        let selected = self.selection();
        self.layout = layout;
        let project = self.selected.and_then(|id| {
            let model = self.engine.model();
            model.project(id).map(|p| (p.id, p.key.clone()))
        });
        // Build the new layout now, so the selected item can be scrolled to and focused.
        if let Some((project, key)) = project {
            self.list.refresh(&self.engine, project, &key, &self.view);
            self.board.refresh(&self.engine, project, &key, &self.view);
        }
        match selected {
            Some(id) => self.focus_issue(id, window, cx),
            None => self.focus.focus(window, cx),
        }
        cx.notify();
    }

    /// Esc closes the innermost thing first: an open menu, palette, picker, dialog, inline input
    /// or view name, description edit, title edit, the X selection, panel, then the newest toast.
    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.close_confirm(window, cx)
            || self.close_choice(window, cx)
            || self.let_go(cx)
            || self.close_file_popup(window, cx)
        {
            return;
        }
        if self.files.viewer.is_some() {
            let over = self.close_title_menu(window, cx)
                || self.close_palette(window, cx)
                || self.close_picker(window, cx);
            if !over {
                self.close_viewer(window, cx);
            }
            return;
        }
        if self.bar.menu_open() {
            return self.close_filter_menu(window, cx);
        }
        if self.close_dates_menu(window, cx)
            || self.close_insights_menu(window, cx)
            || self.close_reports_menu(window, cx)
            || self.close_timesheet_menu(window, cx)
            || self.close_page_menu(window, cx)
        {
            return;
        }
        if self.close_title_menu(window, cx)
            || self.close_palette(window, cx)
            || self.close_picker(window, cx)
            || self.close_completing(window, cx)
            || self.close_starting(window, cx)
            || self.close_finished(window, cx)
        {
            return;
        }
        if self.bar.search_focused(window, cx) {
            // Out of the search to the issues; the query stays, as in the design.
            self.focus.focus(window, cx);
            return;
        }
        if self.keep_unsaved(window, cx)
            || self.close_form(window, cx)
            || self.close_people_popup(window, cx)
            || self.close_work_popup(window, cx)
            || self.close_chat_popup(window, cx)
            || self.leave_full_call(window, cx)
            || self.close_comment_emoji(window, cx)
            || self.close_backlog_add(window, cx)
        {
            return;
        }
        if self.close_new(window, cx) {
            return;
        }
        if self.bar.close_naming() {
            self.focus.focus(window, cx);
            return;
        }
        let closed = self.decline_first_call(cx)
            || self.cancel_description(window, cx)
            || self.leave_sheet_field(window, cx)
            || self.leave_composer(window, cx)
            || self.revert_title(window, cx)
            || !std::mem::take(&mut self.list.chosen).is_empty()
            || self.leave_timeline_popup(window, cx)
            || self.clear_page_picks(window, cx)
            || self.clear_doc_picks(window, cx)
            // The sheet lies over the page.
            || (self.sheet_fits() && self.panel_shown() && self.close_panel(window, cx))
            || self.close_people(window, cx)
            || self.leave_worker(window, cx)
            || self.close_work(window, cx)
            || self.dismiss_chat(window, cx)
            || self.leave_subtask(window, cx)
            || self.leave_details(window, cx)
            || self.close_inbox(window, cx)
            || self.close_budget(window, cx)
            || self.close_subscriptions(window, cx)
            || self.close_insights(window, cx)
            || self.close_mine(window, cx)
            || self.close_reports(window, cx)
            || self.close_timesheet(window, cx)
            || self.close_github(window, cx)
            || self.close_docs(window, cx)
            || self.close_sprints(window, cx)
            || self.close_milestones(window, cx)
            || self.close_triage(window, cx)
            || self.close_timeline(window, cx)
            || self.close_panel(window, cx)
            || self.toasts.pop_back().is_some();
        if !closed {
            cx.propagate();
        }
    }
}

/// As [`refused`], for time on `day`: a far-off day, a week sent for approval or a full day.
fn refused_time(model: &client::Model, op: &Op) -> Option<&'static str> {
    let day = match op {
        Op::LogTime { day, .. } => Some(*day),
        Op::UpdateTimeEntry { id, .. } => model.time_entry(*id).map(|entry| entry.day),
        _ => None,
    };
    // An entry that moves takes time to its new day, too.
    let to = match op {
        Op::UpdateTimeEntry { day: to, .. } => to.filter(|to| Some(*to) != day),
        _ => None,
    };
    let new = to.is_some() || matches!(op, Op::LogTime { .. });
    let day = if day.is_some_and(|day| model.week_locked(day)) {
        day
    } else {
        to.or(day)
    };
    if new && day.is_some_and(|day| !loggable(day, planning::today())) {
        Some("Time can be logged from 1 year back to 1 week ahead, so that was not saved.")
    } else if day.is_some_and(|day| model.week_locked(day)) {
        Some("That week was sent for approval, so its time was not changed.")
    } else if !model.day_holds(op) {
        Some("A day holds at most 24 hours, so that time was not saved.")
    } else {
        None
    }
}

/// Why this user may not make `op`, for issue edits the rules forbid and days that are full;
/// `None` when allowed or not yet known (the server still checks).
fn refused(model: &client::Model, op: &Op) -> Option<&'static str> {
    if in_archived(model, op) {
        return Some("This project is archived. Restore it to change its tasks.");
    }
    refused_by_rule(model, op)
}

/// The same in a project that is open.
#[expect(clippy::too_many_lines, reason = "one line for each change there is")]
fn refused_by_rule(model: &client::Model, op: &Op) -> Option<&'static str> {
    match op {
        Op::UpdateIssue { id, .. } | Op::MoveIssue { id, .. } => refused_edit(model, op, *id),
        Op::LogTime { .. } | Op::UpdateTimeEntry { .. } => refused_time(model, op),
        Op::CreateFolder {
            project, parent, ..
        } => refused_place(model, *project, None, *parent),
        Op::MoveFolder { id, parent } => model
            .folder(*id)
            .and_then(|folder| refused_place(model, folder.project, Some(*id), *parent)),
        Op::CreateProject { .. }
        // The thread offers comment actions only to people who may use them.
        | Op::CreateComment { .. }
        | Op::EditComment { .. }
        | Op::ArchiveComment { .. }
        | Op::React { .. }
        | Op::CreateIssue { .. }
        | Op::SaveView { .. }
        | Op::ArchiveView { .. }
        | Op::ReadNotifications { .. }
        | Op::InviteMember { .. }
        | Op::SetMemberRole { .. }
        | Op::ArchiveMember { .. }
        | Op::SetProjectRole { .. }
        | Op::SaveRole { .. }
        | Op::AssignRole { .. }
        | Op::SetLead { .. }
        | Op::Invite { .. }
        | Op::ResendInvitation { .. }
        | Op::CancelInvitation { .. }
        | Op::SignOutMember { .. }
        | Op::ResetSecondStep { .. }
        | Op::SetProfile { .. }
        | Op::SetWeekHours { .. }
        | Op::RenameWorkspace { .. }
        | Op::SetSecurity { .. }
        | Op::SetEntryRules { .. }
        | Op::SignEverybodyOut
        // The server checks these; the app offers them only to people who may use them.
        | Op::CreateLabel { .. }
        | Op::CreateMilestone { .. }
        | Op::SetMilestoneTarget { .. }
        | Op::UpdateMilestone { .. }
        | Op::ArchiveAttachment { .. }
        | Op::RenameAttachment { .. }
        | Op::MoveAttachment { .. }
        | Op::EraseAttachment { .. }
        | Op::RenameFolder { .. }
        | Op::ArchiveFolder { .. }
        | Op::EraseFolder { .. }
        | Op::PurgeIssue { .. }
        // Timers check EditIssue where they start.
        | Op::StartTimer { .. }
        | Op::StopTimer { .. }
        // Money: the Time & budget screen offers these to finance people only.
        | Op::SetRate { .. }
        | Op::ArchiveRate { .. }
        | Op::SetBudget { .. }
        | Op::SetFinanceAccess { .. }
        | Op::AddExpense { .. }
        | Op::UpdateExpense { .. }
        | Op::AddSubscription { .. }
        | Op::UpdateSubscription { .. }
        | Op::RenewSubscription { .. }
        | Op::SetBilling { .. }
        | Op::SetProjectDates { .. }
        | Op::UpdateProject { .. }
        | Op::ArchiveProject { .. }
        | Op::SetCurrency { .. }
        // GitHub: the GitHub screen offers these to project managers only.
        | Op::ConnectRepo { .. }
        | Op::ArchiveRepo { .. }
        // The Development part of an issue offers these to whoever may edit it.
        | Op::LinkGit { .. }
        | Op::ArchiveGitLink { .. }
        // Cycles: the cycle picker and Sprints offer these to project managers only.
        | Op::CreateCycle { .. }
        | Op::ArchiveCycle { .. }
        | Op::UpdateCycle { .. }
        | Op::CompleteCycle { .. }
        // People offers the time zone to owners and admins only.
        | Op::SetTimeZone { .. }
        // Approval is checked against the stored week; nobody else's time is edited here.
        | Op::SubmitWeek { .. }
        | Op::WithdrawWeek { .. }
        | Op::DecideWeek { .. }
        | Op::CreateTemplate { .. }
        | Op::ArchiveTemplate { .. }
        | Op::CreateIssueFromTemplate { .. }
        | Op::TriageIssue { .. }
        | Op::CreateRecurring { .. }
        | Op::ArchiveRecurring { .. }
        | Op::AddDependency { .. }
        | Op::RemoveDependency { .. }
        // The timeline asks for `PlanTimeline` before it offers any of these.
        | Op::Reschedule { .. }
        | Op::LinkTasks { .. }
        | Op::UnlinkTasks { .. }
        | Op::RestorePlan { .. }
        | Op::LockDates { .. }
        | Op::SetWorkWeek { .. }
        | Op::SetDayOff { .. }
        | Op::ConnectWebhook { .. }
        | Op::ArchiveWebhook { .. }
        // Chat asks `domain` with the channel at hand.
        | Op::CreateChannel { .. }
        | Op::UpdateChannel { .. }
        | Op::OpenDirect { .. }
        | Op::SetChannelMember { .. }
        | Op::ReadChannel { .. }
        | Op::SetChannelNotify { .. }
        | Op::MuteChannel { .. }
        | Op::SetChannelWriters { .. }
        | Op::TimeOut { .. }
        | Op::BanFromChannel { .. }
        | Op::BanFromWorkspace { .. }
        | Op::SetChannelManager { .. }
        | Op::SetCallPlaces { .. }
        | Op::WipeMessages { .. }
        | Op::SetRingsFrom { .. }
        | Op::SetChannelRings { .. }
        | Op::UnreadFrom { .. }
        | Op::PostMessage { .. }
        | Op::EditMessage { .. }
        | Op::DeleteMessage { .. }
        | Op::PinMessage { .. }
        | Op::DecideMessage { .. }
        | Op::SetMessageCard { .. }
        | Op::ReactToMessage { .. }
        | Op::SaveMessage { .. }
        | Op::PostVoice { .. }
        | Op::PostPoll { .. }
        | Op::Vote { .. }
        | Op::ClosePoll { .. }
        | Op::ScheduleMessage { .. }
        | Op::UnscheduleMessage { .. }
        | Op::RemindOfMessage { .. }
        | Op::SortChannels { .. }
        | Op::Unknown => None,
    }
}

/// Why this user may not make the edit `op` to the task `id`.
fn refused_edit(model: &client::Model, op: &Op, id: IssueId) -> Option<&'static str> {
    let issue = model.issue(id)?;
    let project = model.project(issue.project)?;
    let actor = model.actor(Some(issue.project))?;
    let target = Target {
        visibility: project.visibility,
        assignee: issue.assignee,
    };
    if can(&actor, Action::EditIssue, &target) {
        let dates = matches!(op, Op::UpdateIssue { patch, .. }
            if patch.due.is_some() || patch.due_minute.is_some() || patch.start.is_some());
        return (dates && !can(&actor, Action::PlanTimeline, &target))
            .then_some("You can't change dates in this project.");
    }
    Some(if actor.rights.level(Permission::EditTasks) == Level::Own {
        "You can edit only tasks assigned to you."
    } else {
        "You can view this project's tasks but not edit them."
    })
}

/// Whether `op` edits a task, or time on one, whose project is archived.
fn in_archived(model: &client::Model, op: &Op) -> bool {
    let issue = match op {
        Op::UpdateIssue { id, .. } | Op::MoveIssue { id, .. } | Op::LogTime { issue: id, .. } => {
            Some(*id)
        }
        Op::UpdateTimeEntry { id, .. } => model.time_entry(*id).map(|entry| entry.issue),
        _ => None,
    };
    issue
        .and_then(|id| model.project(model.issue(id)?.project))
        .is_some_and(|project| project.archived)
}

/// Why a folder, or a new one, cannot be put there.
fn refused_place(
    model: &client::Model,
    project: ProjectId,
    what: Option<domain::FolderId>,
    into: Option<domain::FolderId>,
) -> Option<&'static str> {
    use domain::DomainError::{FolderGone, FolderInItself, FolderTooDeep};
    match model.folders(project).may_put(what, into) {
        Err(FolderInItself) => Some("A folder cannot be moved into itself."),
        Err(FolderTooDeep) => Some("Folders can be at most 8 deep."),
        Err(FolderGone) => Some("That folder is in the trash."),
        _ => None,
    }
}

fn knows(model: &client::Model, file: domain::AttachmentId) -> bool {
    model.attachment(file).is_some()
}

/// False when the row an undo op targets is gone: an archived issue (unless the op restores
/// it), or a row this device no longer has. A deleted view stays: undoing its delete is the point.
#[expect(clippy::too_many_lines, reason = "one line for each change there is")]
fn still_there(model: &client::Model, op: &Op) -> bool {
    match op {
        Op::UpdateIssue { id, patch } => model
            .issue(*id)
            .is_some_and(|issue| !issue.archived || patch.archived == Some(false)),
        Op::MoveIssue { id, .. } => model.issue(*id).is_some_and(|issue| !issue.archived),
        Op::PurgeIssue { id } => model.issue(*id).is_some(),
        Op::ArchiveAttachment { id, .. }
        | Op::RenameAttachment { id, .. }
        | Op::MoveAttachment { id, .. } => knows(model, *id),
        Op::RenameFolder { id, .. } | Op::MoveFolder { id, .. } | Op::ArchiveFolder { id, .. } => {
            model.folder(*id).is_some()
        }
        Op::SaveView { id, .. } | Op::ArchiveView { id, .. } => view_open(model, *id),
        Op::SetMemberRole { user, .. }
        | Op::ArchiveMember { user, .. }
        | Op::AssignRole { user, .. }
        | Op::SetFinanceAccess { user, .. }
        | Op::SetWeekHours { user, .. }
        | Op::SetLead { user, .. } => model.member(*user).is_some(),
        Op::SaveRole { id, .. } => model.role(*id).is_some(),
        Op::CancelInvitation { id, .. } => still_invited(model, *id),
        Op::SetProjectRole { project, user, .. } => joinable(model, *project, *user),
        Op::EditComment { id, .. } | Op::ArchiveComment { id, .. } => model.comment(*id).is_some(),
        Op::React { comment, .. } => model.comment(*comment).is_some_and(|c| !c.archived),
        Op::UpdateTimeEntry { id, .. } => model.time_entry(*id).is_some(),
        // Undoing a withdrawal: not once the week was sent again, or decided.
        Op::SubmitWeek { week_start, .. } => withdrawn(model, *week_start),
        Op::SetBudget { project, .. }
        | Op::SetProjectDates { project, .. }
        | Op::UpdateProject { id: project, .. } => model.is_open(*project),
        Op::ArchiveProject { id, .. } => model.project(*id).is_some(),
        Op::ArchiveCycle { id, .. } => model.cycle(*id).is_some(),
        Op::UpdateCycle { id, .. } | Op::CompleteCycle { id, .. } => cycle_open(model, *id),
        Op::SetMilestoneTarget { .. } | Op::UpdateMilestone { .. } => milestone_there(model, op),
        Op::RestorePlan { dates, link } => plan_there(model, dates, link.as_ref()),
        Op::Reschedule { item, .. } | Op::LockDates { item, .. } => plannable(model, *item),
        Op::LinkTasks { link, .. } => all_plannable(model, [link.before, link.after]),
        Op::UnlinkTasks { before, after } => all_plannable(model, [*before, *after]),
        Op::ArchiveRepo { id, .. } => repo_open(model, *id),
        Op::UpdateSubscription { id, .. } | Op::RenewSubscription { id, .. } => {
            model.subscription(*id).is_some()
        }
        Op::AddSubscription { .. }
        | Op::SetRate { .. }
        | Op::ArchiveRate { .. }
        | Op::AddExpense { .. }
        | Op::UpdateExpense { .. }
        | Op::SetBilling { .. }
        | Op::SetCurrency { .. }
        | Op::SetTimeZone { .. }
        | Op::WithdrawWeek { .. }
        | Op::DecideWeek { .. }
        | Op::CreateTemplate { .. }
        | Op::ArchiveTemplate { .. }
        | Op::CreateIssueFromTemplate { .. }
        | Op::TriageIssue { .. }
        | Op::CreateRecurring { .. }
        | Op::ArchiveRecurring { .. }
        | Op::AddDependency { .. }
        | Op::RemoveDependency { .. }
        | Op::SetWorkWeek { .. }
        | Op::SetDayOff { .. }
        | Op::ConnectWebhook { .. }
        | Op::ArchiveWebhook { .. }
        | Op::InviteMember { .. }
        | Op::Invite { .. }
        | Op::ResendInvitation { .. }
        | Op::SignOutMember { .. }
        | Op::ResetSecondStep { .. }
        | Op::SetProfile { .. }
        | Op::RenameWorkspace { .. }
        | Op::SetSecurity { .. }
        | Op::SetEntryRules { .. }
        | Op::SignEverybodyOut
        | Op::CreateProject { .. }
        | Op::CreateIssue { .. }
        | Op::CreateComment { .. }
        | Op::ReadNotifications { .. }
        | Op::CreateLabel { .. }
        | Op::CreateMilestone { .. }
        | Op::EraseAttachment { .. }
        | Op::CreateFolder { .. }
        | Op::EraseFolder { .. }
        | Op::StartTimer { .. }
        | Op::StopTimer { .. }
        | Op::LogTime { .. }
        | Op::ConnectRepo { .. }
        | Op::LinkGit { .. }
        | Op::ArchiveGitLink { .. }
        | Op::CreateCycle { .. }
        | Op::CreateChannel { .. }
        | Op::UpdateChannel { .. }
        | Op::OpenDirect { .. }
        | Op::SetChannelMember { .. }
        | Op::ReadChannel { .. }
        | Op::SetChannelNotify { .. }
        | Op::MuteChannel { .. }
        | Op::SetChannelWriters { .. }
        | Op::TimeOut { .. }
        | Op::BanFromChannel { .. }
        | Op::BanFromWorkspace { .. }
        | Op::SetChannelManager { .. }
        | Op::SetCallPlaces { .. }
        | Op::WipeMessages { .. }
        | Op::SetRingsFrom { .. }
        | Op::SetChannelRings { .. }
        | Op::UnreadFrom { .. }
        | Op::PostMessage { .. }
        | Op::EditMessage { .. }
        | Op::DeleteMessage { .. }
        | Op::PinMessage { .. }
        | Op::DecideMessage { .. }
        | Op::SetMessageCard { .. }
        | Op::ReactToMessage { .. }
        | Op::SaveMessage { .. }
        | Op::PostVoice { .. }
        | Op::PostPoll { .. }
        | Op::Vote { .. }
        | Op::ClosePoll { .. }
        | Op::ScheduleMessage { .. }
        | Op::UnscheduleMessage { .. }
        | Op::RemindOfMessage { .. }
        | Op::SortChannels { .. }
        | Op::Unknown => true,
    }
}

fn still_invited(model: &client::Model, id: domain::InvitationId) -> bool {
    model
        .invitation(id)
        .is_some_and(|row| row.state != InvitationState::Accepted)
}

fn joinable(model: &client::Model, project: ProjectId, user: domain::UserId) -> bool {
    model.member(user).is_some() && model.is_open(project)
}

fn view_open(model: &client::Model, id: domain::ViewId) -> bool {
    model
        .view(id)
        .is_some_and(|view| model.is_open(view.project))
}

/// Whether the milestone `op` changes is still there; a removed one can only be put back.
fn milestone_there(model: &client::Model, op: &Op) -> bool {
    match op {
        Op::SetMilestoneTarget { id, .. } => model.milestone(*id).is_some_and(|m| !m.archived),
        Op::UpdateMilestone { id, patch } => {
            (model.milestone(*id)).is_some_and(|m| !m.archived || patch.archived == Some(false))
        }
        _ => false,
    }
}

fn cycle_open(model: &client::Model, id: domain::CycleId) -> bool {
    model.cycle(id).is_some_and(|cycle| !cycle.archived)
}

/// Whether this person took back the week that begins on `start`.
fn withdrawn(model: &client::Model, start: domain::Day) -> bool {
    model
        .week_approval(model.me(), start)
        .is_some_and(|week| week.status == domain::Approval::Withdrawn)
}

/// Whether the project of the repository `id` is still open.
fn repo_open(model: &client::Model, id: RepoId) -> bool {
    model
        .repo(id)
        .and_then(|repo| model.project(repo.project))
        .is_some_and(|project| !project.archived)
}

/// Whether everything a plan is put back to is still on its project's timeline.
fn plan_there(model: &client::Model, dates: &[PlanDates], link: Option<&LinkState>) -> bool {
    let linked = link.into_iter().flat_map(|s| [s.link.before, s.link.after]);
    all_plannable(model, dates.iter().map(|dates| dates.item).chain(linked))
}

fn all_plannable(model: &client::Model, items: impl IntoIterator<Item = PlanItem>) -> bool {
    items.into_iter().all(|item| plannable(model, item))
}

/// Whether `item` is still on its project's timeline.
fn plannable(model: &client::Model, item: PlanItem) -> bool {
    match item {
        PlanItem::Issue(id) => model.issue(id).is_some_and(|issue| !issue.archived),
        PlanItem::Milestone(id) => model.milestone(id).is_some_and(|m| !m.archived),
    }
}

/// What the person called the thing `op` changed, if it has a name.
fn subject(op: &Op, model: &client::Model) -> Option<String> {
    match op {
        Op::CreateIssue { title, .. } => Some(title.clone()),
        Op::CreateProject { name, .. } | Op::CreateFolder { name, .. } => Some(name.clone()),
        Op::PostMessage { channel, .. } => Some(format!(
            "Your message {}",
            chat::place_name(model, *channel)
        )),
        Op::UpdateIssue { id, .. }
        | Op::MoveIssue { id, .. }
        | Op::PurgeIssue { id }
        | Op::CreateComment { issue: id, .. }
        | Op::StartTimer { issue: id, .. }
        | Op::LogTime { issue: id, .. } => model.issue(*id).map(|issue| issue.title.clone()),
        Op::UpdateProject { id, .. } | Op::ArchiveProject { id, .. } => {
            model.project(*id).map(|project| project.name.clone())
        }
        Op::ArchiveAttachment { id, .. }
        | Op::RenameAttachment { id, .. }
        | Op::MoveAttachment { id, .. }
        | Op::EraseAttachment { id } => model.attachment(*id).map(|file| file.name.clone()),
        Op::RenameFolder { id, .. }
        | Op::MoveFolder { id, .. }
        | Op::ArchiveFolder { id, .. }
        | Op::EraseFolder { id } => model.folder(*id).map(|folder| folder.name.clone()),
        _ => None,
    }
}

/// One toast for every change the server just refused, with the names `name` finds: several come
/// at once after working offline.
fn refusals(refused: &[client::Rejection], name: impl Fn(&Op) -> Option<String>) -> Option<String> {
    let first = refused.first()?;
    let mut names: Vec<String> = Vec::new();
    for found in refused.iter().filter_map(|rejection| name(&rejection.op)) {
        if !names.contains(&found) {
            names.push(found);
        }
    }
    if refused.len() == 1 {
        let why = match (&first.op, first.code) {
            (
                Op::CreateCycle { .. }
                | Op::ArchiveCycle { .. }
                | Op::UpdateCycle { .. }
                | Op::CompleteCycle { .. },
                RejectCode::Conflict,
            ) => {
                "The sprint changed meanwhile, or another one has those days. The change was undone."
            }
            (Op::PostMessage { share: None, .. }, _) => {
                "The server did not take it. What you wrote is back where you wrote it."
            }
            (Op::PostMessage { text, .. }, _) if !text.is_empty() => {
                "The server did not forward it. Your note is back in that conversation."
            }
            (
                Op::UpdateTimeEntry {
                    archived: Some(false),
                    ..
                },
                RejectCode::Invalid,
            ) => "A day holds at most 24 hours, so that time stays removed.",
            (Op::SetEntryRules { .. }, RejectCode::Conflict) => {
                "These rules would keep an owner or yourself out, so they stay as they were."
            }
            (Op::ResetSecondStep { .. }, RejectCode::Forbidden) => {
                "They need it in another workspace too, or it is your own: it stays."
            }
            (Op::SetSecurity { .. }, RejectCode::Invalid) => {
                "You signed in that way yourself, so it stays on."
            }
            (Op::SetSecurity { .. }, RejectCode::Conflict) => {
                "An owner has no other way to sign in, so it stays on."
            }
            (Op::SetSecurity { .. }, RejectCode::NotFound) => {
                "Sign out and in again first, so Loomis knows which way is yours."
            }
            (_, code) => refusal(code),
        };
        return Some(match names.pop() {
            Some(name) => format!("{name}: {why}"),
            None => why.to_owned(),
        });
    }
    let count = refused.len();
    let shown: Vec<String> = names.into_iter().take(3).collect();
    Some(if shown.is_empty() {
        format!("The server refused {count} changes. They were undone.")
    } else {
        format!(
            "The server refused {count} changes, such as {}. They were undone.",
            shown.join(", ")
        )
    })
}

fn refusal(code: RejectCode) -> &'static str {
    match code {
        RejectCode::Forbidden => "You're not allowed to do that here. The change was undone.",
        RejectCode::NotFound => "That item no longer exists. The change was undone.",
        RejectCode::Conflict => {
            "That already exists, for example a project key. The change was undone."
        }
        RejectCode::VersionTooOld => {
            "This version of Loomis is too old. Update it to keep editing."
        }
        RejectCode::Invalid | RejectCode::Unknown => {
            "The server could not accept that change. It was undone."
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Read before the model: a change that lands in between is drawn again, never missed.
        self.drawn = Some(*self.engine.watch().borrow());
        planning::follow_zone(self.engine.model().time_zone());
        self.follow_insights();
        self.follow_mutes(cx);
        spots::redraw();
        self.fit_sidebar(window);
        self.fit_status(window, cx);
        let p = theme::palette(cx);
        // Every way of moving (clicks, keys, the palette) ends in a render: note the place here.
        self.history.visit(self.place());
        files::redraw(self, window, cx);
        // A call that has the whole screen is all there is, under the same menus.
        self.follow_full_call(window, cx);
        let full = self.full_call();
        let whole = full.then(|| call::screen::page(self, &p, window, cx));
        let (sidebar, peeked) = if full {
            (None, None)
        } else {
            sidebar::place(self, window, cx)
        };
        let title_bar = (!full).then(|| title_bar::render(self, window, cx));
        let mentions = self.mention_layer(window, cx);
        div()
            .id("workspace")
            .debug_selector(|| "workspace".to_owned())
            .key_context(mention::key_context(mentions.is_some()))
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::create_project))
            .on_action(cx.listener(Self::create_workspace))
            .on_action(cx.listener(Self::create_issue))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::full_call_key))
            .on_action(cx.listener(|this, _: &LogOut, window, cx| this.ask_sign_out(window, cx)))
            .child(spots::presses())
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let pressed = event.pressed_button == Some(MouseButton::Left);
                this.pointer_moved(crate::scale::design(event.position.x), pressed, cx);
            }))
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| this.end_resize(cx)))
            .map(|root| navigation(root, cx))
            .map(|root| sidebar_actions(root, cx))
            .map(|root| view_actions(root, cx))
            .map(|root| scroll::actions(root, cx))
            .on_action(cx.listener(|this, _: &PickStatus, window, cx| {
                this.open_picker(panel::Property::Status, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PickPriority, window, cx| {
                this.open_picker(panel::Property::Priority, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PickAssignee, window, cx| {
                this.open_picker(panel::Property::Assignee, window, cx);
            }))
            .on_action(cx.listener(|this, _: &EditDescription, window, cx| {
                this.edit_description(window, cx);
            }))
            .map(|root| planning_actions(root, cx))
            .map(|root| time_actions(root, cx))
            .map(|root| screen_actions(root, cx))
            .map(|root| thread::actions(root, cx))
            .map(|root| mention::actions(root, cx))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .map(|root| history::actions(root, cx))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            // Geist's own line, which the design's `normal` is; GPUI's default is 1.618.
            .line_height(gpui_kit::relative(1.3))
            .bg(p.canvas)
            .text_color(p.text)
            .text_size(px(13.))
            .font_family(theme::FONT)
            .child(crate::glide::wheel())
            .children(title_bar)
            .children(whole.flatten())
            .children((!full).then(|| self.beside(sidebar, window, cx)))
            .children(self.sheet_layer(window, cx))
            .children(peeked)
            .children(mentions)
            .children(self.dialog_layer())
            .children(chat::popups(self, window, cx).into_iter().flatten())
            .children(thread::layer(self, window))
            .children(sprints::change::layer(self, window, cx))
            .children(sprints::start::layer(self, window, cx))
            .children(sprints::finished::layer(self, window, cx))
            .children(milestones::layer(self, window, cx))
            .children(people::forms::layer(self, window, cx))
            .children(files::layer(self, window, cx))
            .children(self.picker.as_ref().map(|picker| picker.layer(window, cx)))
            .children(
                self.palette
                    .as_ref()
                    .map(|palette| palette_layer(palette.view())),
            )
            .children(files::layers(self, window, cx).into_iter().flatten())
            .children(call::layer(self, window, cx))
            .children(confirm::layer(self, window, cx))
            .children(self.toast_layer(&p, cx))
            .children(theme::wave::front(window, cx))
    }
}

impl Workspace {
    /// The sidebar and the open page.
    fn beside(
        &mut self,
        sidebar: Option<gpui_kit::AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let p = theme::palette(cx);
        let banner = banner(self, cx);
        let lost = lost_banner(self, cx);
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .child(spots::name("page"))
            .when(!self.folded(), |main| {
                main.border_l_1().border_color(p.border)
            })
            .children(banner)
            .children(lost)
            .child(self.content(window, cx));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .children(sidebar)
            .child(main)
    }

    /// The toasts, centred 24 px above the bottom edge.
    fn toast_layer(&self, p: &theme::Palette, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        if self.toasts.is_empty() {
            return None;
        }
        // Over the bar of what is picked (`MyTasks.dc.html:288`) and a call's buttons, not on them.
        let over_a_bar = self.choosing_tasks()
            || (self.open_conversation()).is_some_and(|channel| self.shows_call(channel));
        Some(
            div()
                .absolute()
                .bottom(px(if over_a_bar { 84. } else { 24. }))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .children(self.toasts.iter().map(|toast| {
                    motion::fade_rise(
                        ("toast-in", toast.id),
                        // Undo and Close on a toast stay on it.
                        div().occlude().child(toast_view(toast, p, cx)),
                        6.,
                    )
                })),
        )
    }
}

/// Moving the selection and the selected card, and switching layout.
fn navigation(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &NextIssue, window, cx| this.step(1, 0, window, cx)))
        .on_action(cx.listener(|this, _: &PreviousIssue, window, cx| {
            this.step(-1, 0, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ColumnLeft, window, cx| this.step(0, -1, window, cx)))
        .on_action(cx.listener(|this, _: &ColumnRight, window, cx| this.step(0, 1, window, cx)))
        .on_action(cx.listener(|this, _: &MoveUp, window, cx| this.move_card(-1, 0, window, cx)))
        .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.move_card(1, 0, window, cx)))
        .on_action(cx.listener(|this, _: &MoveLeft, window, cx| this.move_card(0, -1, window, cx)))
        .on_action(cx.listener(|this, _: &MoveRight, window, cx| this.move_card(0, 1, window, cx)))
        .on_action(cx.listener(|this, _: &ToggleLayout, window, cx| {
            let other = match this.layout {
                Layout::List => Layout::Board,
                Layout::Board => Layout::List,
            };
            this.set_layout(other, window, cx);
        }))
}

/// Labels, parent, milestone, due date, estimate, archive, purge and attachments.
fn planning_actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    use panel::Property;
    let pick = |property: Property| {
        move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.open_picker(property, window, cx);
        }
    };
    let (labels, start, due, estimate) = (
        pick(Property::Labels),
        pick(Property::Start),
        pick(Property::Due),
        pick(Property::Estimate),
    );
    let (parent, milestone, release, cycle) = (
        pick(Property::Parent),
        pick(Property::Milestone),
        pick(Property::Release),
        pick(Property::Cycle),
    );
    root.on_action(cx.listener(move |this, _: &PickLabels, window, cx| labels(this, window, cx)))
        .on_action(cx.listener(move |this, _: &PickStart, window, cx| start(this, window, cx)))
        .on_action(cx.listener(move |this, _: &PickDue, window, cx| due(this, window, cx)))
        .on_action(
            cx.listener(move |this, _: &PickEstimate, window, cx| estimate(this, window, cx)),
        )
        .on_action(cx.listener(move |this, _: &PickParent, window, cx| parent(this, window, cx)))
        .on_action(
            cx.listener(move |this, _: &PickMilestone, window, cx| milestone(this, window, cx)),
        )
        .on_action(cx.listener(move |this, _: &PickRelease, window, cx| release(this, window, cx)))
        .on_action(cx.listener(move |this, _: &PickCycle, window, cx| cycle(this, window, cx)))
        .on_action(cx.listener(|this, _: &AttachFile, window, cx| this.attach(window, cx)))
        .on_action(cx.listener(|this, _: &PasteFiles, window, cx| this.paste_here(window, cx)))
        .on_action(cx.listener(|this, _: &ArchiveIssue, window, cx| {
            let tasks = this.targets();
            this.archive_or_restore(&tasks, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleDone, _, cx| this.toggle_done(cx)))
        .on_action(cx.listener(|this, _: &PurgeIssue, window, cx| this.purge(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleArchived, _, cx| this.toggle_show_archived(cx)))
}

/// The timer, logging time and the auto timer.
fn time_actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &ToggleTimer, _, cx| this.toggle_timer(cx)))
        .on_action(cx.listener(|this, _: &LogTime, window, cx| this.open_log_time(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleAutoTimer, _, cx| this.toggle_auto_timer(cx)))
}

/// Opening each screen shown instead of the issues, and the keys it has.
fn screen_actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    [
        people::actions,
        people::work::actions,
        time_zone::actions,
        inbox::actions,
        chat::actions,
        call::actions,
        status::actions,
        budget::actions,
        subscriptions::actions,
        insights::actions,
        planning::actions,
        mine::actions,
        reports::actions,
        timesheet::actions,
        github::actions,
        docs::actions,
        backlog::actions,
        sprints::actions,
        milestones::actions,
        triage::actions,
        timeline::actions,
        project_menu::actions,
    ]
    .into_iter()
    .fold(root, |root, actions| actions(root, cx))
}

/// Filters, the X selection and Undo.
fn view_actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenFilter, window, cx| this.open_filter(window, cx)))
        .on_action(cx.listener(|this, _: &ClearFilters, _, cx| this.clear_filters(cx)))
        .on_action(cx.listener(|this, _: &ToggleChosen, _, cx| this.toggle_chosen(cx)))
        .on_action(cx.listener(|this, _: &ChooseAll, _, cx| this.choose_all(cx)))
        .on_action(cx.listener(|this, _: &FoldAll, window, cx| this.fold_all(window, cx)))
        .on_action(cx.listener(Workspace::undo))
        .on_action(cx.listener(|this, _: &GroupBy, window, cx| this.open_grouping(window, cx)))
        .on_action(cx.listener(|this, _: &OrderBy, window, cx| this.open_order(window, cx)))
        .on_action(cx.listener(|this, _: &SaveView, window, cx| this.save_view(window, cx)))
        .on_action(cx.listener(|this, _: &DeleteView, window, cx| this.delete_view(window, cx)))
        .on_action(cx.listener(Workspace::open_palette))
}

/// Why changes are not reaching the server, or not this computer's disk; `None` when they are.
/// While connecting or signing in again, only with changes waiting.
fn sync_trouble(status: client::Status, waiting: usize, server: &str) -> Option<String> {
    let queued = match waiting {
        0 => String::new(),
        1 => " 1 change waiting to sync.".to_owned(),
        n => format!(" {n} changes waiting to sync."),
    };
    let unsaved = match (status.unsaved, waiting) {
        (false, _) => "",
        (true, 0) => "Loomis cannot save on this computer; its disk may be full.",
        (true, _) => {
            "Loomis cannot save on this computer; its disk may be full. Keep Loomis open until \
             your changes sync."
        }
    };
    let connection = match (status.connection, status.trouble) {
        (Connection::Online, _) => String::new(),
        (Connection::Connecting | Connection::NeedsAuth, _) if waiting == 0 => String::new(),
        (Connection::Connecting | Connection::NeedsAuth, _) => format!("Reconnecting.{queued}"),
        (Connection::Offline, Some(Trouble::TooOld)) => {
            format!("This version of Loomis is too old for the server. Update it to sync.{queued}")
        }
        (Connection::Offline, Some(Trouble::Removed)) => format!(
            "You no longer have access to this workspace. Ask its admin to add you again.{queued}"
        ),
        (Connection::Offline, Some(Trouble::Needs(needs))) => {
            format!("{}{queued}", needs.said())
        }
        (Connection::Offline, Some(Trouble::Unreachable) | None) if waiting == 0 => format!(
            "Offline. Changes you make now are kept and sent when Loomis reconnects. No answer \
             from {server}."
        ),
        (Connection::Offline, Some(Trouble::Unreachable) | None) => {
            format!("Offline.{queued} No answer from {server}.")
        }
    };
    let text = format!("{unsaved} {connection}");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// `sync_trouble` as a strip.
fn banner(this: &Workspace, cx: &mut Context<Workspace>) -> Option<impl IntoElement + use<>> {
    let p = theme::palette(cx);
    let status = *this.engine.watch().borrow();
    let waiting = this.engine.model().waiting();
    let text = sync_trouble(status, waiting, this.engine.server())?;
    let way = match status.trouble {
        _ if status.connection != Connection::Offline => None,
        Some(Trouble::Needs(Needs::SecondStep)) => {
            let code = strip_button("strip-code", "Enter your code");
            Some(
                code.on_click(cx.listener(|this, _, window, cx| this.open_second_step(window, cx))),
            )
        }
        Some(Trouble::Needs(needs)) => {
            let again = strip_button("strip-sign-in", "Sign in again");
            Some(again.on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(WorkspaceEvent::SignInAgain(needs));
            })))
        }
        _ => Some(sync_now("strip-sync-now", cx)),
    };
    Some(strip("offline", text, way, &p))
}

/// Writes kept from the last run that could not be read back; it stays until dismissed.
fn lost_banner(this: &Workspace, cx: &mut Context<Workspace>) -> Option<impl IntoElement + use<>> {
    let p = theme::palette(cx);
    let text = "Some changes from last time could not be read, so they may not have been sent. \
                Check your latest work.";
    this.lost.then(|| {
        let dismiss =
            strip_button("strip-lost", "Got it").on_click(cx.listener(|this, _, window, cx| {
                this.lost = false;
                this.page_focus().focus(window, cx);
                cx.notify();
            }));
        strip("lost", text.to_owned(), Some(dismiss), &p)
    })
}

/// A flush strip across the page, lined up with its content.
fn strip(
    id: &'static str,
    text: String,
    button: Option<ui::Button>,
    p: &theme::Palette,
) -> impl IntoElement + use<> {
    let text = SharedString::from(text);
    div()
        .id(id)
        .role(Role::Status)
        .aria_label(text.clone())
        .flex_none()
        .min_h(px(34.))
        .px(px(28.))
        .py(px(4.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(p.warn_bg)
        .text_size(px(12.5))
        .text_color(p.warn)
        .child(ui::icon(crate::icons::Icon::Cloud, 15., p.warn))
        .child(div().flex_1().min_w_0().child(text))
        .children(button)
}

fn strip_button(id: &'static str, label: &'static str) -> ui::Button {
    ui::text_button(id, label)
        .debug_selector(move || id.to_owned())
        .outline()
        .small()
        .flex_none()
}

/// Connects at once instead of at the next retry.
fn sync_now(id: &'static str, cx: &mut Context<Workspace>) -> ui::Button {
    strip_button(id, "Sync now").on_click(cx.listener(|this, _, _, _| this.engine.retry()))
}

fn toast_view(
    toast: &Toast,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    // `Main.dc.html:321`: the main button's colours, a green dot, the popover shadow.
    div()
        .id(("toast", toast.id))
        .role(Role::Alert)
        .aria_label(toast.text.clone())
        .max_w(px(420.))
        .px(px(16.))
        .py(px(10.))
        .rounded(px(12.))
        .bg(p.primary)
        .text_color(p.on_primary)
        .text_size(px(13.))
        .shadow(ui::lifted(p))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(div().flex_none().size(px(6.)).rounded_full().bg(theme::LIVE))
        // A shrinkable box, so long text wraps inside the toast instead of running off it.
        .child(div().flex_1().min_w_0().child(toast.text.clone()))
        .when(toast.undo.is_some(), |row| {
            let id = toast.id;
            // On the `pri` fill the kit ghost hover would put `tx` on grey: keep `onpri` text and
            // tint with it instead.
            let ink = gpui_kit::Hsla::from(p.on_primary);
            let colours = ButtonCustomVariant::new(cx)
                .foreground(ink)
                .hover_foreground(ink)
                .hover(ink.opacity(0.12))
                .active(ink.opacity(0.2));
            // Ctrl+Z does the same from the keyboard, so this is not a Tab stop.
            row.child(
                ui::text_button(("undo", id), "Undo")
                    .custom(colours)
                    .small()
                    .tooltip(hint("Undo, Ctrl+Z"))
                    .tab_stop(false)
                    .on_click(cx.listener(move |this, _, _, cx| this.undo_toast(id, cx))),
            )
        })
}

/// Project switching, hiding the sidebar and pins.
fn sidebar_actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    macro_rules! go_to {
        ($root:expr, $($action:ident => $nth:literal),*) => {
            $root$(.on_action(cx.listener(|this, _: &$action, window, cx| {
                this.go_to_project($nth, window, cx);
            })))*
        };
    }
    let root = go_to!(root, Project1 => 1, Project2 => 2, Project3 => 3, Project4 => 4,
        Project5 => 5, Project6 => 6, Project7 => 7, Project8 => 8, Project9 => 9);
    root.on_action(cx.listener(|this, _: &NextProject, window, cx| {
        this.step_project(1, window, cx);
    }))
    .on_action(cx.listener(|this, _: &PreviousProject, window, cx| {
        this.step_project(-1, window, cx);
    }))
    .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)))
    .on_action(cx.listener(|this, _: &TogglePin, _, cx| this.toggle_pin(cx)))
}

/// Ctrl+K's palette, the one popup centred across the window. A clear backdrop over the whole
/// window takes the click that closes it, so that click reaches nothing else, the sheet's scrim
/// included.
fn palette_layer(palette: Entity<palette::Palette>) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .pt(px(80.))
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
        .flex()
        .justify_center()
        .items_start()
        .child(motion::pop_in("palette-in", palette))
}

#[cfg(test)]
mod tests;
