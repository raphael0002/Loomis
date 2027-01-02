package com.loomis.mobile.core

import com.loomis.mobile.ui.model.BudgetData
import com.loomis.mobile.ui.model.CallsData
import com.loomis.mobile.ui.model.ChannelData
import com.loomis.mobile.ui.model.ChatData
import com.loomis.mobile.ui.model.ChatsData
import com.loomis.mobile.ui.model.ComposeData
import com.loomis.mobile.ui.model.ConnectionsData
import com.loomis.mobile.ui.model.DecisionsData
import com.loomis.mobile.ui.model.DocumentsData
import com.loomis.mobile.ui.model.EmojiBook
import com.loomis.mobile.ui.model.GitHubData
import com.loomis.mobile.ui.model.HomeData
import com.loomis.mobile.ui.model.InboxData
import com.loomis.mobile.ui.model.InsightsData
import com.loomis.mobile.ui.model.KeptData
import com.loomis.mobile.ui.model.ListData
import com.loomis.mobile.ui.model.MemberData
import com.loomis.mobile.ui.model.PeopleData
import com.loomis.mobile.ui.model.PersonData
import com.loomis.mobile.ui.model.PlansData
import com.loomis.mobile.ui.model.ProfileData
import com.loomis.mobile.ui.model.ProjectData
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.model.RatesData
import com.loomis.mobile.ui.model.ReportsData
import com.loomis.mobile.ui.model.RolesData
import com.loomis.mobile.ui.model.ScheduleData
import com.loomis.mobile.ui.model.SecurityData
import com.loomis.mobile.ui.model.SettingsData
import com.loomis.mobile.ui.model.SprintsData
import com.loomis.mobile.ui.model.SubscriptionsData
import com.loomis.mobile.ui.model.TaskData
import com.loomis.mobile.ui.model.TaskGitData
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.model.TimeData
import com.loomis.mobile.ui.model.TimelineData
import com.loomis.mobile.ui.model.Tone
import com.loomis.mobile.ui.model.TriageData
import com.loomis.mobile.ui.model.VoiceData
import com.loomis.mobile.ui.model.WorkspaceData
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext

/** All the screens know: what to draw, and how to ask for a change. Null means not loaded yet. */
interface Loomis {
    val session: StateFlow<Session?>
    val home: StateFlow<HomeData?>
    val tasks: StateFlow<TasksData?>
    val projects: StateFlow<ProjectsData?>
    val inbox: StateFlow<InboxData?>
    val chats: StateFlow<ChatsData?>
    val time: StateFlow<TimeData?>
    val reports: StateFlow<ReportsData?>
    val compose: StateFlow<ComposeData?>

    /** What rings for this person and whom they ring, known also while no screen is open. */
    val calls: StateFlow<CallsData?>

    /** Watched calls by their channel, and the sheets on people by their id. */
    val openVoices: StateFlow<Map<String, VoiceData>>
    val openPeople: StateFlow<Map<String, PersonData>>

    /** A newer version of this app, once one was found. */
    val update: StateFlow<Event.Update?>

    /** What was opened, so going back to it shows it at once. */
    val openProjects: StateFlow<Map<String, ProjectData>>
    val openChannels: StateFlow<Map<String, ChannelData>>
    val decisions: StateFlow<DecisionsData?>
    val openLists: StateFlow<Map<String, ListData>>
    val openTimelines: StateFlow<Map<String, TimelineData>>
    val openPlans: StateFlow<Map<String, PlansData>>
    val openTriage: StateFlow<Map<String, TriageData>>
    val openSchedules: StateFlow<Map<String, ScheduleData>>
    val openGitHub: StateFlow<Map<String, GitHubData>>
    val openTaskGit: StateFlow<Map<String, TaskGitData>>
    val openDocuments: StateFlow<Map<String, DocumentsData>>
    val openSprints: StateFlow<Map<String, SprintsData>>
    val openBudgets: StateFlow<Map<String, BudgetData>>

    /** What projects pay for again and again, for who may see money. */
    val openSubscriptions: StateFlow<Map<String, SubscriptionsData>>
    val rates: StateFlow<RatesData?>

    /** By project, and under null those of all projects. */
    val openInsights: StateFlow<Map<String?, InsightsData>>
    val openSettings: StateFlow<Map<String, SettingsData>>
    val everyone: StateFlow<PeopleData?>
    val openMembers: StateFlow<Map<String, MemberData>>
    val roles: StateFlow<RolesData?>
    val profile: StateFlow<ProfileData?>
    val workspace: StateFlow<WorkspaceData?>
    val security: StateFlow<SecurityData?>
    val connections: StateFlow<ConnectionsData?>
    val openTasks: StateFlow<Map<String, TaskData>>
    val openChats: StateFlow<Map<Screen.Chat, ChatData>>

    /** The pinned messages of a channel by its id, and under null those saved for later. */
    val kept: StateFlow<Map<String?, KeptData>>

    /** Every emoji in the chosen skin tone, once [readEmoji] was called. */
    val emoji: StateFlow<EmojiBook?>

    /** Watched projects, tasks and chats that no longer exist for this person. */
    val gone: Flow<Screen>

    /** Things the person must hear once, kept until someone listens. */
    val notices: Flow<String>

    /** What the open screens show. */
    fun watch(screens: List<Screen>)

    /** What has to be known whatever is open. */
    fun follow(screens: List<Screen>)
    suspend fun call(call: Call): Reply

    /** Fills [emoji] the first time, and again for another [tone]. Returns what went wrong. */
    suspend fun readEmoji(tone: Tone?): String?
}

/** Keeps the newest of every event; the sources differ only in where events and answers come from. */
abstract class EventLoomis : Loomis {
    final override val session = MutableStateFlow<Session?>(null)
    final override val home = MutableStateFlow<HomeData?>(null)
    final override val tasks = MutableStateFlow<TasksData?>(null)
    final override val projects = MutableStateFlow<ProjectsData?>(null)
    final override val inbox = MutableStateFlow<InboxData?>(null)
    final override val chats = MutableStateFlow<ChatsData?>(null)
    final override val time = MutableStateFlow<TimeData?>(null)
    final override val reports = MutableStateFlow<ReportsData?>(null)
    final override val compose = MutableStateFlow<ComposeData?>(null)
    final override val calls = MutableStateFlow<CallsData?>(null)
    final override val openVoices = MutableStateFlow<Map<String, VoiceData>>(emptyMap())
    final override val openPeople = MutableStateFlow<Map<String, PersonData>>(emptyMap())
    final override val update = MutableStateFlow<Event.Update?>(null)
    final override val openProjects = MutableStateFlow<Map<String, ProjectData>>(emptyMap())
    final override val openChannels = MutableStateFlow<Map<String, ChannelData>>(emptyMap())
    final override val decisions = MutableStateFlow<DecisionsData?>(null)
    final override val openLists = MutableStateFlow<Map<String, ListData>>(emptyMap())
    final override val openTimelines = MutableStateFlow<Map<String, TimelineData>>(emptyMap())
    final override val openPlans = MutableStateFlow<Map<String, PlansData>>(emptyMap())
    final override val openTriage = MutableStateFlow<Map<String, TriageData>>(emptyMap())
    final override val openSchedules = MutableStateFlow<Map<String, ScheduleData>>(emptyMap())
    final override val openGitHub = MutableStateFlow<Map<String, GitHubData>>(emptyMap())
    final override val openTaskGit = MutableStateFlow<Map<String, TaskGitData>>(emptyMap())
    final override val openDocuments = MutableStateFlow<Map<String, DocumentsData>>(emptyMap())
    final override val openSprints = MutableStateFlow<Map<String, SprintsData>>(emptyMap())
    final override val openBudgets = MutableStateFlow<Map<String, BudgetData>>(emptyMap())
    final override val openSubscriptions = MutableStateFlow<Map<String, SubscriptionsData>>(emptyMap())
    final override val rates = MutableStateFlow<RatesData?>(null)
    final override val openInsights = MutableStateFlow<Map<String?, InsightsData>>(emptyMap())
    final override val openSettings = MutableStateFlow<Map<String, SettingsData>>(emptyMap())
    final override val everyone = MutableStateFlow<PeopleData?>(null)
    final override val openMembers = MutableStateFlow<Map<String, MemberData>>(emptyMap())
    final override val roles = MutableStateFlow<RolesData?>(null)
    final override val profile = MutableStateFlow<ProfileData?>(null)
    final override val workspace = MutableStateFlow<WorkspaceData?>(null)
    final override val security = MutableStateFlow<SecurityData?>(null)
    final override val connections = MutableStateFlow<ConnectionsData?>(null)
    final override val openTasks = MutableStateFlow<Map<String, TaskData>>(emptyMap())
    final override val openChats = MutableStateFlow<Map<Screen.Chat, ChatData>>(emptyMap())
    final override val kept = MutableStateFlow<Map<String?, KeptData>>(emptyMap())
    final override val gone = MutableSharedFlow<Screen>(0, 16, BufferOverflow.DROP_OLDEST)
    private val unheard = Channel<String>(16, BufferOverflow.DROP_OLDEST)
    final override val notices = unheard.receiveAsFlow()

    final override val emoji = MutableStateFlow<EmojiBook?>(null)

    private var shown = emptyList<Screen>()
    private var followed = emptyList<Screen>()

    final override fun watch(screens: List<Screen>) {
        shown = screens
        look()
    }

    final override fun follow(screens: List<Screen>) {
        followed = screens
        look()
    }

    private fun look() {
        val screens = (shown + followed).distinct()
        // Someone was muted or moved there once, which must not count when they come back.
        openVoices.update { voices -> voices.filterKeys { Screen.Voice(it) in screens } }
        tell(screens)
    }

    /** Has the core send these screens and no others. */
    protected abstract fun tell(screens: List<Screen>)

    final override suspend fun readEmoji(tone: Tone?): String? {
        if (tone == null && emoji.value != null) return null
        val reply = call(Call.Emoji(tone))
        // Thousands of them take longer than a frame.
        val book = withContext(Dispatchers.Default) { reply.read(EmojiBook.serializer())?.let(::drawn) }
        if (book != null) emoji.value = book
        return reply.error
    }

    /** Whether this phone has a picture for [glyph]; an older one shows an empty box for a newer emoji. */
    protected abstract fun draws(glyph: String): Boolean

    private fun drawn(book: EmojiBook) = book.copy(
        often = book.often.filter(::draws),
        groups = book.groups.map { group -> group.copy(emoji = group.emoji.filter { draws(it.glyph) }) },
    )

    protected fun accept(event: Event) {
        when (event) {
            is Event.SessionChanged -> {
                val before = session.value as? Session.SignedIn
                val now = event.session as? Session.SignedIn
                if (before != null && (before.workspace != now?.workspace || before.me.id != now.me.id)) forget()
                session.value = event.session
            }
            is Event.Home -> home.value = event.data
            is Event.Tasks -> tasks.value = event.data
            is Event.Projects -> projects.value = event.data
            is Event.Project -> openProjects.update { it + (event.data.card.project.id to event.data) }
            is Event.Task -> openTasks.update { it + (event.data.task.id to event.data) }
            is Event.Channel -> openChannels.update { it + (event.data.chat.id to event.data) }
            is Event.Decisions -> decisions.value = event.data
            is Event.List -> openLists.update { it + (event.data.project.id to event.data) }
            is Event.Timeline -> openTimelines.update { it + (event.data.project.id to event.data) }
            is Event.Plans -> openPlans.update { it + (event.data.project.id to event.data) }
            is Event.Triage -> openTriage.update { it + (event.data.project.id to event.data) }
            is Event.Schedule -> openSchedules.update { it + (event.data.project.id to event.data) }
            is Event.GitHub -> openGitHub.update { it + (event.data.project.id to event.data) }
            is Event.TaskGit -> openTaskGit.update { it + (event.data.task to event.data) }
            is Event.Documents -> openDocuments.update { it + (event.data.project.id to event.data) }
            is Event.Sprints -> openSprints.update { it + (event.data.project.id to event.data) }
            is Event.Budget -> openBudgets.update { it + (event.data.project.id to event.data) }
            is Event.Subscriptions -> openSubscriptions.update { it + (event.data.project.id to event.data) }
            is Event.Rates -> rates.value = event.data
            is Event.Insights -> openInsights.update { it + (event.data.project?.id to event.data) }
            is Event.Settings -> openSettings.update { it + (event.data.project.id to event.data) }
            is Event.People -> everyone.value = event.data
            is Event.Member -> openMembers.update { it + (event.data.member.person.id to event.data) }
            is Event.Roles -> roles.value = event.data
            is Event.Profile -> profile.value = event.data
            is Event.Workspace -> workspace.value = event.data
            is Event.Security -> security.value = event.data
            is Event.Connections -> connections.value = event.data
            is Event.Inbox -> inbox.value = event.data
            is Event.Chats -> chats.value = event.data
            is Event.Chat -> openChats.update { it + (Screen.Chat(event.data.chat.id, event.data.thread) to event.data) }
            is Event.Kept -> kept.update { it + (event.data.channel to event.data) }
            is Event.Calls -> calls.value = event.data
            is Event.Voice -> openVoices.update { it + (event.data.channel to event.data) }
            is Event.Someone -> openPeople.update { it + (event.data.person.id to event.data) }
            is Event.Reports -> reports.value = event.data
            is Event.Time -> time.value = event.data
            is Event.Compose -> compose.value = event.data
            is Event.Update -> update.value = event
            is Event.Gone -> {
                when (val screen = event.screen) {
                    is Screen.Project -> openProjects.update { it - screen.id }
                    is Screen.Channel -> openChannels.update { it - screen.id }
                    is Screen.List -> openLists.update { it - screen.id }
                    is Screen.Timeline -> openTimelines.update { it - screen.id }
                    is Screen.Plans -> openPlans.update { it - screen.id }
                    is Screen.Triage -> openTriage.update { it - screen.id }
                    is Screen.Schedule -> openSchedules.update { it - screen.id }
                    is Screen.GitHub -> openGitHub.update { it - screen.id }
                    is Screen.TaskGit -> openTaskGit.update { it - screen.id }
                    is Screen.Documents -> openDocuments.update { it - screen.id }
                    is Screen.Sprints -> openSprints.update { it - screen.id }
                    is Screen.Budget -> openBudgets.update { it - screen.id }
                    is Screen.Subscriptions -> openSubscriptions.update { it - screen.id }
                    Screen.Rates -> rates.value = null
                    is Screen.Insights -> openInsights.update { it - screen.project }
                    is Screen.Settings -> openSettings.update { it - screen.id }
                    is Screen.Member -> openMembers.update { it - screen.user }
                    is Screen.Chat -> openChats.update { it - screen }
                    is Screen.Task -> openTasks.update { it - screen.id }
                    is Screen.Voice -> openVoices.update { it - screen.channel }
                    is Screen.Someone -> openPeople.update { it - screen.user }
                    Screen.Workspace -> workspace.value = null
                    Screen.Security -> security.value = null
                    Screen.Connections -> connections.value = null
                    else -> Unit
                }
                gone.tryEmit(event.screen)
            }
            is Event.Notice -> unheard.trySend(event.text)
        }
    }

    /** Nothing of one workspace or person may show in the next. */
    private fun forget() {
        home.value = null
        tasks.value = null
        projects.value = null
        inbox.value = null
        chats.value = null
        time.value = null
        reports.value = null
        compose.value = null
        openProjects.value = emptyMap()
        openChannels.value = emptyMap()
        decisions.value = null
        openLists.value = emptyMap()
        openTimelines.value = emptyMap()
        openPlans.value = emptyMap()
        openTriage.value = emptyMap()
        openSchedules.value = emptyMap()
        openGitHub.value = emptyMap()
        openTaskGit.value = emptyMap()
        openDocuments.value = emptyMap()
        openSprints.value = emptyMap()
        openBudgets.value = emptyMap()
        openSubscriptions.value = emptyMap()
        rates.value = null
        openInsights.value = emptyMap()
        openSettings.value = emptyMap()
        everyone.value = null
        openMembers.value = emptyMap()
        roles.value = null
        profile.value = null
        workspace.value = null
        security.value = null
        connections.value = null
        openTasks.value = emptyMap()
        openChats.value = emptyMap()
        kept.value = emptyMap()
        calls.value = null
        openVoices.value = emptyMap()
        openPeople.value = emptyMap()
    }
}
