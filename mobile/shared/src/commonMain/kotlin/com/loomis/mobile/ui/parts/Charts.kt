package com.loomis.mobile.ui.parts

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.Haptics
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlin.math.floor

// Every chart of the app is made of what stands here. A chart comes in by drawing itself, bends from
// its old numbers to new ones, and is read by drawing a finger along it.

/** The week, or the day, a chart is read at. */
@Stable
internal class Week(chosen: MutableIntState, private val haptics: Haptics) {
    var at by chosen
        private set

    fun pick(week: Int) {
        if (week == at) return
        haptics.tick()
        at = week
    }

    fun name(weeks: List<Int>, today: Int): String = if (at == weeks.lastIndex) "This week" else "Week of ${shortDay(weeks[at], today)}"
}

/** Where the week that was [chosen] stands now. The chart may have other weeks than when it was last in view: without that one it opens at its [start]. */
internal fun placeOf(chosen: Int?, weeks: List<Int>, start: Int): Int = weeks.indexOf(chosen).let { if (it < 0) start else it }

@Composable
internal fun rememberWeek(weeks: List<Int>, start: Int = weeks.lastIndex): Week {
    val haptics = LocalHaptics.current
    val kept = Saver<MutableIntState, Int>({ weeks.getOrNull(it.intValue) }, { mutableIntStateOf(placeOf(it, weeks, start)) })
    val chosen = rememberSaveable(weeks, saver = kept) { mutableIntStateOf(start) }
    return remember(chosen, haptics) { Week(chosen, haptics) }
}

internal class NumberTab<T>(val value: T, val name: String, val number: String, val enabled: Boolean = true)

/** A few numbers of which one is shown in full below. */
@Composable
internal fun <T> NumberTabs(tabs: List<NumberTab<T>>, chosen: T, onChoose: (T) -> Unit) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    Row(Modifier.fillMaxWidth().selectableGroup(), Arrangement.spacedBy(8.dp)) {
        tabs.forEach { tab ->
            val on = tab.value == chosen
            val fill by animateColorAsState(if (on) colors.info.fill else colors.card, tween(180))
            Column(
                Modifier.weight(1f).press(
                    {
                        haptics.tick()
                        onChoose(tab.value)
                    },
                    Corners.Control,
                    enabled = tab.enabled,
                    role = Role.Tab,
                ).semantics { selected = on }.background(fill, Corners.Control).border(1.5.dp, if (on) colors.info.mark else colors.line, Corners.Control).padding(horizontal = 12.dp, vertical = 11.dp),
            ) {
                OneLine(tab.name, style = type(13f), color = colors.quiet)
                OneLine(tab.number, style = type(20f, Strong, -0.025f, figures = true))
            }
        }
    }
}

/** How steep the line is at each point, so that it never swings past the values it joins. */
internal fun slopes(points: List<Offset>): List<Float> {
    val between = points.zipWithNext { a, b -> (b.y - a.y) / (b.x - a.x) }
    return points.indices.map { i ->
        val before = between.getOrNull(i - 1) ?: return@map between.firstOrNull() ?: 0f
        val after = between.getOrNull(i) ?: return@map before
        if (before * after <= 0f) 0f else 2f / (1f / before + 1f / after)
    }
}

/** Which weeks have their name below: every second one is what fits, or each of a few. */
internal fun named(i: Int, weeks: Int): Boolean = weeks <= 4 || i % 2 == 1

/** [values] spread over [size] places, so that a chart of four weeks can bend into one of eight. */
internal fun resampled(values: List<Float?>, size: Int): List<Float?> {
    if (values.size == size || values.isEmpty()) return values
    return List(size) { i ->
        val at = if (size == 1) values.lastIndex.toFloat() else i * values.lastIndex / (size - 1f)
        val low = floor(at).toInt()
        val (a, b) = values[low] to values[(low + 1).coerceAtMost(values.lastIndex)]
        if (a == null || b == null) a ?: b else a + (b - a) * (at - low)
    }
}

/** Values on their way from what they were to what they are. */
@Stable
internal class Morph(first: List<Float?>) {
    private var from by mutableStateOf(first)
    var to by mutableStateOf(first)
        private set
    private val along = Animatable(1f)

    /** Where the value [i] is now. A new one starts on the ground. */
    fun at(i: Int): Float? {
        val end = to.getOrNull(i) ?: return null
        val start = from.getOrNull(i) ?: 0f
        return start + (end - start) * along.value
    }

    suspend fun go(next: List<Float?>, by: AnimationSpec<Float>) {
        val now = resampled(to.indices.map(::at), next.size)
        along.snapTo(0f)
        from = now
        to = next
        along.animateTo(1f, by)
    }
}

/** [values] as parts of the height of a chart, which bend into the next ones when those come. */
@Composable
private fun morphing(values: List<Float?>): Morph {
    val still = LocalReducedMotion.current
    val morph = remember { Morph(values) }
    LaunchedEffect(values) { if (values != morph.to) morph.go(values, if (still) snap() else tween(420, easing = Glide)) }
    return morph
}

private val Drawn = CubicBezierEasing(0.4f, 0.1f, 0.2f, 1f)

/** One line of a chart. [shown] is each value as people read it. A [plan] is dashed and has no area. */
internal class Line(val name: String, val color: Color, val values: List<Long?>, val shown: List<String>, val plan: Boolean = false)

private val TALL = 150.dp

/**
 * What lies over every chart: a press or a finger drawn along picks a place, with a tick for each, and
 * the [marks] stand below it. TalkBack reads what [said] tells of a place.
 */
@Composable
private fun Readable(marks: List<String>, week: Week, said: (Int) -> String, modifier: Modifier, plot: @Composable BoxScope.() -> Unit) {
    val colors = LoomisTheme.colors
    val count by rememberUpdatedState(marks.size)
    Box(
        modifier.fillMaxWidth().height(TALL + 26.dp).pointerInput(week) {
            detectHorizontalDragGestures { change, _ -> if (count > 0) week.pick((change.position.x / size.width * count).toInt().coerceIn(0, count - 1)) }
        },
    ) {
        Box(Modifier.fillMaxWidth().height(TALL), content = plot)
        Row(Modifier.fillMaxSize().selectableGroup()) {
            marks.forEachIndexed { i, mark ->
                Box(
                    Modifier.weight(1f).fillMaxHeight().selectable(i == week.at, remember { MutableInteractionSource() }, null, role = Role.Tab) { week.pick(i) }.semantics { contentDescription = said(i) },
                    Alignment.BottomCenter,
                ) {
                    // The names of many weeks stand below every second one.
                    if (mark.isNotEmpty()) {
                        Text(
                            mark,
                            Modifier.clearAndSetSemantics { }.wrapContentWidth(unbounded = true),
                            if (i == week.at) colors.text else colors.quiet,
                            style = type(11.5f, if (i == week.at) Medium else FontWeight.Normal, figures = true),
                            maxLines = 1,
                            softWrap = false,
                        )
                    }
                }
            }
        }
    }
}

/** Lines over the same places, with a cursor where they are read. The first one has its area shaded. */
@Composable
internal fun LineChart(lines: List<Line>, names: List<String>, marks: List<String>, week: Week, modifier: Modifier = Modifier) {
    val colors = LoomisTheme.colors
    val most = lines.flatMap { it.values }.maxOfOrNull { it ?: 0L }?.coerceAtLeast(1L) ?: 1L
    val morphs = lines.map { line ->
        morphing(line.values.map { value -> value?.let { it.coerceAtLeast(0L) / (most * 1.12f) } })
    }
    val at by animateFloatAsState(week.at.toFloat(), moving.fastSpatialSpec())
    val inks = lines.map { animateColorAsState(it.color, tween(300)) }
    val along = entrance(900, Drawn)
    Readable(marks, week, { i -> "${names.getOrElse(i) { "" }}: " + lines.joinToString { "${it.name} ${it.shown.getOrElse(i) { "none" }}" } }, modifier) {
        Box(Modifier.fillMaxSize().grid().drawWithCache {
            val ways = morphs.mapIndexed { i, morph -> way(morph, size, !lines[i].plan) }
            val areas = ways.map { area(it, size.height) }
            val dash = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 5.dp.toPx())))
            val solid = Stroke(2.5.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round)
            val shades = inks.map { Brush.verticalGradient(0f to it.value.copy(alpha = 0.24f), 1f to it.value.copy(alpha = 0f)) }
            onDrawBehind {
                val came = along()
                val over = 9.dp.toPx()
                clipRect(-over, -over, (size.width + 2 * over) * came - over, size.height + over) {
                    lines.forEachIndexed { i, line ->
                        val way = ways[i] ?: return@forEachIndexed
                        if (!line.plan) areas[i]?.let { drawPath(it, shades[i], came) }
                        drawPath(way.path, inks[i].value, style = if (line.plan) dash else solid)
                    }
                }
                val count = morphs.maxOfOrNull { it.to.size } ?: return@onDrawBehind
                val x = (at + 0.5f) / count * size.width
                drawLine(colors.quiet, Offset(x, 0f), Offset(x, size.height), 1.dp.toPx(), alpha = 0.45f * came)
                morphs.forEachIndexed { i, morph ->
                    if (lines.getOrNull(i)?.plan != false) return@forEachIndexed
                    val low = floor(at).toInt().coerceIn(0, count - 1)
                    val (a, b) = morph.at(low) to morph.at((low + 1).coerceAtMost(count - 1))
                    val part = if (a == null || b == null) a ?: return@forEachIndexed else a + (b - a) * (at - low)
                    val dot = Offset(x, size.height * (1f - part))
                    drawCircle(colors.card, 7.5.dp.toPx() * came, dot)
                    drawCircle(inks[i].value, 5.5.dp.toPx() * came, dot)
                }
            }
        })
    }
}

/** A line on the plot, and where it starts and ends. */
private class Way(val path: Path, val from: Float, val to: Float)

private fun way(morph: Morph, size: Size, edges: Boolean): Way? {
    val count = morph.to.size
    val points = (0 until count).mapNotNull { i -> morph.at(i)?.let { Offset((i + 0.5f) / count * size.width, size.height * (1f - it)) } }
    if (points.isEmpty()) return null
    // It runs on to the [edges], except where there is nothing to say yet.
    val from = if (edges && morph.to.first() != null) 0f else points.first().x
    val to = if (edges && morph.to.last() != null) size.width else points.last().x
    val steep = slopes(points)
    val path = Path().apply {
        moveTo(from, points.first().y)
        lineTo(points.first().x, points.first().y)
        points.zipWithNext().forEachIndexed { i, (a, b) ->
            val third = (b.x - a.x) / 3
            cubicTo(a.x + third, a.y + steep[i] * third, b.x - third, b.y - steep[i + 1] * third, b.x, b.y)
        }
        lineTo(to, points.last().y)
    }
    return Way(path, from, to)
}

private fun area(way: Way?, ground: Float): Path? = way?.let {
    Path().apply {
        addPath(it.path)
        lineTo(it.to, ground)
        lineTo(it.from, ground)
        close()
    }
}

/** Three hairlines behind a plot, and its ground. */
@Composable
private fun Modifier.grid(): Modifier {
    val line = LoomisTheme.colors.line
    return drawBehind { repeat(4) { i -> (size.height * i / 3).let { y -> drawLine(line, Offset(0f, y), Offset(size.width, y), 1.dp.toPx()) } } }
}

/** One part of every column: its name and colour, and how much of it is in each. */
internal class Layer(val name: String, val color: Color, val values: List<Long>, val shown: List<String>)

/** Columns that stand side by side, the first layer at their foot. The one that is read is full, the others step back. A [goal] is a dashed line. */
@Composable
internal fun ColumnChart(layers: List<Layer>, names: List<String>, marks: List<String>, week: Week, modifier: Modifier = Modifier, goal: Long? = null) {
    val colors = LoomisTheme.colors
    val most = (names.indices.map { i -> layers.sumOf { it.values.getOrElse(i) { 0L } } } + (goal ?: 0L)).maxOrNull()?.coerceAtLeast(1L) ?: 1L
    val morphs = layers.map { layer -> morphing(layer.values.map { it / (most * 1.08f) }) }
    val at by animateFloatAsState(week.at.toFloat(), moving.fastEffectsSpec())
    val along = entrance(1000) { it }
    Readable(marks, week, { i -> "${names.getOrElse(i) { "" }}: " + layers.joinToString { "${it.name} ${it.shown.getOrElse(i) { "0" }}" } }, modifier) {
        Box(Modifier.fillMaxSize().grid().drawWithCache {
            val path = Path()
            val dash = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 5.dp.toPx()))
            onDrawBehind {
                val count = marks.size.coerceAtLeast(1)
                val each = size.width / count
                val wide = (each * 0.58f).coerceAtMost(24.dp.toPx())
                val gap = 2.dp.toPx()
                repeat(count) { i ->
                    val come = Glide.transform(((along() * 1000f - i * 45f) / 520f).coerceIn(0f, 1f))
                    val near = (1f - abs(at - i)).coerceIn(0f, 1f)
                    val x = each * (i + 0.5f) - wide / 2
                    var foot = size.height
                    val last = morphs.indexOfLast { (it.at(i) ?: 0f) > 0f }
                    morphs.forEachIndexed { layer, morph ->
                        val high = (morph.at(i) ?: 0f) * size.height * come
                        if (high <= 0f) return@forEachIndexed
                        val top = foot - (high - if (layer == last) 0f else gap).coerceAtLeast(1f)
                        val round = CornerRadius((if (layer == last) 5.dp else 1.5.dp).toPx())
                        path.rewind()
                        path.addRoundRect(RoundRect(Rect(x, top, x + wide, foot), round, round, CornerRadius.Zero, CornerRadius.Zero))
                        drawPath(path, layers[layer].color, 0.42f + 0.58f * near)
                        foot -= high
                    }
                }
                if (goal != null) {
                    val y = size.height * (1f - goal / (most * 1.08f))
                    drawLine(colors.quiet, Offset(0f, y), Offset(size.width * along(), y), 1.5.dp.toPx(), pathEffect = dash)
                }
            }
        })
    }
}

/** A part of a whole. */
internal class Wedge(val name: String, val color: Color, val value: Long, val shown: String)

/** A ring of parts that sweeps open, with [middle] in it. What the parts are stands beside it, so that is what is read out. */
@Composable
internal fun Donut(slices: List<Wedge>, modifier: Modifier = Modifier, size: Dp = 128.dp, middle: @Composable () -> Unit) {
    val track = LoomisTheme.colors.track
    val all = slices.sumOf { it.value }.coerceAtLeast(1L)
    val morph = morphing(slices.map { it.value.toFloat() / all })
    val along = entrance(900, Drawn)
    Box(
        modifier.size(size).drawBehind {
            val thick = 15.dp.toPx()
            val box = Size(this.size.width - thick, this.size.height - thick)
            val from = Offset(thick / 2, thick / 2)
            val stroke = Stroke(thick)
            drawArc(track, 0f, 360f, false, from, box, style = stroke)
            val some = slices.count { it.value > 0 }
            val gap = if (some > 1) 2.5f else 0f
            var at = -90f
            slices.forEachIndexed { i, slice ->
                val sweep = (morph.at(i) ?: 0f) * 360f * along()
                if (sweep > gap) drawArc(slice.color, at + gap / 2, sweep - gap, false, from, box, style = stroke)
                at += sweep
            }
        },
        Alignment.Center,
    ) { middle() }
}

/** What the colours of a chart stand for, each with its value where the chart is read. */
@Composable
internal fun Legend(entries: List<Triple<String, Color, String>>, modifier: Modifier = Modifier) = FlowRow(modifier, Arrangement.spacedBy(16.dp), Arrangement.spacedBy(5.dp)) {
    entries.forEach { (name, color, value) ->
        Row(Modifier.semantics(mergeDescendants = true) { }, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Dot(color, size = 9.dp)
            Quiet(name, size = 13f)
            Text(value, style = type(13f, Strong, figures = true), maxLines = 1)
        }
    }
}

/** The rows of a ring: each part with its value, in its colour. */
@Composable
internal fun SliceRows(slices: List<Wedge>, modifier: Modifier = Modifier) = Column(modifier) {
    slices.forEach { slice ->
        Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.heightIn(min = 32.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
            Dot(slice.color, size = 9.dp)
            Text(slice.name, Modifier.weight(1f), style = type(14f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(slice.shown, style = type(14f, Strong, figures = true), maxLines = 1)
        }
    }
}

/** A chart on its card: what it shows, where it is read, the chart, its legend, and the same as a table for who wants the numbers. */
@Composable
internal fun ChartCard(
    title: String,
    detail: String?,
    names: List<String>,
    rows: List<Triple<String, Color, List<String>>>,
    week: Week,
    modifier: Modifier = Modifier,
    chart: @Composable () -> Unit,
) {
    var table by rememberSaveable { mutableStateOf(false) }
    Column(modifier.fillMaxWidth().card().padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, style = type(15f, Strong, -0.01f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (detail != null) Quiet(detail, size = 13f)
            }
            TextAction(if (table) "Hide table" else "Table", { table = !table })
        }
        Entering { Box(Modifier.padding(top = 10.dp)) { chart() } }
        Legend(rows.map { (name, color, shown) -> Triple(name, color, shown.getOrElse(week.at) { "–" }) }, Modifier.padding(top = 12.dp))
        AnimatedVisibility(table) { ChartTable(names, rows) }
    }
}

@Composable
private fun ChartTable(names: List<String>, rows: List<Triple<String, Color, List<String>>>) = Column(Modifier.padding(top = 10.dp)) {
    val colors = LoomisTheme.colors
    Row(Modifier.fillMaxWidth().padding(vertical = 7.dp)) {
        Box(Modifier.weight(1.3f))
        rows.forEach { Text(it.first, Modifier.weight(1f), colors.quiet, textAlign = TextAlign.End, style = type(12.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis) }
    }
    names.forEachIndexed { i, name ->
        Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.underline().padding(vertical = 8.dp)) {
            Text(name, Modifier.weight(1.3f), colors.text2, style = type(13f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            rows.forEach { Text(it.third.getOrElse(i) { "–" }, Modifier.weight(1f), textAlign = TextAlign.End, style = type(13f, Medium, figures = true), maxLines = 1) }
        }
    }
}

/** The short names below a chart of [weeks], and the long ones that are read out. */
internal fun marksOf(weeks: List<Int>, today: Int): List<String> = weeks.mapIndexed { i, monday -> if (named(i, weeks.size)) shortDay(monday, today) else "" }

internal fun namesOf(weeks: List<Int>, today: Int): List<String> = weeks.mapIndexed { i, monday -> if (i == weeks.lastIndex) "This week" else "Week of ${shortDay(monday, today)}" }
