package com.loomis.mobile.ui.model

import androidx.compose.runtime.Immutable
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// What Rust sends, field for field (crates/mobile/src/message.rs). A day is its number since
// 1970-01-01. Rules such as canEdit and dueGroup arrive worked out; the app only draws them.

@Serializable
enum class StatusCategory { Backlog, Todo, InProgress, Done, Canceled }

@Serializable
enum class Priority { None, Urgent, High, Medium, Low }

@Serializable
enum class Health { OnTrack, AtRisk, OffTrack }

@Serializable
enum class Reaction { ThumbsUp, Heart, Party, Laugh, Eyes, Thanks }

@Serializable
enum class DueGroup { Overdue, Today, Week, Later, Undated }

/** Named, Answered, Shouted and Called are about a message, those with a week about that, Renewal about a subscription, the others about a task. Unknown is one of a newer Loomis. */
@Serializable
enum class InboxKind { Mention, Assigned, Named, Answered, Shouted, Called, Reminded, Commented, Moved, PullOpened, PullMerged, PullClosed, WeekSent, WeekApproved, WeekReturned, Renewal, Unknown }

@Serializable
enum class ChannelKind { Public, Private, Client, Direct }

/** What a person hears about a channel. */
@Serializable
enum class Notify { All, Mentions, Nothing }

@Serializable
enum class WeekApproval { Open, Sent, Approved, Returned }

@Serializable
enum class MeasureKind { Finished, Hours, Spent }

@Serializable
enum class Link { Connecting, Online, Offline, TooOld, Removed, SignIn, SecondStep }

@Serializable
enum class Provider {
    @SerialName("google")
    Google,

    @SerialName("microsoft")
    Microsoft,

    @SerialName("github")
    GitHub,
}

/** The sign on a person's picture. */
@Serializable
enum class Presence { Offline, Away, InCall, Online, DoNotDisturb }

@Serializable
data class Person(val id: String, val name: String, val slot: Int, val presence: Presence = Presence.Offline, val picture: String? = null)

/** What stands beside that sign in words. */
@Serializable
data class Status(val presence: Presence, val untilMs: Long? = null, val text: String = "", val lastSeenMs: Long? = null)

@Serializable
enum class Choice { Automatic, Away, DoNotDisturb, AppearOffline }

/** What a person set their own status to. */
@Serializable
data class OwnStatus(
    val choice: Choice = Choice.Automatic,
    /** When do not disturb ends. */
    val untilMs: Long? = null,
    val text: String = "",
    val textUntilMs: Long? = null,
    val hidesLastSeen: Boolean = false,
)

/** What the text of the own status may be: its longest, and texts to take instead of writing one. */
@Serializable
data class StatusTexts(val longest: Int, val quick: List<QuickText>)

/** A text for the own status, and for how many minutes it stands; null is until the day is over. */
@Serializable
data class QuickText(val text: String, val minutes: Int? = null)

@Serializable
data class WorkspaceChoice(
    val id: String,
    val name: String,
    val mark: Mark = Mark(),
    /** What one has to do before it opens, in words. */
    val needs: String? = null,
)

/** What stands for a workspace: its [picture], or the shape numbered [look] until that is here. */
@Serializable
data class Mark(val picture: String? = null, val look: Int = 0)

/** A shape on a ground of two colours, drawn in a square of 64; the forms are SVG path data. */
@Serializable
data class LookShape(val from: Int, val to: Int, val back: String, val front: String)

@Serializable
data class ProjectRef(val id: String, val key: String, val name: String, val color: String)

@Serializable
data class State(val id: String, val name: String, val category: StatusCategory)

@Serializable
data class Label(val id: String, val name: String, val color: String)

@Serializable
data class Progress(val done: Int = 0, val total: Int = 0, val percent: Int = 0)

@Serializable
data class Task(
    val id: String,
    val key: String,
    val title: String,
    val project: ProjectRef,
    val state: State,
    val priority: Priority,
    /** Its priority and its date ask for work on it now. */
    val pressing: Boolean = false,
    val assignee: Person? = null,
    val labels: List<Label>,
    val due: Int? = null,
    /** The time it is due on that day, in minutes after midnight. */
    val dueMinute: Int? = null,
    val dueGroup: DueGroup,
    val estimate: Int? = null,
    val subtasks: Progress,
    val canEdit: Boolean,
    /** Whether this person may also change its dates. */
    val canPlan: Boolean = false,
    val canTrack: Boolean,
    val timing: Boolean,
)

@Serializable
data class Timer(
    val entry: String,
    val task: String,
    val key: String,
    val title: String,
    val project: ProjectRef,
    val startedMs: Long? = null,
    val loggedMinutes: Int,
)

@Serializable
data class Week(
    val monday: Int,
    val days: List<Int>,
    val total: Int,
    val billable: Int,
    val today: Int,
    val dayTarget: Int,
)

@Serializable
data class HomeData(
    val today: Int,
    val name: String,
    val open: Int,
    val soon: Int,
    val overdue: Int,
    val focus: List<Task>,
    val timer: Timer? = null,
    val week: Week,
    val split: List<Slice>,
    val needs: List<Need>,
    val canTrack: Boolean,
)

/** Minutes that went into one project. */
@Serializable
data class Slice(val project: ProjectRef, val minutes: Int)

/** One card of "Needs you". */
@Serializable
sealed interface Need {
    @Serializable
    @SerialName("Weeks")
    data class Weeks(val people: List<Person>) : Need

    @Serializable
    @SerialName("Word")
    data class Word(val item: InboxItem) : Need

    @Serializable
    @SerialName("Late")
    data class Late(val risk: Risk, val project: ProjectRef) : Need

    @Serializable
    @SerialName("Budget")
    data class Budget(val standing: Standing) : Need
}

/** A milestone that [count] tasks run past; [task] ends last. */
@Serializable
data class Risk(val milestone: Milestone, val task: String, val title: String, val ends: Int, val count: Int)

@Serializable
data class Milestone(val id: String, val name: String, val day: Int)

/** How a project stands. [used] is the percent of its budget, null when there is none to see. */
@Serializable
data class Standing(
    val project: ProjectRef,
    val health: Health? = null,
    val used: Int? = null,
    val budget: String? = null,
    val lasts: Lasts? = null,
    val next: Milestone? = null,
    val progress: Progress,
    val target: Int? = null,
)

/** How long a budget lasts at the pace of late. */
@Serializable
sealed interface Lasts {
    @Serializable
    @SerialName("UsedUp")
    data object UsedUp : Lasts

    @Serializable
    @SerialName("Until")
    data class Until(val day: Int) : Lasts

    @Serializable
    @SerialName("Open")
    data object Open : Lasts
}

@Serializable
data class TasksData(
    val today: Int,
    val groups: List<TaskGroup>,
    val done: List<Task>,
    /** The columns of a board of these tasks, in workflow order. */
    val stages: List<Stage> = emptyList(),
    val timer: Timer? = null,
)

/** What a status is in any project, and the [states] that are this one there. */
@Serializable
data class Stage(val name: String, val category: StatusCategory, val states: List<StageState>)

@Serializable
data class StageState(val project: String, val state: State)

@Serializable
data class TaskGroup(val group: DueGroup, val tasks: List<Task>)

@Serializable
data class ProjectsData(
    val projects: List<ProjectCard>,
    val canCreate: Boolean,
    /** Archived ones this person can bring back. */
    val archived: List<ProjectRef> = emptyList(),
)

@Serializable
data class ProjectCard(
    val project: ProjectRef,
    val progress: Progress,
    val health: Health? = null,
    val target: Int? = null,
    val team: List<Person>,
    val people: Int,
    /** Whether its budget opens for this person. */
    val budget: Boolean = false,
    /** Whether what it pays for again and again opens for this person. */
    val subscriptions: Boolean = false,
)

@Serializable
data class ProjectData(
    val today: Int,
    val card: ProjectCard,
    val columns: List<Column>,
    val standing: Standing,
    val canCreateTask: Boolean,
    val showing: Showing = Showing(),
)

@Serializable
enum class TaskKind { Task, Bug, Feature, Improvement }

/** Which tasks of a project its list and board show, and how. A choice that is empty lets all through; null in it stands for those without one. */
@Serializable
data class Showing(
    val states: List<String> = emptyList(),
    val priorities: List<Priority> = emptyList(),
    val assignees: List<String?> = emptyList(),
    val types: List<TaskKind> = emptyList(),
    val labels: List<String> = emptyList(),
    val due: List<DueGroup> = emptyList(),
    val milestones: List<String?> = emptyList(),
    val releases: List<String?> = emptyList(),
    val sprints: List<String?> = emptyList(),
    /** Only the tasks of this week or month. */
    val period: Period? = null,
    val countBy: CountBy = CountBy.Due,
    val archived: Boolean = false,
    val group: GroupBy = GroupBy.Status,
    val order: Order = Order.Manual,
    val saved: String? = null,
)

/** A week from its Monday, or a month from its first day. */
@Serializable
data class Period(val every: Every, val first: Int)

@Serializable
enum class Every { Week, Month }

/** The day of a task that puts it in a [Period]: when it is due, every day from its start to then, or when it was made. */
@Serializable
enum class CountBy { Due, Plan, Made }

@Serializable
enum class GroupBy { Status, Milestone, Release, Assignee, Priority, None }

@Serializable
enum class Order { Manual, Priority, Newest }

@Serializable
enum class Layout { List, Board }

@Serializable
data class ListData(
    val today: Int,
    val project: ProjectRef,
    val showing: Showing,
    val groups: List<ListGroup>,
    val options: Options,
    val views: List<SavedView>,
    val canCreateTask: Boolean,
)

/** Has at most one of the marks. */
@Serializable
data class ListGroup(val name: String, val state: State? = null, val person: Person? = null, val priority: Priority? = null, val plan: String? = null, val tasks: List<Task>) {
    /** Names are no use: two milestones can have the same one. */
    val key: String get() = state?.id ?: person?.id ?: priority?.name ?: plan ?: name
}

@Serializable
data class SavedView(val id: String, val name: String, val showing: Showing, val layout: Layout)

/** A sprint a task can be in, [now] while today is one of its days. */
@Serializable
data class SprintRef(val id: String, val name: String, val starts: Int, val ends: Int, val now: Boolean)

/** Where several tasks go at once. */
@Serializable
sealed interface TasksTo {
    @Serializable
    @SerialName("State")
    data class State(val id: String) : TasksTo

    @Serializable
    @SerialName("Done")
    data object Done : TasksTo

    @Serializable
    @SerialName("Review")
    data object Review : TasksTo
}

@Serializable
data class TimelineData(
    val today: Int,
    val project: ProjectRef,
    val bars: List<Bar>,
    val milestones: List<Milestone>,
    val risk: Risk? = null,
    val canPlan: Boolean,
)

/** How a milestone or a release stands. A milestone is reached once its tasks are done, a release once it is out. */
enum class Reach { Late, Upcoming, Undated, Reached }

/** The milestones and releases of a project, in the order they are shown. */
@Serializable
data class PlansData(
    val today: Int,
    val project: ProjectRef,
    val milestones: List<Plan>,
    val releases: List<Plan>,
    /** Whether this person may make and change them. */
    val canPlan: Boolean,
)

@Serializable
data class Plan(
    val id: String,
    val name: String,
    /** What it is for, in a line; may be empty. */
    val about: String,
    val day: Int? = null,
    /** The day a release went out. */
    val released: Int? = null,
    val done: Int,
    val total: Int,
    val reach: Reach,
    /** Open ones first. */
    val tasks: List<Task>,
)

/** A milestone or a release a task is in, or can be put in. */
@Serializable
data class PlanRef(val id: String, val name: String, val day: Int? = null)

@Serializable
data class Bar(val task: Task, val start: Int, val end: Int, val percent: Int)

@Serializable
data class Column(val state: State, val tasks: List<Task>)

@Serializable
data class TaskData(
    val today: Int,
    val task: Task,
    val description: String,
    val start: Int? = null,
    val archived: Boolean,
    val parent: Task? = null,
    val subtasks: List<Task>,
    val blockedBy: List<Task>,
    val loggedMinutes: Int,
    val options: Options,
    val comments: List<Comment>,
    val commentsLoaded: Boolean,
    val news: Boolean,
    val olderComments: Boolean,
    val canComment: Boolean,
    val milestone: PlanRef? = null,
    val release: PlanRef? = null,
    val blocking: List<Task> = emptyList(),
    val files: List<File> = emptyList(),
    val trashed: List<File> = emptyList(),
    val going: List<Going> = emptyList(),
    val kind: TaskKind = TaskKind.Task,
    val sprint: SprintRef? = null,
    /** Whether it waits on triage. */
    val triage: Boolean = false,
    /** What happened to it, newest first. */
    val changes: List<TaskChanged> = emptyList(),
    /** The server has more of them than it sent. */
    val olderChanges: Boolean = false,
)

/** One change of a task, in words: "moved it from Todo to In progress". Without [who] an integration did it, or someone who left. */
@Serializable
data class TaskChanged(val who: Person? = null, val name: String, val did: String, val atMs: Long)

/** How one task belongs to another: it is a step of it, waits for it, or holds it up. */
enum class Tie { Parent, WaitsFor, Blocks }

@Serializable
data class Options(
    val states: List<State>,
    val labels: List<Label>,
    val people: List<Person>,
    val milestones: List<PlanRef> = emptyList(),
    val releases: List<PlanRef> = emptyList(),
    val sprints: List<SprintRef> = emptyList(),
    val canLabel: Boolean = false,
    /** Whether this person may give tasks dates. */
    val canPlan: Boolean = false,
)

@Serializable
data class Comment(
    val id: String,
    val author: Person? = null,
    val parent: String? = null,
    val body: String,
    val createdMs: Long,
    val edited: Boolean,
    val deleted: Boolean,
    val reactions: List<ReactionCount>,
    val canEdit: Boolean = false,
    val canDelete: Boolean = false,
)

@Serializable
data class ReactionCount(val reaction: Reaction, val emoji: String, val count: Int, val mine: Boolean)

@Serializable
data class InboxData(val items: List<InboxItem>, val unread: Int)

@Serializable
data class InboxItem(
    val id: String,
    val kind: InboxKind = InboxKind.Unknown,
    val actor: Person? = null,
    val task: Task? = null,
    val message: Place? = null,
    val week: WeekRef? = null,
    val renewal: RenewalRef? = null,
    val text: String,
    val createdMs: Long,
    val read: Boolean,
)

/** A subscription of a project that renews on [day]. */
@Serializable
data class RenewalRef(val subscription: String, val project: ProjectRef, val name: String, val day: Int)

/** A timesheet week and how it stands now. */
@Serializable
data class WeekRef(val monday: Int, val approval: WeekApproval)

/** What comes by email when it was not read here. */
@Serializable
data class EmailChoices(val tasks: Boolean, val chat: Boolean, val github: Boolean, val timesheets: Boolean)

/** Where a message stands. */
@Serializable
data class Place(val channel: String, val name: String, val thread: String? = null, val message: String? = null)

@Serializable
data class ChatsData(
    val chats: List<Chat>,
    val people: List<Colleague>,
    val canCreate: Boolean,
    val saved: Int = 0,
    /** Messages that wait to be sent or are brought back. */
    val waiting: Int = 0,
    /** The favourites, if there are any, and this person's groups. No chat is in two of them. */
    val groups: List<Kin> = emptyList(),
    val voice: Boolean = false,
)

/** A channel, or a direct chat with [person]. */
@Serializable
data class Chat(
    val id: String,
    val kind: ChannelKind,
    val name: String,
    val topic: String,
    val person: Person? = null,
    /** Theirs. */
    val status: Status? = null,
    val people: Int,
    val last: LastWord? = null,
    val unread: Int,
    val notify: Notify,
    val mutedUntil: Long? = null,
    /** Nothing about it is told now, for a while or for good. */
    val quiet: Boolean = false,
    /** Calls into it ring here, unless it is [quiet]. */
    val rings: Boolean = true,
    /** It can have a call; [voice] channels are there for that. */
    val calls: Boolean = false,
    val voice: Boolean = false,
    /** Who is in its call now. */
    val inCall: List<Person> = emptyList(),
    /** Something was written here and not sent. */
    val draft: Boolean = false,
    /** This person is in it. */
    val joined: Boolean = false,
    val canPost: Boolean = false,
)

@Serializable
data class LastWord(val author: String, val mine: Boolean, val text: String, val createdMs: Long)

@Serializable
data class Colleague(
    val person: Person,
    val role: String,
    val status: Status,
    /** Of the channels, they can only be in those for clients. */
    val guest: Boolean = false,
)

@Serializable
data class ChatData(
    val chat: Chat,
    val thread: String? = null,
    val root: Message? = null,
    val messages: List<Message>,
    val loaded: Boolean,
    val older: Boolean,
    val typing: List<String>,
    val people: List<Person>,
    val canPost: Boolean,
    /** Only chosen people write here. */
    val chosen: Boolean = false,
    val pins: Int = 0,
    val pin: String? = null,
    /** How many messages were not read yet, and the first of them. */
    val news: Int = 0,
    val firstNew: String? = null,
    /** Null when this person cannot tell everyone, or not change who writes. */
    val shout: ShoutSize? = null,
    val writers: WhoWrites? = null,
    /** This person's files that are not sent yet. */
    val going: List<Going> = emptyList(),
    /** How many of this person's messages here wait for their time. */
    val waiting: Int = 0,
)

/** A file on its way into a chat or onto a task: how far it is, or the [error] that keeps it. */
@Serializable
data class Going(
    val id: String,
    val name: String,
    val percent: Int? = null,
    val error: String? = null,
    /** How long it is, when it is a spoken message. */
    val voice: Int? = null,
)

/** Everyone in a channel, or those who are here now. */
@Serializable
enum class Shout { Everyone, Here }

/** How many people each tells; more than [asksAbove] asks first. */
@Serializable
data class ShoutSize(val everyone: Int, val here: Int, val asksAbove: Int)

@Serializable
data class WhoWrites(val everyone: Boolean, val people: List<String>, val members: List<Person>)

/** Pinned messages of [channel], or without one those saved for later, those to be sent, and those one is told of again. */
@Serializable
data class KeptData(val channel: String? = null, val items: List<Kept>, val waiting: List<Waiting> = emptyList(), val reminders: List<Kept> = emptyList())

@Serializable
data class Kept(val message: Message, val place: Place)

/** Equal ones are drawn once, though every change to a chat brings new copies. */
@Immutable
@Serializable
data class Message(
    val id: String,
    val author: Person? = null,
    val mine: Boolean,
    val text: String,
    /** Whom the text names, in its order and as often. */
    val mentions: List<String> = emptyList(),
    /** [text] as it is drawn. */
    val body: List<Block> = emptyList(),
    /** All of it in one line, for where only that fits. Hidden words stay hidden. */
    val said: String = "",
    /** A few emoji and nothing else. */
    val large: Boolean = false,
    /** What happened, for a line that nobody wrote. */
    val event: String? = null,
    /** The call that this line is about. */
    val call: CallLine? = null,
    val reply: Replied? = null,
    val shared: Quote? = null,
    val createdMs: Long,
    val edited: Boolean,
    val deleted: Boolean,
    val decided: Boolean,
    val pinned: Boolean = false,
    val saved: Boolean = false,
    /** When this person is told of it again. */
    val remindMs: Long? = null,
    val sending: Boolean,
    val task: Task? = null,
    val poll: Poll? = null,
    val files: List<File>,
    val reactions: List<EmojiCount>,
    val replies: Int,
    val canEdit: Boolean,
    val canDelete: Boolean,
    /** Reply and react. */
    val canAnswer: Boolean = false,
    /** Pin it, decide it, make a task of it. */
    val canMark: Boolean = false,
    val canForward: Boolean = false,
)

/** What a message replies to, as that is now. */
@Serializable
data class Replied(val id: String, val state: RepliedState, val author: Person? = null, val text: String = "")

@Serializable
enum class RepliedState { Here, Deleted, Loading }

/** A part of a message's text. */
@Serializable
sealed interface Block {
    @Serializable
    @SerialName("Text")
    data class Text(val spans: List<Span>) : Block

    @Serializable
    @SerialName("Quote")
    data class Quote(val spans: List<Span>) : Block

    /** Numbered from [from] on, or with dots without it. */
    @Serializable
    @SerialName("List")
    data class Items(val from: Int? = null, val items: List<List<Span>>) : Block

    @Serializable
    @SerialName("Code")
    data class Code(val language: String = "", val text: String) : Block
}

/** Words that look alike, and what a press on them opens. */
@Serializable
data class Span(
    val text: String,
    val bold: Boolean = false,
    val italic: Boolean = false,
    val struck: Boolean = false,
    val code: Boolean = false,
    val hidden: Boolean = false,
    /** An address that is not [text] itself is shown before it opens. */
    val link: String? = null,
    val task: String? = null,
    val message: String? = null,
    /** It names someone, and [me] this person. */
    val person: Boolean = false,
    val me: Boolean = false,
)

/** A message passed on: who said it, what, and where it stands for someone who reads there. */
@Serializable
data class Quote(
    val id: String = "",
    val author: String,
    val text: String,
    val body: List<Block> = emptyList(),
    val createdMs: Long? = null,
    val files: List<File> = emptyList(),
    val place: Place? = null,
)

/** What was written in a chat and not sent. */
@Serializable
data class Unsent(val text: String = "", val mentions: List<String> = emptyList(), val replyTo: String? = null, val quiet: Boolean = false)

/** Who answered a message with one emoji. */
@Serializable
data class Reacted(val emoji: String, val people: List<Person>)

/** The skin of the hands and people among emoji, with a hand in it. */
@Serializable
enum class Tone(val hand: String) { None("✋"), Light("✋🏻"), MediumLight("✋🏼"), Medium("✋🏽"), MediumDark("✋🏾"), Dark("✋🏿") }

@Serializable
data class Emoji(val glyph: String, val name: String, val code: String)

/** Every emoji, in the chosen [tone]. */
@Serializable
data class EmojiBook(val tone: Tone, val often: List<String>, val groups: List<EmojiGroup>)

@Serializable
data class EmojiGroup(val name: String, val emoji: List<Emoji>)

@Serializable
enum class FileKind {
    @SerialName("picture") Picture,
    @SerialName("pdf") Pdf,
    @SerialName("text") Text,
    @SerialName("word") Word,
    @SerialName("excel") Excel,
    @SerialName("power_point") PowerPoint,
    @SerialName("video") Video,
    @SerialName("sound") Sound,
    @SerialName("other") Other,
}

/** A file of a chat, or of a task, where it is also known who put it there and whether this person may change it. */
@Serializable
data class File(
    val id: String,
    val name: String,
    val size: Long,
    val kind: FileKind,
    /** There are pictures of it. */
    val pictured: Boolean,
    /** Another app may be asked to open it. */
    val opens: Boolean,
    val voice: Voice? = null,
    val by: Person? = null,
    val createdMs: Long? = null,
    val canChange: Boolean = false,
)

/** What stands in a text file; [cut] when there is more. */
@Serializable
data class FileWords(val text: String, val cut: Boolean)

/** How many [pages] a PDF has, once they are counted. */
@Serializable
data class FileFacts(val pages: Int? = null)

@Serializable
data class EmojiCount(val emoji: String, val count: Int, val mine: Boolean)

@Serializable
data class TimeData(val today: Int, val timer: Timer? = null, val weeks: List<TimeWeek>, val canTrack: Boolean)

@Serializable
data class TimeWeek(
    val monday: Int,
    val total: Int,
    val target: Int,
    val days: List<TimeDay>,
    val approval: WeekApproval,
    val note: String,
    val canSubmit: Boolean,
)

@Serializable
data class TimeDay(val day: Int, val minutes: Int, val split: List<Slice>, val entries: List<Entry>)

@Serializable
data class ReportsData(
    val today: Int,
    val approvals: List<SentWeek>,
    val canApprove: Boolean,
    val weeks: List<Int>,
    val measures: List<Measure>,
    val projects: List<Standing>,
)

@Serializable
data class SentWeek(val user: Person, val monday: Int, val note: String, val minutes: Int? = null)

/** One value for each of the weeks, and the same as people read it. */
@Serializable
data class Measure(val kind: MeasureKind, val values: List<Long>, val shown: List<String>)

@Serializable
data class Entry(
    val id: String,
    val task: String,
    val key: String,
    val title: String,
    val project: ProjectRef,
    val minutes: Int,
    val note: String,
    val billable: Boolean,
    val locked: Boolean,
)

@Serializable
data class ComposeData(val today: Int, val projects: List<ComposeProject>)

@Serializable
data class ComposeProject(val project: ProjectRef, val options: Options)

@Serializable
data class SearchHits(val projects: List<ProjectRef>, val people: List<Colleague>, val tasks: List<Task>)
