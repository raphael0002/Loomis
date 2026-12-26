package com.loomis.mobile.core

/** The page a notification leads to: a task, or a chat with the thread it is in. */
data class Target(val workspace: String, val task: String? = null, val channel: String? = null, val thread: String? = null)

/** A notification that came while the app was closed. */
class News(val id: String, val text: String, val chat: Boolean, val about: Target)

private val Id = Regex("[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}")

/** Null unless it is one page, given by proper ids: they come from outside the app. */
fun target(workspace: String?, task: String? = null, channel: String? = null, thread: String? = null): Target? {
    if (workspace == null || (task == null) == (channel == null)) return null
    if (!listOfNotNull(workspace, task, channel, thread).all(Id::matches)) return null
    return Target(workspace, task, channel, thread)
}

/** The server sends only names and ids, and the words are made here. Null for a kind this app does not know. */
fun news(data: Map<String, String>): News? {
    val by = data["by"]
    val task = data["task"]
    val text = when (data["kind"]) {
        "mention" -> {
            val where = task ?: "a chat"
            if (by == null) "You were mentioned in $where" else "$by mentioned you in $where"
        }
        "assigned" -> if (task == null) return null else if (by == null) "$task was assigned to you" else "$by assigned you $task"
        "reply" -> if (by == null) "New reply" else "New reply from $by"
        "message" -> if (by == null) "New message" else "New message from $by"
        else -> return null
    }
    val about = target(data["workspace"], data["issue"], data["channel"], data["thread"]) ?: return null
    return News(data["id"] ?: return null, text, about.channel != null, about)
}
