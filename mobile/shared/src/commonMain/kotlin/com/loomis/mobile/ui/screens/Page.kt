package com.loomis.mobile.ui.screens

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsTopHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.Session
import com.loomis.mobile.core.Spot
import com.loomis.mobile.ui.model.File
import com.loomis.mobile.ui.model.Invitee
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Listing
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.Status as Presence
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.Unsent
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Badge
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Field
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Title
import com.loomis.mobile.ui.parts.WorkspaceMark
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.underline
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlinx.coroutines.delay

/** The five places of the bar at the bottom. */
enum class Tab(val title: String, val icon: ImageVector) {
    Home("Home", Icons.Home),
    Tasks("Tasks", Icons.Tasks),
    Chat("Chat", Icons.Chat),
    Time("Time", Icons.Clock),
    More("More", Icons.Everything),
}

/** How the tasks of a project show, and the project itself at a glance. */
enum class TaskView(val title: String) { Board("Board"), List("List"), Overview("Overview") }

/** The sheets that any page can open. */
sealed interface Over {
    data object Email : Over

    /** This person's own second step. To [pass] it, whoever has one types a code. */
    data class SecondStep(val pass: Boolean) : Over
    data object SignInAgain : Over

    /** This person's picture, or what stands for the [workspace]. */
    data object OwnEmoji : Over
    data class Portrait(val workspace: Boolean) : Over
    data object Status : Over
    data class Make(val time: Boolean) : Over
    data class Menu(val task: Task, val page: Boolean = false, val archived: Boolean = false, val parent: Task? = null) : Over
    data class Edit(val task: Task, val field: Field) : Over
    data class Share(val task: Task) : Over

    /** Ties a task to another one, now a step of [parent]. */
    data class Link(val task: Task, val parent: Task?) : Over
    data class Facts(val project: ProjectRef) : Over

    /** Which milestone or release a task is in. */
    data class PlanOf(val task: Task, val kind: PlanKind) : Over
    data class SprintOf(val task: Task) : Over

    /** When a task or milestone is, what it waits for and what it holds up. */
    data class Dates(val project: String, val id: String) : Over

    /** What can be done with a task on GitHub. */
    data class TaskGit(val task: Task) : Over

    /** One milestone or release: how it stands, its tasks, and what can be done with it. */
    data class Plan(val project: String, val id: String) : Over

    /** A new one, for the task [into] when that asked for it. */
    data class NewPlan(val project: String, val kind: PlanKind, val into: Task? = null) : Over
    data object People : Over
    data object Saved : Over
    data object NewChannel : Over

    /** Whom to call together. */
    data object CallPeople : Over
    data object NewProject : Over
    data object InvitePeople : Over
    data object InviteLink : Over
    data object NewWorkspace : Over
    data object Switch : Over

    /** The workspaces this person is in. */
    data object Workspaces : Over
    data object Alerts : Over
    data class Update(val found: Event.Update) : Over
    data class Join(val channel: String) : Over
    data class Invite(val channel: String) : Over
    data class Someone(val user: String, val channel: String?) : Over
    data object Outputs : Over

    /** What the own camera sees. */
    data object Camera : Over
    data object RingsFrom : Over

    /** Someone who is away or not to be disturbed, before they are called, or rung [into] a channel's call. */
    data class Doubt(val person: Person, val status: Presence, val into: Pair<String, Invitee>? = null) : Over
}

/** Where the screens can send a person. */
internal interface Go {
    fun task(id: String)

    /** [at] is the message to show there. */
    fun chat(channel: String, thread: String? = null, at: String? = null)
    fun search()

    /** Looks through messages, those of one [channel] if it is given. */
    fun hunt(channel: String? = null)
    fun timer()
    fun tab(tab: Tab)

    /** What happened to this person's tasks, messages and weeks. */
    fun notifications()

    /** How the company does, and the weeks that wait for a yes. */
    fun reports()
    fun project(id: String, view: TaskView)

    /** Another page of a project, in the place of the one that is open. */
    fun turn(page: ProjectPage, project: String)
    fun timeline(project: String)

    /** The milestones and releases of a project. */
    fun plans(project: String)

    /** The sprints of a project, or its [backlog]: what waits for one. */
    fun sprints(project: String, backlog: Boolean = false)

    /** What a project may cost and costs, for people who may see money. */
    fun budget(project: String)

    /** What a project pays for again and again, for people who may see money. */
    fun subscriptions(project: String)

    /** What an hour of everyone costs, for those who set it. */
    fun rates()

    /** How work moves through a project, or through all of them. */
    fun insights(project: String? = null)

    /** What waits on the triage of a project. */
    fun triage(project: String)
    fun templates(project: String)

    /** The repositories of a project, and what happened in them. */
    fun github(project: String)

    /** Every project, archived ones too, to look after them. */
    fun projects()

    /** The name, lead, dates and people of a project. */
    fun settings(project: String)

    /** Everyone in the workspace, and who is asked to join. */
    fun people()
    fun member(user: String)
    fun roles()

    /** A role, or a new one that starts [from] another. */
    fun role(id: String?, from: String? = null)

    /** Everything there is to set, their own things and the workspace's. */
    fun account()

    /** This person's own name, job and hours, and from there their devices. */
    fun profile()
    fun devices()

    /** What the workspace is called and how it counts, and from there the rest of its settings. */
    fun workspace()
    fun security()
    fun auditLog()
    fun connections()
    fun spot(spot: Spot, day: Int? = null)

    /** What a channel is, and what is kept in it. */
    fun channel(id: String)

    /** Everything that was decided. */
    fun decisions()

    /** One sheet at a time: from within another, it waits until that one has gone. */
    fun open(over: Over)
    fun logTime(task: String, day: Int? = null)
    fun back()

    /** Closes the page of this task, unless the person has gone on from it. */
    fun leaveTask(id: String)
    fun leaveTimer()

    /** The page of the call this phone is in. */
    fun call()
    fun leaveCall()

    /** Someone's shared screen on the whole phone, and from there back to the call. */
    fun watch(user: String)
    fun leaveWatch()

    /** One of these [files] on the whole phone, the others beside it. On a [task] they are what it has then. The one shown can open at a [page]; documents belong to a [project]. */
    fun files(files: List<File>, at: String, task: String? = null, project: String? = null, page: Int = 1)
    fun documents(project: String)

    /** What the workspace keeps, for its owners and admins, and the files behind it. */
    fun storage()
    fun stored(listing: Listing)

    /** Calls someone, after a question where they may not want that. */
    fun dial(person: Person, status: Presence)
    fun invite(channel: String, one: Invitee)
    fun callPeople(name: String, users: List<String>)
}

internal val LocalGo = staticCompositionLocalOf<Go> { error("no Go") }
val LocalSession = staticCompositionLocalOf<Session.SignedIn> { error("not signed in") }

/** How much room there is: a phone has its tabs at the foot, a tablet at the side, and a wide window shows two pages beside each other. */
internal enum class Room { Phone, Rail, Wide }

internal val LocalRoom = staticCompositionLocalOf { Room.Phone }

/** Tasks that were opened, the latest first. */
internal val LocalRecent = staticCompositionLocalOf { mutableStateListOf<Task>() }

/** Comments that were begun on tasks and not sent, with what they answer: they are there again when the task is. */
internal val LocalUnsent = staticCompositionLocalOf { mutableMapOf<String, Unsent>() }

/** What the page in view asks before it is left, if something on it is not saved. */
internal class Leave {
    var asks: ((then: () -> Unit) -> Unit)? = null

    /** Goes on with [then] once the page may be left. */
    fun first(then: () -> Unit) = asks?.invoke(then) ?: then()
}

internal val LocalLeave = staticCompositionLocalOf { Leave() }

/** While something is not saved, [ask] comes before the page is left: by Back, and by a pick at its left in a wide window. */
@Composable
internal fun AsksFirst(unsaved: Boolean, ask: (then: () -> Unit) -> Unit) {
    val go = LocalGo.current
    val leave = LocalLeave.current
    val now by rememberUpdatedState(ask)
    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = unsaved) { now(go::back) }
    if (unsaved) DisposableEffect(leave) {
        val asks: (() -> Unit) -> Unit = { now(it) }
        leave.asks = asks
        // The next page may have put its own there already.
        onDispose { if (leave.asks === asks) leave.asks = null }
    }
}

/** Goes up when the tab in view is pressed again: its page returns to the top. */
internal val LocalTop = compositionLocalOf { 0 }

/** Something above the pages keeps clear of the phone's own bar already. */
internal val LocalCovered = compositionLocalOf { false }

/** The head of this page is away, so that what is below gets its room. */
internal val LocalFolded = compositionLocalOf { false }

/** In a window this low, as on a phone on its side, heads and bars would leave next to nothing for the page itself. */
private val LOW = 480.dp

/** In a low window what [Folds] goes away while the page is scrolled down, and comes back as soon as it is scrolled up. Another page [of] the same place starts with all of it. */
@Composable
internal fun Folding(of: Any?, content: @Composable () -> Unit) {
    val low = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp() } < LOW
    var folded by remember(of, low) { mutableStateOf(false) }
    val scroll = remember(of, low) {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                if (abs(available.y) > maxOf(1f, abs(available.x))) folded = available.y < 0
                return Offset.Zero
            }
        }
    }
    CompositionLocalProvider(LocalFolded provides folded) {
        Box(if (low) Modifier.nestedScroll(scroll) else Modifier) { content() }
    }
}

/** A part of a page that makes room in a low window. */
@Composable
internal fun Folds(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val still = LocalReducedMotion.current
    val size: FiniteAnimationSpec<IntSize> = if (still) snap() else spring(0.9f, 480f)
    AnimatedVisibility(!LocalFolded.current, modifier, expandVertically(size) + fadeIn(tween(160)), shrinkVertically(size) + fadeOut(tween(120))) { Column { content() } }
}

/** The same for the head of a page: without it the phone's own bar still has its room. */
@Composable
internal fun FoldingHead(content: @Composable () -> Unit) = Box(Modifier.fillMaxWidth().background(LoomisTheme.colors.ground)) {
    Spacer(Modifier.windowInsetsTopHeight(WindowInsets.statusBars))
    Folds(content = content)
}

/** The page that came in last. Coming back to it from a task, it stands there already. */
internal val LocalEntered = staticCompositionLocalOf { arrayOfNulls<Any>(1) }

/** Wider than this a page of words and rows is hard to read: it stays in the middle. */
internal val READS = 720.dp

/** A tab's page: who and where, a big title with what belongs beside it, then what is there. [fresh] things come in again. */
@Composable
internal fun TabPage(
    title: String,
    loaded: Boolean,
    list: LazyListState = rememberLazyListState(),
    fresh: Any = Unit,
    over: String? = null,
    end: (@Composable () -> Unit)? = null,
    content: LazyListScope.() -> Unit,
) {
    val top = LocalTop.current
    val seen = remember { intArrayOf(top) }
    LaunchedEffect(top) {
        if (top != seen[0]) list.animateScrollToItem(0)
        seen[0] = top
    }
    val scrolled by remember(list) { derivedStateOf { list.canScrollBackward } }
    val entered = LocalEntered.current
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground), horizontalAlignment = Alignment.CenterHorizontally) {
        Who(scrolled)
        OfflineBanner()
        key(fresh, loaded) {
            val now = listOf(title, fresh, loaded)
            val comes = remember { entered[0] != now }
            SideEffect { entered[0] = now }
            Entering(comes) {
                LazyColumn(Modifier.weight(1f).widthIn(max = READS).fillMaxWidth(), list, PaddingValues(bottom = LocalBottomSpace.current)) {
                    item("title") { PageTitle(title, over, end) }
                    if (loaded) content() else item("wait") { Skeleton() }
                }
            }
        }
    }
}

/** The same for a page that does not scroll as a whole, such as a board: what is in [content] stays where it is. */
@Composable
internal fun TabFrame(title: String, over: String? = null, end: (@Composable () -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        FoldingHead {
            Who(false)
            OfflineBanner()
        }
        Entering {
            Folds { PageTitle(title, over, end) }
            content()
        }
    }

/** The name of a tab's page, a quiet line [over] it, and what belongs beside it. */
@Composable
internal fun PageTitle(title: String, over: String? = null, end: (@Composable () -> Unit)? = null) =
    Row(Modifier.arrives().fillMaxWidth().padding(start = 20.dp, end = 16.dp, top = 6.dp, bottom = 14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            if (over != null) Quiet(over, size = 13.5f)
            Title(title)
        }
        end?.invoke()
    }

/** The workspace, which a press changes, whether all is sent, and the ways that lead out of every tab. A line parts it from what scrolled under it. */
@Composable
internal fun Who(scrolled: Boolean) {
    val go = LocalGo.current
    val session = LocalSession.current
    val said = session.said(LocalHere.current)
    val line = LoomisTheme.colors.line
    val part by animateColorAsState(if (scrolled) line else line.copy(alpha = 0f), tween(180))
    Row(
        Modifier.fillMaxWidth().drawBehind { drawLine(part, Offset(0f, size.height), Offset(size.width, size.height), 1.dp.toPx()) }
            .statusBarsPadding().padding(start = 12.dp, end = 8.dp, top = if (LocalCovered.current) 8.dp else 0.dp).heightIn(min = 52.dp),
        Arrangement.SpaceBetween,
        Alignment.CenterVertically,
    ) {
        Row(
            Modifier.weight(1f, fill = false).press({ go.open(Over.Workspaces) }, Corners.Control, label = "Change workspace").heightIn(min = 48.dp).padding(horizontal = 4.dp),
            Arrangement.spacedBy(9.dp),
            Alignment.CenterVertically,
        ) {
            WorkspaceMark(session.mark, size = 28.dp)
            Text(session.workspaceName, Modifier.weight(1f, fill = false), style = type(15.5f, Strong, -0.015f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.UpDown, null, Modifier.size(15.dp), tint = LoomisTheme.colors.quiet)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Synced()
            HeadAction(Icons.Search, "Search", go::search)
            HeadAction(Icons.Bell, if (session.unread > 0) "Notifications, ${session.unread} new" else "Notifications", go::notifications, count = session.unread)
            Box(
                Modifier.press(go::account, CircleShape).semantics { contentDescription = "Your account, status and settings"; stateDescription = said }.size(44.dp, 48.dp),
                Alignment.Center,
            ) { Avatar(session.me, size = 31.dp) }
        }
    }
}

/** A sign in the head of a page, and how much waits behind it. */
@Composable
internal fun HeadAction(icon: ImageVector, label: String, onClick: () -> Unit, modifier: Modifier = Modifier, tint: Color = LoomisTheme.colors.text, count: Int = 0) =
    Box(modifier.press(onClick, Corners.Control).semantics { contentDescription = label }.size(44.dp, 48.dp), Alignment.Center) {
        Icon(icon, null, Modifier.size(22.dp), tint = tint)
        if (count > 0) Badge(count, Modifier.align(Alignment.TopCenter).padding(top = 8.dp).clearAndSetSemantics { })
    }

/** Whether everything is sent. A press tries again. */
@Composable
private fun Synced() {
    val session = LocalSession.current
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    val waits = session.waiting
    val (icon, tint, said) = when {
        session.link == Link.Online && waits == 0 -> Triple(Icons.Synced, colors.quiet, "Everything is sent")
        session.link == Link.Online || session.link == Link.Connecting -> Triple(Icons.Refresh, colors.quiet, if (waits == 0) "Connecting" else "Sending ${count(waits, "change")}")
        else -> Triple(Icons.Offline, colors.warn.mark, if (waits == 0) "Not connected" else "${count(waits, "change")} not sent yet")
    }
    HeadAction(icon, said, { if (session.link == Link.Offline) actions.send(Call.Retry) else actions.say(said) }, Modifier.pulses(icon == Icons.Refresh), tint)
}

/** The head of a page over the tabs. */
@Composable
internal fun PageHead(line: Boolean = false, onBack: () -> Unit = LocalGo.current::back, end: @Composable () -> Unit = { }, middle: @Composable RowScope.() -> Unit) {
    Row(
        (if (line) Modifier.underline() else Modifier).fillMaxWidth().statusBarsPadding().padding(start = 6.dp, end = 8.dp, bottom = if (line) 4.dp else 0.dp).heightIn(min = 52.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconAction(Icons.Back, "Back", onBack)
        middle()
        end()
    }
}

/** Shown only when the link stays down: a blink of the network is nobody's business. */
@Composable
fun OfflineBanner(modifier: Modifier = Modifier) {
    val session = LocalSession.current
    val actions = LocalActions.current
    val go = LocalGo.current
    val trouble = when (session.link) {
        Link.Offline -> when (session.waiting) {
            0 -> "Offline. Changes you make are kept"
            1 -> "Offline. 1 change waits to be sent"
            else -> "Offline. ${session.waiting} changes wait to be sent"
        }
        Link.TooOld -> "This version is too old to sync. Update Loomis"
        Link.Removed -> "You are no longer a member of this workspace"
        Link.SignIn -> "This workspace asks you to sign in again"
        Link.SecondStep -> "This workspace asks for a second step"
        Link.Connecting, Link.Online -> null
    }
    var shown by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(trouble) {
        if (trouble != null && shown == null) delay(1500)
        shown = trouble
    }
    var last by remember { mutableStateOf("") }
    LaunchedEffect(shown) { shown?.let { last = it } }
    val tone = LoomisTheme.colors.warn
    AnimatedVisibility(shown != null, modifier) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).background(tone.fill, Corners.Control).heightIn(min = 48.dp).padding(start = 16.dp, end = 4.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Icon(Icons.Offline, null, Modifier.size(20.dp), tint = tone.text)
            Text(shown ?: last, Modifier.weight(1f).padding(vertical = 10.dp), tone.text, style = type(14f, Medium))
            when (session.link) {
                Link.Offline -> TextAction("Retry", { actions.send(Call.Retry) }, color = tone.text)
                Link.SignIn -> TextAction("Sign in", { go.open(Over.SignInAgain) }, color = tone.text)
                Link.SecondStep -> TextAction("Continue", { go.open(Over.SecondStep(pass = true)) }, color = tone.text)
                else -> Unit
            }
        }
    }
}

/** The shape of a list while the workspace arrives for the first time. */
@Composable
fun Skeleton(modifier: Modifier = Modifier) {
    var late by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(300)
        late = true
    }
    if (!late) return
    val fill = LoomisTheme.colors.track
    Column(
        modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp).semantics { contentDescription = "Loading" }.pulses(),
        Arrangement.spacedBy(18.dp),
    ) {
        Box(Modifier.fillMaxWidth(0.5f).height(26.dp).background(fill, round(9)))
        Box(Modifier.fillMaxWidth().height(34.dp).background(fill, Corners.Small))
        repeat(5) { i ->
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(25.dp).background(fill, CircleShape))
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(Modifier.fillMaxWidth(if (i % 2 == 0) 0.8f else 0.6f).height(14.dp).background(fill, round(5)))
                    Box(Modifier.fillMaxWidth(0.35f).height(11.dp).background(fill, round(4)))
                }
            }
        }
    }
}
