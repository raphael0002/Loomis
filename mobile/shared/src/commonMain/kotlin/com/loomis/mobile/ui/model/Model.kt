package com.loomis.mobile.ui.model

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

/** Named and Answered are about a message, those with a week about that, the others about a task. */
@Serializable
enum class InboxKind { Mention, Assigned, Named, Answered, Commented, Moved, PullOpened, PullMerged, PullClosed, WeekSent, WeekApproved, WeekReturned }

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
enum class Link { Connecting, Online, Offline, TooOld, Removed }

@Serializable
enum class Provider {
    @SerialName("google")
    Google,

    @SerialName("microsoft")
    Microsoft,

    @SerialName("github")
    GitHub,
}

@Serializable
data class Person(val id: String, val name: String, val slot: Int)

@Serializable
data class WorkspaceChoice(val id: String, val name: String)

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
    val assignee: Person? = null,
    val labels: List<Label>,
    val due: Int? = null,
    val dueGroup: DueGroup,
    val estimate: Int? = null,
    val subtasks: Progress,
    val canEdit: Boolean,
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
    val timer: Timer? = null,
)

@Serializable
data class TaskGroup(val group: DueGroup, val tasks: List<Task>)

@Serializable
data class ProjectsData(val projects: List<ProjectCard>, val canCreate: Boolean)

@Serializable
data class ProjectCard(
    val project: ProjectRef,
    val progress: Progress,
    val health: Health? = null,
    val target: Int? = null,
    val team: List<Person>,
    val people: Int,
)

@Serializable
data class ProjectData(
    val today: Int,
    val card: ProjectCard,
    val columns: List<Column>,
    val standing: Standing,
    val canCreateTask: Boolean,
)

@Serializable
data class TimelineData(
    val today: Int,
    val project: ProjectRef,
    val bars: List<Bar>,
    val milestones: List<Milestone>,
    val risk: Risk? = null,
    val canPlan: Boolean,
)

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
)

@Serializable
data class Options(val states: List<State>, val labels: List<Label>, val people: List<Person>)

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
)

@Serializable
data class ReactionCount(val reaction: Reaction, val emoji: String, val count: Int, val mine: Boolean)

@Serializable
data class InboxData(val items: List<InboxItem>, val unread: Int)

@Serializable
data class InboxItem(
    val id: String,
    val kind: InboxKind,
    val actor: Person? = null,
    val task: Task? = null,
    val message: Place? = null,
    val week: WeekRef? = null,
    val text: String,
    val createdMs: Long,
    val read: Boolean,
)

/** A timesheet week and how it stands now. */
@Serializable
data class WeekRef(val monday: Int, val approval: WeekApproval)

/** What comes by email when it was not read here. */
@Serializable
data class EmailChoices(val tasks: Boolean, val chat: Boolean, val github: Boolean, val timesheets: Boolean)

/** Where a message stands. */
@Serializable
data class Place(val channel: String, val name: String, val thread: String? = null)

@Serializable
data class ChatsData(val chats: List<Chat>, val people: List<Colleague>, val canCreate: Boolean)

/** A channel, or a direct chat with [person]. */
@Serializable
data class Chat(
    val id: String,
    val kind: ChannelKind,
    val name: String,
    val topic: String,
    val person: Person? = null,
    val online: Boolean,
    val people: Int,
    val last: LastWord? = null,
    val unread: Int,
    val notify: Notify,
)

@Serializable
data class LastWord(val author: String, val mine: Boolean, val text: String, val createdMs: Long)

@Serializable
data class Colleague(val person: Person, val role: String, val online: Boolean)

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
)

@Serializable
data class Message(
    val id: String,
    val author: Person? = null,
    val mine: Boolean,
    val text: String,
    /** Whom the text names, in its order and as often. */
    val mentions: List<String> = emptyList(),
    val shared: Quote? = null,
    val createdMs: Long,
    val edited: Boolean,
    val deleted: Boolean,
    val decided: Boolean,
    val sending: Boolean,
    val task: Task? = null,
    val files: List<File>,
    val reactions: List<EmojiCount>,
    val replies: Int,
    val canEdit: Boolean,
    val canDelete: Boolean,
)

/** A message passed on: who said it, and what. */
@Serializable
data class Quote(val author: String, val text: String)

@Serializable
data class File(val id: String, val name: String, val size: Long)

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
data class SentWeek(val user: Person, val monday: Int, val note: String)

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
