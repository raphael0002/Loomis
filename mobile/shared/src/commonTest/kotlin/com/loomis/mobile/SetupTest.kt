package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.ProfileChange
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.AuditKind
import com.loomis.mobile.ui.model.HookKind
import com.loomis.mobile.ui.model.Makers
import com.loomis.mobile.ui.model.Provider
import com.loomis.mobile.ui.screens.dayWords
import com.loomis.mobile.ui.screens.weekWords
import com.loomis.mobile.ui.screens.workDays
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull

class SetupTest {
    private fun sent(call: Call) = LoomisJson.encodeToString(Call.serializer(), call)

    @Test
    fun callsReadAsTheCoreExpectsThem() {
        assertEquals("""{"t":"EditProfile","change":{"t":"Day","starts":540,"ends":1080}}""", sent(Setup.EditProfile(ProfileChange.Day(540, 1080))))
        assertEquals("""{"t":"EditProfile","change":{"t":"Day"}}""", sent(Setup.EditProfile(ProfileChange.Day())))
        assertEquals("""{"t":"SetDayOff","day":21000}""", sent(Setup.SetDayOff(21000)))
        assertEquals("""{"t":"SetSignIn","provider":"github","on":false}""", sent(Setup.SetSignIn(Provider.GitHub, false)))
        assertEquals("""{"t":"SetMakers","makers":"Leads"}""", sent(Setup.SetMakers(Makers.Leads)))
        assertEquals("""{"t":"Audit","kind":"private","text":"ada"}""", sent(Setup.Audit(AuditKind.Private, "ada")))
        assertEquals("""{"t":"Audit","fromMs":5,"untilMs":9}""", sent(Setup.Audit(fromMs = 5, untilMs = 9)))
        assertEquals("""{"t":"ConnectHook","project":"p","kind":"Teams","url":"https://a.b"}""", sent(Setup.ConnectHook("p", HookKind.Teams, "https://a.b")))
    }

    @Test
    fun withoutFinanceAccessThereIsNoMoney() {
        val json = """{"t":"Workspace","name":"Acme","zone":"UTC","canRun":true,"money":null,"makers":null,"canSetMakers":false,
            "week":[true,true,true,true,true,false,false],"dayMinutes":480,"daysOff":[{"day":21000,"name":"Holi"}],"today":20900}"""
        val data = assertIs<Event.Workspace>(Event.parse(json)).data
        assertNull(data.money)
        assertEquals("Holi", data.daysOff.single().name)
    }

    @Test
    fun weeksAndDaysAreSaidInWords() {
        assertEquals("40 hours", weekWords(2400))
        assertEquals("37.5 hours", weekWords(2250))
        assertEquals("37h 20m", weekWords(2240))
        assertEquals("0.5 hours", weekWords(30))
        assertEquals("Not set", dayWords(null, null, true))
        assertEquals("9:00 to 18:00", dayWords(540, 1080, true))
        fun week(vararg on: Int) = List(7) { it in on }
        assertEquals("Mon to Fri", workDays(week(0, 1, 2, 3, 4)))
        assertEquals("Sun", workDays(week(6)))
        assertEquals("Mon, Tue", workDays(week(0, 1)))
        assertEquals("Mon, Tue, Thu", workDays(week(0, 1, 3)))
        assertEquals("Every day", workDays(week(0, 1, 2, 3, 4, 5, 6)))
    }
}
