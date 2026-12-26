package com.loomis.mobile.ui.parts

import androidx.compose.foundation.layout.width
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** Lucide (ISC licence) and the desktop app's own marks in its style: strokes on a 24 grid. */
object Icons {
    /** The Loomis symbol, from crates/app/assets/symbol.svg, on a 256 grid. */
    internal const val SYMBOL = "M76 40H180A36 36 0 0 1 216 76V78A6 6 0 0 1 210 84H150V111A6 6 0 0 1 144 117H84V144A6 6 0 0 1 78 150H46A6 6 0 0 1 40 144V76A36 36 0 0 1 76 40Z" +
        "M180 216H76A36 36 0 0 1 40 180V178A6 6 0 0 1 46 172H106V145A6 6 0 0 1 112 139H172V112A6 6 0 0 1 178 106H210A6 6 0 0 1 216 112V180A36 36 0 0 1 180 216Z"

    val Today = stroke("M5 11l7-6l7 6v8a1 1 0 0 1-1 1h-4v-5h-4v5H6a1 1 0 0 1-1-1z")
    val Tasks = stroke("M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM8 12l3 3l5-6")
    val Projects = stroke("M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z")
    val Clock = stroke("M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18zM12 7v5l3 2")
    val Search = stroke("M4 11a7 7 0 1 0 14 0a7 7 0 1 0 -14 0M20 20l-4.2-4.2")
    val Back = stroke("M20 12H4M11 5l-7 7l7 7", 2f)
    val Close = stroke("M6 6l12 12M18 6L6 18", 2.2f)
    val Plus = stroke("M12 5v14M5 12h14", 2.2f)
    val Attach = stroke("M12 5v14M5 12h14", 1.9f)
    val Minus = stroke("M5 12h14", 2f)
    val More = stroke("M5 12h.01M12 12h.01M19 12h.01", 2.6f)
    val Check = stroke("M5 12.5l4.5 4.5l9.5-10", 2.6f)
    val Tick = stroke("M5 12.5l4.5 4.5l9.5-10", 3.5f)
    val Play = fill("M7 4.5v15a1 1 0 0 0 1.5.9l12-7.5a1 1 0 0 0 0-1.8l-12-7.5A1 1 0 0 0 7 4.5z")
    val Stop = fill("M8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z")
    val Calendar = stroke("M5 5h14v15H5zM5 10h14M9 3v4M15 3v4")
    val Person = stroke("M12 12a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM4 21c1-4 4-6 8-6s7 2 8 6")
    val Chat = stroke("M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z")
    val Send = stroke("M12 19V5M6 11l6-6l6 6", 2.3f)
    val Move = stroke("M5 12h14M13 6l6 6l-6 6", 2.2f)
    val Down = stroke("M6 9l6 6l6-6", 2.2f)
    val Reports = stroke("M5 20v-6M12 20V5M19 20v-9")
    val Bell = stroke("M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 21h4")
    val Warning = stroke("M12 8v5M12 17h.01M10.3 3.9L2.4 18a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z")
    val Offline = stroke("M7 18a5 5 0 0 1-.6-10A6 6 0 0 1 18 9a4.5 4.5 0 0 1-.5 9zM4 4l16 16")
    val Google = stroke("M20 12.2c0-.7-.1-1.3-.2-1.9H12v3.6h4.5a3.9 3.9 0 0 1-1.7 2.5M20 12.2A8 8 0 1 1 17.5 6.3", 2f)
    val Microsoft = Projects
    val GitHub = stroke("M6 3v12M18 9a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM6 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM18 9a9 9 0 0 1-9 9")

    val Symbol = fill(SYMBOL, grid = 256f)
}

private fun stroke(path: String, width: Float = 1.8f): ImageVector = builder(24f)
    .addPath(
        pathData = addPathNodes(path),
        stroke = SolidColor(Color.Black),
        strokeLineWidth = width,
        strokeLineCap = StrokeCap.Round,
        strokeLineJoin = StrokeJoin.Round,
    )
    .build()

private fun fill(path: String, grid: Float = 24f): ImageVector =
    builder(grid).addPath(pathData = addPathNodes(path), fill = SolidColor(Color.Black)).build()

private fun builder(grid: Float) = ImageVector.Builder(
    defaultWidth = 24.dp,
    defaultHeight = 24.dp,
    viewportWidth = grid,
    viewportHeight = grid,
)
