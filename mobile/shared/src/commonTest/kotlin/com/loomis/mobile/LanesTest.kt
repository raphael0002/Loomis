package com.loomis.mobile

import com.loomis.mobile.ui.model.Column
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.Order
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.Progress
import com.loomis.mobile.ui.model.ProjectCard
import com.loomis.mobile.ui.model.ProjectData
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.Showing
import com.loomis.mobile.ui.model.Stage
import com.loomis.mobile.ui.model.StageState
import com.loomis.mobile.ui.model.Standing
import com.loomis.mobile.ui.model.State
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TaskGroup
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.screens.ProjectPage
import com.loomis.mobile.ui.screens.folds
import com.loomis.mobile.ui.screens.lanes
import com.loomis.mobile.ui.screens.pagesOf
import com.loomis.mobile.ui.screens.shove
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull

/** The board of one's own tasks, and the pages a project has. */
class LanesTest {
    private val web = ProjectRef("web", "WEB", "Website", "#6366F1")
    private val shop = ProjectRef("shop", "SHO", "Shop", "#0D9488")

    private fun state(project: ProjectRef, name: String, category: StatusCategory) = State("${project.id} $name", name, category)

    private fun task(id: String, project: ProjectRef, state: State) = Task(
        id = id, key = id, title = id, project = project, state = state, priority = Priority.None, labels = emptyList(),
        dueGroup = DueGroup.Undated, subtasks = Progress(), canEdit = true, canTrack = true, timing = false,
    )

    private val webTodo = state(web, "Todo", StatusCategory.Todo)
    private val webDoing = state(web, "In progress", StatusCategory.InProgress)
    private val webReview = state(web, "In review", StatusCategory.InProgress)
    private val webDone = state(web, "Done", StatusCategory.Done)
    private val shopTodo = state(shop, "Next up", StatusCategory.Todo)
    private val shopDoing = state(shop, "Baking", StatusCategory.InProgress)
    private val shopDone = state(shop, "Sold", StatusCategory.Done)

    private fun stage(name: String, category: StatusCategory, vararg states: Pair<ProjectRef, State>) = Stage(name, category, states.map { (of, it) -> StageState(of.id, it) })

    private val first = task("WEB-1", web, webTodo)
    private val second = task("SHO-1", shop, shopTodo)
    private val baking = task("SHO-2", shop, shopDoing)
    private val sold = task("SHO-3", shop, shopDone)
    private val lanes = TasksData(
        today = 0,
        groups = listOf(TaskGroup(DueGroup.Today, listOf(second, baking)), TaskGroup(DueGroup.Undated, listOf(first))),
        done = listOf(sold),
        stages = listOf(
            stage("To do", StatusCategory.Todo, shop to shopTodo, web to webTodo),
            stage("In progress", StatusCategory.InProgress, shop to shopDoing, web to webDoing),
            stage("In review", StatusCategory.InProgress, web to webReview),
            stage("Done", StatusCategory.Done, shop to shopDone, web to webDone),
        ),
    ).lanes()

    @Test
    fun tasksOfEveryProjectStandInOneBoard() {
        assertEquals(listOf("To do", "In progress", "In review", "Done"), lanes.columns.map { it.state.name })
        assertEquals(listOf(listOf("SHO-1", "WEB-1"), listOf("SHO-2"), emptyList(), listOf("SHO-3")), lanes.columns.map { column -> column.tasks.map { it.id } })
        assertFalse(lanes.ordered)
    }

    @Test
    fun aCardGetsTheStatusOfItsOwnProject() {
        assertEquals(webDoing, lanes.status(first, 1))
        assertEquals(shopDoing, lanes.status(second, 1))
        assertNull(lanes.status(second, 2), "the shop has no reviews")
        assertNull(lanes.next(second, 2), "nor a step after them")
    }

    @Test
    fun theNextStepSkipsWhatTheProjectDoesNotHave() {
        assertEquals(webDoing, lanes.next(first, 0))
        assertEquals(shopDone, lanes.next(baking, 1))
        assertEquals(webReview, lanes.next(first.copy(state = webDoing), 1))
        assertEquals(shopTodo, lanes.next(sold, 3), "from the end back to where work waits")
    }

    @Test
    fun everyPageOfTheDesktopIsThere() {
        val desktop = listOf("Board", "List", "Timeline", "Backlog", "Sprints", "Milestones & releases", "Documents", "GitHub", "Budget", "Subscriptions", "Insights", "Triage")
        val card = ProjectCard(web, Progress(), team = emptyList(), people = 1)
        assertEquals(emptyList(), desktop - pagesOf(card.copy(budget = true, subscriptions = true)).map { it.title }.toSet())
        assertEquals(listOf(ProjectPage.Budget, ProjectPage.Subscriptions), ProjectPage.entries - pagesOf(card).toSet())
        assertEquals(listOf(ProjectPage.Subscriptions), ProjectPage.entries - pagesOf(card.copy(budget = true)).toSet())
    }

    private fun project(order: Order): ProjectData {
        val tasks = listOf(Priority.Low, Priority.None, Priority.Urgent, Priority.High).mapIndexed { i, priority -> task("WEB-${i + 1}", web, webTodo).copy(priority = priority) }
        val progress = Progress()
        return ProjectData(0, ProjectCard(web, progress, team = emptyList(), people = 1), listOf(Column(webTodo, tasks)), Standing(web, progress = progress), true, Showing(order = order))
    }

    @Test
    fun aBoardGoesByUrgencyWhenAsked() {
        val lanes = project(Order.Priority).lanes()
        assertEquals(listOf("WEB-3", "WEB-4", "WEB-1", "WEB-2"), lanes.columns[0].tasks.map { it.id })
        assertFalse(lanes.ordered, "a card does not stay where it was dropped")
    }

    @Test
    fun aBoardKeepsItsOwnOrderOtherwise() {
        val lanes = project(Order.Manual).lanes()
        assertEquals(listOf("WEB-1", "WEB-2", "WEB-3", "WEB-4"), lanes.columns[0].tasks.map { it.id })
        assertEquals(true, lanes.ordered)
        assertEquals(listOf("WEB-4", "WEB-3", "WEB-2", "WEB-1"), project(Order.Newest).lanes().columns[0].tasks.map { it.id })
    }

    @Test
    fun anEmptyColumnFoldsUntilItIsOpened() {
        val empty = Column(webDoing, emptyList())
        val full = Column(webTodo, listOf(first))
        assertEquals(listOf(true, false), listOf(empty, full).map { it.folds(emptyMap()) })
        assertEquals(listOf(false, true), listOf(empty, full).map { it.folds(mapOf(webDoing.id to false, webTodo.id to true)) })
    }

    @Test
    fun aFingerAtAnEdgePushesTheBoardHarderTheFurtherOutItIs() {
        assertEquals(listOf(-1f, -1f, -0.5f, 0f, 0f, 0.5f, 1f, 1f), listOf(-40f, 0f, 30f, 60f, 940f, 970f, 1000f, 1100f).map { shove(it, 1000f, 60f) })
    }
}
