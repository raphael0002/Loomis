package com.loomis.mobile.core

import com.loomis.mobile.ui.parts.shortDay

/** A place that has a name of its own in a link. */
enum class Spot(val word: String) {
    Inbox("inbox"),
    Chat("chat"),
    Timesheet("timesheet"),

    /** The weeks this person decides on. */
    Approvals("approvals"),

    /** The call this phone is in. */
    Call("call"),
}

/** The page a notification or link leads to: a task, by its id or its [key], a chat with the thread it is in, what a project pays for by its id as [subscriptions], or a [spot], for a timesheet in the week with [day]. */
data class Target(
    val workspace: String,
    val task: String? = null,
    val channel: String? = null,
    val thread: String? = null,
    val key: String? = null,
    val spot: Spot? = null,
    val day: Int? = null,
    val subscriptions: String? = null,
)

/** A notification that came while the app was closed. */
class News(val id: String, val text: String, val chat: Boolean, val about: Target)

private val Id = Regex("[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}")

/** Null unless it is one page, given by proper ids: they come from outside the app. */
fun target(workspace: String?, task: String? = null, channel: String? = null, thread: String? = null, spot: String? = null, day: Int? = null, subscriptions: String? = null): Target? {
    if (workspace == null || listOfNotNull(task, channel, spot, subscriptions).size != 1) return null
    if (!listOfNotNull(workspace, task, channel, thread, subscriptions).all(Id::matches)) return null
    val place = Spot.entries.find { it.word == spot }
    return if (spot != null && place == null) null else Target(workspace, task, channel, thread, spot = place, day = day, subscriptions = subscriptions)
}

private val Link = Regex("loomis://open/([^/]+)/([a-z]+|([A-Z0-9]+)-([0-9]+)|channel-([^/]+))/?")

/** The page behind `loomis://open/<workspace>/<what>`, the button of an email. Any page or app can open one, so it has to have this exact form and only ever shows something. */
fun link(url: String): Target? {
    val (workspace, what, key, number, channel) = Link.matchEntire(url)?.destructured ?: return null
    if (!Id.matches(workspace)) return null
    if (channel.isNotEmpty()) return target(workspace.lowercase(), channel = channel.lowercase())
    if (key.isEmpty()) return Spot.entries.find { it.word == what }?.let { Target(workspace.lowercase(), spot = it) }
    return number.toUIntOrNull()?.let { Target(workspace.lowercase(), key = what) }
}

/** The server sends only names and ids, and the words are made here. What a project pays for comes without its name, which [subscription] may know by its id. Null for a kind this app does not know. */
fun news(data: Map<String, String>, subscription: (String) -> String? = { null }): News? {
    val by = data["by"]
    val task = data["task"]
    val kind = data["kind"]
    val text = when (kind) {
        "mention" -> {
            val where = task ?: "a chat"
            if (by == null) "You were mentioned in $where" else "$by mentioned you in $where"
        }
        "assigned" -> if (task == null) return null else if (by == null) "$task was assigned to you" else "$by assigned you $task"
        "comment" -> if (task == null) return null else "${by ?: "Someone"} commented on $task"
        "moved" -> if (task == null) return null else if (by == null) "$task has a new status" else "$by moved $task"
        "pull_opened", "pull_merged", "pull_closed" -> if (task == null) return null else "Pull request ${kind.removePrefix("pull_")} for $task"
        "week_submitted" -> "${by ?: "Someone"} sent a week for approval"
        "week_approved" -> if (by == null) "Your week was approved" else "$by approved your week"
        "week_rejected" -> if (by == null) "Your week was sent back" else "$by sent back your week"
        "renewal" -> when (val name = data["subscription"]?.let(subscription)) {
            null -> "A subscription renews soon"
            else -> "$name renews " + (data["day"]?.toIntOrNull()?.let { "on ${shortDay(it, it)}" } ?: "soon")
        }
        "reply" -> if (by == null) "New reply" else "New reply from $by"
        "missed_call" -> if (by == null) "Missed call" else "Missed call from $by"
        "message" -> if (data["reminder"] != null) (if (by == null) "Your reminder about a message" else "Your reminder about a message from $by")
        else if (data["shout"] != null) "${by ?: "Someone"} wrote to you and others in a chat" else if (by == null) "New message" else "New message from $by"
        else -> return null
    }
    val workspace = data["workspace"]
    val about = when {
        kind == "renewal" -> target(workspace, subscriptions = data["project"])
        !kind.startsWith("week_") -> target(workspace, data["issue"], data["channel"], data["thread"])
        kind == "week_submitted" -> target(workspace, spot = Spot.Approvals.word)
        else -> target(workspace, spot = Spot.Timesheet.word, day = data["week"]?.toIntOrNull())
    } ?: return null
    return News(data["id"] ?: return null, text, about.channel != null, about)
}
