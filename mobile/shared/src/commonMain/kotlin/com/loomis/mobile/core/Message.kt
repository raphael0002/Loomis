package com.loomis.mobile.core

import com.loomis.mobile.ui.model.Billed
import com.loomis.mobile.ui.model.BudgetData
import com.loomis.mobile.ui.model.CallAction
import com.loomis.mobile.ui.model.CallsData
import com.loomis.mobile.ui.model.ChannelData
import com.loomis.mobile.ui.model.ChatData
import com.loomis.mobile.ui.model.ChatsData
import com.loomis.mobile.ui.model.ComposeData
import com.loomis.mobile.ui.model.ConnectionsData
import com.loomis.mobile.ui.model.DecisionsData
import com.loomis.mobile.ui.model.DocumentsData
import com.loomis.mobile.ui.model.EmailChoices
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.GitHubData
import com.loomis.mobile.ui.model.Grant
import com.loomis.mobile.ui.model.HomeData
import com.loomis.mobile.ui.model.InboxData
import com.loomis.mobile.ui.model.InsightsData
import com.loomis.mobile.ui.model.Keep
import com.loomis.mobile.ui.model.KeptData
import com.loomis.mobile.ui.model.Layout
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.LinkChange
import com.loomis.mobile.ui.model.ListData
import com.loomis.mobile.ui.model.Listing
import com.loomis.mobile.ui.model.Looking
import com.loomis.mobile.ui.model.Mark
import com.loomis.mobile.ui.model.MemberData
import com.loomis.mobile.ui.model.Notify
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.model.OwnEmoji
import com.loomis.mobile.ui.model.OwnStatus
import com.loomis.mobile.ui.model.PeopleData
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.PersonData
import com.loomis.mobile.ui.model.PlansData
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.ProfileData
import com.loomis.mobile.ui.model.ProjectData
import com.loomis.mobile.ui.model.ProjectRole
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.model.Provider
import com.loomis.mobile.ui.model.RatesData
import com.loomis.mobile.ui.model.Reaction
import com.loomis.mobile.ui.model.ReportOf
import com.loomis.mobile.ui.model.ReportsData
import com.loomis.mobile.ui.model.RingsFrom
import com.loomis.mobile.ui.model.RolesData
import com.loomis.mobile.ui.model.Same
import com.loomis.mobile.ui.model.ScheduleData
import com.loomis.mobile.ui.model.SecurityData
import com.loomis.mobile.ui.model.SettingsData
import com.loomis.mobile.ui.model.Shout
import com.loomis.mobile.ui.model.Showing
import com.loomis.mobile.ui.model.SprintTo
import com.loomis.mobile.ui.model.SprintsData
import com.loomis.mobile.ui.model.StatusTexts
import com.loomis.mobile.ui.model.SubscriptionDraft
import com.loomis.mobile.ui.model.SubscriptionState
import com.loomis.mobile.ui.model.SubscriptionsData
import com.loomis.mobile.ui.model.TaskData
import com.loomis.mobile.ui.model.TaskGitData
import com.loomis.mobile.ui.model.TaskKind
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.model.TasksTo
import com.loomis.mobile.ui.model.Thing
import com.loomis.mobile.ui.model.Tie
import com.loomis.mobile.ui.model.TimeData
import com.loomis.mobile.ui.model.TimelineData
import com.loomis.mobile.ui.model.Tone
import com.loomis.mobile.ui.model.TriageData
import com.loomis.mobile.ui.model.Unsent
import com.loomis.mobile.ui.model.VoiceData
import com.loomis.mobile.ui.model.WaitingOrder
import com.loomis.mobile.ui.model.WorkspaceChoice
import com.loomis.mobile.ui.model.WorkspaceData
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonClassDiscriminator
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

val LoomisJson = Json {
    classDiscriminator = "t"
    ignoreUnknownKeys = true
    explicitNulls = false
    // A value of a newer Loomis counts as left out, so that it does not take all it came with away.
    coerceInputValues = true
}

@Serializable
sealed interface Call {
    @Serializable
    @SerialName("Providers")
    data class Providers(val server: String) : Call

    @Serializable
    @SerialName("SignIn")
    data class SignIn(val server: String, val provider: Provider) : Call

    @Serializable
    @SerialName("CancelSignIn")
    data object CancelSignIn : Call

    @Serializable
    @SerialName("SignOut")
    data object SignOut : Call

    /** Answers with [Looked]. */
    @Serializable
    @SerialName("LookForUpdate")
    data object LookForUpdate : Call

    /** Later was chosen for this version, or its file is on its way. */
    @Serializable
    @SerialName("PutOffUpdate")
    data class PutOffUpdate(val version: String) : Call

    @Serializable
    @SerialName("SwitchWorkspace")
    data class SwitchWorkspace(val id: String) : Call

    @Serializable
    @SerialName("Retry")
    data object Retry : Call

    @Serializable
    @SerialName("Away")
    data class Away(val away: Boolean) : Call

    /** Someone's picture or a workspace's; answers with where on this phone it lies. */
    @Serializable
    @SerialName("Picture")
    data class Picture(val id: String) : Call

    /** Answers with every [com.loomis.mobile.ui.model.LookShape], by their numbers. */
    @Serializable
    @SerialName("Looks")
    data object Looks : Call

    /** Makes the cut picture at [path] this person's own, or the [workspace]'s. */
    @Serializable
    @SerialName("SetPicture")
    data class SetPicture(val workspace: Boolean, val path: String) : Call

    @Serializable
    @SerialName("RemovePicture")
    data object RemovePicture : Call

    @Serializable
    @SerialName("SetLook")
    data class SetLook(val look: Int) : Call

    @Serializable
    @SerialName("SetStatus")
    data class SetStatus(val status: OwnStatus) : Call

    /** Where Google reaches this app; null turns notifications off. */
    @Serializable
    @SerialName("Push")
    data class Push(val token: String?) : Call

    @Serializable
    @SerialName("Watch")
    data class Watch(val screens: List<Screen>) : Call

    @Serializable
    @SerialName("Search")
    data class Search(val query: String) : Call

    @Serializable
    @SerialName("CreateTask")
    data class CreateTask(
        val project: String,
        val title: String,
        val description: String = "",
        val state: String? = null,
        val priority: Priority? = null,
        val assignee: String? = null,
        val labels: List<String> = emptyList(),
        val due: Int? = null,
        val dueMinute: Int? = null,
        val parent: String? = null,
    ) : Call

    @Serializable
    @SerialName("EditTask")
    data class EditTask(val id: String, val change: TaskChange) : Call

    @Serializable
    @SerialName("MoveTask")
    data class MoveTask(val id: String, val state: String, val before: String? = null) : Call

    @Serializable
    @SerialName("ToggleDone")
    data class ToggleDone(val id: String) : Call

    @Serializable
    @SerialName("Comment")
    data class Comment(val task: String, val body: String, val parent: String? = null) : Call

    @Serializable
    @SerialName("EditComment")
    data class EditComment(val id: String, val body: String) : Call

    @Serializable
    @SerialName("DeleteComment")
    data class DeleteComment(val id: String) : Call

    /** Replies with the new label's id. */
    @Serializable
    @SerialName("MakeLabel")
    data class MakeLabel(val project: String, val name: String, val color: String) : Call

    /** [task] can only start once [other] is done. */
    @Serializable
    @SerialName("WaitFor")
    data class WaitFor(val task: String, val other: String, val on: Boolean) : Call

    /** Replies with the tasks that [task] can still be tied to that way. */
    @Serializable
    @SerialName("TiesFor")
    data class TiesFor(val task: String, val tie: Tie, val query: String) : Call

    @Serializable
    @SerialName("React")
    data class React(val comment: String, val reaction: Reaction, val on: Boolean) : Call

    @Serializable
    @SerialName("LoadOlderComments")
    data class LoadOlderComments(val task: String) : Call

    @Serializable
    @SerialName("StartTimer")
    data class StartTimer(val task: String) : Call

    @Serializable
    @SerialName("StopTimer")
    data object StopTimer : Call

    @Serializable
    @SerialName("LogMinutes")
    data class LogMinutes(val task: String, val minutes: Int, val day: Int, val note: String = "") : Call

    @Serializable
    @SerialName("EditEntry")
    data class EditEntry(val id: String, val minutes: Int, val note: String, val day: Int) : Call

    @Serializable
    @SerialName("DeleteEntry")
    data class DeleteEntry(val id: String) : Call

    @Serializable
    @SerialName("SubmitWeek")
    data class SubmitWeek(val monday: Int) : Call

    @Serializable
    @SerialName("WithdrawWeek")
    data class WithdrawWeek(val monday: Int) : Call

    @Serializable
    @SerialName("DecideWeek")
    data class DecideWeek(val user: String, val monday: Int, val approve: Boolean, val note: String = "") : Call

    @Serializable
    @SerialName("MoveMilestone")
    data class MoveMilestone(val id: String, val day: Int) : Call

    /** A new milestone of a project, or a [release]. Replies with its id. */
    @Serializable
    @SerialName("MakePlan")
    data class MakePlan(val project: String, val release: Boolean, val name: String, val about: String, val day: Int?) : Call

    @Serializable
    @SerialName("EditPlan")
    data class EditPlan(val id: String, val name: String, val about: String, val day: Int?) : Call

    /** Its tasks stay in the project. */
    @Serializable
    @SerialName("RemovePlan")
    data class RemovePlan(val id: String) : Call

    @Serializable
    @SerialName("EditProject")
    data class EditProject(val id: String, val change: ProjectChange) : Call

    /** Puts someone in a project, gives them another role there, or takes them out with none. */
    @Serializable
    @SerialName("SetProjectRole")
    data class SetProjectRole(val project: String, val user: String, val role: ProjectRole?) : Call

    /** Gives someone another role in the workspace. */
    @Serializable
    @SerialName("SetRole")
    data class SetRole(val user: String, val role: String) : Call

    /** Puts someone in another person's team, or in none. */
    @Serializable
    @SerialName("SetTeamLead")
    data class SetTeamLead(val user: String, val lead: String?) : Call

    /** Lets someone see budgets and rates. */
    @Serializable
    @SerialName("SetFinance")
    data class SetFinance(val user: String, val on: Boolean) : Call

    /** On every device they use. */
    @Serializable
    @SerialName("SignOutMember")
    data class SignOutMember(val user: String) : Call

    /** For someone who lost their phone and the spare codes. */
    @Serializable
    @SerialName("ResetSecondStep")
    data class ResetSecondStep(val user: String) : Call

    /** Replies with [com.loomis.mobile.ui.model.Addressed]. */
    @Serializable
    @SerialName("CheckAddresses")
    data class CheckAddresses(val text: String) : Call

    @Serializable
    @SerialName("Invite")
    data class Invite(val emails: List<String>, val role: String, val projects: List<String>) : Call

    @Serializable
    @SerialName("ResendInvitation")
    data class ResendInvitation(val id: String) : Call

    @Serializable
    @SerialName("CancelInvitation")
    data class CancelInvitation(val id: String) : Call

    /** Replies with [com.loomis.mobile.ui.model.InviteLink]. */
    @Serializable
    @SerialName("InviteLink")
    data object InviteLink : Call

    /** Replies with the link as it is then. */
    @Serializable
    @SerialName("ChangeInviteLink")
    data class ChangeInviteLink(val change: LinkChange) : Call

    /** Without an [id] it is a new one, made from [copyOf]. Replies with its id. */
    @Serializable
    @SerialName("SaveRole")
    data class SaveRole(val id: String?, val copyOf: String?, val name: String, val about: String, val rights: List<Grant>) : Call

    /** A new sprint, two weeks from the first free day. Replies with its id. */
    @Serializable
    @SerialName("MakeSprint")
    data class MakeSprint(val project: String) : Call

    /** It runs from today. */
    @Serializable
    @SerialName("StartSprint")
    data class StartSprint(val id: String, val name: String, val goal: String, val ends: Int) : Call

    /** An empty [name] lets it go by its number. */
    @Serializable
    @SerialName("EditSprint")
    data class EditSprint(val id: String, val name: String, val goal: String, val starts: Int, val ends: Int) : Call

    @Serializable
    @SerialName("CompleteSprint")
    data class CompleteSprint(val id: String, val to: SprintTo) : Call

    /** Its tasks go back to the backlog. */
    @Serializable
    @SerialName("RemoveSprint")
    data class RemoveSprint(val id: String) : Call

    /** Budgets as they were typed: an empty one is taken away, null stays as it is. */
    @Serializable
    @SerialName("SetBudget")
    data class SetBudget(val project: String, val hours: String? = null, val money: String? = null, val billed: Billed? = null) : Call

    /** A new expense, or a change to the one with this [id]. */
    @Serializable
    @SerialName("SaveExpense")
    data class SaveExpense(val project: String, val id: String? = null, val day: Int, val amount: String, val category: String, val note: String, val billable: Boolean) : Call

    @Serializable
    @SerialName("RemoveExpense")
    data class RemoveExpense(val id: String) : Call

    /** A new subscription of a project, or a change to the one with this [id], whose sheet [opened] with this: what was left alone stays as others made it since. */
    @Serializable
    @SerialName("SaveSubscription")
    data class SaveSubscription(val project: String, val id: String? = null, val draft: SubscriptionDraft, val opened: SubscriptionDraft? = null) : Call

    /** Pauses, resumes or cancels one. */
    @Serializable
    @SerialName("TurnSubscription")
    data class TurnSubscription(val id: String, val state: SubscriptionState) : Call

    @Serializable
    @SerialName("ArchiveSubscription")
    data class ArchiveSubscription(val id: String, val archived: Boolean) : Call

    /** The renewal of [due] was paid: it becomes an expense of today, and the date moves on. */
    @Serializable
    @SerialName("RenewSubscription")
    data class RenewSubscription(val id: String, val due: Int) : Call

    /** What an hour of someone costs and is billed at [from] a day on, in one project or in every one without its own. */
    @Serializable
    @SerialName("SaveRate")
    data class SaveRate(val user: String, val project: String? = null, val cost: String, val bill: String, val from: Int) : Call

    @Serializable
    @SerialName("RemoveRate")
    data class RemoveRate(val id: String) : Call

    /** Replies with a [com.loomis.mobile.ui.model.SharedReport]. */
    @Serializable
    @SerialName("ShareReport")
    data class ShareReport(val of: ReportOf) : Call

    /** Marks a release as out today. Its unfinished tasks go to the release [rest]: itself keeps them, null takes them out. */
    @Serializable
    @SerialName("Ship")
    data class Ship(val id: String, val rest: String?) : Call

    @Serializable
    @SerialName("Unship")
    data class Unship(val id: String) : Call

    /** Replies with the id of the chat. */
    @Serializable
    @SerialName("OpenDirect")
    data class OpenDirect(val user: String) : Call

    /** Replies with its id. */
    @Serializable
    @SerialName("CreateChannel")
    data class CreateChannel(
        val name: String,
        val private: Boolean,
        val members: List<String>,
        val voice: Boolean = false,
        /** Guests can be in it, and [private] says nothing. */
        val client: Boolean = false,
        val topic: String = "",
    ) : Call

    /** Joins, adds, leaves or takes out: [user] may be this person. */
    @Serializable
    @SerialName("SetChannelMember")
    data class SetChannelMember(val channel: String, val user: String, val on: Boolean) : Call

    /** Lets someone moderate a channel and its calls, or no longer. */
    @Serializable
    @SerialName("SetManager")
    data class SetManager(val channel: String, val user: String, val on: Boolean) : Call

    @Serializable
    @SerialName("KeepOut")
    data class KeepOut(val user: String, val what: Keep, val reason: String = "") : Call

    @Serializable
    @SerialName("LetIn")
    data class LetIn(val user: String, val what: Keep) : Call

    /** Its name, topic and how many fit in its call from now on; without [places] as many as there can be. */
    @Serializable
    @SerialName("EditChannel")
    data class EditChannel(val channel: String, val name: String, val topic: String, val places: Int?) : Call

    @Serializable
    @SerialName("ArchiveChannel")
    data class ArchiveChannel(val channel: String) : Call

    @Serializable
    @SerialName("LeaveChannel")
    data class LeaveChannel(val channel: String) : Call

    /** Rings several into a private channel made for it, named after them without a [name]. Replies with [Called][com.loomis.mobile.ui.model.Called]. */
    @Serializable
    @SerialName("CallPeople")
    data class CallPeople(val name: String, val users: List<String>) : Call

    /** Rings people into the call of a channel. Replies with a list of [NotRung][com.loomis.mobile.ui.model.NotRung]. */
    @Serializable
    @SerialName("Ring")
    data class Ring(val channel: String, val users: List<String>) : Call

    /** Stops ringing [user], or everyone this person rings into that call. */
    @Serializable
    @SerialName("StopRing")
    data class StopRing(val channel: String, val user: String? = null) : Call

    @Serializable
    @SerialName("AnswerRing")
    data class AnswerRing(val channel: String, val accept: Boolean, val said: String = "") : Call

    /** Declines what rings in another workspace than the open one. */
    @Serializable
    @SerialName("DeclineElsewhere")
    data class DeclineElsewhere(val workspace: String, val channel: String) : Call

    /** Puts away how a ring went. */
    @Serializable
    @SerialName("CloseRing")
    data class CloseRing(val channel: String, val user: String) : Call

    @Serializable
    @SerialName("SetRingsFrom")
    data class SetRingsFrom(val from: RingsFrom) : Call

    @Serializable
    @SerialName("SetChatRings")
    data class SetChatRings(val channel: String, val on: Boolean) : Call

    /** Replies with a [Door][com.loomis.mobile.ui.model.Door], open for one minute. */
    @Serializable
    @SerialName("JoinCall")
    data class JoinCall(val channel: String) : Call

    /** Before this phone shows something to the call it is in, and once it no longer does. */
    @Serializable
    @SerialName("Show")
    data class Show(val channel: String, val show: com.loomis.mobile.ui.model.Show, val on: Boolean) : Call

    /** Which call this phone is in, and how; null once it left. */
    @Serializable
    @SerialName("InCall")
    data class InCall(val channel: String? = null, val muted: Boolean = false, val soundOff: Boolean = false) : Call

    @Serializable
    @SerialName("ModerateCall")
    data class ModerateCall(val channel: String, val user: String, val action: CallAction) : Call

    /**
     * [text] names a person as "@Rohan", with their id in [mentions]; [thread] is the message under
     * which it answers, [replyTo] the one it is about, whose author hears nothing when [quiet].
     */
    @Serializable
    @SerialName("SendMessage")
    data class SendMessage(
        val channel: String,
        val thread: String? = null,
        val text: String,
        val mentions: List<String> = emptyList(),
        val task: String? = null,
        val replyTo: String? = null,
        val quiet: Boolean = false,
        val shout: Shout? = null,
    ) : Call

    @Serializable
    @SerialName("EditMessage")
    data class EditMessage(val id: String, val text: String, val mentions: List<String> = emptyList()) : Call

    @Serializable
    @SerialName("DeleteMessage")
    data class DeleteMessage(val id: String) : Call

    @Serializable
    @SerialName("ReactMessage")
    data class ReactMessage(val id: String, val emoji: String, val on: Boolean) : Call

    @Serializable
    @SerialName("DecideMessage")
    data class DecideMessage(val id: String, val on: Boolean) : Call

    @Serializable
    @SerialName("PinMessage")
    data class PinMessage(val id: String, val on: Boolean) : Call

    @Serializable
    @SerialName("SaveMessage")
    data class SaveMessage(val id: String, val on: Boolean) : Call

    @Serializable
    @SerialName("UnreadFrom")
    data class UnreadFrom(val id: String) : Call

    /** [people] are those without a chat yet. */
    @Serializable
    @SerialName("ForwardMessage")
    data class ForwardMessage(val id: String, val chats: List<String>, val people: List<String> = emptyList(), val note: String = "") : Call

    /** Replies with its [Place][com.loomis.mobile.ui.model.Place], or nothing while it may still arrive. */
    @Serializable
    @SerialName("FindMessage")
    data class FindMessage(val id: String) : Call

    /** Replies with a list of [Reacted][com.loomis.mobile.ui.model.Reacted]. */
    @Serializable
    @SerialName("WhoReacted")
    data class WhoReacted(val id: String) : Call

    /** Replies with the [EmojiBook][com.loomis.mobile.ui.model.EmojiBook], once [tone] is kept if there is one. */
    @Serializable
    @SerialName("Emoji")
    data class Emoji(val tone: Tone? = null) : Call

    /** Replies with a list of [Emoji][com.loomis.mobile.ui.model.Emoji]. */
    @Serializable
    @SerialName("FindEmoji")
    data class FindEmoji(val query: String) : Call

    /** Replies with a list of emoji. */
    @Serializable
    @SerialName("OftenUsed")
    data object OftenUsed : Call

    @Serializable
    @SerialName("UsedEmoji")
    data class UsedEmoji(val emoji: String) : Call

    /** Replies with what is [Unsent] there, if anything. */
    @Serializable
    @SerialName("Draft")
    data class Draft(val channel: String, val thread: String? = null) : Call

    @Serializable
    @SerialName("SaveDraft")
    data class SaveDraft(val channel: String, val thread: String? = null, val draft: Unsent) : Call

    /** Replies with the new task's id. */
    @Serializable
    @SerialName("TaskFromMessage")
    data class TaskFromMessage(val id: String, val project: String) : Call

    @Serializable
    @SerialName("ReadChat")
    data class ReadChat(val channel: String, val thread: String? = null) : Call

    @Serializable
    @SerialName("Typing")
    data class Typing(val channel: String, val thread: String? = null) : Call

    @Serializable
    @SerialName("NotifyChat")
    data class NotifyChat(val channel: String, val notify: Notify) : Call

    /** Null tells of it again. */
    @Serializable
    @SerialName("MuteChat")
    data class MuteChat(val channel: String, val untilMs: Long? = null) : Call

    @Serializable
    @SerialName("SetWriters")
    data class SetWriters(val channel: String, val everyone: Boolean, val people: List<String>) : Call

    @Serializable
    @SerialName("LoadOlderMessages")
    data class LoadOlderMessages(val channel: String, val thread: String? = null) : Call

    /** Sends the file at [path], now or once there is a connection. Loomis takes it over and keeps it with its reply until then. */
    @Serializable
    @SerialName("SendFile")
    data class SendFile(
        val channel: String,
        val thread: String? = null,
        val name: String,
        val path: String,
        val replyTo: String? = null,
        val quiet: Boolean = false,
    ) : Call

    /** Tries a file that was not sent again. */
    @Serializable
    @SerialName("RetryFile")
    data class RetryFile(val id: String) : Call

    /** Takes a file back that was not sent yet. Replies with an [Unsent] of what it replied to. */
    @Serializable
    @SerialName("CancelFile")
    data class CancelFile(val id: String) : Call

    /** The list and the board of a project show its tasks like this from now on. */
    @Serializable
    @SerialName("ShowAs")
    data class ShowAs(val project: String, val showing: Showing) : Call

    /** The same change to each, taken back as one. */
    @Serializable
    @SerialName("EditTasks")
    data class EditTasks(val ids: List<String>, val change: TaskChange) : Call

    @Serializable
    @SerialName("MoveTasks")
    data class MoveTasks(val ids: List<String>, val to: TasksTo) : Call

    /** Keeps the filter, the groups and the order under a name, or as the view with this [id] from now on. Replies with its id. */
    @Serializable
    @SerialName("SaveView")
    data class SaveView(val project: String, val id: String? = null, val name: String, val showing: Showing, val layout: Layout) : Call

    @Serializable
    @SerialName("RemoveView")
    data class RemoveView(val id: String) : Call

    /** Puts the file at [path] on a task in the same way. */
    @Serializable
    @SerialName("AddFile")
    data class AddFile(val task: String, val name: String, val path: String) : Call

    /** The documents of a project show like this from now on. */
    @Serializable
    @SerialName("ShowDocuments")
    data class ShowDocuments(val project: String, val looking: Looking) : Call

    @Serializable
    @SerialName("MakeFolder")
    data class MakeFolder(val project: String, val parent: String?, val name: String) : Call

    @Serializable
    @SerialName("RenameFolder")
    data class RenameFolder(val id: String, val name: String) : Call

    /** Replies with a list of [com.loomis.mobile.ui.model.FolderPlace]: the tree, with where all of these can go. */
    @Serializable
    @SerialName("PlacesFor")
    data class PlacesFor(val things: List<Thing>) : Call

    /** With no [folder] they go to the top of the project. */
    @Serializable
    @SerialName("MoveDocuments")
    data class MoveDocuments(val things: List<Thing>, val folder: String?) : Call

    /** Moves them to the trash, or brings them back. */
    @Serializable
    @SerialName("TrashDocuments")
    data class TrashDocuments(val things: List<Thing>, val on: Boolean) : Call

    @Serializable
    @SerialName("EraseDocuments")
    data class EraseDocuments(val things: List<Thing>) : Call

    /** Replies with [com.loomis.mobile.ui.model.Taken] and adds nothing when the name is taken and [same] does not say what then. */
    @Serializable
    @SerialName("AddDocument")
    data class AddDocument(val project: String, val folder: String?, val name: String, val path: String, val same: Same? = null) : Call

    /** Replies with [com.loomis.mobile.ui.model.FoundFiles], of one project or of all. */
    @Serializable
    @SerialName("SearchFiles")
    data class SearchFiles(val query: String, val project: String? = null, val kind: FileKind? = null, val person: String? = null) : Call

    /** Replies with [com.loomis.mobile.ui.model.Storage]. This and the next four are for owners and admins. */
    @Serializable
    @SerialName("Storage")
    data object Storage : Call

    /** Replies with [com.loomis.mobile.ui.model.StoredFiles]. */
    @Serializable
    @SerialName("ListFiles")
    data class ListFiles(val listing: Listing) : Call

    /** Replies with [com.loomis.mobile.ui.model.StorageRules]. */
    @Serializable
    @SerialName("StorageRules")
    data object StorageRules : Call

    /** Takes one of the choices there. */
    @Serializable
    @SerialName("SetStorageRules")
    data class SetStorageRules(val rules: JsonElement) : Call

    /** Replies with how many files were erased. */
    @Serializable
    @SerialName("EmptyFileTrash")
    data object EmptyFileTrash : Call

    /** An ending that is not typed stays. */
    @Serializable
    @SerialName("RenameFile")
    data class RenameFile(val id: String, val name: String) : Call

    /** Moves a file of a task to the trash, or brings it back. */
    @Serializable
    @SerialName("TrashFile")
    data class TrashFile(val id: String, val on: Boolean) : Call

    /** Replies with where on this phone a picture of the file lies, or of one [page] of it, from 1. The file [itself] will do on a server that makes no smaller pictures. */
    @Serializable
    @SerialName("ShowFile")
    data class ShowFile(val id: String, val page: Int? = null, val small: Boolean, val itself: Boolean) : Call

    /** Replies with [com.loomis.mobile.ui.model.FileWords]. */
    @Serializable
    @SerialName("ReadFile")
    data class ReadFile(val id: String) : Call

    /** Replies with [com.loomis.mobile.ui.model.FileFacts]. */
    @Serializable
    @SerialName("AboutFile")
    data class AboutFile(val id: String) : Call

    /** Writes the file into [folder] and replies with where it lies. Refused when another app that opens it [outside] could run it. */
    @Serializable
    @SerialName("SaveFile")
    data class SaveFile(val id: String, val name: String, val folder: String, val outside: Boolean) : Call

    /** Replies with the id of the task with this key, or nothing while it may still arrive. */
    @Serializable
    @SerialName("FindTask")
    data class FindTask(val key: String) : Call

    /** Replies with what one gets by email in this workspace, once [choices] are saved if there are any. */
    @Serializable
    @SerialName("Email")
    data class Email(val choices: EmailChoices? = null) : Call

    /** All news about the task is read: its page is open. */
    @Serializable
    @SerialName("ReadTask")
    data class ReadTask(val task: String) : Call

    @Serializable
    @SerialName("ReadInbox")
    data class ReadInbox(val ids: List<String>, val read: Boolean) : Call

    @Serializable
    @SerialName("CreateProject")
    data class CreateProject(val name: String, val key: String? = null, val color: String) : Call

    @Serializable
    @SerialName("Undo")
    data object Undo : Call
}

@Serializable
sealed interface ProjectChange {
    @Serializable
    @SerialName("Name")
    data class Name(val value: String) : ProjectChange

    @Serializable
    @SerialName("Color")
    data class Color(val value: String) : ProjectChange

    /** They get the Lead role in it too. */
    @Serializable
    @SerialName("Lead")
    data class Lead(val value: String?) : ProjectChange

    /** Without one it is worked out from the dates. */
    @Serializable
    @SerialName("Health")
    data class Health(val value: com.loomis.mobile.ui.model.Health?) : ProjectChange

    @Serializable
    @SerialName("Dates")
    data class Dates(val start: Int?, val target: Int?) : ProjectChange

    @Serializable
    @SerialName("Archived")
    data class Archived(val value: Boolean) : ProjectChange
}

@Serializable
sealed interface TaskChange {
    @Serializable
    @SerialName("Title")
    data class Title(val value: String) : TaskChange

    @Serializable
    @SerialName("Description")
    data class Description(val value: String) : TaskChange

    @Serializable
    @SerialName("Priority")
    data class SetPriority(val value: Priority) : TaskChange

    @Serializable
    @SerialName("Assignee")
    data class Assignee(val value: String?) : TaskChange

    @Serializable
    @SerialName("Labels")
    data class Labels(val value: List<String>) : TaskChange

    @Serializable
    @SerialName("Kind")
    data class Kind(val value: TaskKind) : TaskChange

    @Serializable
    @SerialName("Sprint")
    data class Sprint(val value: String?) : TaskChange

    @Serializable
    @SerialName("Due")
    data class Due(val value: Int?) : TaskChange

    /** A day and the time on it, in minutes after midnight; no time is the whole day. */
    @Serializable
    @SerialName("DueAt")
    data class DueAt(val day: Int, val minute: Int?) : TaskChange

    @Serializable
    @SerialName("Start")
    data class Start(val value: Int?) : TaskChange

    @Serializable
    @SerialName("Milestone")
    data class Milestone(val value: String?) : TaskChange

    @Serializable
    @SerialName("Release")
    data class Release(val value: String?) : TaskChange

    @Serializable
    @SerialName("Estimate")
    data class Estimate(val value: Int?) : TaskChange

    @Serializable
    @SerialName("Parent")
    data class Parent(val value: String?) : TaskChange

    @Serializable
    @SerialName("Archived")
    data class Archived(val value: Boolean) : TaskChange
}

/** What came of a look for a version newer than [running]. */
@Serializable
data class Looked(val running: String, val newer: Event.Update?)

/** The app file of a newer version, as the makers of Loomis signed it: one of another [size] or [sha256] is not it. */
@Serializable
data class NewerFile(val address: String, val size: Long, val sha256: String)

@Serializable
data class Reply(
    val error: String? = null,
    val value: JsonElement = JsonNull,
    val undo: Boolean = false,
) {
    fun <T> read(shape: DeserializationStrategy<T>): T? =
        if (error == null && value != JsonNull) LoomisJson.decodeFromJsonElement(shape, value) else null
}

@Serializable
sealed interface Screen {
    @Serializable
    @SerialName("Home")
    data object Home : Screen

    @Serializable
    @SerialName("Tasks")
    data object Tasks : Screen

    @Serializable
    @SerialName("Projects")
    data object Projects : Screen

    @Serializable
    @SerialName("Project")
    data class Project(val id: String, val facts: Boolean = false) : Screen

    @Serializable
    @SerialName("Task")
    data class Task(val id: String) : Screen

    /** The tasks of the project [id], shown as [Call.ShowAs] says. */
    @Serializable
    @SerialName("List")
    data class List(val id: String) : Screen

    @Serializable
    @SerialName("Timeline")
    data class Timeline(val id: String) : Screen

    /** What the channel [id] is, and what is kept in it. */
    @Serializable
    @SerialName("Channel")
    data class Channel(val id: String) : Screen

    /** What was decided in every channel this person sees. */
    @Serializable
    @SerialName("Decisions")
    data object Decisions : Screen

    /** The milestones and releases of the project [id]. */
    @Serializable
    @SerialName("Plans")
    data class Plans(val id: String) : Screen

    /** What waits on a project's triage, its templates, and what repeats. */
    @Serializable
    @SerialName("Triage")
    data class Triage(val id: String) : Screen

    /** What waits for what in a project's plan, and when. */
    @Serializable
    @SerialName("Schedule")
    data class Schedule(val id: String) : Screen

    /** The repositories of a project, and what happened in them. */
    @Serializable
    @SerialName("GitHub")
    data class GitHub(val id: String) : Screen

    /** What GitHub has of a task. */
    @Serializable
    @SerialName("TaskGit")
    data class TaskGit(val id: String) : Screen

    /** A project's documents, shown as [Call.ShowDocuments] says. */
    @Serializable
    @SerialName("Documents")
    data class Documents(val id: String) : Screen

    /** The sprints of a project and its backlog, that one read in [order]. */
    @Serializable
    @SerialName("Sprints")
    data class Sprints(val id: String, val order: WaitingOrder = WaitingOrder.Yours) : Screen

    /** What the project [id] may cost and costs, for people who may see money. */
    @Serializable
    @SerialName("Budget")
    data class Budget(val id: String) : Screen

    /** What a project pays for again and again, for who may see money. */
    @Serializable
    @SerialName("Subscriptions")
    data class Subscriptions(val id: String) : Screen

    /** What an hour of everyone costs, for those who set it. */
    @Serializable
    @SerialName("Rates")
    data object Rates : Screen

    /** How work moves through a [project], or through all of them, over four [weeks] or eight. */
    @Serializable
    @SerialName("Insights")
    data class Insights(val project: String? = null, val weeks: Int) : Screen

    /** What a project is and who is in it. */
    @Serializable
    @SerialName("Settings")
    data class Settings(val id: String) : Screen

    /** The people of the workspace, and who is asked to join. */
    @Serializable
    @SerialName("People")
    data object People : Screen

    @Serializable
    @SerialName("Member")
    data class Member(val user: String) : Screen

    @Serializable
    @SerialName("Roles")
    data object Roles : Screen

    /** This person's own name, job and hours. */
    @Serializable
    @SerialName("Profile")
    data object Profile : Screen

    /** What the workspace is called and how it counts days and money. */
    @Serializable
    @SerialName("Workspace")
    data object Workspace : Screen

    /** Who may sign in to it, and for how long. */
    @Serializable
    @SerialName("Security")
    data object Security : Screen

    /** Where task updates go besides here. */
    @Serializable
    @SerialName("Connections")
    data object Connections : Screen

    @Serializable
    @SerialName("Inbox")
    data object Inbox : Screen

    @Serializable
    @SerialName("Chats")
    data object Chats : Screen

    /** A channel, or the answers to one message in it. */
    @Serializable
    @SerialName("Chat")
    data class Chat(val channel: String, val thread: String? = null) : Screen

    /** The pinned messages of a chat that is open too. */
    @Serializable
    @SerialName("Pins")
    data class Pins(val channel: String) : Screen

    @Serializable
    @SerialName("Saved")
    data object Saved : Screen

    /** What rings, and whom this person rings. */
    @Serializable
    @SerialName("Calls")
    data object Calls : Screen

    /** The call of a channel. */
    @Serializable
    @SerialName("Voice")
    data class Voice(val channel: String) : Screen

    @Serializable
    @SerialName("Person")
    data class Someone(val user: String, val channel: String? = null) : Screen

    @Serializable
    @SerialName("Reports")
    data object Reports : Screen

    @Serializable
    @SerialName("Time")
    data object Time : Screen

    @Serializable
    @SerialName("Compose")
    data object Compose : Screen
}

@OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
@Serializable
@JsonClassDiscriminator("state")
sealed interface Session {
    @Serializable
    @SerialName("SignedOut")
    data class SignedOut(val server: String, val hosted: String, val reason: String? = null) : Session

    @Serializable
    @SerialName("SignedIn")
    data class SignedIn(
        val server: String,
        val workspace: String,
        val workspaceName: String,
        val mark: Mark = Mark(),
        /** Whether this person may change that mark. */
        val dresses: Boolean = false,
        /** The settings this person has besides their own. */
        val offers: List<Offer> = emptyList(),
        /** The workspace's own emoji, by name. */
        val emoji: List<OwnEmoji> = emptyList(),
        /** Whether this person may add and remove them. */
        val addsEmoji: Boolean = false,
        /** Whether this person may see money, and whether they set what an hour of everyone costs. */
        val seesMoney: Boolean = false,
        val setsRates: Boolean = false,
        val me: Person,
        val status: OwnStatus = OwnStatus(),
        val statusTexts: StatusTexts,
        val workspaces: List<WorkspaceChoice>,
        val link: Link,
        val waiting: Int,
        /** Unread activity, chats with something unread, and weeks that wait for a yes. */
        val unread: Int,
        val chats: Int,
        val approvals: Int,
        /** False until the workspace first arrives. */
        val loaded: Boolean,
    ) : Session
}

sealed interface Event {
    data class SessionChanged(val session: Session) : Event
    data class Home(val data: HomeData) : Event
    data class Tasks(val data: TasksData) : Event
    data class Projects(val data: ProjectsData) : Event
    data class Project(val data: ProjectData) : Event
    data class Task(val data: TaskData) : Event
    data class List(val data: ListData) : Event
    data class Timeline(val data: TimelineData) : Event
    data class Plans(val data: PlansData) : Event
    data class Triage(val data: TriageData) : Event
    data class Schedule(val data: ScheduleData) : Event
    data class GitHub(val data: GitHubData) : Event
    data class TaskGit(val data: TaskGitData) : Event
    data class Documents(val data: DocumentsData) : Event
    data class Sprints(val data: SprintsData) : Event
    data class Budget(val data: BudgetData) : Event
    data class Subscriptions(val data: SubscriptionsData) : Event
    data class Rates(val data: RatesData) : Event
    data class Insights(val data: InsightsData) : Event
    data class Settings(val data: SettingsData) : Event
    data class People(val data: PeopleData) : Event
    data class Member(val data: MemberData) : Event
    data class Roles(val data: RolesData) : Event
    data class Profile(val data: ProfileData) : Event
    data class Workspace(val data: WorkspaceData) : Event
    data class Security(val data: SecurityData) : Event
    data class Connections(val data: ConnectionsData) : Event
    data class Inbox(val data: InboxData) : Event
    data class Chats(val data: ChatsData) : Event
    data class Chat(val data: ChatData) : Event
    data class Kept(val data: KeptData) : Event
    data class Channel(val data: ChannelData) : Event
    data class Decisions(val data: DecisionsData) : Event
    data class Calls(val data: CallsData) : Event
    data class Voice(val data: VoiceData) : Event
    data class Someone(val data: PersonData) : Event
    data class Reports(val data: ReportsData) : Event
    data class Time(val data: TimeData) : Event
    data class Compose(val data: ComposeData) : Event
    data class Gone(val screen: Screen) : Event
    data class Notice(val text: String) : Event

    /** A newer Loomis is out, on [page]. */
    @Serializable
    data class Update(val version: String, val page: String, val file: NewerFile?, val asks: Boolean) : Event

    companion object {
        /** The data sits beside the tag, so the tag picks the shape. Null for an event this app does not know. */
        fun parse(json: String): Event? {
            val body = LoomisJson.parseToJsonElement(json)
            fun <T> read(shape: DeserializationStrategy<T>) = LoomisJson.decodeFromJsonElement(shape, body)
            return when (body.jsonObject["t"]?.jsonPrimitive?.content) {
                "Session" -> SessionChanged(read(Session.serializer()))
                "Home" -> Home(read(HomeData.serializer()))
                "Tasks" -> Tasks(read(TasksData.serializer()))
                "Projects" -> Projects(read(ProjectsData.serializer()))
                "Project" -> Project(read(ProjectData.serializer()))
                "Task" -> Task(read(TaskData.serializer()))
                "List" -> List(read(ListData.serializer()))
                "Timeline" -> Timeline(read(TimelineData.serializer()))
                "Plans" -> Plans(read(PlansData.serializer()))
                "Triage" -> Triage(read(TriageData.serializer()))
                "Schedule" -> Schedule(read(ScheduleData.serializer()))
                "GitHub" -> GitHub(read(GitHubData.serializer()))
                "TaskGit" -> TaskGit(read(TaskGitData.serializer()))
                "Documents" -> Documents(read(DocumentsData.serializer()))
                "Sprints" -> Sprints(read(SprintsData.serializer()))
                "Budget" -> Budget(read(BudgetData.serializer()))
                "Subscriptions" -> Subscriptions(read(SubscriptionsData.serializer()))
                "Rates" -> Rates(read(RatesData.serializer()))
                "Insights" -> Insights(read(InsightsData.serializer()))
                "Settings" -> Settings(read(SettingsData.serializer()))
                "People" -> People(read(PeopleData.serializer()))
                "Member" -> Member(read(MemberData.serializer()))
                "Roles" -> Roles(read(RolesData.serializer()))
                "Profile" -> Profile(read(ProfileData.serializer()))
                "Workspace" -> Workspace(read(WorkspaceData.serializer()))
                "Security" -> Security(read(SecurityData.serializer()))
                "Connections" -> Connections(read(ConnectionsData.serializer()))
                "Inbox" -> Inbox(read(InboxData.serializer()))
                "Chats" -> Chats(read(ChatsData.serializer()))
                "Chat" -> Chat(read(ChatData.serializer()))
                "Kept" -> Kept(read(KeptData.serializer()))
                "Channel" -> Channel(read(ChannelData.serializer()))
                "Decisions" -> Decisions(read(DecisionsData.serializer()))
                "Calls" -> Calls(read(CallsData.serializer()))
                "Voice" -> Voice(read(VoiceData.serializer()))
                "Person" -> Someone(read(PersonData.serializer()))
                "Reports" -> Reports(read(ReportsData.serializer()))
                "Time" -> Time(read(TimeData.serializer()))
                "Compose" -> Compose(read(ComposeData.serializer()))
                "Gone" -> Gone(LoomisJson.decodeFromJsonElement(Screen.serializer(), body.jsonObject.getValue("screen")))
                "Update" -> read(Update.serializer())
                "Notice" -> Notice(body.jsonObject.getValue("text").jsonPrimitive.content)
                else -> null
            }
        }
    }
}
