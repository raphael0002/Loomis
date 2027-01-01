package com.loomis.mobile.ui.screens

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSliderState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.LocalPictures
import com.loomis.mobile.ui.parts.LookMark
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Picked
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.WorkspaceMark
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.type
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** This person's picture, or what stands for the [workspace]: chosen, cut, or taken away. */
@Composable
internal fun PortraitSheet(workspace: Boolean, onClosed: () -> Unit) {
    val session = LocalSession.current
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val haptics = LocalHaptics.current
    var picture by remember { mutableStateOf<ImageBitmap?>(null) }
    var asking by remember { mutableStateOf(false) }
    val open = opener { picture = it }
    if (asking) {
        return Confirm("Remove your picture?", "Everyone sees your initials instead.", "Remove", { actions.send(Call.RemovePicture, "Picture removed") }, onClosed)
    }
    picture?.let {
        return CropSheet(it, "Save", corner = 0.28f.takeIf { workspace }, onClosed) { path, failed, close ->
            actions.send(Call.SetPicture(workspace, path), if (workspace) "The workspace has a new picture" else "You have a new picture", failed = failed) {
                haptics.confirm()
                close()
            }
        }
    }
    Sheet(if (workspace) session.workspaceName else "Your picture", onClosed) { close ->
        Column(Modifier.padding(start = 10.dp, end = 10.dp, bottom = 22.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(Modifier.padding(top = 4.dp, bottom = 16.dp)) {
                if (workspace) WorkspaceMark(session.mark, size = 104.dp) else Avatar(session.me, size = 104.dp, signed = false)
            }
            SheetRow("Choose a picture", mark = { Icon(Icons.Plus, null) }) { phone.picture(open) }
            SheetRow("Take a photo", mark = { Icon(Icons.Camera, null) }) { phone.photo(open) }
            if (workspace) {
                Shapes(session.mark.look.takeIf { session.mark.picture == null }) { look ->
                    actions.send(Call.SetLook(look), "Shape changed")
                    close()
                }
            } else if (session.me.picture != null) {
                SheetRow("Remove your picture", color = LoomisTheme.colors.bad.text, mark = { Icon(Icons.Bin, null, tint = LoomisTheme.colors.bad.text) }) { asking = true }
            }
        }
    }
}

/** Opens a chosen picture to be cut, or says that it cannot be. */
@Composable
internal fun opener(onOpened: (ImageBitmap) -> Unit): (Picked) -> Unit {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val scope = rememberCoroutineScope()
    return { file ->
        scope.launch {
            val read = phone.read(file.path, OPENED)
            if (read == null || min(read.width, read.height) < SMALLEST) actions.refuse("This picture cannot be used. Try another one.") else onOpened(read)
        }
    }
}

/** Every shape in every colour; the one worn has a ring. */
@Composable
private fun Shapes(worn: Int?, onPick: (Int) -> Unit) {
    val looks = LocalPictures.current?.looks.orEmpty()
    val haptics = LocalHaptics.current
    val ring = LoomisTheme.colors.accent
    Text("Or a shape", Modifier.fillMaxWidth().padding(start = 12.dp, top = 12.dp, bottom = 8.dp), LoomisTheme.colors.text2, style = type(13.5f))
    LazyVerticalGrid(GridCells.Adaptive(56.dp), Modifier.fillMaxWidth().heightIn(max = 260.dp).padding(horizontal = 6.dp)) {
        items(looks.indices.toList()) { number ->
            val chosen = number == worn
            Box(
                Modifier.aspectRatio(1f).press({ haptics.tick(); onPick(number) }, round(16)).semantics { contentDescription = "Shape ${number + 1}"; selected = chosen }
                    .then(if (chosen) Modifier.border(2.dp, ring, round(16)) else Modifier).padding(5.dp),
            ) { LookMark(looks[number], Modifier.clip(round(12))) }
        }
    }
}

/** Which part of a picture is kept: its middle, in the picture's own pixels, and how far it is zoomed in. */
internal data class Cut(val middle: Offset, val zoom: Float) {
    fun side(picture: IntSize) = min(picture.width, picture.height) / zoom

    /** Never past the edge of the picture. */
    fun within(picture: IntSize): Cut {
        val zoom = zoom.coerceIn(1f, ZOOM_MOST)
        val half = copy(zoom = zoom).side(picture) / 2
        return Cut(Offset(middle.x.coerceIn(half, max(half, picture.width - half)), middle.y.coerceIn(half, max(half, picture.height - half))), zoom)
    }

    fun rect(picture: IntSize): IntRect {
        val side = side(picture).roundToInt().coerceIn(1, min(picture.width, picture.height))
        val left = (middle.x - side / 2f).roundToInt().coerceIn(0, picture.width - side)
        val top = (middle.y - side / 2f).roundToInt().coerceIn(0, picture.height - side)
        return IntRect(IntOffset(left, top), IntSize(side, side))
    }
}

/** Moves and zooms [picture] under a window of the shape it will have: round, or a square with this much of a [corner]. */
@Composable
internal fun CropSheet(picture: ImageBitmap, verb: String, corner: Float?, onClosed: () -> Unit, onCut: (path: String, failed: () -> Unit, close: () -> Unit) -> Unit) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val scope = rememberCoroutineScope()
    val size = IntSize(picture.width, picture.height)
    var cut by remember { mutableStateOf(Cut(Offset(size.width / 2f, size.height / 2f), 1f)) }
    var busy by remember { mutableStateOf(false) }
    // A pinch moves the slider too.
    val zoom = rememberSliderState(1f, 0, 1f..ZOOM_MOST)
    SideEffect { zoom.value = cut.zoom }
    Sheet("Place your picture", onClosed) { close ->
        Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
            Text("Drag to move it, pinch to zoom.", color = LoomisTheme.colors.text2, style = type(14.5f), textAlign = TextAlign.Center)
            Canvas(
                // On a low screen it gives way to the buttons.
                Modifier.weight(1f, fill = false).aspectRatio(1f).clip(round(20)).pointerInput(size) {
                    detectTransformGestures { at, moved, zoomed, _ ->
                        val scale = this.size.width / cut.side(size)
                        // What lies under the fingers stays there.
                        val under = cut.middle + (at - Offset(this.size.width / 2f, this.size.height / 2f)) / scale
                        val zoom = (cut.zoom * zoomed).coerceIn(1f, ZOOM_MOST)
                        cut = Cut(under + (cut.middle - under) * (cut.zoom / zoom) - moved / scale, zoom).within(size)
                    }
                }.semantics { contentDescription = "Your picture" },
            ) {
                val part = cut.rect(size)
                drawImage(picture, part.topLeft, part.size, IntOffset.Zero, IntSize(this.size.width.roundToInt(), this.size.height.roundToInt()), filterQuality = FilterQuality.Medium)
                // The corners that fall away.
                val left = Path().apply {
                    fillType = PathFillType.EvenOdd
                    val all = Rect(Offset.Zero, this@Canvas.size)
                    addRect(all)
                    if (corner != null) addRoundRect(RoundRect(all, CornerRadius(all.width * corner))) else addOval(all)
                }
                drawPath(left, Color.Black, alpha = 0.55f)
            }
            Slider(
                zoom,
                { cut = cut.copy(zoom = it).within(size) },
                Modifier.fillMaxWidth().semantics { contentDescription = "Zoom" },
                colors = SliderDefaults.colors(thumbColor = LoomisTheme.colors.accent, activeTrackColor = LoomisTheme.colors.accent, inactiveTrackColor = LoomisTheme.colors.track),
            )
            MainButton(if (busy) "Saving…" else verb, {
                busy = true
                scope.launch {
                    val path = phone.cut(picture, cut.rect(size))
                    if (path == null) {
                        busy = false
                        return@launch actions.refuse("This phone could not save the picture.")
                    }
                    onCut(path, { busy = false }, close)
                }
            }, enabled = !busy)
            WideButton("Cancel", close)
        }
    }
}

private const val ZOOM_MOST = 4f

/** The longest side a chosen picture is opened with. */
private const val OPENED = 2048

/** The server wants at least this much to cut from. */
private const val SMALLEST = 64
