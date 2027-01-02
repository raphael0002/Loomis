package com.loomis.mobile

import com.loomis.mobile.core.Event
import com.loomis.mobile.ui.model.InboxData
import com.loomis.mobile.ui.model.InboxKind
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.screens.about
import com.loomis.mobile.ui.screens.said
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** 2026-12-28. */
private const val DAY = 20_815
private const val WEB = """{"id":"p","key":"WEB","name":"Website","color":"#5E6AD2"}"""
private const val ADA = """{"id":"a","name":"Ada Lovelace","slot":0,"picture":null,"presence":"Online"}"""

private fun item(id: String, kind: String, more: String = "") =
    """{"id":"$id","kind":"$kind","actor":$ADA,"task":null,"message":null,"week":null,"text":"","createdMs":5,"read":false$more}"""

private fun inbox(vararg items: String): InboxData = assertIs<Event.Inbox>(Event.parse("""{"t":"Inbox","items":[${items.joinToString(",")}],"unread":1}""")).data

class InboxTest {
    @Test
    fun aRenewalSaysWhatRenewsAndWhen() {
        val item = inbox(item("n", "Renewal", ""","renewal":{"subscription":"s","project":$WEB,"name":"Figma","day":${DAY + 12}}""")).items.single()
        assertEquals(InboxKind.Renewal, item.kind)
        assertEquals("p", item.renewal?.project?.id)
        assertEquals("Figma renews on Jan 9", item.said)
        assertEquals("Website", item.about(DAY))
    }

    @Test
    fun aKindOfANewerLoomisLeavesTheRestOfTheInbox() {
        val items = inbox(item("n", "SomethingNew"), item("w", "WeekApproved", ""","week":{"monday":$DAY,"approval":"Approved"}""")).items
        assertEquals(listOf(InboxKind.Unknown, InboxKind.WeekApproved), items.map { it.kind })
        assertEquals("Something new from Ada", items.first().said)
        assertEquals("Update Loomis to see what it is", items.first().about(DAY))
    }

    /** What may be left out is left out when this app does not know it. */
    @Test
    fun anUnknownValueOfAFieldWithoutNeedIsNone() {
        val card = """{"project":$WEB,"progress":{"done":1,"total":2,"percent":50},"health":"Radiant","target":null,"team":[],"people":1,"budget":true,"subscriptions":true}"""
        val data: ProjectsData = assertIs<Event.Projects>(Event.parse("""{"t":"Projects","today":$DAY,"projects":[$card],"canCreate":true}""")).data
        assertNull(data.projects.single().health)
        assertTrue(data.projects.single().subscriptions)
    }

    @Test
    fun aCoreWithoutSubscriptionsHasNone() {
        val card = """{"project":$WEB,"progress":{"done":1,"total":2,"percent":50},"health":null,"target":null,"team":[],"people":1}"""
        assertFalse(assertIs<Event.Projects>(Event.parse("""{"t":"Projects","today":$DAY,"projects":[$card],"canCreate":true}""")).data.projects.single().subscriptions)
    }
}
