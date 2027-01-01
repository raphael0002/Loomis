package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Named
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.Title
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme

/** A page of the settings: its title, then what is there once it is [ready], or the [problem] that kept it away. */
@Composable
internal fun SetupPage(
    title: String?,
    ready: Boolean,
    about: String? = null,
    offered: Boolean = true,
    problem: String? = null,
    onAgain: () -> Unit = {},
    end: @Composable () -> Unit = {},
    content: LazyListScope.() -> Unit,
) {
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHead(end = end) { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        if (!offered) return@Column Message(Icons.Lock, "Not for your role", "An admin of the workspace can give you a role that opens this page.")
        if (!ready && problem != null) return@Column Message(Icons.Offline, "Not loaded", problem, action = "Try again", onAction = onAgain)
        if (!ready) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxHeight().widthIn(max = READS).fillMaxWidth(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = max(under + 28.dp, LocalBottomSpace.current))) {
                if (title != null) item("title") { SetupTitle(title, about) }
                content()
            }
        }
    }
}

/** The name of a page and what it is for, over what it shows. */
@Composable
internal fun SetupTitle(title: String, about: String?, modifier: Modifier = Modifier) = Column(modifier.padding(start = 4.dp, bottom = 14.dp)) {
    Title(title)
    if (about != null) Quiet(about, Modifier.padding(top = 2.dp), 15f)
}

/** One line of words to change. [onSave] makes the call that keeps them, and [said] says that it did. */
@Composable
internal fun WordSheet(title: String, now: String, hint: String, note: String, said: (String) -> String, onSave: (String) -> Call, onClosed: () -> Unit, optional: Boolean = false, action: String = "Save", field: String = title) {
    var words by rememberSaveable { mutableStateOf(now) }
    var saved by remember { mutableStateOf(false) }
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    val written = words.trim()
    Written({ !saved && written != now }, onClosed) { closed ->
        Sheet(title, closed) { close ->
            fun save() {
                if (written == now) return close()
                sending.send(onSave(written), said(written)) {
                    haptics.confirm()
                    saved = true
                    close()
                }
            }
            // Nothing to read first, so one can write at once.
            LaunchedEffect(Unit) { if (now.isEmpty()) focus.requestFocus() }
            Form({ MainButton(action, ::save, enabled = !sending.busy && (optional || written.isNotEmpty())) }) {
                Named(field, words, { words = it.replace('\n', ' ') }, hint, Modifier.focusRequester(focus), note, onDone = ::save)
            }
        }
    }
}

/** A name is enough for a new workspace, and it opens at once. */
@Composable
internal fun NewWorkspaceSheet(onClosed: () -> Unit) = WordSheet(
    "New workspace",
    "",
    "What is it called?",
    "It has its own people, projects and chats, and you own it. Once it is open you can choose its picture and invite people.",
    { "$it is ready" },
    { Setup.MakeWorkspace(it) },
    onClosed,
    action = "Create workspace",
)
