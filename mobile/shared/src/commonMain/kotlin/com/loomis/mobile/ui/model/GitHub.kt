package com.loomis.mobile.ui.model

import kotlinx.serialization.Serializable

/** What GitHub links to a task. */
@Serializable
data class TaskGitData(
    val task: String,
    /** Pull requests, then branches, then commits, the newest first. */
    val links: List<GitLine>,
    /** The repositories of its project. */
    val repos: List<RepoRef>,
    /** What a branch for it is called. */
    val branch: String,
    val canLink: Boolean,
)

@Serializable
data class RepoRef(val id: String, val name: String)

/** The repositories of a project, and what happened in them, the newest first. */
@Serializable
data class GitHubData(val today: Int, val project: ProjectRef, val repos: List<Repo>, val lines: List<GitLine>, val canConnect: Boolean)

@Serializable
data class Repo(
    val id: String,
    val name: String,
    /** When GitHub last sent something. */
    val heardMs: Long? = null,
    /** Why what GitHub sent last was not taken. */
    val trouble: String? = null,
)

/** A pull request, branch or commit that names a task. */
@Serializable
data class GitLine(
    val id: String,
    val kind: GitKind,
    /** The branch name, pull request number or commit hash. */
    val external: String,
    val title: String,
    val url: String,
    val state: GitState,
    val checks: GitChecks? = null,
    val updatedMs: Long,
    val task: String,
    val key: String,
)

@Serializable
enum class GitKind { Pull, Branch, Commit, Unknown }

@Serializable
enum class GitState { Open, Draft, Merged, Closed, Unknown }

@Serializable
enum class GitChecks(val words: String) { Running("checks running"), Passed("checks passed"), Failed("checks failed"), Unknown("checks unknown") }

/** Something on GitHub that a task can be linked to. */
@Serializable
data class GitFound(val repo: String, val kind: GitKind, val external: String, val title: String = "", val state: GitState)

/** The [code] to enter on the [page] of GitHub. */
@Serializable
data class GitHubCode(val code: String, val page: String)

/** A repository on GitHub; only its [admin] can connect it. */
@Serializable
data class GitHubChoice(val name: String, val about: String? = null, val private: Boolean, val admin: Boolean, val connected: Boolean)
