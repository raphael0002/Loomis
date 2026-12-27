package com.loomis.mobile.core

import com.loomis.mobile.ui.model.ChatData
import com.loomis.mobile.ui.model.ChatsData
import com.loomis.mobile.ui.model.ComposeData
import com.loomis.mobile.ui.model.HomeData
import com.loomis.mobile.ui.model.InboxData
import com.loomis.mobile.ui.model.ProjectData
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.model.ReportsData
import com.loomis.mobile.ui.model.TaskData
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.model.TimeData
import com.loomis.mobile.ui.model.TimelineData
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update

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

    /** A newer version of this app, once one was found. */
    val update: StateFlow<Event.Update?>

    /** What was opened, so going back to it shows it at once. */
    val openProjects: StateFlow<Map<String, ProjectData>>
    val openTimelines: StateFlow<Map<String, TimelineData>>
    val openTasks: StateFlow<Map<String, TaskData>>
    val openChats: StateFlow<Map<Screen.Chat, ChatData>>

    /** Watched projects, tasks and chats that no longer exist for this person. */
    val gone: Flow<Screen>

    /** Things the person must hear once, kept until someone listens. */
    val notices: Flow<String>

    fun watch(screens: List<Screen>)
    suspend fun call(call: Call): Reply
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
    final override val update = MutableStateFlow<Event.Update?>(null)
    final override val openProjects = MutableStateFlow<Map<String, ProjectData>>(emptyMap())
    final override val openTimelines = MutableStateFlow<Map<String, TimelineData>>(emptyMap())
    final override val openTasks = MutableStateFlow<Map<String, TaskData>>(emptyMap())
    final override val openChats = MutableStateFlow<Map<Screen.Chat, ChatData>>(emptyMap())
    final override val gone = MutableSharedFlow<Screen>(0, 16, BufferOverflow.DROP_OLDEST)
    private val unheard = Channel<String>(16, BufferOverflow.DROP_OLDEST)
    final override val notices = unheard.receiveAsFlow()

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
            is Event.Timeline -> openTimelines.update { it + (event.data.project.id to event.data) }
            is Event.Inbox -> inbox.value = event.data
            is Event.Chats -> chats.value = event.data
            is Event.Chat -> openChats.update { it + (Screen.Chat(event.data.chat.id, event.data.thread) to event.data) }
            is Event.Reports -> reports.value = event.data
            is Event.Time -> time.value = event.data
            is Event.Compose -> compose.value = event.data
            is Event.Update -> update.value = event
            is Event.Gone -> {
                when (val screen = event.screen) {
                    is Screen.Project -> openProjects.update { it - screen.id }
                    is Screen.Timeline -> openTimelines.update { it - screen.id }
                    is Screen.Chat -> openChats.update { it - screen }
                    is Screen.Task -> openTasks.update { it - screen.id }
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
        openTimelines.value = emptyMap()
        openTasks.value = emptyMap()
        openChats.value = emptyMap()
    }
}
