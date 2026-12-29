package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.model.Provider
import com.loomis.mobile.ui.model.SecurityData
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.theme.LocalHaptics

private sealed interface SecurityOver {
    data class Off(val way: Provider) : SecurityOver
    data object Idle : SecurityOver
}

private val Provider.about: String
    get() = when (this) {
        Provider.Google -> "For Google and Google Workspace accounts"
        Provider.Microsoft -> "For Entra ID accounts"
        Provider.GitHub -> "For GitHub accounts"
    }

private fun idleWords(days: Int?): String = if (days == null) "Never" else "After ${count(days, "day")}"

/** Who may sign in to the workspace, and for how long. */
@Composable
internal fun SecurityPage() {
    Watch(Screen.Security)
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val data by actions.loomis.security.collectAsStateWithLifecycle()
    val sheets = remember { Sheets<SecurityOver>() }
    SetupPage("Security", ready = data != null, offered = Offer.Security in LocalSession.current.offers) {
        val shown = data ?: return@SetupPage
        item("ways") {
            Column {
                Heading("Ways to sign in", Modifier.padding(bottom = 4.dp))
                Column(Modifier.layoutOut(12.dp)) {
                    shown.ways.forEach { way ->
                        val name = way.provider.name
                        SheetRow(name, if (way.last) "Keep at least one way to sign in" else way.provider.about, turned = way.on, mark = { Icon(way.provider.icon, null) }, onClick = if (way.last) null else ({
                            if (way.on) sheets.show(SecurityOver.Off(way.provider)) else {
                                haptics.toggle(true)
                                actions.send(Setup.SetSignIn(way.provider, true), "$name sign-in is on")
                            }
                        }))
                    }
                }
                Quiet("The way you signed in yourself stays on: turned off, it would lock you out.", Modifier.padding(top = 6.dp), 13.5f)
            }
        }
        item("idle") {
            Column {
                Heading("Sessions", Modifier.padding(top = 24.dp, bottom = 4.dp))
                Column(Modifier.layoutOut(12.dp)) { SheetRow("Sign out when idle", "Applies to everyone, on every device", end = idleWords(shown.idleDays)) { sheets.show(SecurityOver.Idle) } }
            }
        }
    }
    data?.let { SecuritySheets(it, sheets) }
}

@Composable
private fun SecuritySheets(data: SecurityData, sheets: Sheets<SecurityOver>) {
    val actions = LocalActions.current
    when (val sheet = sheets.open) {
        null -> {}
        is SecurityOver.Off -> Confirm("Turn off ${sheet.way.name} sign-in?", "People who only sign in this way can’t get in until it is on again.", "Turn off", {
            actions.send(Setup.SetSignIn(sheet.way, false), "${sheet.way.name} sign-in is off")
        }, sheets::closed)
        SecurityOver.Idle -> Picker(
            "Sign people out when idle?",
            data.idleChoices.map { Option<Int?>(it, idleWords(it)) {} } + Option(null, idleWords(null)) {},
            setOf(data.idleDays),
            { days ->
                if (days != data.idleDays) actions.send(Setup.SetIdle(days), if (days == null) "People stay signed in until they sign out" else "People are signed out after ${count(days, "day")} without use")
            },
            sheets::closed,
        )
    }
}
