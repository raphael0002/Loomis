package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.SecondStep
import com.loomis.mobile.ui.model.SecondStepCodes
import com.loomis.mobile.ui.model.SecondStepSecret
import com.loomis.mobile.ui.model.WorkspaceChoice
import com.loomis.mobile.ui.screens.SecurityOver
import com.loomis.mobile.ui.screens.StepAsks
import com.loomis.mobile.ui.screens.asks
import com.loomis.mobile.ui.screens.codeDigits
import com.loomis.mobile.ui.screens.codeReady
import com.loomis.mobile.ui.screens.domainWords
import com.loomis.mobile.ui.screens.inFours
import com.loomis.mobile.ui.screens.spareWords
import com.loomis.mobile.ui.screens.stepSwitch
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SecurityTest {
    private fun sent(call: Call) = LoomisJson.encodeToString(Call.serializer(), call)

    private fun reply(value: String) = LoomisJson.decodeFromString(Reply.serializer(), """{"error":null,"value":$value,"undo":false}""")

    @Test
    fun callsReadAsTheCoreExpectsThem() {
        assertEquals("""{"t":"SetSessionDays","days":30}""", sent(Setup.SetSessionDays(30)))
        assertEquals("""{"t":"SetSessionDays"}""", sent(Setup.SetSessionDays()))
        assertEquals("""{"t":"SetDomains","text":"acme.com, b.org"}""", sent(Setup.SetDomains("acme.com, b.org")))
        assertEquals("""{"t":"AskSecondStep","on":true}""", sent(Setup.AskSecondStep(true)))
        assertEquals("""{"t":"SignEverybodyOut"}""", sent(Setup.SignEverybodyOut))
        assertEquals("""{"t":"SecondStep"}""", sent(Setup.SecondStep))
        assertEquals("""{"t":"BeginSecondStep"}""", sent(Setup.BeginSecondStep))
        assertEquals("""{"t":"PassSecondStep","code":"123456"}""", sent(Setup.PassSecondStep("123456")))
        assertEquals("""{"t":"EndSecondStep","code":"123456"}""", sent(Setup.EndSecondStep("123456")))
        assertEquals("""{"t":"SignInAgain"}""", sent(Setup.SignInAgain))
        assertEquals("""{"t":"ResetSecondStep","user":"u"}""", sent(Call.ResetSecondStep("u")))
    }

    @Test
    fun theRulesOfAWorkspaceAreRead() {
        val json = """{"t":"Security","ways":[],"idleDays":null,"idleChoices":[7],"sessionDays":30,"sessionChoices":[1,7,30,90],"domains":["acme.com"],"secondStep":true}"""
        val data = assertIs<Event.Security>(Event.parse(json)).data
        assertEquals(30, data.sessionDays)
        assertEquals(listOf(1, 7, 30, 90), data.sessionChoices)
        assertEquals(listOf("acme.com"), data.domains)
        assertTrue(data.secondStep)
        val choice = """{"id":"w","name":"Acme","mark":{"picture":null,"look":0},"role":"member","needs":"Sign in again."}"""
        assertEquals("Sign in again.", LoomisJson.decodeFromString(WorkspaceChoice.serializer(), choice).needs)
    }

    @Test
    fun theSecondStepIsReadAndItsSecretsAreNotWrittenOut() {
        assertEquals(SecondStep(offered = true, on = true, passed = false, spare = 9), reply("""{"offered":true,"on":true,"passed":false,"spare":9}""").read(SecondStep.serializer()))
        val secret = reply("""{"secret":"ABCDEFGH","link":"otpauth://totp/x?secret=ABCDEFGH"}""").read(SecondStepSecret.serializer())!!
        assertEquals("ABCDEFGH", secret.secret)
        assertFalse("ABCDEFGH" in secret.toString())
        assertEquals(listOf("AAAA-BBBB"), reply("""{"spare":["AAAA-BBBB"]}""").read(SecondStepCodes.serializer())?.spare)
    }

    @Test
    fun aServerFromBeforeTheseRulesIsToldApart() {
        fun step(json: String) = reply(json).read(SecondStep.serializer())!!
        assertTrue(step("""{"offered":false,"on":false,"passed":false,"spare":0}""").known)
        val old = step("""{"known":false,"offered":false,"on":false,"passed":false,"spare":0}""")
        assertFalse(old.known)
        assertNull(stepSwitch(on = false, old))
    }

    @Test
    fun theSheetAsksForWhatIsMissing() {
        fun step(on: Boolean) = SecondStep(offered = true, on = on, passed = false, spare = 0)
        assertEquals(StepAsks.SetUp, step(on = false).asks(pass = true))
        assertEquals(StepAsks.SetUp, step(on = false).asks(pass = false))
        assertEquals(StepAsks.Code, step(on = true).asks(pass = true))
        assertEquals(StepAsks.Manage, step(on = true).asks(pass = false))
    }

    @Test
    fun whoeverAsksEverybodyHasPassedTheirOwn() {
        fun own(offered: Boolean = true, on: Boolean = true, passed: Boolean = true) = SecondStep(offered, on, passed, 10)
        assertNull(stepSwitch(on = false, own = null))
        assertNull(stepSwitch(on = false, own(offered = false, on = false, passed = false)))
        assertEquals(SecurityOver.OwnFirst, stepSwitch(on = false, own(on = false, passed = false)))
        assertEquals(SecurityOver.OwnFirst, stepSwitch(on = false, own(passed = false)))
        assertEquals(SecurityOver.AskStep, stepSwitch(on = false, own()))
        // Turning it off needs nothing, or a server that lost its key would keep it on.
        assertEquals(SecurityOver.StopStep, stepSwitch(on = true, own = null))
    }

    @Test
    fun codesAreTakenAsPeopleTypeThem() {
        assertEquals("123456", codeDigits("123 456"))
        assertEquals("123456", codeDigits("1234567"))
        assertTrue(codeReady("123456", spare = false))
        assertFalse(codeReady("12345", spare = false))
        assertTrue(codeReady("ABCD-EFGH", spare = true))
        assertFalse(codeReady(" ", spare = true))
        assertEquals("ABCD EFGH IJ", inFours("ABCDEFGHIJ"))
        assertEquals("1 spare code left", spareWords(1))
        assertEquals("No spare codes left", spareWords(0))
    }

    @Test
    fun theDomainsAreSaidShortly() {
        assertEquals("All", domainWords(emptyList()))
        assertEquals("acme.com", domainWords(listOf("acme.com")))
        assertEquals("2 domains", domainWords(listOf("acme.com", "acme.org")))
    }
}
