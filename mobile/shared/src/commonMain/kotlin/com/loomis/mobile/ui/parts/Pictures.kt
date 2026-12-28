package com.loomis.mobile.ui.parts

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.Session
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.LookShape
import com.loomis.mobile.ui.model.Mark
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

/** The pictures of people and workspaces that are on this phone, and the shapes that stand in for them. */
class Pictures(private val loomis: Loomis, private val phone: Phone) {
    private val here = mutableStateMapOf<String, ImageBitmap>()
    private val asked = mutableSetOf<String>()

    /** Goes up with every new connection: what did not come is asked for again. */
    private var tries by mutableIntStateOf(0)
    var looks by mutableStateOf<List<LookShape>>(emptyList())
        private set

    suspend fun follow() {
        looks = loomis.call(Call.Looks).read(ListSerializer(LookShape.serializer())).orEmpty()
        loomis.session.map { (it as? Session.SignedIn)?.link == Link.Online }.distinctUntilChanged().collect { if (it) tries++ }
    }

    @Composable
    fun picture(id: String?): ImageBitmap? {
        if (id == null) return null
        LaunchedEffect(id, tries) { fetch(id) }
        return here[id]
    }

    private suspend fun fetch(id: String) {
        if (id in here || !asked.add(id)) return
        try {
            val path = loomis.call(Call.Picture(id)).read(String.serializer()) ?: return
            phone.read(path, SIDE)?.let { here[id] = it }
        } finally {
            asked -= id
        }
    }

    private companion object {
        /** As large as the server keeps them. */
        const val SIDE = 256
    }
}

/** Null where there is no app around, as in a call that rings over the lock. */
val LocalPictures = staticCompositionLocalOf<Pictures?> { null }

/** What stands for a workspace: its picture, or the shape it wears. */
@Composable
fun WorkspaceMark(mark: Mark, modifier: Modifier = Modifier, size: Dp) {
    val pictures = LocalPictures.current
    val picture = pictures?.picture(mark.picture)
    Box(modifier.size(size).clip(round((size.value * 0.28f).toInt())).clearAndSetSemantics { }) {
        if (picture != null) {
            Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else {
            pictures?.looks?.getOrNull(mark.look)?.let { LookMark(it) }
        }
    }
}

@Composable
internal fun LookMark(look: LookShape, modifier: Modifier = Modifier) {
    val (back, front) = remember(look) { listOf(look.back, look.front).map { PathParser().parsePathString(it).toPath() } }
    val ground = remember(look) { listOf(look.from, look.to).map { Color(0xFF000000 or it.toLong()) } }
    Canvas(modifier.fillMaxSize()) {
        drawRect(Brush.linearGradient(ground, Offset.Zero, Offset(size.width, size.height)))
        scale(size.minDimension / GRID, Offset.Zero) {
            drawPath(back, Color.White, alpha = 0.5f)
            drawPath(front, Color.White)
        }
    }
}

/** The square the shapes are drawn in. */
private const val GRID = 64f
