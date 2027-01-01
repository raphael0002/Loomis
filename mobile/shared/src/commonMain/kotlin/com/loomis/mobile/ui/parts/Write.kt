package com.loomis.mobile.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import com.loomis.mobile.ui.screens.placed
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** What the words below are about, over the field they are written in. */
@Composable
internal fun AboutBar(title: String, text: String, cancel: String, end: @Composable () -> Unit = {}, onCancel: () -> Unit) {
    val colors = LoomisTheme.colors
    Entering {
        Row(
            Modifier.arrives().padding(start = 14.dp, end = 14.dp, top = 6.dp).fillMaxWidth().background(colors.soft, Corners.Control).padding(start = 16.dp, top = 4.dp, end = 4.dp, bottom = 4.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(title, style = type(13.5f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(text.replace('\n', ' '), color = colors.quiet, style = type(13.5f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            end()
            IconAction(Icons.Close, cancel, onCancel, size = 18.dp)
        }
    }
}

/** Puts the cursor in the field once it is [asked] for and no sheet is open: until then the keyboard would belong to that. */
@Composable
internal fun FocusOnce(asked: MutableState<Boolean>, sheet: Boolean, focus: FocusRequester) {
    val keys = LocalSoftwareKeyboardController.current
    LaunchedEffect(asked.value, sheet) {
        if (!asked.value || sheet) return@LaunchedEffect
        withFrameMillis { }
        focus.requestFocus()
        keys?.show()
        asked.value = false
    }
}

/** The field at the bottom of a page and the button that sends it. It stands clear of the phone's own bar. */
@Composable
internal fun WriteBar(
    words: TextFieldState,
    hint: String,
    ready: Boolean,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
    focus: FocusRequester = remember { FocusRequester() },
    gap: Dp = 8.dp,
    onLater: (() -> Unit)? = null,
    /** Takes the place of the field and what stands before it. */
    instead: (@Composable RowScope.() -> Unit)? = null,
    /** Stands where the way to send does while nothing is written. */
    end: (@Composable () -> Unit)? = null,
    /** A sign at the end of the field. */
    inside: (@Composable () -> Unit)? = null,
    start: @Composable () -> Unit = {},
) {
    val under = WindowInsets.navigationBars.exclude(WindowInsets.ime).asPaddingValues().calculateBottomPadding()
    Row(modifier.padding(bottom = max(14.dp, under)), Arrangement.spacedBy(gap), Alignment.Bottom) {
        if (instead != null) {
            instead()
        } else {
            start()
            Box(Modifier.weight(1f)) {
                SoftField(words, hint, Modifier.fillMaxWidth().focusRequester(focus), room = if (inside == null) 0.dp else 32.dp)
                if (inside != null) Box(Modifier.align(Alignment.BottomEnd)) { inside() }
            }
        }
        if (end != null && (instead != null || words.text.isBlank())) end() else SendButton(ready && words.text.isNotBlank(), "Send", onLater, onSend)
    }
}

/** Puts [sign] around what is chosen, or around the cursor, and takes it away again where it stands. */
internal fun TextFieldState.mark(sign: String) = edit {
    val (from, to) = selection.min to selection.max
    val text = asCharSequence()
    val before = text.substring(0, from)
    // Two stars are another mark than one.
    val other = sign == "*" && before.takeLastWhile { it == '*' }.length == 2
    if (!other && before.endsWith(sign) && text.startsWith(sign, to)) {
        replace(to, to + sign.length, "")
        replace(from - sign.length, from, "")
        selection = TextRange(from - sign.length, to - sign.length)
    } else {
        replace(to, to, sign)
        replace(from, from, sign)
        selection = TextRange(from + sign.length, to + sign.length)
    }
}

/** A named set of choices in a form, side by side and off the edges of the sheet. */
@Composable
internal fun Group(name: String, content: @Composable RowScope.() -> Unit) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
    Heading(name, Modifier.padding(start = 2.dp))
    Row(
        Modifier.layoutOut(20.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 20.dp),
        Arrangement.spacedBy(8.dp),
        content = content,
    )
}

/** Reaches [out] past the padding it stands in, on both sides. */
internal fun Modifier.layoutOut(out: Dp): Modifier = layout { measurable, limits ->
    val more = out.roundToPx()
    val placed = measurable.measure(limits.copy(minWidth = limits.maxWidth + 2 * more, maxWidth = limits.maxWidth + 2 * more))
    layout(limits.maxWidth, placed.height) { placed.place(-more, 0) }
}

/** Chips in a line that runs to both edges of the page. */
@Composable
internal fun Chips(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) =
    Row(modifier.layoutOut(16.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp), content = content)
