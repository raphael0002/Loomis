package com.loomis.mobile.ui.parts

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** The name of a page. */
@Composable
fun Title(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier.semantics { heading() }.snug(34f, 1.1f), style = type(34f, Strong, -0.035f, 1.1f))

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
    Text(
        buildAnnotatedString {
            append(text)
            if (count != null) withStyle(SpanStyle(quiet, fontWeight = FontWeight.Normal)) { append(" $count") }
        },
        modifier.semantics { heading() },
        color = color,
        style = type(18f, Strong, -0.02f),
    )
}

/** The one large number of a page. */
@Composable
fun Figure(text: String, modifier: Modifier = Modifier) = Text(text, modifier, style = type(26f, Strong, -0.03f, figures = true), maxLines = 1)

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
    Box(modifier.fillMaxWidth().background(colors.track, round(16)).padding(4.dp)) {
        Box(Modifier.matchParentSize()) {
            Box(
                Modifier.fillMaxHeight().fillMaxWidth(1f / options.size).graphicsLayer { translationX = at.value * size.width }
                    .dropShadow(Corners.Small, Shadow(radius = 3.dp, color = SEGMENT_SHADOW, offset = DpOffset(0.dp, 1.dp)))
                    .background(colors.chosen, Corners.Small),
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
                        Corners.Small,
                        role = Role.Tab,
                    ).semantics { selected = on }.heightIn(min = 40.dp).padding(horizontal = 6.dp),
                    Alignment.Center,
                ) { OneLine(text, style = type(14f, Medium), color = ink) }
            }
        }
    }
}

private val SEGMENT_SHADOW = Color(0x1F101018)

/** A round choice in a row of them. [strong] marks where one is, the accent what one picked. */
@Composable
fun ChipButton(text: String, on: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, color: Color? = null, strong: Boolean = false, icon: ImageVector? = null) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    val edge by animateColorAsState(if (!on) colors.edge else if (strong) colors.text else colors.accent, tween(150))
    val fill by animateColorAsState(if (!on) Clear else if (strong) colors.soft else colors.info.fill, tween(150))
    Row(
        modifier.press(
            {
                haptics.tick()
                onClick()
            },
            CircleShape,
        ).semantics { selected = on }
            .background(fill, CircleShape).border(1.5.dp, edge, CircleShape).heightIn(min = 44.dp).padding(horizontal = 16.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(16.dp))
        if (color != null) Square(color, size = 9.dp)
        Text(text, style = type(if (strong) 14f else 14.5f, Medium), maxLines = 1)
    }
}

/** On or off. The row it stands in is what is pressed. */
@Composable
fun Knob(on: Boolean) {
    val fill by animateColorAsState(if (on) DoneGreen else LoomisTheme.colors.faint, tween(180))
    val at by animateDpAsState(if (on) 20.dp else 0.dp, moving.fastSpatialSpec())
    Box(Modifier.size(50.dp, 30.dp).background(fill, CircleShape).padding(3.dp)) {
        Box(Modifier.graphicsLayer { translationX = at.toPx() }.size(24.dp).background(Color.White, CircleShape))
    }
}

/** The one main button of a page or sheet. */
@Composable
fun MainButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    val colors = LoomisTheme.colors
    Box(
        modifier.fillMaxWidth().press(onClick, CircleShape, enabled).alpha(if (enabled) 1f else 0.4f)
            .background(colors.main, CircleShape).heightIn(min = 56.dp).padding(horizontal = 20.dp, vertical = 8.dp),
        Alignment.Center,
    ) { Text(text, color = colors.onMain, style = type(16f, Strong), textAlign = TextAlign.Center) }
}

/** What a card offers. */
@Composable
fun SmallButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LoomisTheme.colors
    Box(
        modifier.press(onClick, CircleShape).background(colors.main, CircleShape).heightIn(min = 44.dp).padding(horizontal = 18.dp, vertical = 6.dp),
        Alignment.Center,
    ) { Text(text, color = colors.onMain, style = type(14f, Medium), textAlign = TextAlign.Center) }
}

/** A wide button that is not the main one: soft, or just an outline once it was used. */
@Composable
fun WideButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, outline: Boolean = false, icon: ImageVector? = null) {
    val colors = LoomisTheme.colors
    Row(
        modifier.fillMaxWidth().press(onClick, Corners.Control)
            .then(if (outline) Modifier.border(1.5.dp, colors.edge, Corners.Control) else Modifier.background(colors.track, Corners.Control))
            .heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(20.dp))
        Text(text, style = type(15.5f, Medium), textAlign = TextAlign.Center)
    }
}

/** A small act in the accent. */
@Composable
fun TextAction(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, color: Color = LoomisTheme.colors.accent, size: Float = 14f) = Box(
    modifier.press(onClick, CircleShape).heightIn(min = 48.dp).padding(horizontal = 12.dp),
    Alignment.Center,
) { Text(text, color = color, style = type(size, Medium), maxLines = 1) }

/** A picture for a button: 48 wide, whatever the icon measures. */
@Composable
fun IconAction(icon: ImageVector, label: String, onClick: () -> Unit, modifier: Modifier = Modifier, size: Dp = 24.dp, tint: Color = LoomisTheme.colors.text) = Box(
    modifier.press(onClick, CircleShape).semantics { contentDescription = label }.size(48.dp),
    Alignment.Center,
) { Icon(icon, null, Modifier.size(size), tint = tint) }

/** The look of every soft round field. */
@Composable
internal fun Modifier.soft(): Modifier = background(LoomisTheme.colors.track, Corners.Card).heightIn(min = 48.dp).padding(horizontal = 18.dp, vertical = 12.dp)

/** A soft round field. It grows with what is written, up to a few lines, unless it takes [one] line. */
@Composable
internal fun SoftField(
    state: TextFieldState,
    hint: String,
    modifier: Modifier = Modifier,
    one: Boolean = false,
    keyboard: KeyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
    onDone: (() -> Unit)? = null,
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
            if (state.text.isEmpty()) Text(hint, color = colors.quiet, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
            field()
        },
    )
}

@Composable
internal fun SendButton(ready: Boolean, label: String, onLater: (() -> Unit)? = null, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    val alpha by animateFloatAsState(if (ready) 1f else 0.4f, tween(150))
    Box(
        Modifier.press(onClick, CircleShape, ready, holdLabel = "Send later", onHold = onLater).semantics { contentDescription = label }.alpha(alpha).size(48.dp).background(colors.accent, CircleShape),
        Alignment.Center,
    ) { Icon(Icons.Send, null, Modifier.size(22.dp), tint = colors.ground) }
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
