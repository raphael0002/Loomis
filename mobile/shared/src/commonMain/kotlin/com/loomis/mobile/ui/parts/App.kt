package com.loomis.mobile.ui.parts

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.core.Updates
import com.loomis.mobile.ui.model.KeptVoices
import com.loomis.mobile.ui.model.Looking
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.Timer
import com.loomis.mobile.ui.theme.Haptics
import com.loomis.mobile.ui.theme.Look
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer

/** This phone's own choices, kept by whatever small store the platform gives. */
class Prefs(private val read: (String) -> String?, private val write: (String, String) -> Unit) {
    private var lookState by mutableStateOf(Look.entries.find { it.name == read("look") } ?: Look.System)
    private var hapticsState by mutableStateOf(read("haptics") != "off")

    private var quietState by mutableStateOf(read("quiet") == "on")

    /** Whoever a reply is to is not told, as chosen last. */
    var quiet: Boolean
        get() = quietState
        set(value) {
            quietState = value
            write("quiet", if (value) "on" else "off")
        }

    /** How the documents of a project were sorted last, and whether as cards. */
    fun documents(project: String): Looking =
        read("documents $project")?.let { runCatching { LoomisJson.decodeFromString(Looking.serializer(), it) }.getOrNull() } ?: Looking()

    fun keepDocuments(project: String, looking: Looking) = write("documents $project", LoomisJson.encodeToString(Looking.serializer(), looking.at(null)))

    /** The columns of a [board] this person folded or opened by hand. The others fold while they are empty. */
    fun folded(board: String): Map<String, Boolean> =
        read("folded $board")?.let { runCatching { LoomisJson.decodeFromString(Folded, it) }.getOrNull() } ?: emptyMap()

    fun keepFolded(board: String, folded: Map<String, Boolean>) = write("folded $board", LoomisJson.encodeToString(Folded, folded))

    /** Spoken messages that are not sent, as Android can end the app at any time. */
    var voices: KeptVoices
        get() = read("voices")?.let { runCatching { LoomisJson.decodeFromString(KeptVoices.serializer(), it) }.getOrNull() } ?: KeptVoices()
        set(value) = write("voices", LoomisJson.encodeToString(KeptVoices.serializer(), value))

    var look: Look
        get() = lookState
        set(value) {
            lookState = value
            write("look", value.name)
        }

    var haptics: Boolean
        get() = hapticsState
        set(value) {
            hapticsState = value
            write("haptics", if (value) "on" else "off")
        }

    /** Whose camera goes on without the question. Someone else on this phone is asked. */
    private var cameraState by mutableStateOf(read("camera"))

    fun turnsCameraOn(user: String): Boolean = cameraState == user

    fun turnCameraOn(user: String, atOnce: Boolean) {
        val whose = if (atOnce) user else ""
        cameraState = whose
        write("camera", whose)
    }
}

private val Folded = MapSerializer(String.serializer(), Boolean.serializer())

val LocalPrefs = staticCompositionLocalOf<Prefs> { error("no Prefs") }

/** A file the person chose, copied to where the core can read it. */
class Picked(val name: String, val path: String)

/** What only the platform can do. */
interface Phone {
    fun copy(text: String)
    fun photo(then: (Picked) -> Unit)

    /** Files, or photos and videos, of which several can be chosen: [then] is called for each. */
    fun files(then: (Picked) -> Unit)
    fun media(then: (Picked) -> Unit)

    /** A folder for the file with this [id], until it is with another app or in the downloads. */
    fun outbox(id: String): String

    /** Opens the file at [path] with another app; false when none can. */
    fun open(path: String): Boolean

    /** Offers [text] as the file [name] to the other apps of the phone; false when it could not be written. */
    fun share(name: String, text: String): Boolean

    /** Moves the file at [path] into the phone's downloads. */
    fun keep(path: String, then: (Boolean) -> Unit)

    /** One of the phone's own pictures. */
    fun picture(then: (Picked) -> Unit)

    /** Opens the picture at [path] the right way up, its longer side at most [most]; null for anything else. */
    suspend fun read(path: String, most: Int): ImageBitmap?

    /** Writes [part] of [picture] as a small file of its own; null when there is no room for it. */
    suspend fun cut(picture: ImageBitmap, part: IntRect): String?

    /** The page behind the phone's own bars is dark, whatever the look. */
    fun lightBars(on: Boolean)

    /** Asks for the microphone. Who [insist]s is shown where to allow it once the phone does not ask any more. */
    fun microphone(insist: Boolean = false, then: (Boolean) -> Unit)

    /** Asks for the camera, and shows where to allow it once the phone does not ask any more. */
    fun camera(then: (Boolean) -> Unit)

    /** The phone's own question whether its screen may be shared. A yes is good for one time. */
    fun screen(then: (Boolean) -> Unit)

    /** Null where this app has no way to get them. */
    val alerts: Alerts?
    val updates: Updates
    val speech: Speech
}

/** Notifications while the app is closed. */
interface Alerts {
    val on: Boolean

    /** The person has not said yet whether they want them. */
    val unasked: Boolean

    /** Asks for the phone's permission where that is needed. */
    fun turn(on: Boolean)
}

val LocalPhone = staticCompositionLocalOf<Phone> { error("no Phone") }

/** The workspace's day and the phone's own clock, read again whenever the app comes to the front. [local] moves a moment to local time. */
class Here(val today: Int, val hour: Int, val fullDay: Boolean, val local: (Long) -> Long)

val LocalHere = staticCompositionLocalOf<Here> { error("no Here") }

/** A sheet that is open over the page. What is refused meanwhile is said on it: the page lies behind. */
internal class OpenSheet {
    var refusal by mutableStateOf<String?>(null)
}

/** What just happened, said at the top for a moment. */
class Toast(val text: String, val undo: Boolean)

/** Sends changes, says what was refused, and offers Undo. */
class Actions(val loomis: Loomis, private val scope: CoroutineScope, private val haptics: Haptics) {
    internal val sheets = mutableStateListOf<OpenSheet>()

    var toast by mutableStateOf<Toast?>(null)
        private set

    /** Goes up with every change that went through, for what is asked once and not watched. */
    var changes by mutableIntStateOf(0)
        private set

    /** Tasks finished a moment ago: they stay in place until their tick has been seen. */
    val finishing = mutableStateMapOf<String, Boolean>()

    /** How often a change to a task was refused; a new number shakes it. */
    val refused = mutableStateMapOf<String, Int>()

    fun send(call: Call, done: String? = null, task: String? = null, failed: () -> Unit = {}, then: (Reply) -> Unit = {}) {
        sheets.lastOrNull()?.refusal = null
        scope.launch {
            val reply = loomis.call(call)
            val error = reply.error
            if (error != null) {
                if (task != null) refused[task] = (refused[task] ?: 0) + 1
                failed()
                refuse(error)
            } else {
                // Undo takes back the newest change, so an older offer would now undo the wrong one.
                if (done != null) say(done, undo = reply.undo) else if (reply.undo) dropUndo()
                changes++
                then(reply)
            }
        }
    }

    fun refuse(text: String) {
        haptics.reject()
        sheets.lastOrNull()?.let { it.refusal = text } ?: say(text)
    }

    /** Of a row that was swiped out its tick is not [seen], so the list need not wait for it. */
    fun toggleDone(task: Task, wasDone: Boolean, seen: Boolean = true) {
        if (finishing.containsKey(task.id)) return
        if (wasDone) haptics.toggle(false) else haptics.confirm()
        finishing[task.id] = !wasDone
        val over: () -> Unit = { if (!seen) finishing.remove(task.id) }
        send(Call.ToggleDone(task.id), if (wasDone) "${task.key} is open again" else "Done. Nice work", task.id, failed = over) { over() }
        if (seen) scope.launch {
            delay(TICK_MS)
            finishing.remove(task.id)
        }
    }

    fun setDue(task: Task, day: Int?, today: Int) =
        send(Call.EditTask(task.id, TaskChange.Due(day)), if (day == null) "Due date removed" else "Due ${dueDay(day, today).inside}", task.id)

    /** With no [minute] it is the whole day. */
    fun setDueAt(task: Task, day: Int, minute: Int?, here: Here) =
        send(Call.EditTask(task.id, TaskChange.DueAt(day, minute)), if (minute == null) "Due time removed" else "Due ${dueAt(day, minute, here).inside}", task.id)

    fun startTimer(task: String) {
        haptics.toggle(true)
        send(Call.StartTimer(task), "Timer started", task)
    }

    fun stopTimer(timer: Timer) {
        haptics.toggle(false)
        val saved = timer.startedMs?.let { savedMinutes(it, nowMs()) }
        send(Call.StopTimer, if (saved == null) "Under a minute, not saved" else "${hm(saved)} saved to ${timer.key}")
    }

    fun say(text: String, undo: Boolean = false) {
        toast = Toast(text, undo)
    }

    fun undo() {
        toast = null
        send(Call.Undo)
    }

    fun hush(seen: Toast) {
        if (toast === seen) toast = null
    }

    fun dropUndo() {
        if (toast?.undo == true) toast = null
    }

    private companion object {
        const val TICK_MS = 650L
    }
}

val LocalActions = staticCompositionLocalOf<Actions> { error("no Actions") }

/** What the open screens show, so Rust sends that and nothing else. */
class Watching {
    internal val screens = mutableStateListOf<Screen>()
}

val LocalWatching = staticCompositionLocalOf { Watching() }

@Composable
fun Watch(screen: Screen) {
    val watching = LocalWatching.current
    DisposableEffect(watching, screen) {
        watching.screens += screen
        onDispose { watching.screens -= screen }
    }
}

/** Height the bar and what floats above it cover; pages keep that much room under their last row. */
val LocalBottomSpace = compositionLocalOf { 0.dp }

/** Keeps showing the old list while a finished task shows its tick, then lets the row leave. */
@Composable
fun <T> held(value: T): T {
    val finishing = LocalActions.current.finishing
    val kept = remember { Kept(value) }
    if (finishing.isEmpty()) kept.value = value
    return kept.value
}

private class Kept<T>(var value: T)
