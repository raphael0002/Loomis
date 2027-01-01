package com.loomis.mobile.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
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

/** The card that rows of a page stand on. */
@Composable
internal fun Modifier.panel(): Modifier = fillMaxWidth().card()

/** A hairline over a row on a card, [inset] so that it starts where the words do. That of the first row lies under the card's edge. */
@Composable
internal fun Modifier.parted(inset: Dp = WORDS): Modifier {
    val line = LoomisTheme.colors.line
    return if (!LocalPanel.current) this else drawWithContent {
        drawContent()
        val y = 0.5.dp.toPx()
        drawLine(line, Offset(inset.toPx(), y), Offset(size.width, y), 1.dp.toPx())
    }
}

/** Where the words of a row start: all signs stand in one column before that. */
internal val WORDS = 54.dp
private val SIGNS = 28.dp

/** Rows that belong together, on one card under their name. [note] says what holds for all of them. */
@Composable
internal fun Panel(name: String?, modifier: Modifier = Modifier, note: String? = null, content: @Composable ColumnScope.() -> Unit) = Column(modifier.fillMaxWidth()) {
    if (name != null) Heading(name, Modifier.padding(start = 4.dp, bottom = 8.dp))
    Column(Modifier.panel()) { CompositionLocalProvider(LocalPanel provides true) { content() } }
    if (note != null) Quiet(note, Modifier.padding(start = 4.dp, end = 4.dp, top = 8.dp), 13f)
}

/** A row of a long list that looks like part of one card with its neighbours. */
@Composable
internal fun PanelRow(at: Int, of: Int, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val (top, bottom) = (if (at == 0) 18.dp else 0.dp) to (if (at == of - 1) 18.dp else 0.dp)
    val line = LoomisTheme.colors.line
    Box(
        modifier.fillMaxWidth().clip(RoundedCornerShape(top, top, bottom, bottom)).background(LoomisTheme.colors.card).drawWithContent {
            drawContent()
            // The edge of the whole card, of which this row shows its part.
            val (thin, far) = 1.dp.toPx() to 40.dp.toPx()
            val from = if (at == 0) thin / 2 else -far
            val to = if (at == of - 1) size.height - thin / 2 else size.height + far
            drawRoundRect(line, Offset(thin / 2, from), Size(size.width - thin, to - from), CornerRadius(18.dp.toPx()), Stroke(thin))
        },
    ) { CompositionLocalProvider(LocalPanel provides true, content = content) }
}

/** The sign of a row, bare, in the column where all signs stand. */
@Composable
internal fun Tile(icon: ImageVector, tone: Tone = LoomisTheme.colors.neutral) =
    Box(Modifier.width(SIGNS), Alignment.Center) {
        Icon(icon, null, Modifier.size(23.dp), tint = if (tone == LoomisTheme.colors.neutral) LoomisTheme.colors.text2 else tone.mark)
    }

/** What needs a look before the rest of a page does: what it is, what that means, and what can be done about it, on a tint. */
@Composable
internal fun Notice(icon: ImageVector, title: String, text: String, tone: Tone, modifier: Modifier = Modifier, acts: (@Composable RowScope.() -> Unit)? = null) = Row(
    modifier.fillMaxWidth().background(tone.fill, Corners.Card).padding(14.dp),
    Arrangement.spacedBy(12.dp),
) {
    Icon(icon, null, Modifier.padding(top = 1.dp).size(21.dp), tint = tone.text)
    Column(Modifier.weight(1f)) {
        Column(Modifier.semantics(mergeDescendants = true) { }, Arrangement.spacedBy(2.dp)) {
            Text(title, style = type(15f, Strong, -0.01f, 1.3f))
            Text(text, color = LoomisTheme.colors.text2, style = type(13.5f, line = 1.4f))
        }
        if (acts != null) Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically, acts)
    }
}

/** One fact of a task: its sign and name, and what it is now. A press changes it. */
@Composable
internal fun FactRow(name: String, value: String, onClick: (() -> Unit)?, color: Color = LoomisTheme.colors.text, mark: @Composable () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().then(if (onClick != null) Modifier.tap(onClick, label = "Change") else Modifier.semantics(mergeDescendants = true) { }).parted()
            .heightIn(min = 50.dp).padding(horizontal = 14.dp, vertical = 6.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Box(Modifier.size(SIGNS, 24.dp), Alignment.Center) { mark() }
        Text(name, color = colors.quiet, style = type(15f), maxLines = 1)
        Text(value, Modifier.weight(1f), color, textAlign = TextAlign.End, style = type(15f, Medium, figures = true), maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (onClick != null) Icon(Icons.Next, null, Modifier.size(15.dp), tint = colors.faint)
    }
}

/** The sign of a [FactRow] that has no picture of its own. */
@Composable
internal fun FactSign(icon: ImageVector, tint: Color = LoomisTheme.colors.quiet) = Icon(icon, null, Modifier.size(21.dp), tint = tint)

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
        Text(person.name, Modifier.padding(top = 10.dp).semantics { heading() }, textAlign = TextAlign.Center, style = type(23f, Strong, -0.025f, 1.2f))
        if (about.isNotEmpty()) Text(about, Modifier.widthIn(max = 320.dp), colors.quiet, textAlign = TextAlign.Center, style = type(14.5f))
        below()
    }
}

/** One of a few things to do side by side: its sign over its name. */
@Composable
internal fun ActTile(icon: ImageVector, name: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Column(
        modifier.press(onClick, Corners.Control).card(Corners.Control).heightIn(min = 68.dp).padding(horizontal = 6.dp, vertical = 10.dp),
        Arrangement.spacedBy(5.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Icon(icon, null, Modifier.size(23.dp), tint = colors.text)
        OneLine(name, style = type(12.5f, Medium), color = colors.text)
    }
}

/** How one is seen now, and the way to change it. */
@Composable
internal fun StatusPill(presence: Presence, words: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        modifier.press(onClick, Corners.Control, label = "Change your status").card(Corners.Control).heightIn(min = 46.dp).padding(horizontal = 16.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        PresenceMark(presence, size = 12.dp)
        Text(words, Modifier.weight(1f, fill = false), style = type(14.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Icon(Icons.Down, null, Modifier.size(14.dp), tint = colors.quiet)
    }
}
