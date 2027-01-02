package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.GitHubCall
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.ScheduleCall
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TriageAction
import com.loomis.mobile.core.TriageCall
import com.loomis.mobile.ui.model.GitFound
import com.loomis.mobile.ui.model.GitKind
import com.loomis.mobile.ui.model.GitState
import com.loomis.mobile.ui.model.LinkRule
import com.loomis.mobile.ui.screens.GitTab
import com.loomis.mobile.ui.screens.conflict
import com.loomis.mobile.ui.screens.gapWords
import com.loomis.mobile.ui.screens.lateWords
import com.loomis.mobile.ui.screens.name
import com.loomis.mobile.ui.screens.of
import com.loomis.mobile.ui.screens.words
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull

/** 2026-12-28. */
private const val TODAY = 20_815

private const val PROJECT = """{"id":"p","key":"WEB","name":"Website","color":"#5E6AD2"}"""

private const val SCHEDULE = """{"t":"Schedule","today":$TODAY,"project":$PROJECT,"items":[
{"id":"a","key":"WEB-1","name":"Design","dates":{"start":${TODAY},"end":${TODAY + 3}},"locked":true,"first":{"start":${TODAY - 3},"end":${TODAY}},"late":3},
{"id":"b","key":"WEB-2","name":"Build","dates":{"start":${TODAY + 2},"end":${TODAY + 4}},"locked":false,"first":null,"late":0},
{"id":"m","key":null,"name":"Launch","dates":{"start":${TODAY + 1},"end":${TODAY + 1}},"locked":false,"first":null,"late":0}],
"links":[{"before":"a","after":"b","rule":"FinishStart","gap":0,"fix":{"start":${TODAY + 4},"end":${TODAY + 8}}},
{"before":"b","after":"m","rule":"FinishFinish","gap":-1,"fix":{"start":${TODAY + 3},"end":${TODAY + 3}}},
{"before":"a","after":"m","rule":"StartStart","gap":2,"fix":null}],"canPlan":true,"gapMax":90,"overlapMax":30}"""

private const val GITHUB = """{"t":"GitHub","today":$TODAY,"project":$PROJECT,"repos":[{"id":"r","name":"acme/web","heardMs":null,"trouble":null}],"lines":[
{"id":"1","kind":"Pull","external":"48","title":"Add login","url":"https://github.com/acme/web/pull/48","state":"Open","checks":"Passed","updatedMs":1,"task":"a","key":"WEB-1"},
{"id":"2","kind":"Pull","external":"47","title":"","url":"https://github.com/acme/web/pull/47","state":"Merged","checks":null,"updatedMs":1,"task":"a","key":"WEB-1"},
{"id":"3","kind":"Branch","external":"web-1-login","title":"","url":"https://github.com/acme/web/tree/web-1-login","state":"Closed","checks":null,"updatedMs":1,"task":"a","key":"WEB-1"},
{"id":"4","kind":"Commit","external":"a1b2c3d4e5","title":"Trim","url":"https://github.com/acme/web/commit/a1b2c3d4e5","state":"Open","checks":null,"updatedMs":1,"task":"a","key":"WEB-1"}],"canConnect":false}"""

class TasksRestTest {
    @Test
    fun aBrokenLinkSaysWhy() {
        val data = assertIs<Event.Schedule>(Event.parse(SCHEDULE)).data
        assertEquals(
            listOf("Build starts Dec 30, but Design finishes Dec 31.", "Launch is Dec 29, but Build finishes Jan 1.", null),
            data.links.map { data.conflict(it) },
        )
        assertEquals(listOf("3 working days later than first planned", null, null), data.items.map { it.lateWords() })
        assertEquals("1 working day sooner than first planned", data.items.first().copy(late = -1).lateWords())
        assertEquals(listOf("straight away", "overlaps by 1 working day", "2 working days of wait"), data.links.map { gapWords(it.gap) })
    }

    @Test
    fun gitHubIsNamedAndSorted() {
        val data = assertIs<Event.GitHub>(Event.parse(GITHUB)).data
        assertEquals(listOf("#48 Add login", "#47", "web-1-login", "Trim"), data.lines.map { it.name() })
        assertEquals(listOf("Open, checks passed", "Merged", "Branch, deleted", "Commit a1b2c3d"), data.lines.map { it.words() })
        assertEquals(listOf(1, 0, 4), GitTab.entries.map { data.of(it).size })
        assertNull(data.repos.single().heardMs)
    }

    @Test
    fun theCoreIsAskedInItsOwnWords() {
        fun said(call: Call) = LoomisJson.encodeToString(Call.serializer(), call)
        assertEquals("""{"t":"TriageTask","task":"a","action":"Accept"}""", said(TriageCall.TriageTask("a", TriageAction.Accept)))
        assertEquals("""{"t":"LinkPlan","before":"a","after":"b","rule":"FinishStart","gap":0}""", said(ScheduleCall.LinkPlan("a", "b", LinkRule.FinishStart, 0)))
        assertEquals("""{"t":"GitHubAccount"}""", said(GitHubCall.Account))
        val found = GitFound("r", GitKind.Pull, "48", "Add login", GitState.Open)
        assertEquals("""{"t":"LinkGit","task":"a","found":{"repo":"r","kind":"Pull","external":"48","title":"Add login","state":"Open"}}""", said(GitHubCall.Link("a", found)))
        assertEquals("""{"t":"TaskGit","id":"a"}""", LoomisJson.encodeToString(Screen.serializer(), Screen.TaskGit("a")))
    }
}
