package com.loomis.mobile

import com.loomis.mobile.ui.model.Gauge
import com.loomis.mobile.ui.model.Amount
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Billed
import com.loomis.mobile.ui.model.Billing
import com.loomis.mobile.ui.model.Figures
import com.loomis.mobile.ui.model.Lasts
import com.loomis.mobile.ui.model.ReportOf
import com.loomis.mobile.ui.model.Strain
import com.loomis.mobile.ui.screens.effect
import com.loomis.mobile.ui.screens.kept
import com.loomis.mobile.ui.parts.named
import com.loomis.mobile.ui.screens.over
import com.loomis.mobile.ui.screens.words
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull

/** 2026-12-28. */
private const val DAY = 20_815
private const val WEB = """{"id":"p","key":"WEB","name":"Website","color":"#5E6AD2"}"""
private const val ADA = """{"id":"a","name":"Ada Lovelace","slot":0,"picture":null,"presence":"Online"}"""

private fun rate(id: String, project: String, from: Int) =
    """{"id":"$id","project":$project,"cost":{"shown":"${'$'}50.00","typed":"50"},"bill":{"shown":"${'$'}80.00","typed":"80"},"margin":38,"from":$from}"""

private val BUDGET = """{"t":"Budget","today":$DAY,"project":$WEB,"currency":"USD",
"hours":{"used":"2h","budget":null,"percent":0,"strain":"Fine","outlook":null},
"money":{"used":"$100","budget":{"shown":"$105.00","typed":"105"},"percent":95,"strain":"Near","outlook":{"pace":"$25","lasts":{"t":"Until","day":${DAY + 2}},"before":${DAY + 9}}},
"unrated":null,"ending":{"cost":"$400","left":"$295","over":true},"gain":{"profit":"$60","loss":false,"margin":38,"revenue":"$160","cost":"$100"},
"billing":null,"fee":null,"unbilled":null,
"expenses":[{"id":"e","day":$DAY,"amount":{"shown":"$12.00","typed":"12"},"category":"Fonts","note":"","billable":true}],"spent":"$12.00","categories":["Fonts"],
"rates":[{"person":$ADA,"rate":${rate("r", "null", DAY)}},{"person":$ADA,"rate":null}],"canBudget":true,"canSpend":true,"canRate":false}"""

private val INSIGHTS = """{"t":"Insights","today":$DAY,"project":null,"projects":[$WEB],"state":"Ready","weeks":[${DAY - 7},$DAY],
"trends":[{"kind":"TimeToFinish","value":"3.5 days","change":null,"good":true,"values":[null,35],"shown":["None","3.5 days"],"usual":"Average 3.5"}],
"burns":[{"money":false,"values":[60,120],"shown":["1h","2h"],"plan":[90,180],"budget":"40h","planned":"3h","target":${DAY + 9},"pace":"1h","lasts":{"t":"Open"}}],
"findings":[{"kind":"OverBudget","title":"Website is over budget","text":"It used 111%.","project":$WEB}],"working":60,"waiting":"2 days",
"stays":[{"stage":"Review","task":"t","key":"WEB-1","title":"Fix login","time":"3 days"}],"finish":{"half":"2 days","most":"5 days","count":4},"flow":[[1,0,2]],"limit":3,
"people":[{"person":$ADA,"here":1,"total":3,"full":true}],"logged":"2 h","parts":null,
"gains":[{"project":$WEB,"profit":"$5","loss":true,"margin":-4,"revenue":"$100","cost":"$105","ending":"$400"}]}"""

class MoneyTest {
    @Test
    fun aBudgetIsReadAndSaysHowLongItLasts() {
        val data = assertIs<Event.Budget>(Event.parse(BUDGET)).data
        assertEquals(Strain.Near, data.money?.strain)
        assertNull(data.hours.budget)
        assertNull(data.billing)
        assertEquals("At $25 a week, as in the last four weeks, it lasts until Dec 30, before the target date of Jan 6.", data.money?.outlook?.words(DAY))
        assertEquals("The budget is used up.", data.money?.outlook?.copy(lasts = Lasts.UsedUp)?.words(DAY))
        assertEquals("$50.00 an hour, billed at $80.00, 38% margin", data.rates.first().rate?.words())
        assertNull(data.rates.last().rate)
        assertEquals("$50.00 an hour, not billed", data.rates.first().rate?.copy(bill = null, margin = null)?.words())
    }

    @Test
    fun aGaugeSaysItsWorryInWords() {
        val gauge = Gauge("$920", Amount("$1,000", "1000"), 92, Strain.Near)
        assertEquals("Near the limit, 92% of $1,000", gauge.words())
        assertEquals("Over budget, 112% of $1,000", gauge.copy(percent = 112, strain = Strain.Over).words())
        assertEquals("20% of $1,000", gauge.copy(percent = 20, strain = Strain.Fine).words())
        assertEquals("No budget", gauge.copy(budget = null).words())
    }

    @Test
    fun withoutMoneyABudgetIsItsHours() {
        val hours = """{"t":"Budget","today":$DAY,"project":$WEB,"hours":{"used":"2h","budget":null,"percent":0,"strain":"Fine","outlook":null},"canBudget":true}"""
        val data = assertIs<Event.Budget>(Event.parse(hours)).data
        assertNull(data.money)
        assertEquals(listOf(true, false, false), listOf(data.canBudget, data.canSpend, data.canRate))
        assertEquals("""{"t":"SetBudget","project":"p","hours":"40"}""", LoomisJson.encodeToString(Call.serializer(), Call.SetBudget("p", "40", null)))
    }

    @Test
    fun whatWasLeftAloneStaysAsOthersMadeIt() {
        assertNull("5,000".over("5,000"))
        assertEquals("", "".over("5,000"))
        assertEquals("theirs", kept("old", "old", "theirs"))
        assertEquals("mine", kept("mine", "old", "theirs"))
        assertEquals("new", kept("new", null, null))
    }

    @Test
    fun aRateSaysWhatItDoesToTheOthers() {
        val rates = """{"t":"Rates","today":$DAY,"currency":"USD","people":[{"person":$ADA,"now":null,"rates":[${rate("r", "null", DAY - 5)},${rate("s", WEB, DAY)}]}],"projects":[$WEB]}"""
        val are = assertIs<Event.Rates>(Event.parse(rates)).data.people.single().rates
        assertEquals("Replaces the rate that starts Dec 23.", effect(are, null, DAY - 5, DAY))
        assertEquals("Time before Dec 28 keeps the rate it had.", effect(are, null, DAY, DAY))
        assertEquals("Counts for time from Dec 27 on.", effect(are, "p", DAY - 1, DAY))
        assertEquals("Counts for time from Dec 28 on.", effect(are, "other", DAY, DAY))
    }

    @Test
    fun insightsAreReadWithWeeksThatHaveNothing() {
        val data = assertIs<Event.Insights>(Event.parse(INSIGHTS)).data
        assertEquals(Figures.Ready, data.state)
        assertEquals(listOf(null, 35L), data.trends.single().values)
        assertNull(data.parts)
        val burn = data.burns.single()
        assertEquals(listOf("2h used against a plan of 3h by today; 40h by Jan 6.", "No time in the last four weeks, so the budget is not running down."), burn.words(DAY))
        assertEquals(listOf("2h of 40h used."), burn.copy(planned = null, lasts = null).words(DAY))
        assertEquals(emptyList(), burn.copy(budget = null, planned = null, lasts = null).words(DAY))
        assertEquals(listOf(1, 3, 5, 7), (0..7).filter { named(it, 8) })
        assertEquals(4, (0..3).count { named(it, 4) })
    }

    @Test
    fun callsAreWrittenAsTheCoreReadsThem() {
        fun written(call: Call) = LoomisJson.encodeToString(Call.serializer(), call)
        assertEquals("""{"t":"SetBudget","project":"p","hours":"","money":"5"}""", written(Call.SetBudget("p", "", "5")))
        assertEquals("""{"t":"SetBudget","project":"p","billed":{"billing":"NonBillable"}}""", written(Call.SetBudget("p", billed = Billed(Billing.NonBillable))))
        assertEquals("""{"t":"SaveExpense","project":"p","day":5,"amount":"1","category":"a","note":"","billable":false}""", written(Call.SaveExpense("p", null, 5, "1", "a", "", false)))
        assertEquals("""{"t":"SaveRate","user":"a","cost":"1","bill":"","from":5}""", written(Call.SaveRate("a", null, "1", "", 5)))
        assertEquals("""{"t":"ShareReport","of":{"t":"Insights","weeks":8}}""", written(Call.ShareReport(ReportOf.Insights(null, 8))))
        assertEquals("""{"t":"ShareReport","of":{"t":"Profit"}}""", written(Call.ShareReport(ReportOf.Profit)))
        fun shown(screen: Screen) = LoomisJson.encodeToString(Screen.serializer(), screen)
        assertEquals("""{"t":"Insights","weeks":4}""", shown(Screen.Insights(null, 4)))
        assertEquals("""{"t":"Rates"}""", shown(Screen.Rates))
    }
}
