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
    /** The Loomis symbol, on a 256 grid. */
    internal const val SYMBOL = "M45 51A27 27 0 0 1 99 51L99 109A48 48 0 0 0 147 157L147 211A102 102 0 0 1 45 109ZM211 205A27 27 0 0 1 157 205L157 147A48 48 0 0 0 109 99L109 45A102 102 0 0 1 211 147Z"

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
    val Pause = fill("M8 5h1a1.5 1.5 0 0 1 1.5 1.5v11A1.5 1.5 0 0 1 9 19H8a1.5 1.5 0 0 1-1.5-1.5v-11A1.5 1.5 0 0 1 8 5zM15 5h1a1.5 1.5 0 0 1 1.5 1.5v11A1.5 1.5 0 0 1 16 19h-1a1.5 1.5 0 0 1-1.5-1.5v-11A1.5 1.5 0 0 1 15 5z")
    val Stop = fill("M8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z")
    val Calendar = stroke("M5 5h14v15H5zM5 10h14M9 3v4M15 3v4")
    val Timeline = stroke("M4 6h9M8 12h9M12 18h8", 2.4f)
    val Milestone = stroke("M4 22V4a1 1 0 0 1 .4-.8A6 6 0 0 1 8 2c3 0 5 2 7.3 2q2 0 3.1-.8A1 1 0 0 1 20 4v10a1 1 0 0 1-.4.8A6 6 0 0 1 16 16c-3 0-5-2-8-2a6 6 0 0 0-4 1.5")
    val Sprint = stroke("M13 2L4 14h7l-1 8l9-12h-7z")
    val Release = stroke("M11 21.7a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16V8a2 2 0 0 0-1-1.7l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.7zM12 22V12M3.3 7L12 12l8.7-5M7.5 4.3l9 5.1")
    val Person = stroke("M12 12a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM4 21c1-4 4-6 8-6s7 2 8 6")
    val Chat = stroke("M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z")
    val Send = stroke("M12 19V5M6 11l6-6l6 6", 2.3f)
    val Move = stroke("M5 12h14M13 6l6 6l-6 6", 2.2f)
    val Next = stroke("M9 6l6 6l-6 6", 2.2f)
    val Before = stroke("M15 5l-7 7l7 7", 2f)
    val Down = stroke("M6 9l6 6l6-6", 2.2f)
    val Reports = stroke("M5 20v-6M12 20V5M19 20v-9")
    val Coins = stroke("M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18zM15 9.2A3 2.2 0 0 0 12 7.5c-1.7 0-3 .9-3 2.2c0 3 6 1.6 6 4.6c0 1.3-1.3 2.2-3 2.2a3 2.2 0 0 1-3-1.7M12 6v1.5M12 16.5V18")
    val Share = stroke("M12 15V4M8 7.5L12 3.5L16 7.5M6 11H5v9h14v-9h-1")
    val Bell = stroke("M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 21h4")
    val Warning = stroke("M12 8v5M12 17h.01M10.3 3.9L2.4 18a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z")
    val Offline = stroke("M7 18a5 5 0 0 1-.6-10A6 6 0 0 1 18 9a4.5 4.5 0 0 1-.5 9zM4 4l16 16")
    val Google = stroke("M20 12.2c0-.7-.1-1.3-.2-1.9H12v3.6h4.5a3.9 3.9 0 0 1-1.7 2.5M20 12.2A8 8 0 1 1 17.5 6.3", 2f)
    val Microsoft = Projects
    val GitHub = stroke("M6 3v12M18 9a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM6 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM18 9a9 9 0 0 1-9 9")

    val Camera = stroke("M4.5 6h9A1.5 1.5 0 0 1 15 7.5v9a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 3 16.5v-9A1.5 1.5 0 0 1 4.5 6zM15 10.5l6-3.5v10l-6-3.5")
    val CameraOff = stroke("M9.5 6h4A1.5 1.5 0 0 1 15 7.5v4M4.2 6A1.5 1.5 0 0 0 3 7.5v9A1.5 1.5 0 0 0 4.5 18h9a1.5 1.5 0 0 0 1.5-1.3M15 10.5l6-3.5v10l-3-1.75M4 4l16 16")
    val CameraTurn = stroke("M11 19H4a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5M13 5h7a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-5M12 15a3 3 0 1 0 0-6a3 3 0 1 0 0 6zM18 22l-3-3l3-3M6 2l3 3l-3 3")
    val Screen = stroke("M5 4h14a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 19 16H5a1.5 1.5 0 0 1-1.5-1.5v-9A1.5 1.5 0 0 1 5 4zM8 20h8M12 16v4M12 13V7.5M9.5 10L12 7.5l2.5 2.5")
    val Expand = stroke("M15 4h5v5M9 20H4v-5M20 4l-6 6M4 20l6-6")

    val Reply = stroke("M9 7L4 12l5 5M4 12h10a6 6 0 0 1 6 6v1")
    val Forward = stroke("M15 7l5 5l-5 5M20 12H10a6 6 0 0 0-6 6v1")
    val Copy = stroke("M9 9h11v11H9zM5 15H4V4h11v1")
    val Link = stroke("M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.8 1.7M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7")
    val Pin = stroke("M12 17v5M9 4h6l-.6 6l3.6 3.5V17H6v-3.5L9.6 10z")
    val Unread = stroke("M4 6h9M4 12h16M4 18h16M19 7a1.5 1.5 0 1 0 0-3a1.5 1.5 0 1 0 0 3z")
    val Keep = stroke("M7 4h10a1 1 0 0 1 1 1v16l-6-4l-6 4V5a1 1 0 0 1 1-1z")
    val Settings = stroke("M4 8h9M19 8h1M16 5.5v5M4 16h1M11 16h9M8 13.5v5")
    val Folder = stroke("M3 7a2 2 0 0 1 2-2h4l2.5 2.5H19a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z")
    val Rows = stroke("M4 6h16M4 12h16M4 18h16")
    val Cards = stroke("M4 5h6.5v6H4zM13.5 5H20v6h-6.5zM4 14h6.5v5H4zM13.5 14H20v5h-6.5z")
    val Pencil = stroke("M4 20l1-4.5L16.5 4a2 2 0 0 1 3 0l.5.5a2 2 0 0 1 0 3L8.5 19z")
    val Bin = stroke("M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3")
    val Smile = stroke("M12 21a9 9 0 1 0 0-18a9 9 0 1 0 0 18zM8.5 14a4.5 4.5 0 0 0 7 0M9 9.5h.01M15 9.5h.01")
    val Mute = stroke("M6 16V11a6 6 0 0 1 1-3.3M10 5.3A6 6 0 0 1 18 11v4M16 18H4.5L6 16M10 21h4M4 4l16 16")
    val Threads = stroke("M20 11a7 7 0 0 1-10 6.3L4 19l1.5-4.5A7 7 0 1 1 20 11zM9 9h7M9 13h4")
    val People = stroke("M9 11a3.5 3.5 0 1 0 0-7a3.5 3.5 0 1 0 0 7zM2.5 20c.8-3.5 3.3-5 6.5-5s5.7 1.5 6.5 5M16 4.3a3.5 3.5 0 0 1 0 6.4M18.5 15.5c1.6.8 2.6 2.2 3 4.5")

    val Phone = stroke("M22 16.9v3a2 2 0 0 1-2.2 2a19.8 19.8 0 0 1-8.6-3a19.5 19.5 0 0 1-6-6a19.8 19.8 0 0 1-3.1-8.7A2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7a12.8 12.8 0 0 0 .7 2.8a2 2 0 0 1-.4 2.1L8.1 9.9a16 16 0 0 0 6 6l1.3-1.3a2 2 0 0 1 2.1-.4a12.8 12.8 0 0 0 2.8.7A2 2 0 0 1 22 16.9z")
    val Mic = stroke("M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3zM19 10v2a7 7 0 0 1-14 0v-2M12 19v3")
    val MicOff = stroke("M2 2l20 20M18.9 13.2A7.1 7.1 0 0 0 19 12v-2M5 10v2a7 7 0 0 0 12 5M15 9.3V5a3 3 0 0 0-5.7-1.3M9 9v3a3 3 0 0 0 5.1 2.1M12 19v3")
    val Hash = stroke("M5 9h15M4 15h15M10 4L8 20M16 4l-2 16")
    val Lock = stroke("M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3")
    val Sound = stroke("M11 5L6 9H2v6h4l5 4zM16 9a5 5 0 0 1 0 6M19.4 18.4a9 9 0 0 0 0-12.8")
    val SoundOff = stroke("M11 5L6 9H2v6h4l5 4zM22 9l-6 6M16 9l6 6")
    val Headphones = stroke("M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3")
    val Invite = stroke("M9 11a4 4 0 1 0 0-8a4 4 0 1 0 0 8zM2 21v-1a5 5 0 0 1 5-5h4a5 5 0 0 1 5 5v1M19 8v6M22 11h-6")

    val Mail = stroke("M4 5.5h16a1.5 1.5 0 0 1 1.5 1.5v10a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 17V7A1.5 1.5 0 0 1 4 5.5zM3 7.5l9 6l9-6")
    val Shield = stroke("M12 3l7.5 3v5.5c0 4.5-3 7.8-7.5 9.5c-4.5-1.7-7.5-5-7.5-9.5V6z")
    val Leave = stroke("M10 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h4M15 16l4-4l-4-4M19 12H9")
    val Touch = stroke("M8.5 4h7a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM3.5 9v6M20.5 9v6")
    val Refresh = stroke("M20 12a8 8 0 1 1-2.4-5.7L20 8.5M20 4v4.5h-4.5")
    val Server = stroke("M4 4h16v6H4zM4 14h16v6H4zM8 7h.01M8 17h.01")
    val Filter = stroke("M4 6h16M7 12h10M10 18h4")
    val Tag = stroke("M3 5v6l9.5 9.5l8-8L11 3H5a2 2 0 0 0-2 2zM7.5 7.5h.01")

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
