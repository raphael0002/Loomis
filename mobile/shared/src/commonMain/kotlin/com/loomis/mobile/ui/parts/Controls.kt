package com.loomis.mobile.ui.parts

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** The name of a page. */
@Composable
fun Title(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier.semantics { heading() }.snug(28f, 1.2f), style = type(28f, Strong, -0.025f, 1.2f))

/** What Geist asks for a line, in font sizes. */
private const val LINE = 1.3f

/** Lets large words of [size] stand in [line] times their size: Android keeps the first and last line at what the font asks for. */
internal fun Modifier.snug(size: Float, line: Float): Modifier = layout { words, room ->
    val placed = words.measure(room)
    val spare = ((LINE - line) * size.sp.toPx()).roundToInt()
    layout(placed.width, placed.height - spare) { placed.place(0, -spare / 2) }
}

/** The name of a part of a page, and how much is in it. */
@Composable
fun Heading(text: String, modifier: Modifier = Modifier, count: Int? = null, color: Color = LoomisTheme.colors.text) {
    val quiet = LoomisTheme.colors.quiet
    val mono = mono
    Text(
        buildAnnotatedString {
            append(text)
            if (count != null) withStyle(SpanStyle(quiet, 12.sp, FontWeight.Normal, fontFamily = mono)) { append("  $count") }
        },
        modifier.semantics { heading() },
        color = color,
        style = type(16f, Strong, -0.012f, 1.3f),
    )
}

/** The one large number of a page. */
@Composable
fun Figure(text: String, modifier: Modifier = Modifier) = Text(text, modifier, style = type(22f, Strong, -0.025f, 1.27f, figures = true), maxLines = 1)

@Composable
fun Quiet(text: String, modifier: Modifier = Modifier, size: Float = 14f, color: Color = LoomisTheme.colors.quiet) =
    Text(text, modifier, color, style = type(size, figures = true))

/** One choice of a few. */
@Composable
fun <T> Segments(options: List<Pair<T, String>>, chosen: T, onChoose: (T) -> Unit, modifier: Modifier = Modifier) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    val at = animateFloatAsState(options.indexOfFirst { it.first == chosen }.coerceAtLeast(0).toFloat(), moving.fastSpatialSpec())
    // Its corners run along those of the choice inside it.
    val inner = round(10)
    Box(modifier.fillMaxWidth().background(colors.track, round(13)).padding(3.dp)) {
        Box(Modifier.matchParentSize()) {
            Box(
                Modifier.fillMaxHeight().fillMaxWidth(1f / options.size).graphicsLayer { translationX = at.value * size.width }
                    .dropShadow(inner, Shadow(radius = 3.dp, color = SEGMENT_SHADOW, offset = DpOffset(0.dp, 1.dp)))
                    .background(colors.chosen, inner),
            )
        }
        Row(Modifier.selectableGroup()) {
            options.forEach { (value, text) ->
                val on = value == chosen
                val ink by animateColorAsState(if (on) colors.text else colors.quiet, tween(150))
                Box(
                    Modifier.weight(1f).press(
                        {
                            if (!on) haptics.tick()
                            onChoose(value)
                        },
                        inner,
                        role = Role.Tab,
                    ).semantics { selected = on }.heightIn(min = 38.dp).padding(horizontal = 6.dp),
                    Alignment.Center,
                ) { OneLine(text, style = type(13.5f, Medium), color = ink) }
            }
        }
    }
}

private val SEGMENT_SHADOW = Color(0x1F101018)

/** A choice in a row of them, filled once it is picked. [count] says how much is behind it. */
@Composable
fun ChipButton(text: String, on: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, color: Color? = null, icon: ImageVector? = null, count: Int? = null, mark: (@Composable () -> Unit)? = null) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    val edge by animateColorAsState(if (on) colors.main else colors.edge, tween(150))
    val fill by animateColorAsState(if (on) colors.main else colors.card, tween(150))
    val ink by animateColorAsState(if (on) colors.onMain else colors.text2, tween(150))
    Row(
        modifier.press(
            {
                haptics.tick()
                onClick()
            },
            Corners.Small,
        ).semantics { selected = on }.padding(vertical = 4.dp)
            .background(fill, Corners.Small).border(1.dp, edge, Corners.Small).heightIn(min = 36.dp).padding(horizontal = 13.dp),
        Arrangement.spacedBy(7.dp),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(16.dp), tint = ink)
        if (color != null) Square(color, size = 9.dp)
        mark?.invoke()
        Text(text, color = ink, style = type(13.5f, Medium), maxLines = 1)
        if (count != null) Text("$count", color = if (on) ink else colors.quiet, fontFamily = mono, style = type(12f, Medium), maxLines = 1)
    }
}

/** On or off. The row it stands in is what is pressed. */
@Composable
fun Knob(on: Boolean) {
    val fill by animateColorAsState(if (on) LoomisTheme.colors.ownBubble else LoomisTheme.colors.faint, tween(180))
    val at by animateDpAsState(if (on) 20.dp else 0.dp, moving.fastSpatialSpec())
    Box(Modifier.size(50.dp, 30.dp).background(fill, CircleShape).padding(3.dp)) {
        Box(Modifier.graphicsLayer { translationX = at.toPx() }.size(24.dp).background(Color.White, CircleShape))
    }
}

/** The one main button of a page or sheet. */
@Composable
fun MainButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true, icon: ImageVector? = null) {
    val colors = LoomisTheme.colors
    Row(
        modifier.fillMaxWidth().press(onClick, round(16), enabled).alpha(if (enabled) 1f else 0.4f)
            .background(colors.main, round(16)).heightIn(min = 50.dp).padding(horizontal = 18.dp, vertical = 8.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(20.dp), tint = colors.onMain)
        Text(text, color = colors.onMain, style = type(15.5f, Strong, -0.01f), textAlign = TextAlign.Center)
    }
}

/** What a card offers. */
@Composable
fun SmallButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, main: Boolean = true) {
    val colors = LoomisTheme.colors
    Box(
        modifier.press(onClick, round(11)).padding(vertical = 4.dp).background(if (main) colors.main else colors.card, round(11))
            .border(1.dp, if (main) colors.main else colors.edge, round(11)).heightIn(min = 36.dp).padding(horizontal = 14.dp, vertical = 5.dp),
        Alignment.Center,
    ) { Text(text, color = if (main) colors.onMain else colors.text, style = type(13.5f, Strong), textAlign = TextAlign.Center) }
}

/** A wide button that is not the main one: soft, or just an outline once it was used. */
@Composable
fun WideButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, outline: Boolean = false, icon: ImageVector? = null) {
    val colors = LoomisTheme.colors
    Row(
        modifier.fillMaxWidth().press(onClick, Corners.Control)
            .then(if (outline) Modifier.border(1.dp, colors.edge, Corners.Control) else Modifier.background(colors.neutral.fill, Corners.Control))
            .heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(9.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(20.dp))
        Text(text, style = type(15f, Strong), textAlign = TextAlign.Center)
    }
}

/** A small act in the accent. */
@Composable
fun TextAction(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, color: Color = LoomisTheme.colors.link, size: Float = 13.5f) = Box(
    modifier.press(onClick, Corners.Small).heightIn(min = 48.dp).padding(horizontal = 12.dp),
    Alignment.Center,
) { Text(text, color = color, style = type(size, Medium), maxLines = 1) }

/** A picture for a button: 48 wide, whatever the icon measures. */
@Composable
fun IconAction(icon: ImageVector, label: String, onClick: () -> Unit, modifier: Modifier = Modifier, size: Dp = 24.dp, tint: Color = LoomisTheme.colors.text) = Box(
    modifier.press(onClick, Corners.Control).semantics { contentDescription = label }.size(48.dp),
    Alignment.Center,
) { Icon(icon, null, Modifier.size(size), tint = tint) }

/** The look of every soft round field. */
@Composable
internal fun Modifier.soft(): Modifier = background(LoomisTheme.colors.card, Corners.Control).border(1.dp, LoomisTheme.colors.edge, Corners.Control).heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 12.dp)

/** A name over a field, and what to know about it below. */
@Composable
internal fun Named(
    name: String,
    value: String,
    onChange: (String) -> Unit,
    hint: String,
    modifier: Modifier = Modifier,
    about: String? = null,
    keyboard: KeyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
    style: TextStyle = type(16f),
    onDone: (() -> Unit)? = null,
) = Column(modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp)) {
    Text(name, Modifier.clearAndSetSemantics { }.padding(start = 2.dp), style = type(14.5f, Medium))
    Plain(value, onChange, hint, style, Modifier.fillMaxWidth().soft(), keyboard, onDone, name)
    if (about != null) Quiet(about, Modifier.padding(start = 2.dp), 13.5f)
}

/** A soft round field. It grows with what is written, up to a few lines, unless it takes [one] line. */
@Composable
internal fun SoftField(
    state: TextFieldState,
    hint: String,
    modifier: Modifier = Modifier,
    one: Boolean = false,
    keyboard: KeyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
    onDone: (() -> Unit)? = null,
    /** Kept free at its end. */
    room: Dp = 0.dp,
) {
    val colors = LoomisTheme.colors
    val style = type(16f)
    BasicTextField(
        state,
        modifier.soft().semantics { contentDescription = hint },
        textStyle = style.copy(color = colors.text),
        keyboardOptions = keyboard,
        onKeyboardAction = onDone?.let { act -> KeyboardActionHandler { act() } },
        cursorBrush = SolidColor(colors.accent),
        lineLimits = if (one) TextFieldLineLimits.SingleLine else TextFieldLineLimits.MultiLine(maxHeightInLines = 5),
        decorator = { field ->
            Box(Modifier.padding(end = room)) {
                if (state.text.isEmpty()) Text(hint, color = colors.quiet, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
                field()
            }
        },
    )
}

@Composable
internal fun SendButton(ready: Boolean, label: String, onLater: (() -> Unit)? = null, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    val alpha by animateFloatAsState(if (ready) 1f else 0.4f, tween(150))
    Box(
        Modifier.press(onClick, round(16), ready, holdLabel = "Send later", onHold = onLater).semantics { contentDescription = label }.alpha(alpha).size(48.dp).padding(2.dp).background(colors.ownBubble, round(16)),
        Alignment.Center,
    ) { Icon(Icons.Send, null, Modifier.size(21.dp), tint = Color.White) }
}

/** Bare large words, typed straight onto the page or sheet. */
@Composable
internal fun Plain(
    value: String,
    onChange: (String) -> Unit,
    hint: String,
    style: TextStyle,
    modifier: Modifier = Modifier,
    keyboard: KeyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
    onDone: (() -> Unit)? = null,
    name: String = hint,
) {
    val colors = LoomisTheme.colors
    val state = remember { TextFieldState(value) }
    val change by rememberUpdatedState(onChange)
    val told = remember { arrayOf(value) }
    val scope = rememberCoroutineScope()
    // Words that come from elsewhere, a kept draft or a suggestion, put the cursor after them.
    SideEffect {
        if (value != told[0]) {
            told[0] = value
            state.setTextAndPlaceCursorAtEnd(value)
        }
    }
    LaunchedEffect(state) {
        snapshotFlow { state.text.toString() }.collect {
            if (it != told[0]) {
                told[0] = it
                change(it)
            }
        }
    }
    BasicTextField(
        state,
        modifier.fillMaxWidth().semantics { contentDescription = name },
        textStyle = style.copy(color = colors.text),
        keyboardOptions = keyboard.copy(imeAction = if (onDone != null) ImeAction.Done else ImeAction.Default),
        inputTransformation = if (onDone == null) null else InputTransformation {
            // Enter on a real keyboard says done; pasted lines become one.
            val typed = if (changes.changeCount == 1) asCharSequence().substring(changes.getRange(0).start, changes.getRange(0).end) else ""
            if (typed == "\n") {
                revertAllChanges()
                scope.launch { onDone() }
            }
            asCharSequence().forEachIndexed { at, sign -> if (sign == '\n') replace(at, at + 1, " ") }
        },
        onKeyboardAction = onDone?.let { act -> KeyboardActionHandler { act() } },
        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 5),
        cursorBrush = SolidColor(colors.accent),
        decorator = { field ->
            Box {
                if (state.text.isEmpty()) Text(hint, color = colors.quiet, style = style)
                field()
            }
        },
    )
}

/** A short name that must stay whole: at large font settings it shrinks to its place before it breaks. */
@Composable
fun OneLine(text: String, modifier: Modifier = Modifier, style: TextStyle = LocalTextStyle.current, color: Color = Color.Unspecified) =
    Text(text, modifier, color, TextAutoSize.StepBased(9.sp, style.fontSize, 0.5.sp), maxLines = 1, overflow = TextOverflow.Ellipsis, style = style)
