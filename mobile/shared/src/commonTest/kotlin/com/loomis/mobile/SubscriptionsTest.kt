package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.ui.model.CadenceUnit
import com.loomis.mobile.ui.model.Renews
import com.loomis.mobile.ui.model.SubscriptionDraft
import com.loomis.mobile.ui.model.SubscriptionKind
import com.loomis.mobile.ui.screens.about
import com.loomis.mobile.ui.screens.renewsIn
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlinx.serialization.json.jsonObject

/** 2026-12-28. */
private const val DAY = 20_815

private val PAID = """{"id":"s","name":"example.com","provider":"Namecheap","kind":"Hologram","price":{"shown":"$12","typed":"12"},"month":"$1.00","rhythm":"Yearly",
"every":1,"unit":"Year","started":null,"next":${DAY + 3},"auto":true,"state":"Active","due":"Soon","renewable":true,"url":"https://namecheap.com/","note":"","person":null}"""
private val PAGE = """{"t":"Subscriptions","today":$DAY,"project":{"id":"p","key":"WEB","name":"Website","color":"#5E6AD2"},"currency":"USD",
"costs":[{"month":"$1","year":"$12","kinds":[{"kind":"Hologram","month":100,"shown":"$1"}]}],"next":${DAY + 3},"active":1,"subscriptions":[$PAID],"people":[],"canChange":true}"""

class SubscriptionsTest {
    private val data = assertIs<Event.Subscriptions>(Event.parse(PAGE)).data
    private val paid = data.subscriptions.single()

    @Test
    fun aKindOfANewerLoomisIsOther() {
        assertEquals(SubscriptionKind.Other, paid.kind)
        assertEquals(SubscriptionKind.Other, data.costs.single().kinds.single().kind)
    }

    @Test
    fun oneSaysWhenItRenews() {
        assertEquals("In 3 days", paid.renewsIn(DAY))
        assertEquals("Tomorrow", paid.renewsIn(DAY + 2))
        assertEquals("Today", paid.renewsIn(DAY + 3))
        assertEquals("1 day late", paid.copy(due = Renews.Late).renewsIn(DAY + 4))
        assertEquals("12 days late", paid.copy(due = Renews.Late).renewsIn(DAY + 15))
        assertEquals("Mar 8", paid.copy(next = DAY + 70, due = Renews.Later).renewsIn(DAY))
        assertEquals("Active", paid.copy(due = Renews.Archived).renewsIn(DAY))
        assertEquals("Namecheap, yearly", paid.about)
        assertEquals("Yearly", paid.copy(provider = "").about)
    }

    /** The core needs what the sheet opened with, to leave alone what someone else changed meanwhile. */
    @Test
    fun aChangeSaysWhatItsSheetOpenedWith() {
        val was = paid.draft()
        fun sent(call: Call) = LoomisJson.encodeToJsonElement(Call.serializer(), call).jsonObject
        val change = sent(Call.SaveSubscription("p", "s", was.copy(name = "example.org"), was))
        assertEquals(was, LoomisJson.decodeFromJsonElement(SubscriptionDraft.serializer(), change.getValue("opened")))
        assertFalse("opened" in sent(Call.SaveSubscription("p", draft = was)))
    }

    @Test
    fun aRhythmOfANewerLoomisIsReadAndNotOffered() {
        assertEquals(CadenceUnit.Unknown, LoomisJson.decodeFromString(CadenceUnit.serializer(), "\"Unknown\""))
        assertFalse(CadenceUnit.Unknown in CadenceUnit.offered)
    }

    /** The core needs every one of these, also when it is what a new one starts with. */
    @Test
    fun aNewOneIsSentWhole() {
        val draft = SubscriptionDraft("", kind = SubscriptionKind.Domain, amount = "", every = 1, unit = CadenceUnit.Year, next = DAY, auto = true)
        val sent = LoomisJson.encodeToJsonElement(Call.serializer(), Call.SaveSubscription("p", null, draft)).jsonObject.getValue("draft").jsonObject
        assertEquals(setOf("name", "kind", "amount", "every", "unit", "next", "auto"), sent.keys)
    }
}
