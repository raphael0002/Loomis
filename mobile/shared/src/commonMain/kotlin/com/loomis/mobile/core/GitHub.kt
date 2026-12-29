package com.loomis.mobile.core

import com.loomis.mobile.ui.model.GitFound
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** What is asked of GitHub, or done with it (crates/mobile/src/message/github.rs). */
@Serializable
sealed interface GitHubCall : Call {
    /** Replies whether this phone is signed in to GitHub. */
    @Serializable
    @SerialName("GitHubAccount")
    data object Account : GitHubCall

    /** Replies with a [GitHubCode][com.loomis.mobile.ui.model.GitHubCode] to enter on GitHub. */
    @Serializable
    @SerialName("GitHubSignIn")
    data object SignIn : GitHubCall

    /** Replies once the code was entered. */
    @Serializable
    @SerialName("GitHubWait")
    data object Wait : GitHubCall

    /** Gives up on the code. */
    @Serializable
    @SerialName("GitHubStop")
    data object Stop : GitHubCall

    @Serializable
    @SerialName("GitHubSignOut")
    data object SignOut : GitHubCall

    /** Replies with the repositories this person has on GitHub, as [GitHubChoice][com.loomis.mobile.ui.model.GitHubChoice]. */
    @Serializable
    @SerialName("GitHubRepos")
    data class Repos(val project: String) : GitHubCall

    @Serializable
    @SerialName("ConnectRepo")
    data class Connect(val project: String, val name: String) : GitHubCall

    /** Replies with what is left to do on GitHub, if anything is. */
    @Serializable
    @SerialName("DisconnectRepo")
    data class Disconnect(val id: String) : GitHubCall

    /** Replies with the pull requests and branches a task can be linked to, as [GitFound]. */
    @Serializable
    @SerialName("FindGit")
    data class Find(val task: String) : GitHubCall

    @Serializable
    @SerialName("LinkGit")
    data class Link(val task: String, val found: GitFound) : GitHubCall

    @Serializable
    @SerialName("LinkAddress")
    data class LinkAddress(val task: String, val address: String) : GitHubCall

    /** Makes the branch of a task on GitHub and links it. Replies with its name. */
    @Serializable
    @SerialName("MakeBranch")
    data class MakeBranch(val task: String, val repo: String) : GitHubCall

    @Serializable
    @SerialName("UnlinkGit")
    data class Unlink(val task: String, val id: String) : GitHubCall
}
