package com.loomis.mobile.ui.screens

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.Crossfade
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.SaveableStateHolder
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavDestination
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.toRoute
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Calling
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Ringer
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Session
import com.loomis.mobile.core.Spot
import com.loomis.mobile.core.Target
import com.loomis.mobile.ui.model.File
import com.loomis.mobile.ui.model.Invitee
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Listing
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.Status
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.Timer
import com.loomis.mobile.ui.model.Unsent
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Badge
import com.loomis.mobile.ui.parts.ClockText
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalOwnEmoji
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.LocalPictures
import com.loomis.mobile.ui.parts.LocalPrefs
import com.loomis.mobile.ui.parts.LocalWatching
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.Phone
import com.loomis.mobile.ui.parts.Pictures
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Toasts
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.Watching
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.elapsedSeconds
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.jsonSaver
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.Haptics
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.bouncySpec
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.serializer

@Serializable
private data object MainRoute

@Serializable
private data class TaskRoute(val id: String)

/** The board, the list or the overview of a project. */
@Serializable
private data class ProjectRoute(val id: String)

@Serializable
private data object ReportsRoute

@Serializable
private data object NewsRoute

@Serializable
private data class PlansRoute(val project: String)

@Serializable
private data class TriageRoute(val project: String)

@Serializable
private data class TemplatesRoute(val project: String)

@Serializable
private data class GitHubRoute(val project: String)

@Serializable
private data class TimelineRoute(val project: String)

@Serializable
private data class SprintsRoute(val project: String, val backlog: Boolean = false)

@Serializable
private data class BudgetRoute(val project: String)

@Serializable
private data class SubscriptionsRoute(val project: String)

@Serializable
private data object RatesRoute

@Serializable
private data class InsightsRoute(val project: String?)

@Serializable
private data object ProjectsRoute

@Serializable
private data class SettingsRoute(val project: String)

@Serializable
private data object PeopleRoute

@Serializable
private data class MemberRoute(val user: String)

@Serializable
private data object RolesRoute

@Serializable
private data class RoleRoute(val id: String?, val from: String?)

@Serializable
private data object AccountRoute

@Serializable
private data object ProfileRoute

@Serializable
private data object DevicesRoute

@Serializable
private data object WorkspaceRoute

@Serializable
private data object SecurityRoute

@Serializable
private data object AuditRoute

@Serializable
private data object ConnectionsRoute

@Serializable
private data class ChannelRoute(val id: String)

@Serializable
private data object DecisionsRoute

@Serializable
private data class ChatRoute(val channel: String, val thread: String? = null, val at: String? = null)

@Serializable
private data object SearchRoute

@Serializable
private data class HuntRoute(val channel: String?)

@Serializable
private data object TimerRoute

@Serializable
private data object CallRoute

@Serializable
private data class WatchRoute(val user: String)

/** Those next to the file with the id [at]. All of a very full folder would be more than Android keeps for a page. */
private fun List<File>.around(at: String): List<File> {
    val from = (indexOfFirst { it.id == at } - NEAR).coerceAtLeast(0)
    return subList(from, (from + 2 * NEAR).coerceAtMost(size))
}

private const val NEAR = 150

/** [files] as JSON: a page can only be asked for with plain words. */
@Serializable
private data class FilesRoute(val files: String, val at: String, val task: String?, val project: String?, val page: Int)

@Serializable
private data class DocumentsRoute(val project: String)

@Serializable
private data object StorageRoute

/** [listing] is a [Listing] as JSON: a place in the app is made of plain values. */
@Serializable
private data class StoredRoute(val listing: String)

/** The call, or a screen that is shared in it. */
private val NavDestination.ofCall: Boolean get() = hasRoute<CallRoute>() || hasRoute<WatchRoute>()

/** The whole app. The platform gives where data comes from, its small store, its clock, what only it can do, the page a notification was [tapped] for, and on a cold start the [opening]. */
@Composable
fun LoomisApp(
    loomis: Loomis,
    calling: Calling,
    ringer: Ringer,
    prefs: Prefs,
    phone: Phone,
    tapped: MutableStateFlow<Target?>,
    reducedMotion: Boolean,
    here: () -> Here,
    opening: Opening?,
    onShown: () -> Unit,
) {
    LoomisTheme(prefs.look, reducedMotion) {
        val feedback = LocalHapticFeedback.current
        val haptics = remember(feedback) { Haptics(feedback) { prefs.haptics } }
        val scope = rememberCoroutineScope()
        // Above the switch between sessions, so what is on its way when one ends is still said.
        val actions = remember(loomis, haptics) { Actions(loomis, scope, haptics) }
        LaunchedEffect(actions) { loomis.notices.collect(actions::refuse) }
        val pictures = remember(loomis, phone) { Pictures(loomis, phone) }
        LaunchedEffect(pictures) { pictures.follow() }
        val session by loomis.session.collectAsStateWithLifecycle()
        var clock by remember { mutableStateOf(here()) }
        // Days are the workspace's: near midnight the phone may already be a day ahead of it.
        val home by loomis.home.collectAsStateWithLifecycle()
        val day by remember { derivedStateOf { home?.today } }
        val now = remember(clock, day) { Here(day ?: clock.today, clock.hour, clock.fullDay, clock.local) }
        LifecycleStartEffect(loomis) {
            clock = here()
            // Both at once: they stay in order, and the window may close with the second.
            scope.launch(start = CoroutineStart.UNDISPATCHED) { loomis.call(Call.Away(false)) }
            onStopOrDispose { scope.launch(start = CoroutineStart.UNDISPATCHED) { loomis.call(Call.Away(true)) } }
        }
        LaunchedEffect((session as? Session.SignedIn)?.workspace) { actions.dropUndo() }
        CompositionLocalProvider(
            LocalHaptics provides haptics,
            LocalActions provides actions,
            LocalOpening provides opening,
            LocalPhone provides phone,
            LocalPictures provides pictures,
            LocalPrefs provides prefs,
            LocalHere provides now,
            LocalCalling provides calling,
        ) {
            Box(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
                Opened(opening, firstScreenReady(loomis, session), onShown) {
                    Crossfade(session?.let { it is Session.SignedIn }, animationSpec = moving.slowEffectsSpec()) { signedIn ->
                        // Kept from before the crossfade: the page fading out still needs its session.
                        val last = remember { arrayOfNulls<Session>(1) }
                        session?.takeIf { (it is Session.SignedIn) == signedIn }?.let { last[0] = it }
                        when (val shown = last[0]) {
                            // Another workspace or person starts over at Today.
                            is Session.SignedIn -> key(shown.workspace, shown.me.id) { Shell(prefs, shown, ringer, tapped) }
                            is Session.SignedOut -> SignInScreen(loomis, shown)
                            null -> Unit
                        }
                    }
                }
                Toasts(Modifier.align(Alignment.TopCenter).statusBarsPadding().padding(top = 6.dp))
            }
        }
    }
}

/** The first screen has something to show. Only Today is waited for, and a page restored in its place soon gives up on that. */
@Composable
private fun firstScreenReady(loomis: Loomis, session: Session?): Boolean {
    val home by loomis.home.collectAsStateWithLifecycle()
    var waited by remember { mutableStateOf(false) }
    val signedIn = session as? Session.SignedIn
    // Asked for before Today is built, so that both happen at the same time.
    LaunchedEffect(signedIn == null) { if (signedIn != null && home == null) loomis.watch(listOf(Screen.Home)) }
    LaunchedEffect(signedIn?.loaded) {
        if (signedIn?.loaded != true) return@LaunchedEffect
        delay(HOME_MS)
        waited = true
    }
    return session != null && (signedIn?.loaded != true || home != null || waited)
}

private const val HOME_MS = 250L
private const val WORKSPACES_MS = 10_000L
private const val ASK_MS = 1_500L
private const val LOOKS = 20
private const val LOOK_MS = 500L

@Composable
private fun Shell(prefs: Prefs, session: Session.SignedIn, ringer: Ringer, tapped: MutableStateFlow<Target?>) {
    val nav = rememberNavController()
    val actions = LocalActions.current
    val loomis = actions.loomis
    val watching = remember { Watching() }
    val place = rememberSaveable(saver = Place.Saver) { Place() }
    val sheets = remember { Sheets<Over>() }
    val recent = remember { mutableStateListOf<Task>() }
    val entered = remember { arrayOfNulls<Any>(1) }
    val unsent = remember { mutableMapOf<String, Unsent>() }
    val leave = remember { Leave() }
    val here by rememberUpdatedState(LocalHere.current)
    val me = session.me.id
    val taskDraft = rememberSaveable(stateSaver = jsonSaver(TaskDraft.serializer())) { mutableStateOf(TaskDraft()) }
    val timeDraft = rememberSaveable(stateSaver = jsonSaver(TimeDraft.serializer())) { mutableStateOf(TimeDraft()) }
    val projectDraft = rememberSaveable(stateSaver = jsonSaver(ProjectDraft.serializer())) { mutableStateOf(ProjectDraft()) }

    val calling = LocalCalling.current
    val phone = LocalPhone.current
    val scope = rememberCoroutineScope()
    val ringing = remember { arrayOfNulls<Job>(1) }
    /** One after the other: a double tap calls once. */
    fun ring(what: suspend () -> Unit) {
        if (ringing[0]?.isActive != true) phone.speak(calling) { ringing[0] = scope.launch { what() } }
    }

    val go = remember(nav) {
        object : Go {
            /** The page that is open makes way for the next one. */
            private var turning = false

            private fun open(route: Any) {
                val top = nav.currentBackStackEntry?.takeIf { turning }?.destination
                turning = false
                nav.navigate(route) {
                    launchSingleTop = true
                    if (top != null) popUpTo(top.id) { inclusive = true }
                }
            }

            override fun turn(page: ProjectPage, project: String) {
                turning = nav.currentBackStackEntry?.ofProject != null
                page(page, project)
                turning = false
            }
            // Each page keeps its own place and what is typed there; only a double tap is one visit.
            override fun task(id: String) {
                if (nav.currentBackStackEntry?.taskId != id) nav.navigate(TaskRoute(id))
            }
            override fun chat(channel: String, thread: String?, at: String?) {
                val top = nav.currentBackStackEntry
                when (wayTo(Screen.Chat(channel, thread), at, top?.chat)) {
                    Way.Page -> nav.navigate(ChatRoute(channel, thread, at))
                    Way.Jump -> top?.savedStateHandle?.set(JUMP, at)
                    Way.Stay -> Unit
                }
            }
            override fun search() = nav.navigate(SearchRoute) { launchSingleTop = true }
            override fun hunt(channel: String?) = nav.navigate(HuntRoute(channel)) { launchSingleTop = true }
            override fun timer() = nav.navigate(TimerRoute) { launchSingleTop = true }
            override fun tab(tab: Tab) {
                place.tab = tab
                nav.popBackStack(MainRoute, false)
            }
            override fun project(id: String, view: TaskView) {
                place.project = id
                place.view = view
                open(ProjectRoute(id))
            }
            override fun notifications() = open(NewsRoute)
            override fun reports() = open(ReportsRoute)
            override fun timeline(project: String) = nav.navigate(TimelineRoute(project)) { launchSingleTop = true }
            override fun plans(project: String) = nav.navigate(PlansRoute(project)) { launchSingleTop = true }
            override fun triage(project: String) = nav.navigate(TriageRoute(project)) { launchSingleTop = true }
            override fun templates(project: String) = nav.navigate(TemplatesRoute(project)) { launchSingleTop = true }
            override fun github(project: String) = nav.navigate(GitHubRoute(project)) { launchSingleTop = true }
            override fun sprints(project: String, backlog: Boolean) = nav.navigate(SprintsRoute(project, backlog)) { launchSingleTop = true }
            override fun budget(project: String) = nav.navigate(BudgetRoute(project)) { launchSingleTop = true }
            override fun subscriptions(project: String) = nav.navigate(SubscriptionsRoute(project)) { launchSingleTop = true }
            override fun rates() = nav.navigate(RatesRoute) { launchSingleTop = true }
            override fun insights(project: String?) = nav.navigate(InsightsRoute(project)) { launchSingleTop = true }
            override fun projects() = nav.navigate(ProjectsRoute) { launchSingleTop = true }
            override fun settings(project: String) = nav.navigate(SettingsRoute(project)) { launchSingleTop = true }
            override fun people() = nav.navigate(PeopleRoute) { launchSingleTop = true }
            override fun member(user: String) = nav.navigate(MemberRoute(user)) { launchSingleTop = true }
            override fun roles() = nav.navigate(RolesRoute) { launchSingleTop = true }
            override fun role(id: String?, from: String?) = nav.navigate(RoleRoute(id, from)) { launchSingleTop = true }
            override fun account() = nav.navigate(AccountRoute) { launchSingleTop = true }
            override fun profile() = nav.navigate(ProfileRoute) { launchSingleTop = true }
            override fun devices() = nav.navigate(DevicesRoute) { launchSingleTop = true }
            override fun workspace() = nav.navigate(WorkspaceRoute) { launchSingleTop = true }
            override fun security() = nav.navigate(SecurityRoute) { launchSingleTop = true }
            override fun auditLog() = nav.navigate(AuditRoute) { launchSingleTop = true }
            override fun connections() = nav.navigate(ConnectionsRoute) { launchSingleTop = true }
            override fun channel(id: String) = nav.navigate(ChannelRoute(id)) { launchSingleTop = true }
            override fun decisions() = nav.navigate(DecisionsRoute) { launchSingleTop = true }
            override fun spot(spot: Spot, day: Int?) {
                when (spot) {
                    Spot.Inbox -> notifications()
                    Spot.Chat -> tab(Tab.Chat)
                    Spot.Timesheet -> {
                        tab(Tab.Time)
                        place.day = day?.takeIf { here.today !in it..it + 6 }
                    }
                    Spot.Approvals -> reports()
                    Spot.Call -> if (calling.own.value != null) call()
                }
            }
            override fun open(over: Over) = openSheet(over)
            override fun logTime(task: String, day: Int?) {
                timeDraft.value = timeDraft.value.copy(task = task, day = day)
                openSheet(Over.Make(time = true))
            }

            private fun openSheet(asked: Over) {
                if (asked is Over.Make) taskDraft.value = taskDraft.value.opened(nav.currentBackStackEntry?.ofProject, me, here.today)
                sheets.show(asked)
            }

            // The page has to be fully open: the second tap of a double tap would close the one below too.
            override fun back() {
                val open = nav.currentBackStackEntry?.lifecycle?.currentState == Lifecycle.State.RESUMED
                if (open && nav.previousBackStackEntry != null) nav.popBackStack()
            }
            override fun leaveTask(id: String) {
                if (nav.currentBackStackEntry?.taskId == id) nav.popBackStack()
            }
            override fun leaveTimer() {
                nav.popBackStack(TimerRoute, true)
            }
            override fun call() {
                if (!nav.popBackStack(CallRoute, false)) nav.navigate(CallRoute) { launchSingleTop = true }
            }
            override fun leaveCall() {
                if (nav.currentBackStackEntry?.destination?.ofCall == true) nav.popBackStack(CallRoute, true)
            }
            override fun watch(user: String) = nav.navigate(WatchRoute(user)) { launchSingleTop = true }
            override fun leaveWatch() {
                if (nav.currentBackStackEntry?.destination?.hasRoute<WatchRoute>() == true) nav.popBackStack()
            }
            override fun files(files: List<File>, at: String, task: String?, project: String?, page: Int) =
                nav.navigate(FilesRoute(LoomisJson.encodeToString(FileList, files.around(at)), at, task, project, page)) { launchSingleTop = true }
            override fun documents(project: String) = nav.navigate(DocumentsRoute(project)) { launchSingleTop = true }
            override fun storage() = nav.navigate(StorageRoute) { launchSingleTop = true }
            override fun stored(listing: Listing) = nav.navigate(StoredRoute(LoomisJson.encodeToString(listing))) { launchSingleTop = true }
            override fun dial(person: Person, status: Status) =
                if (status.doubtful) openSheet(Over.Doubt(person, status)) else ring { calling.call(person.id, person.name) }
            override fun invite(channel: String, one: Invitee) =
                if (one.status.doubtful) openSheet(Over.Doubt(one.person, one.status, channel to one)) else ring { calling.invite(channel, one) }
            override fun callPeople(name: String, users: List<String>) = ring { calling.callPeople(name, users) }
        }
    }
    LaunchedEffect(loomis) { snapshotFlow { watching.screens.distinct() }.distinctUntilChanged().collect(loomis::watch) }
    LaunchedEffect(loomis) {
        loomis.gone.collect { screen ->
            val entry = nav.currentBackStackEntry ?: return@collect
            val gone = when (screen) {
                is Screen.Task -> "That task is no longer here".takeIf { entry.taskId == screen.id }
                is Screen.Chat -> "That chat is no longer here".takeIf { entry.chat == screen }
                is Screen.Channel -> "That channel is no longer here".takeIf { entry.channel == screen.id }
                is Screen.Plans -> "That project is no longer here".takeIf { entry.plans == screen.id }
                is Screen.Triage -> "That project is no longer here".takeIf { entry.triage == screen.id }
                is Screen.GitHub -> "That project is no longer here".takeIf { entry.github == screen.id }
                is Screen.Sprints -> "That project is no longer here".takeIf { entry.sprints == screen.id }
                is Screen.Budget -> "You can no longer see that budget".takeIf { entry.budget == screen.id }
                is Screen.Subscriptions -> "You can no longer see those subscriptions".takeIf { entry.subscriptions == screen.id }
                Screen.Rates -> "You can no longer see the rates".takeIf { entry.destination.hasRoute<RatesRoute>() }
                is Screen.Settings -> "That project is no longer here".takeIf { entry.settings == screen.id }
                is Screen.Documents -> "That project is no longer here".takeIf { screen.id == entry.documents || screen.id == entry.filesOf }
                is Screen.Insights -> "That project is no longer here".takeIf { screen.project != null && entry.insights == screen.project }
                is Screen.Timeline -> "That project is no longer here".takeIf { entry.timeline == screen.id }
                is Screen.Project -> {
                    if (place.project == screen.id) place.project = null
                    "That project is no longer here".takeIf { entry.project == screen.id }
                }
                else -> null
            } ?: return@collect
            nav.popBackStack()
            // A file of the project lies over its documents.
            if (screen is Screen.Documents && nav.currentBackStackEntry?.documents == screen.id) nav.popBackStack()
            actions.say(gone)
        }
    }

    val target by tapped.collectAsStateWithLifecycle()
    LaunchedEffect(target, session.workspaces) {
        val to = target ?: return@LaunchedEffect
        if (to.workspace != session.workspace) {
            // Opened there, this starts over. One that was just joined is asked for, which needs a connection.
            if (session.workspaces.none { it.id == to.workspace }) {
                withTimeoutOrNull(WORKSPACES_MS) { loomis.session.first { it is Session.SignedIn && it.link == Link.Online } }
            }
            val refused = loomis.call(Call.SwitchWorkspace(to.workspace)).error ?: return@LaunchedEffect
            if (!tapped.compareAndSet(to, null)) return@LaunchedEffect
            return@LaunchedEffect actions.refuse(refused)
        }
        var task = to.task
        if (to.key != null) {
            // What this phone does not have yet may still be on its way.
            for (look in 1..LOOKS) {
                val reply = loomis.call(Call.FindTask(to.key))
                task = reply.read(String.serializer())
                if (task != null) break
                if (reply.error == null && look < LOOKS) {
                    delay(LOOK_MS)
                    continue
                }
                if (!tapped.compareAndSet(to, null)) return@LaunchedEffect
                return@LaunchedEffect actions.refuse(reply.error ?: "${to.key} is not on this phone yet. Check your connection and try again")
            }
        }
        // Another may have been tapped meanwhile.
        if (!tapped.compareAndSet(to, null)) return@LaunchedEffect
        if (sheets.open != null) sheets.closed()
        when {
            to.channel != null -> go.chat(to.channel, to.thread)
            to.spot != null -> go.spot(to.spot, to.day)
            to.subscriptions != null -> go.subscriptions(to.subscriptions)
            task != null -> go.task(task)
        }
    }
    // A call that was just joined, made or answered is shown.
    val taken by calling.taken.collectAsStateWithLifecycle()
    LaunchedEffect(taken) { if (calling.own.value != null) go.call() }
    val own by calling.own.collectAsStateWithLifecycle()
    val onCall = nav.currentBackStackEntryAsState().value?.destination?.ofCall == true
    val seesCall by rememberUpdatedState(onCall)
    LaunchedEffect(calling) { calling.news.collect { if (!it.shows || !seesCall) actions.say(it.text) } }
    // Under a sheet the card would not be seen, so Android shows its own then.
    LifecycleStartEffect(ringer) {
        val looks = scope.launch { snapshotFlow { actions.sheets.isEmpty() }.collect { ringer.inApp.value = it } }
        onStopOrDispose {
            looks.cancel()
            ringer.inApp.value = false
        }
    }
    val alerts = phone.alerts
    LaunchedEffect(session.loaded) {
        if (!session.loaded || alerts?.unasked != true) return@LaunchedEffect
        // After the first look around.
        delay(ASK_MS)
        snapshotFlow { sheets.open }.first { it == null }
        if (alerts.unasked) sheets.show(Over.Alerts)
    }
    val update by loomis.update.collectAsStateWithLifecycle()
    val wantsQuiet by rememberUpdatedState(session.me.presence == Presence.DoNotDisturb)
    var askedAbout by rememberSaveable { mutableStateOf<String?>(null) }
    LaunchedEffect(update, session.loaded) {
        val found = update?.takeIf { session.loaded && it.asks && it.version != askedAbout } ?: return@LaunchedEffect
        delay(ASK_MS)
        // Not over a call or one that rings, nor to someone who wants quiet: it stays on Today until then.
        combine(snapshotFlow { sheets.open == null && !wantsQuiet }, calling.own, ringer.rings) { free, call, rings ->
            free && call == null && rings.isEmpty()
        }.first { it }
        askedAbout = found.version
        sheets.show(Over.Update(found))
    }

    val wide = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() }
    val room = if (wide >= 840.dp) Room.Wide else if (wide >= 600.dp) Room.Rail else Room.Phone
    CompositionLocalProvider(LocalRoom provides room, LocalGo provides go, LocalSession provides session, LocalWatching provides watching, LocalRecent provides recent, LocalUnsent provides unsent, LocalLeave provides leave, LocalEntered provides entered, LocalVoices provides rememberVoices(me), LocalOwnEmoji provides remember(session.emoji) { session.emoji.associate { it.name to it.picture } }) {
        // The running timer shows on every tab, on its own page and on its task.
        Watch(Screen.Home)
        // What sheets and tabs open with is there before they do, so none of them starts empty and jumps.
        if (session.loaded) {
            Watch(Screen.Compose)
            Watch(Screen.Tasks)
            Watch(Screen.Chats)
        }
        val bar = own.takeIf { !onCall }
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize()) {
                CallBar(bar)
                Box(Modifier.weight(1f).then(if (bar != null) Modifier.consumeWindowInsets(WindowInsets.statusBars) else Modifier)) {
                    CompositionLocalProvider(LocalCovered provides (bar != null)) { Panes(nav, place) }
                }
            }
            if (bar != null) SmallCall(bar)
            IncomingCards(ringer, Modifier.align(Alignment.TopCenter).statusBarsPadding().padding(top = 8.dp))
        }
        val closed = sheets::closed
        // Another sheet of the same kind is a new one.
        key(sheets.open) {
            when (val sheet = sheets.open) {
                null -> Unit
                Over.Email -> EmailSheet(closed)
                is Over.SecondStep -> SecondStepSheet(sheet.pass, closed)
                Over.SignInAgain -> SignInAgainSheet(closed)
                is Over.Portrait -> PortraitSheet(sheet.workspace, closed)
                Over.OwnEmoji -> OwnEmojiSheet(closed)
                Over.Status -> StatusSheet(closed)
                is Over.Make -> MakeSheet(sheet.time, taskDraft, timeDraft, place.day, closed)
                is Over.Dates -> DatesSheet(sheet.project, sheet.id, closed)
                is Over.TaskGit -> TaskGitSheet(sheet.task, closed)
                is Over.Menu -> TaskMenu(sheet.task, sheet.page, sheet.archived, sheet.parent, closed)
                is Over.Edit -> EditSheet(sheet.task, sheet.field, closed)
                is Over.Share -> ShareSheet(sheet.task, closed)
                is Over.Link -> TieSheet(sheet.task, sheet.parent, closed)
                is Over.Facts -> ProjectFacts(sheet.project, closed)
                is Over.PlanOf -> PlanPicker(sheet.task, sheet.kind, closed)
                is Over.SprintOf -> SprintPicker(sheet.task, closed)
                is Over.Plan -> PlanSheet(sheet.project, sheet.id, closed)
                is Over.NewPlan -> NewPlanSheet(sheet.project, sheet.kind, sheet.into, closed)
                Over.People -> PeopleSheet(closed)
                Over.Saved -> KeptSheet(null, null, closed)
                Over.NewChannel -> ChannelSheet(closed)
                Over.CallPeople -> CallPeopleSheet(closed)
                Over.NewProject -> ProjectSheet(projectDraft, closed)
                Over.InvitePeople -> InvitePeopleSheet(closed)
                Over.InviteLink -> InviteLinkSheet(closed)
                Over.NewWorkspace -> NewWorkspaceSheet(closed)
                Over.Switch -> SwitchSheet(closed)
                Over.Workspaces -> WorkspacesSheet(closed)
                is Over.Update -> UpdateSheet(sheet.found, closed)
                Over.Alerts -> if (alerts != null) AlertsSheet(alerts, closed)
                is Over.Join -> JoinSheet(sheet.channel, closed)
                is Over.Invite -> InviteSheet(sheet.channel, closed)
                is Over.Someone -> PersonSheet(sheet.user, sheet.channel, closed)
                Over.Outputs -> OutputsSheet(closed)
                Over.Camera -> CameraSheet(closed)
                Over.RingsFrom -> RingsFromSheet(closed)
                is Over.Doubt -> DoubtSheet(sheet.person, sheet.status, {
                    ring { if (sheet.into == null) calling.call(sheet.person.id, sheet.person.name) else calling.invite(sheet.into.first, sheet.into.second) }
                }, closed)
            }
        }
    }
}

/** Where a person is among the tabs. */
@Stable
internal class Place(tab: Tab = Tab.Home, view: TaskView = TaskView.Board, project: String? = null, mine: Boolean = true, own: TaskView = TaskView.List) {
    private var shown by mutableStateOf(tab)
    var tab: Tab
        get() = shown
        set(next) {
            if (next != shown) day = null
            shown = next
        }

    /** How the tasks of a project show, and how this person's own ones do. */
    var view by mutableStateOf(view)
    var own by mutableStateOf(own)

    /** Tasks shows your own ones instead of the projects. */
    var mine by mutableStateOf(mine)

    /** The project that was open last. */
    var project by mutableStateOf(project)

    /** What the page in view puts in the place of the button that adds something, while it has other things to do. */
    var instead by mutableStateOf<(@Composable () -> Unit)?>(null)

    /** The day in view on Time, where time is logged from there. */
    var day by mutableStateOf<Int?>(null)

    companion object {
        val Saver = listSaver<Place, String>(
            { listOf(it.tab.name, it.view.name, it.project.orEmpty(), "", it.mine.toString(), it.own.name) },
            { saved ->
                // An earlier version may have kept it, with a tab or view that has another name now and without the last parts.
                val (tab, view, project) = saved
                fun view(name: String?) = TaskView.entries.find { it.name == name }
                Place(tabOf(tab), view(view) ?: TaskView.Board, project.ifEmpty { null }, saved.getOrNull(4) != "false", view(saved.getOrNull(5)) ?: TaskView.List)
            },
        )
    }
}

private fun tabOf(name: String) = Tab.entries.find { it.name == name } ?: if (name == "Reports") Tab.More else Tab.Home

/** Under this name an open chat finds the message it is to show next. */
private const val JUMP = "jump"

/** How to get to a chat: on a page of its own, to a message on the page that is open, or not at all. */
internal enum class Way { Page, Jump, Stay }

/** The way to [chat], and to the message [at] in it, while [top] is open. */
internal fun wayTo(chat: Screen.Chat, at: String?, top: Screen.Chat?) = if (chat != top) Way.Page else if (at != null) Way.Jump else Way.Stay

private val NavBackStackEntry.taskId: String? get() = if (destination.hasRoute<TaskRoute>()) toRoute<TaskRoute>().id else null
private val NavBackStackEntry.project: String? get() = if (destination.hasRoute<ProjectRoute>()) toRoute<ProjectRoute>().id else null
private val NavBackStackEntry.insights: String? get() = if (destination.hasRoute<InsightsRoute>()) toRoute<InsightsRoute>().project else null

/** The project whose page this is. */
private val NavBackStackEntry.ofProject: String? get() = project ?: timeline ?: plans ?: github ?: triage ?: documents ?: sprints ?: budget ?: subscriptions ?: settings ?: insights
private val NavBackStackEntry.timeline: String? get() = if (destination.hasRoute<TimelineRoute>()) toRoute<TimelineRoute>().project else null
private val NavBackStackEntry.plans: String? get() = if (destination.hasRoute<PlansRoute>()) toRoute<PlansRoute>().project else null
private val NavBackStackEntry.github: String? get() = if (destination.hasRoute<GitHubRoute>()) toRoute<GitHubRoute>().project else null
private val NavBackStackEntry.triage: String?
    get() = when {
        destination.hasRoute<TriageRoute>() -> toRoute<TriageRoute>().project
        destination.hasRoute<TemplatesRoute>() -> toRoute<TemplatesRoute>().project
        else -> null
    }
private val NavBackStackEntry.documents: String? get() = if (destination.hasRoute<DocumentsRoute>()) toRoute<DocumentsRoute>().project else null
private val NavBackStackEntry.filesOf: String? get() = if (destination.hasRoute<FilesRoute>()) toRoute<FilesRoute>().project else null
private val NavBackStackEntry.sprints: String? get() = if (destination.hasRoute<SprintsRoute>()) toRoute<SprintsRoute>().project else null
private val NavBackStackEntry.budget: String? get() = if (destination.hasRoute<BudgetRoute>()) toRoute<BudgetRoute>().project else null
private val NavBackStackEntry.subscriptions: String? get() = if (destination.hasRoute<SubscriptionsRoute>()) toRoute<SubscriptionsRoute>().project else null
private val NavBackStackEntry.settings: String? get() = if (destination.hasRoute<SettingsRoute>()) toRoute<SettingsRoute>().project else null
private val NavBackStackEntry.channel: String? get() = if (destination.hasRoute<ChannelRoute>()) toRoute<ChannelRoute>().id else null
private val NavBackStackEntry.chat: Screen.Chat? get() = if (destination.hasRoute<ChatRoute>()) toRoute<ChatRoute>().let { Screen.Chat(it.channel, it.thread) } else null

/** What stands at the left of a page where there is room for both. */
private enum class Leads { Tab, Settings }

/** What may stand beside the chats and tasks it was opened from, and beside the settings. */
private val NavDestination.besideTab: Boolean get() = hasRoute<MainRoute>() || hasRoute<TaskRoute>() || hasRoute<ChatRoute>() || hasRoute<ChannelRoute>()
private val NavDestination.besideSettings: Boolean
    get() = hasRoute<AccountRoute>() || hasRoute<ProfileRoute>() || hasRoute<DevicesRoute>() || hasRoute<WorkspaceRoute>() || hasRoute<SecurityRoute>() ||
        hasRoute<AuditRoute>() || hasRoute<ConnectionsRoute>() || hasRoute<PeopleRoute>() || hasRoute<MemberRoute>() || hasRoute<RolesRoute>() || hasRoute<RoleRoute>() ||
        hasRoute<RatesRoute>() || hasRoute<StorageRoute>()

/** Fills the whole window, whatever its size. */
private val NavDestination.whole: Boolean get() = ofCall || hasRoute<FilesRoute>() || hasRoute<TimerRoute>()

/** On a phone one page at a time. A tablet has its tabs at the side, and a wide one shows tasks, chats and settings beside what was opened from them. */
@Composable
private fun Panes(nav: NavHostController, place: Place) {
    val room = LocalRoom.current
    val go = LocalGo.current
    val leave = LocalLeave.current
    val haptics = LocalHaptics.current
    val kept = rememberSaveableStateHolder()
    var again by remember { mutableIntStateOf(0) }
    val top = nav.currentBackStackEntryAsState().value?.destination
    val lead = when {
        room != Room.Wide || top == null -> null
        top.besideSettings && runCatching { nav.getBackStackEntry<AccountRoute>() }.isSuccess -> Leads.Settings
        // A board wants the whole width.
        top.besideTab && (place.tab == Tab.Tasks && place.own != TaskView.Board || place.tab == Tab.Chat) -> Leads.Tab
        else -> null
    }
    val pick: (Tab) -> Unit = { tab ->
        haptics.tick()
        if (tab != place.tab || top?.hasRoute<MainRoute>() != true) go.tab(tab) else again++
    }
    val main: @Composable () -> Unit = { Main(place, kept, again, top?.hasRoute<MainRoute>() == true, pick) }
    Row(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        if (room != Room.Phone && top?.whole != true) Rail(place.tab, pick)
        if (lead != null) {
            val beside = remember(go, nav, lead) { Beside(go, nav, lead, leave) }
            CompositionLocalProvider(LocalGo provides beside) { Box(Modifier.width(LEAD).fillMaxHeight()) { if (lead == Leads.Tab) main() else AccountPage() } }
            Box(Modifier.width(1.dp).fillMaxHeight().background(LoomisTheme.colors.line))
        }
        Box(Modifier.weight(1f)) { Pages(nav, place, lead, main) }
    }
}

private val LEAD = 384.dp

/** The ways out of what stands at the left. What is open at the right makes room for what is picked, so Back does not go through all that was looked at. */
private class Beside(private val go: Go, private val nav: NavHostController, private val lead: Leads, private val leave: Leave) : Go by go {
    private val top get() = nav.currentBackStackEntry

    private fun pick(open: Boolean, way: () -> Unit) {
        if (open) return way()
        leave.first {
            if (lead == Leads.Tab) nav.popBackStack(MainRoute, false) else nav.popBackStack(AccountRoute, false)
            way()
        }
    }

    private inline fun <reified T : Any> turn(noinline way: () -> Unit) = pick(top?.destination?.hasRoute<T>() == true, way)

    override fun task(id: String) = pick(top?.taskId == id) { go.task(id) }
    override fun chat(channel: String, thread: String?, at: String?) = pick(top?.chat == Screen.Chat(channel, thread)) { go.chat(channel, thread, at) }
    override fun profile() = turn<ProfileRoute>(go::profile)
    override fun devices() = turn<DevicesRoute>(go::devices)
    override fun security() = turn<SecurityRoute>(go::security)
    override fun connections() = turn<ConnectionsRoute>(go::connections)
    override fun workspace() = turn<WorkspaceRoute>(go::workspace)
    override fun people() = turn<PeopleRoute>(go::people)
    override fun rates() = turn<RatesRoute>(go::rates)
    override fun storage() = turn<StorageRoute>(go::storage)
}

/** What the larger part of a wide window says until something is opened in it. */
@Composable
private fun Aside() = Box(Modifier.fillMaxSize().background(LoomisTheme.colors.ground), Alignment.Center) {
    Message(Icons.Inbox, "Nothing is open", "What you choose at the left shows here.")
}

/** A page comes in from the side over the one before, which steps back, and goes the same way, under a finger too. The pages of a project change in place, and the timer opens out of its bar. */
@Composable
private fun Pages(nav: NavHostController, place: Place, beside: Leads?, main: @Composable () -> Unit) {
    val still = LocalReducedMotion.current
    val push = moving.defaultSpatialSpec<IntOffset>()
    val fade = moving.slowEffectsSpec<Float>()
    val under = tween<IntOffset>(300, easing = Glide)
    NavHost(
        nav,
        MainRoute,
        Modifier.fillMaxSize(),
        enterTransition = {
            when {
                targetState.destination.hasRoute<TimerRoute>() -> EnterTransition.None
                still || sideways -> fadeIn(fade)
                targetState.destination.hasRoute<CallRoute>() -> slideInVertically(push) { it / 6 } + fadeIn(fade)
                else -> slideInHorizontally(push) { it }
            }
        },
        exitTransition = { if (still || sideways || rises) ExitTransition.KeepUntilTransitionsFinished else stepsBack(push, fade) },
        popEnterTransition = { if (still || rises) EnterTransition.None else slideInHorizontally(push) { -it / BACK } + fadeIn(fade, DIM) },
        popExitTransition = { leaving(push, still) },
        predictivePopEnterTransition = { if (still || rises) EnterTransition.None else slideInHorizontally(under) { -it / BACK } + fadeIn(tween(300), DIM) },
        predictivePopExitTransition = { leaving(under, still) },
    ) {
        composable<MainRoute> { if (beside == Leads.Tab) Aside() else main() }
        composable<ProjectRoute> { ProjectScreen(it.toRoute<ProjectRoute>().id, place) }
        composable<ReportsRoute> { ReportsPage() }
        composable<NewsRoute> { NewsPage() }
        composable<TaskRoute> { TaskPage(it.toRoute<TaskRoute>().id) }
        composable<TimelineRoute> { TimelinePage(it.toRoute<TimelineRoute>().project) }
        composable<PlansRoute> { PlansPage(it.toRoute<PlansRoute>().project) }
        composable<TriageRoute> { TriagePage(it.toRoute<TriageRoute>().project) }
        composable<TemplatesRoute> { TemplatesPage(it.toRoute<TemplatesRoute>().project) }
        composable<GitHubRoute> { GitHubPage(it.toRoute<GitHubRoute>().project) }
        composable<DocumentsRoute> { DocumentsPage(it.toRoute<DocumentsRoute>().project) }
        composable<StorageRoute> { StoragePage() }
        composable<StoredRoute> { StoredPage(LoomisJson.decodeFromString(it.toRoute<StoredRoute>().listing)) }
        composable<SprintsRoute> { entry -> entry.toRoute<SprintsRoute>().let { SprintsPage(it.project, it.backlog) } }
        composable<BudgetRoute> { BudgetPage(it.toRoute<BudgetRoute>().project) }
        composable<SubscriptionsRoute> { SubscriptionsPage(it.toRoute<SubscriptionsRoute>().project) }
        composable<RatesRoute> { RatesPage() }
        composable<InsightsRoute> { InsightsPage(it.toRoute<InsightsRoute>().project) }
        composable<ProjectsRoute> { ProjectsPage() }
        composable<SettingsRoute> { SettingsPage(it.toRoute<SettingsRoute>().project) }
        composable<PeopleRoute> { PeoplePage() }
        composable<MemberRoute> { MemberPage(it.toRoute<MemberRoute>().user) }
        composable<RolesRoute> { RolesPage() }
        composable<RoleRoute> { entry -> entry.toRoute<RoleRoute>().let { RolePage(it.id, it.from) } }
        composable<AccountRoute> { if (beside == Leads.Settings) Aside() else AccountPage() }
        composable<ProfileRoute> { ProfilePage() }
        composable<DevicesRoute> { DevicesPage() }
        composable<WorkspaceRoute> { WorkspacePage() }
        composable<SecurityRoute> { SecurityPage() }
        composable<AuditRoute> { AuditPage() }
        composable<ConnectionsRoute> { ConnectionsPage() }
        composable<ChatRoute> { entry ->
            val jump by entry.savedStateHandle.getStateFlow<String?>(JUMP, null).collectAsStateWithLifecycle()
            entry.toRoute<ChatRoute>().let { ChatPage(it.channel, it.thread, it.at, jump) { entry.savedStateHandle[JUMP] = null } }
        }
        composable<ChannelRoute> { ChannelPage(it.toRoute<ChannelRoute>().id) }
        composable<DecisionsRoute> { DecisionsPage() }
        composable<SearchRoute> { SearchPage() }
        composable<HuntRoute> { HuntPage(it.toRoute<HuntRoute>().channel) }
        composable<TimerRoute> { TimerPage(transition) }
        composable<CallRoute> { CallPage() }
        composable<WatchRoute> { WatchPage(it.toRoute<WatchRoute>().user) }
        composable<FilesRoute> { entry -> entry.toRoute<FilesRoute>().let { FilesPage(LoomisJson.decodeFromString(FileList, it.files), it.at, it.task, it.project, it.page) } }
    }
}

/** How far back the page below stands, as a part of its width, and how dim it is there. */
private const val BACK = 4
private const val DIM = 0.55f

private typealias Turn = AnimatedContentTransitionScope<NavBackStackEntry>

/** From one page of a project to another one of it. */
private val Turn.sideways: Boolean get() = initialState.ofProject != null && targetState.ofProject != null

/** One of the two comes from below and not from the side. */
private val Turn.rises: Boolean get() = listOf(initialState, targetState).any { it.destination.hasRoute<TimerRoute>() || it.destination.hasRoute<CallRoute>() }

private fun stepsBack(push: FiniteAnimationSpec<IntOffset>, fade: FiniteAnimationSpec<Float>): ExitTransition =
    slideOutHorizontally(push) { -it / BACK } + fadeOut(fade, DIM)

/** How a page goes, by its button or under a finger: aside, a call down, and the timer into its bar. */
private fun Turn.leaving(push: FiniteAnimationSpec<IntOffset>, still: Boolean): ExitTransition = when {
    initialState.destination.hasRoute<TimerRoute>() -> ExitTransition.KeepUntilTransitionsFinished
    still || sideways -> fadeOut(tween(150))
    initialState.destination.hasRoute<CallRoute>() -> slideOutVertically(push) { it / 4 } + fadeOut(tween(180))
    else -> slideOutHorizontally(push) { it } + scaleOut(tween(300, easing = Glide), 0.94f)
}

/** The tabs, the bar that changes between them, and what floats above it. Back goes to Today, but first closes what is open beside them: only [alone] are they left. */
@Composable
private fun Main(place: Place, kept: SaveableStateHolder, again: Int, alone: Boolean, onPick: (Tab) -> Unit) {
    val still = LocalReducedMotion.current
    val slide = moving.defaultSpatialSpec<IntOffset>()
    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = alone && place.tab != Tab.Home) { place.tab = Tab.Home }
    Floating(place.instead, adding(place.tab), of = place.tab, bar = { if (LocalRoom.current == Room.Phone) Bar(place.tab, onPick) }) {
        CompositionLocalProvider(LocalTop provides again) {
            AnimatedContent(
                place.tab,
                transitionSpec = {
                    val side = if (still) 0 else if (targetState > initialState) 1 else -1
                    slideInHorizontally(slide) { it / 16 * side } + fadeIn(tween(160)) togetherWith fadeOut(tween(70)) using null
                },
            ) { tab ->
                kept.SaveableStateProvider(tab) {
                    when (tab) {
                        Tab.Home -> HomeScreen(place)
                        Tab.Tasks -> TasksScreen(place)
                        Tab.Chat -> ChatsScreen()
                        Tab.Time -> TimeScreen(place)
                        Tab.More -> MoreScreen(place)
                    }
                }
            }
        }
    }
}

/**
 * A page with the running timer floating over its foot, the button that makes [new] things beside it,
 * and the [bar] of the tabs below. It is told by [LocalBottomSpace] how much of it they cover. What
 * comes [instead] of the timer is about things that were chosen on the page.
 */
@Composable
internal fun Floating(instead: (@Composable () -> Unit)?, new: New?, bar: @Composable () -> Unit = {}, of: Any? = null, page: @Composable () -> Unit) = Folding(of) {
    var covered by remember { mutableIntStateOf(0) }
    val ground = LoomisTheme.colors.ground
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Box(Modifier.fillMaxSize().background(ground)) {
        CompositionLocalProvider(LocalBottomSpace provides with(LocalDensity.current) { covered.toDp() } + 20.dp, content = page)
        // What scrolls under them fades out first, so nothing shows between or below them.
        Column(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { covered = it.height }
                .background(Brush.verticalGradient(0f to ground.copy(alpha = 0f), 0.55f to ground.copy(alpha = 0.92f), 1f to ground)).padding(bottom = max(14.dp, under)),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            instead?.invoke() ?: Folds { Dock(new) }
            bar()
        }
    }
}

/** What the button beside the timer makes. */
internal class New(val label: String, val icon: ImageVector = Icons.Plus, val make: () -> Unit)

/** What a [tab] is about can be made from it. */
@Composable
internal fun adding(tab: Tab): New {
    val go = LocalGo.current
    val home by LocalActions.current.loomis.home.collectAsStateWithLifecycle()
    return when {
        tab == Tab.Time && home?.canTrack != false -> New("Log time") { go.open(Over.Make(time = true)) }
        tab == Tab.Chat -> New("New message", Icons.Write) { go.open(Over.People) }
        else -> New("New task") { go.open(Over.Make(time = false)) }
    }
}

/** The running timer, one press from anywhere, and the button that makes something [new], if there is one. */
@Composable
private fun Dock(new: New?) {
    val home by LocalActions.current.loomis.home.collectAsStateWithLifecycle()
    val still = LocalReducedMotion.current
    Row(Modifier.widthIn(max = 560.dp).fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        val rise = with(LocalDensity.current) { if (still) 0 else 24.dp.roundToPx() }
        val spring = moving.defaultSpatialSpec<IntOffset>()
        AnimatedContent(
            home?.timer,
            Modifier.weight(1f),
            transitionSpec = { fadeIn(tween(200)) + slideInVertically(spring) { rise } togetherWith fadeOut(tween(120)) + slideOutVertically(tween(160)) { rise } using null },
            contentKey = { it?.entry },
        ) { running -> if (running != null) TimerPill(running) else Spacer(Modifier.fillMaxWidth()) }
        if (new == null) return@Row
        val colors = LoomisTheme.colors
        Box(
            Modifier.press(new.make, round(19)).semantics { contentDescription = new.label }.floats(round(19)).size(56.dp).background(colors.main, round(19)),
            Alignment.Center,
        ) {
            Crossfade(new.icon, animationSpec = tween(160)) { Icon(it, null, Modifier.size(25.dp), tint = colors.onMain) }
        }
    }
}

@Composable
private fun TimerPill(running: Timer) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().floats(round(19)).background(colors.card, round(19)).border(1.dp, colors.line, round(19)).heightIn(min = 54.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            Modifier.weight(1f).press(go::timer, round(19), label = "Open timer").heightIn(min = 54.dp).padding(start = 15.dp, end = 4.dp),
            Arrangement.spacedBy(11.dp),
            Alignment.CenterVertically,
        ) {
            Dot(colors.ok.mark, Modifier.pulses(), 9.dp)
            Column(Modifier.weight(1f)) {
                Text(running.title, style = type(13.5f, Medium, line = 1.3f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                ClockText(elapsedSeconds(running.startedMs), type(12.5f, figures = true).copy(fontFamily = mono), color = colors.quiet)
            }
        }
        Box(
            Modifier.padding(end = 4.dp).press({ actions.stopTimer(running) }, Corners.Control).semantics { contentDescription = "Stop and save" }.size(48.dp),
            Alignment.Center,
        ) { Box(Modifier.size(17.dp).border(2.dp, colors.bad.mark, round(4))) }
    }
}

private fun Tab.count(session: Session.SignedIn) = when (this) {
    Tab.Chat -> session.chats
    Tab.More -> session.approvals
    else -> 0
}

/** Floats over the page. The mark of the chosen tab stretches on its way to the next one: its front gets there before its back. */
@Composable
private fun Bar(tab: Tab, onPick: (Tab) -> Unit) {
    val session = LocalSession.current
    val colors = LoomisTheme.colors
    val front = animateFloatAsState(tab.ordinal.toFloat(), moving.fastSpatialSpec())
    val back = animateFloatAsState(tab.ordinal.toFloat(), moving.slowSpatialSpec())
    val (pill, edge) = colors.neutral.fill to Corners.Bar
    Row(
        Modifier.padding(horizontal = 12.dp).widthIn(max = 560.dp).fillMaxWidth()
            .floats(edge).background(colors.card, edge).border(1.dp, colors.line, edge).padding(5.dp)
            .drawBehind {
                val each = size.width / Tab.entries.size
                val from = min(front.value, back.value)
                val far = max(front.value, back.value)
                drawRoundRect(pill, Offset(each * from, 0f), Size(each * (far - from + 1f), size.height), CornerRadius(19.dp.toPx()))
            }.selectableGroup(),
    ) { Tab.entries.forEach { TabItem(it, it == tab, it.count(session), Modifier.weight(1f).heightIn(min = 52.dp)) { onPick(it) } } }
}

@Composable
private fun TabItem(item: Tab, on: Boolean, count: Int, modifier: Modifier, onPick: () -> Unit) {
    val colors = LoomisTheme.colors
    val tint by animateColorAsState(if (on) colors.text else colors.quiet, moving.defaultEffectsSpec())
    val grown = animateFloatAsState(if (on) 1.08f else 1f, moving.bouncySpec())
    Column(
        modifier.press(onPick, round(19), role = Role.Tab).semantics { selected = on }.padding(horizontal = 4.dp),
        Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(40.dp, 25.dp), Alignment.Center) {
            Icon(
                item.icon,
                null,
                Modifier.graphicsLayer {
                    scaleX = grown.value
                    scaleY = grown.value
                }.size(22.dp),
                tint = tint,
            )
            if (count > 0) Badge(count, Modifier.align(Alignment.TopCenter))
        }
        OneLine(item.title, style = type(11f, Medium, line = 1.2f), color = tint)
    }
}

/** The tabs at the side of a tablet. */
@Composable
private fun Rail(tab: Tab, onPick: (Tab) -> Unit) {
    val session = LocalSession.current
    val colors = LoomisTheme.colors
    val at = animateFloatAsState(tab.ordinal.toFloat(), moving.fastSpatialSpec())
    val (tall, gap) = 62.dp * LocalDensity.current.fontScale.coerceIn(1f, 1.5f) to 6.dp
    Column(
        Modifier.fillMaxHeight().width(88.dp).background(colors.card).drawBehind { drawLine(colors.line, Offset(size.width, 0f), Offset(size.width, size.height), 1.dp.toPx()) }
            .statusBarsPadding().padding(horizontal = 8.dp, vertical = 12.dp).verticalScroll(rememberScrollState()),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier.drawBehind { drawRoundRect(colors.neutral.fill, Offset(0f, (tall + gap).toPx() * at.value), Size(size.width, tall.toPx()), CornerRadius(19.dp.toPx())) }.selectableGroup(),
            Arrangement.spacedBy(gap),
        ) { Tab.entries.forEach { TabItem(it, it == tab, it.count(session), Modifier.fillMaxWidth().height(tall)) { onPick(it) } } }
    }
}
