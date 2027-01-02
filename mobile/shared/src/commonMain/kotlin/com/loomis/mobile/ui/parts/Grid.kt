package com.loomis.mobile.ui.parts

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.roundToLong

/** A way into something: its sign over its name. [count] says how much waits there, [lit] that one is there now. */
internal class GridSign(val icon: ImageVector, val name: String, val count: Int = 0, val lit: Boolean = false, val warns: Boolean = false, val tint: Color? = null, val said: String? = null, val act: () -> Unit)

/** Signs in rows of four, more where there is room and fewer with large text. They stand bare on the page. */
@Composable
internal fun SignGrid(signs: List<GridSign>, modifier: Modifier = Modifier) = BoxWithConstraints(modifier.fillMaxWidth()) {
    val each = 84.dp * LocalDensity.current.fontScale.coerceIn(1f, 1.5f)
    val across = (maxWidth / each).toInt().coerceIn(2, 8)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        signs.chunked(across).forEach { some ->
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
                some.forEach { SignTile(it, Modifier.weight(1f)) }
                repeat(across - some.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

@Composable
private fun SignTile(sign: GridSign, modifier: Modifier) {
    val colors = LoomisTheme.colors
    val ink = sign.tint ?: if (sign.lit) colors.link else colors.text
    val said = sign.said
    Column(
        modifier.press(sign.act, Corners.Control, label = said).semantics { selected = sign.lit; if (sign.count > 0) stateDescription = "${sign.count} waiting" else if (sign.warns) stateDescription = "One is late" }
            .heightIn(min = 72.dp).padding(horizontal = 2.dp, vertical = 8.dp),
        Arrangement.spacedBy(7.dp),
        Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(40.dp, 28.dp), Alignment.Center) {
            Icon(sign.icon, null, Modifier.size(25.dp), tint = ink)
            if (sign.count > 0) Badge(sign.count, Modifier.align(Alignment.TopCenter).clearAndSetSemantics { })
            if (sign.warns) Dot(colors.bad.mark, Modifier.align(Alignment.TopEnd), 8.dp)
        }
        Text(sign.name, color = if (sign.lit) ink else colors.text2, style = type(12f, Medium, line = 1.25f), textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** One number of a page: what it is, how much, and what that means. [part] fills a bar below it. */
internal class Number(val name: String, val value: String, val detail: String, val color: Color? = null, val part: Float? = null, val bar: Color? = null, val act: (() -> Unit)? = null)

/** The numbers a page starts with, two beside each other, or four where there is room, on one card with hairlines between them. */
@Composable
internal fun NumberGrid(numbers: List<Number>, modifier: Modifier = Modifier) = BoxWithConstraints(modifier.fillMaxWidth()) {
    val across = if (maxWidth >= 720.dp) numbers.size.coerceIn(1, 4) else if (LocalDensity.current.fontScale > 1.5f) 1 else 2
    val line = LoomisTheme.colors.line
    Column(Modifier.card()) {
        numbers.chunked(across).forEachIndexed { row, some ->
            if (row > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(line))
            Row(Modifier.height(IntrinsicSize.Min)) {
                some.forEachIndexed { at, one ->
                    if (at > 0) Box(Modifier.width(1.dp).fillMaxHeight().background(line))
                    NumberTile(one, Modifier.weight(1f).fillMaxHeight())
                }
            }
        }
    }
}

@Composable
private fun NumberTile(one: Number, modifier: Modifier) {
    val colors = LoomisTheme.colors
    val act = one.act
    Column(
        modifier.then(if (act != null) Modifier.tap(act) else Modifier).semantics(mergeDescendants = true) { }.padding(start = 14.dp, end = 14.dp, top = 13.dp, bottom = 14.dp),
        Arrangement.spacedBy(3.dp),
    ) {
        Text(one.name, color = colors.text2, style = type(13f, line = 1.3f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Counted(one.value, type(22f, Strong, -0.025f, 1.27f, figures = true))
        Text(one.detail, color = one.color ?: colors.quiet, style = type(13f, line = 1.3f), maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (one.part != null) {
            Spacer(Modifier.weight(1f))
            Meter(one.part, one.bar ?: colors.ownBubble, Modifier.padding(top = 5.dp).fillMaxWidth())
        }
    }
}

private val Figure = Regex("""\d+""")

/** [text] with its figures on the way up from nothing, or from what they were: the words between them stay. */
internal fun counting(from: List<Long>, text: String, along: Float): String {
    if (along >= 1f) return text
    var at = 0
    return Figure.replace(text) { found ->
        // What is written with more signs than a number has, or starts with a nought, is a name or a part of one.
        val to = found.value.toLongOrNull() ?: return@replace found.value
        val start = from.getOrElse(at++) { 0L }
        (start + ((to - start) * along).roundToLong()).toString().padStart(if (found.value.startsWith('0')) found.value.length else 0, '0')
    }
}

internal fun figuresOf(text: String): List<Long> = Figure.findAll(text).mapNotNull { it.value.toLongOrNull() }.toList()

/** A number that counts to what it is, when it comes and when it changes. It is read out whole. */
@Composable
internal fun Counted(text: String, style: TextStyle, modifier: Modifier = Modifier, color: Color = Color.Unspecified) {
    val come = entrance(700, Glide)
    val still = LocalReducedMotion.current
    val first = remember { text }
    val last = remember { mutableListOf<Long>() }
    val from = remember(text) { last.toList().also { last.clear(); last += figuresOf(text) } }
    val along = remember(text) { Animatable(if (text == first || still) 1f else 0f) }
    LaunchedEffect(along) { along.animateTo(1f, tween(450, easing = Glide)) }
    // The clock of the page goes on after the number has come, and is not followed any further.
    val shown by remember(text, come) { derivedStateOf { counting(from, text, if (from.isEmpty()) come() else along.value) } }
    Text(shown, modifier.semantics { contentDescription = text }, color, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
}
