package com.loomis.mobile.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.Tone
import com.loomis.mobile.ui.theme.type

/** Rows on a card show that they lead on. */
internal val LocalPanel = staticCompositionLocalOf { false }

/** The card that rows of a page stand on. Its corners run along those of a pressed row. */
@Composable
internal fun Modifier.panel(): Modifier = fillMaxWidth().background(LoomisTheme.colors.soft, Corners.Card).padding(6.dp)

/** Rows that belong together, on one card under their name. [note] says what holds for all of them. */
@Composable
internal fun Panel(name: String?, modifier: Modifier = Modifier, note: String? = null, content: @Composable ColumnScope.() -> Unit) = Column(modifier.fillMaxWidth()) {
    if (name != null) Text(name, Modifier.padding(start = 6.dp, bottom = 8.dp).semantics { heading() }, LoomisTheme.colors.quiet, style = type(13.5f, Medium))
    Column(Modifier.panel()) { CompositionLocalProvider(LocalPanel provides true) { content() } }
    if (note != null) Quiet(note, Modifier.padding(start = 6.dp, end = 6.dp, top = 8.dp), 13f)
}

/** A row of a long list that looks like part of one card with its neighbours. */
@Composable
internal fun PanelRow(at: Int, of: Int, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val (top, bottom) = (if (at == 0) 24.dp else 0.dp) to (if (at == of - 1) 24.dp else 0.dp)
    Box(
        modifier.fillMaxWidth().background(LoomisTheme.colors.soft, RoundedCornerShape(top, top, bottom, bottom))
            .padding(start = 6.dp, end = 6.dp, top = if (at == 0) 6.dp else 0.dp, bottom = if (at == of - 1) 6.dp else 0.dp),
    ) { CompositionLocalProvider(LocalPanel provides true, content = content) }
}

/** The sign of a row, on a square in its colour. */
@Composable
internal fun Tile(icon: ImageVector, tone: Tone = LoomisTheme.colors.neutral) =
    Box(Modifier.size(36.dp).background(if (tone == LoomisTheme.colors.neutral) LoomisTheme.colors.edge.copy(alpha = 0.7f) else tone.fill, round(11)), Alignment.Center) {
        Icon(icon, null, Modifier.size(19.dp), tint = tone.text)
    }

/** One fact of a task: its sign and name, and what it is now. A press changes it. */
@Composable
internal fun FactRow(name: String, value: String, onClick: (() -> Unit)?, color: Color = LoomisTheme.colors.text, mark: @Composable () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().then(if (onClick != null) Modifier.tap(onClick, Corners.Control, label = "Change") else Modifier.semantics(mergeDescendants = true) { })
            .heightIn(min = 50.dp).padding(horizontal = 12.dp, vertical = 6.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Box(Modifier.size(24.dp), Alignment.Center) { mark() }
        Text(name, color = colors.quiet, style = type(15f), maxLines = 1)
        Text(value, Modifier.weight(1f), color, textAlign = TextAlign.End, style = type(15f, Medium, figures = true), maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (onClick != null) Icon(Icons.Next, null, Modifier.size(15.dp), tint = colors.faint)
    }
}

/** The sign of a [FactRow] that has no picture of its own. */
@Composable
internal fun FactSign(icon: ImageVector, tint: Color = LoomisTheme.colors.quiet) = Icon(icon, null, Modifier.size(20.dp), tint = tint)

/** Who a page is about: their picture, name and what they do. [onPicture] changes the picture. */
@Composable
internal fun Hero(person: Person, about: String, modifier: Modifier = Modifier, size: Dp = 88.dp, onPicture: (() -> Unit)? = null, below: @Composable ColumnScope.() -> Unit = {}) {
    val colors = LoomisTheme.colors
    Column(modifier.fillMaxWidth().padding(top = 4.dp, bottom = 4.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
        Box(if (onPicture == null) Modifier else Modifier.press(onPicture, CircleShape).semantics { contentDescription = "Change your picture" }) {
            Avatar(person, size = size, signed = onPicture == null)
            if (onPicture != null) {
                Box(Modifier.align(Alignment.BottomEnd).size(30.dp).background(colors.ground, CircleShape).padding(2.dp).background(colors.main, CircleShape), Alignment.Center) {
                    Icon(Icons.Pencil, null, Modifier.size(14.dp), tint = colors.onMain)
                }
            }
        }
        Text(person.name, Modifier.padding(top = 10.dp).semantics { heading() }, textAlign = TextAlign.Center, style = type(25f, Strong, -0.03f, 1.2f))
        if (about.isNotEmpty()) Text(about, Modifier.widthIn(max = 320.dp), colors.quiet, textAlign = TextAlign.Center, style = type(14.5f))
        below()
    }
}

/** One of a few things to do side by side: its sign over its name. */
@Composable
internal fun ActTile(icon: ImageVector, name: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Column(
        modifier.press(onClick, Corners.Control).background(colors.soft, Corners.Control).heightIn(min = 68.dp).padding(horizontal = 6.dp, vertical = 10.dp),
        Arrangement.spacedBy(5.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Icon(icon, null, Modifier.size(21.dp), tint = colors.accent)
        OneLine(name, style = type(13f, Medium), color = colors.text)
    }
}

/** How one is seen now, and the way to change it. */
@Composable
internal fun StatusPill(presence: Presence, words: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        modifier.press(onClick, CircleShape, label = "Change your status").background(colors.soft, CircleShape).heightIn(min = 48.dp).padding(horizontal = 18.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        PresenceMark(presence, size = 12.dp)
        Text(words, Modifier.weight(1f, fill = false), style = type(14.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Icon(Icons.Down, null, Modifier.size(14.dp), tint = colors.quiet)
    }
}
