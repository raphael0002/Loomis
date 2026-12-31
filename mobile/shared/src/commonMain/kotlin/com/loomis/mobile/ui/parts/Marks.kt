package com.loomis.mobile.ui.parts

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.toPath
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.model.Health
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.State
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.theme.BadgeRed
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.Tone
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type


/** The desktop draws a status named for review as its own mark; the category is the same. */
internal val State.review: Boolean
    get() = category == StatusCategory.InProgress && name.contains("review", ignoreCase = true)

@Composable
internal fun State.tone(): Tone = LoomisTheme.colors.status(category, review)

private val Half = PathParser().parsePathString("M12 7a5 5 0 0 1 0 10z").toPath()
private val ThreeQuarters = PathParser().parsePathString("M12 7a5 5 0 1 1-5 5h5z").toPath()

/** The status of a task: a dashed ring, half full, three quarters, full. */
@Composable
fun StatusMark(state: State, modifier: Modifier = Modifier, size: Dp = 19.dp, color: Color = state.tone().mark) {
    Canvas(modifier.size(size)) {
        val dash = if (state.category == StatusCategory.Todo || state.category == StatusCategory.Backlog) {
            PathEffect.dashPathEffect(floatArrayOf(3f, if (state.category == StatusCategory.Backlog) 6.4f else 3.2f))
        } else {
            null
        }
        scale(this.size.minDimension / 24f, Offset.Zero) {
            val middle = Offset(12f, 12f)
            drawCircle(color, 9f, middle, style = Stroke(2.2f, pathEffect = dash))
            when (state.category) {
                StatusCategory.InProgress -> drawPath(if (state.review) ThreeQuarters else Half, color)
                StatusCategory.Done -> drawCircle(color, 6f, middle)
                StatusCategory.Canceled -> {
                    drawLine(color, Offset(9f, 9f), Offset(15f, 15f), 2.2f, StrokeCap.Round)
                    drawLine(color, Offset(15f, 9f), Offset(9f, 15f), 2.2f, StrokeCap.Round)
                }
                StatusCategory.Backlog, StatusCategory.Todo -> Unit
            }
        }
    }
}

/** The empty ring that takes a tick. */
@Composable
fun Tick(on: Boolean, modifier: Modifier = Modifier, shape: Shape = CircleShape, color: Color = DoneGreen) {
    val fill by animateColorAsState(if (on) color else color.copy(alpha = 0f), moving.fastEffectsSpec())
    Box(
        modifier.size(25.dp).pops(on).background(fill, shape).border(2.dp, if (on) color else LoomisTheme.colors.faint, shape),
        Alignment.Center,
    ) { if (on) Icon(Icons.Tick, null, Modifier.size(14.dp), tint = Color.White) }
}

/** A card's priority with its name, on a tint of its colour. Urgent alone is filled: the eye finds it first. */
@Composable
fun PriorityTag(priority: Priority, modifier: Modifier = Modifier) {
    val colors = LoomisTheme.colors
    val urgent = priority == Priority.Urgent
    val color = if (urgent) BadgeRed else colors.priority(priority)
    Row(
        modifier.background(if (urgent) color else color.copy(alpha = 0.12f), CircleShape).padding(start = 6.dp, end = 8.dp, top = 2.dp, bottom = 2.dp)
            .clearAndSetSemantics { contentDescription = "${priority.label} priority" },
        Arrangement.spacedBy(4.dp),
        Alignment.CenterVertically,
    ) {
        PriorityBars(priority, Modifier.size(14.dp), color)
        Text(priority.label, color = if (urgent) Color.White else colors.text2, style = type(12f, Medium), maxLines = 1)
    }
}

/** Bars that fill with importance; urgent is a filled square with a mark, never colour alone. */
@Composable
fun PriorityBars(priority: Priority, modifier: Modifier = Modifier, color: Color = LoomisTheme.colors.priority(priority)) {
    val empty = LoomisTheme.colors.faint
    Canvas(modifier.size(18.dp)) {
        val unit = size.minDimension / 18f
        if (priority == Priority.Urgent) {
            drawRoundRect(color, Offset(1.5f * unit, 1.5f * unit), Size(15f * unit, 15f * unit), CornerRadius(4f * unit))
            drawLine(Color.White, Offset(9f * unit, 5f * unit), Offset(9f * unit, 9.6f * unit), 2f * unit, StrokeCap.Round)
            drawCircle(Color.White, 1.2f * unit, Offset(9f * unit, 12.8f * unit))
            return@Canvas
        }
        val filled = when (priority) {
            Priority.High -> 3
            Priority.Medium -> 2
            Priority.Low -> 1
            else -> 0
        }
        repeat(3) { i ->
            val height = (5f + 4f * i) * unit
            drawRoundRect(
                color = if (i < filled) color else empty,
                topLeft = Offset((2f + 5f * i) * unit, 16f * unit - height),
                size = Size(3.6f * unit, height),
                cornerRadius = CornerRadius(1.4f * unit),
            )
        }
    }
}

/** Letters in a shape, sized to it and not to the text setting: the name is said beside it. */
@Composable
fun Letters(text: String, fill: Color, color: Color, modifier: Modifier = Modifier, size: Dp = 36.dp, shape: Shape = CircleShape, scale: Float = 0.33f) {
    Box(modifier.size(size).background(fill, shape).clearAndSetSemantics { }, Alignment.Center) {
        val letters = with(LocalDensity.current) { (size * scale).toSp() }
        Text(text, color = color, fontSize = letters, lineHeight = letters, fontWeight = Strong, maxLines = 1, softWrap = false)
    }
}

private val Bitten = PathParser().parsePathString("M10.8 0.1A12 12 0 1 0 23.9 13.2A9.3 9.3 0 0 1 10.8 0.1z").toPath()
private val Handset = PathParser().parsePathString(
    "M12 0a12 12 0 1 0 0 24a12 12 0 1 0 0-24zM19 15.4v2.1a1.4 1.4 0 0 1-1.5 1.4a13.9 13.9 0 0 1-6-2.2a13.7 13.7 0 0 1-4.2-4.2" +
        "a13.9 13.9 0 0 1-2.2-6.1A1.4 1.4 0 0 1 6.5 5h2.1a1.4 1.4 0 0 1 1.4 1.2a9 9 0 0 0 .5 2a1.4 1.4 0 0 1-.3 1.4l-.9 1a11.2 11.2 0 0 0 4.2 4.2" +
        "l.9-.9a1.4 1.4 0 0 1 1.5-.3a9 9 0 0 0 2 .5A1.4 1.4 0 0 1 19 15.4z",
).toPath().apply { fillType = PathFillType.EvenOdd }
private val Barred = PathParser().parsePathString("M12 0a12 12 0 1 0 0 24a12 12 0 1 0 0-24zM7 9.5h10a2.5 2.5 0 0 1 0 5H7a2.5 2.5 0 0 1 0-5z").toPath()
    .apply { fillType = PathFillType.EvenOdd }

/** The sign of a status, [wide] from [at]: a disc, a moon, a telephone, a bar, a ring. None needs its colour. */
private fun DrawScope.sign(presence: Presence, color: Color, at: Offset, wide: Float) = translate(at.x, at.y) {
    scale(wide / 24f, Offset.Zero) {
        when (presence) {
            Presence.Online -> drawCircle(color, 12f, Offset(12f, 12f))
            Presence.Away -> drawPath(Bitten, color)
            Presence.InCall -> drawPath(Handset, color)
            Presence.DoNotDisturb -> drawPath(Barred, color)
            Presence.Offline -> drawCircle(color, 9.5f, Offset(12f, 12f), style = Stroke(5f))
        }
    }
}

/** The sign alone, beside its name. */
@Composable
fun PresenceMark(presence: Presence, modifier: Modifier = Modifier, size: Dp = 18.dp) {
    val color = LoomisTheme.colors.presence(presence)
    Canvas(modifier.size(size)) { sign(presence, color, Offset.Zero, this.size.minDimension) }
}

/** Cuts the corner out of a picture and puts the sign there, so that it stands on any ground. */
@Composable
private fun Modifier.signed(presence: Presence, size: Dp): Modifier {
    if (size < SIGNED_FROM) return this
    val color = LoomisTheme.colors.presence(presence)
    return graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        val wide = (size * 0.3f).coerceIn(9.dp, 14.dp).toPx()
        val at = Offset(this.size.width - wide, this.size.height - wide)
        drawCircle(Color.Black, wide / 2 + 2.dp.toPx(), at + Offset(wide / 2, wide / 2), blendMode = BlendMode.Clear)
        sign(presence, color, at, wide)
    }
}

/** A smaller picture has no room for a sign beside its letters. */
private val SIGNED_FROM = 24.dp

/** A person's letters in their colours, with the sign of their status. */
@Composable
fun Avatar(person: Person?, modifier: Modifier = Modifier, size: Dp = 28.dp, signed: Boolean = true) {
    if (person == null) {
        val quiet = LoomisTheme.colors.quiet
        Box(modifier.size(size).border(1.5.dp, LoomisTheme.colors.faint, CircleShape), Alignment.Center) {
            Icon(Icons.Person, null, Modifier.size(size * 0.55f), tint = quiet)
        }
        return
    }
    LocalPictures.current?.picture(person.picture)?.let {
        val round = Modifier.size(size).clip(CircleShape).clearAndSetSemantics { }
        return Image(it, null, if (signed) modifier.signed(person.presence, size).then(round) else modifier.then(round), contentScale = ContentScale.Crop)
    }
    val (fill, text) = LoomisTheme.colors.avatar(person.slot)
    Letters(initials(person.name), fill, text, if (signed) modifier.signed(person.presence, size) else modifier, size, scale = if (size < 40.dp) 0.35f else 0.32f)
}

/** The small square in a project's colour. */
@Composable
fun Square(color: Color, modifier: Modifier = Modifier, size: Dp = 8.dp) = Box(modifier.size(size).background(color, round(if (size < 12.dp) 3 else 4)))

@Composable
fun Dot(color: Color, modifier: Modifier = Modifier, size: Dp = 12.dp) = Box(modifier.size(size).background(color, CircleShape))

/** A quiet track and the part of it that is full. */
@Composable
fun Meter(part: Float, color: Color, modifier: Modifier = Modifier) {
    Box(modifier.height(8.dp).clip(round(4)).background(LoomisTheme.colors.track)) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(part.coerceIn(0f, 1f)).fills().background(color, round(4)))
    }
}

/** How much is done, as a ring that fills; a tick once it is all [done]. */
@Composable
fun Ring(part: Float, done: Boolean, modifier: Modifier = Modifier, size: Dp = 42.dp) {
    val colors = LoomisTheme.colors
    val come = entrance(700, Glide)
    val full by animateFloatAsState(if (done) 1f else part.coerceIn(0f, 1f), if (LocalReducedMotion.current) snap() else tween(350, easing = Glide))
    val ink by animateColorAsState(if (done) DoneGreen else colors.accent, moving.defaultEffectsSpec())
    Box(modifier.size(size), Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val band = Stroke(4.5.dp.toPx(), cap = StrokeCap.Round)
            val inset = band.width / 2
            val arc = Size(this.size.width - band.width, this.size.height - band.width)
            drawArc(colors.edge, 0f, 360f, false, Offset(inset, inset), arc, style = band)
            if (full > 0f) drawArc(ink, -90f, 360f * full * come(), false, Offset(inset, inset), arc, style = band)
        }
        if (done) Icon(Icons.Tick, null, Modifier.size(size * 0.4f), tint = colors.ok.text)
    }
}

internal val Health.label: String
    get() = when (this) {
        Health.OnTrack -> "On track"
        Health.AtRisk -> "At risk"
        Health.OffTrack -> "Off track"
    }
