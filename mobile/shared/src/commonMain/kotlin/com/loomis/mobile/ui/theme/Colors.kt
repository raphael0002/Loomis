package com.loomis.mobile.ui.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import com.loomis.mobile.ui.model.Health
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.StatusCategory

/** A colour for marks, and a quiet pair of it to write on. */
@Immutable
data class Tone(val mark: Color, val fill: Color, val text: Color)

/** The design's own names, light and dark (design/mobile). */
@Immutable
data class LoomisColors(
    val dark: Boolean,
    val ground: Color,
    val card: Color,
    val soft: Color,
    /** Hairlines, then the edge of a control, then an empty check. */
    val line: Color,
    val edge: Color,
    val faint: Color,
    val text: Color,
    val text2: Color,
    val quiet: Color,
    /** The main button and what is written on it. */
    val main: Color,
    val onMain: Color,
    val accent: Color,
    /** Words that act, in the accent. */
    val link: Color,
    /** The track of a segmented control or a bar, and its chosen part. */
    val track: Color,
    val chosen: Color,
    val bar: Color,
    val shadow: Color,
    val ownBubble: Color,
    val neutral: Tone,
    val info: Tone,
    val ok: Tone,
    val warn: Tone,
    val bad: Tone,
    val urgent: Tone,
    val high: Tone,
    val medium: Tone,
    val low: Tone,
    val avatars: List<Pair<Color, Color>>,
) {
    fun status(category: StatusCategory, review: Boolean): Tone = when (category) {
        StatusCategory.Backlog, StatusCategory.Todo, StatusCategory.Canceled -> neutral
        StatusCategory.InProgress -> if (review) info else warn
        StatusCategory.Done -> ok
    }

    fun priority(priority: Priority): Tone = when (priority) {
        Priority.None -> neutral
        Priority.Urgent -> urgent
        Priority.High -> high
        Priority.Medium -> medium
        Priority.Low -> low
    }

    fun presence(presence: Presence): Color = when (presence) {
        Presence.Online, Presence.InCall -> ok.mark
        Presence.Away -> warn.mark
        Presence.DoNotDisturb -> bad.mark
        Presence.Offline -> neutral.mark
    }

    fun health(health: Health): Tone = when (health) {
        Health.OnTrack -> ok
        Health.AtRisk -> warn
        Health.OffTrack -> bad
    }

    fun avatar(slot: Int): Pair<Color, Color> = avatars[slot.mod(avatars.size)]

    /** A colour people chose, `#RRGGBB`, lifted on dark so it stays visible. */
    fun chosen(hex: String): Color {
        val color = parsed(hex) ?: return accent
        return if (dark) projectShades[hex.uppercase()]?.first ?: lerp(color, Color.White, DARK_LIFT) else color
    }

    /** The same one deep enough for white words on it. */
    fun deep(hex: String): Color {
        val color = parsed(hex) ?: return ownBubble
        projectShades[hex.uppercase()]?.let { return it.second }
        return (0..10).map { lerp(color, Color.Black, it * 0.08f) }.first { 1.05f / (it.luminance() + 0.05f) >= 4.5f }
    }

    private fun parsed(hex: String): Color? =
        hex.removePrefix("#").takeIf { it.length == 6 }?.toLongOrNull(16)?.let { Color(0xFF000000 or it) }
}

private const val DARK_LIFT = 0.28f

/** The design's colours for projects: on dark, and deep. */
private val projectShades = mapOf(
    "#6366F1" to (Color(0xFF818CF8) to Color(0xFF4F46C9)),
    "#0D9488" to (Color(0xFF2DD4BF) to Color(0xFF0F6F68)),
    "#EA580C" to (Color(0xFFFB923C) to Color(0xFFB0430A)),
    "#DB2777" to (Color(0xFFF472B6) to Color(0xFFB81E63)),
    "#71717A" to (Color(0xFFA1A1AA) to Color(0xFF52525B)),
    "#52525B" to (Color(0xFFA1A1AA) to Color(0xFF52525B)),
    "#16A34A" to (Color(0xFF4ADE80) to Color(0xFF15803D)),
)

/** The same on both themes, with white on them. */
internal val DoneGreen = Color(0xFF16A34A)
internal val StepGreen = Color(0xFF22C55E)
internal val SwipeGreen = Color(0xFF15803D)
internal val SwipeRed = Color(0xFFB91C1C)
internal val SwipeAmber = Color(0xFFB45309)
internal val BadgeRed = Color(0xFFDC2626)
internal val EndedGray = Color(0xFF52525B)
internal val Scrim = Color(0x7308080E)

internal val LightColors = LoomisColors(
    dark = false,
    ground = Color(0xFFF7F7F8),
    card = Color.White,
    soft = Color(0xFFF4F4F6),
    line = Color(0xFFECECEE),
    edge = Color(0xFFE0E0E4),
    faint = Color(0xFFC9C9D0),
    text = Color(0xFF0A0A0B),
    text2 = Color(0xFF3F3F46),
    quiet = Color(0xFF66666F),
    main = Color(0xFF0A0A0B),
    onMain = Color.White,
    accent = Color(0xFF5B5BD6),
    link = Color(0xFF4F46C9),
    track = Color(0xFFECECEF),
    chosen = Color.White,
    bar = Color(0xF7FFFFFF),
    shadow = Color(0x24101018),
    ownBubble = Color(0xFF5B5BD6),
    neutral = Tone(Color(0xFF66666F), Color(0xFFF1F1F3), Color(0xFF3F3F46)),
    info = Tone(Color(0xFF6366F1), Color(0xFFEEF0FF), Color(0xFF4338CA)),
    ok = Tone(Color(0xFF16A34A), Color(0xFFE9FBF0), Color(0xFF15803D)),
    warn = Tone(Color(0xFFCF6E04), Color(0xFFFFF4E5), Color(0xFFA84B05)),
    bad = Tone(Color(0xFFDC2626), Color(0xFFFEF0F0), Color(0xFFB91C1C)),
    urgent = Tone(Color(0xFFDC2626), Color(0xFFFEF0F0), Color(0xFFB91C1C)),
    high = Tone(Color(0xFFEA580C), Color(0xFFFFF1E8), Color(0xFFB0430A)),
    medium = Tone(Color(0xFFCA8A04), Color(0xFFFDF8E3), Color(0xFF854D0E)),
    low = Tone(Color(0xFF6366F1), Color(0xFFEEF0FF), Color(0xFF4338CA)),
    avatars = listOf(
        Color(0xFFE0E7FF) to Color(0xFF3730A3),
        Color(0xFFCCFBF1) to Color(0xFF115E59),
        Color(0xFFFCE7F3) to Color(0xFF9D174D),
        Color(0xFFFEF3C7) to Color(0xFF92400E),
        Color(0xFFE0F2FE) to Color(0xFF075985),
        Color(0xFFFFEDD5) to Color(0xFF9A3412),
        Color(0xFFEDE9FE) to Color(0xFF5B21B6),
    ),
)

internal val DarkColors = LoomisColors(
    dark = true,
    ground = Color(0xFF0B0B0D),
    card = Color(0xFF141418),
    soft = Color(0xFF1B1B20),
    line = Color(0xFF212127),
    edge = Color(0xFF2E2E36),
    faint = Color(0xFF4A4A55),
    text = Color(0xFFF4F4F5),
    text2 = Color(0xFFD4D4D8),
    quiet = Color(0xFFA1A1AA),
    main = Color(0xFFF4F4F5),
    onMain = Color(0xFF0A0A0B),
    accent = Color(0xFF8B90FA),
    link = Color(0xFFA5AAFF),
    track = Color(0xFF1A1A1F),
    chosen = Color(0xFF303039),
    bar = Color(0xF718181D),
    shadow = Color(0x99000000),
    ownBubble = Color(0xFF5458D8),
    neutral = Tone(Color(0xFFA1A1AA), Color(0xFF222228), Color(0xFFD4D4D8)),
    info = Tone(Color(0xFF818CF8), Color(0x336366F1), Color(0xFFB4BCFE)),
    ok = Tone(Color(0xFF4ADE80), Color(0x2422C55E), Color(0xFF4ADE80)),
    warn = Tone(Color(0xFFF59E0B), Color(0x26F59E0B), Color(0xFFFBBF24)),
    bad = Tone(Color(0xFFF87171), Color(0x29EF4444), Color(0xFFFCA5A5)),
    urgent = Tone(Color(0xFFF87171), Color(0x29EF4444), Color(0xFFFCA5A5)),
    high = Tone(Color(0xFFFB923C), Color(0x29EA580C), Color(0xFFFDBA74)),
    medium = Tone(Color(0xFFFACC15), Color(0x21EAB308), Color(0xFFFDE047)),
    low = Tone(Color(0xFF818CF8), Color(0x336366F1), Color(0xFFB4BCFE)),
    avatars = listOf(
        Color(0xFF2E2B6B) to Color(0xFFC7D2FE),
        Color(0xFF134E4A) to Color(0xFF99F6E4),
        Color(0xFF5B1A3A) to Color(0xFFFBCFE8),
        Color(0xFF4A3410) to Color(0xFFFDE68A),
        Color(0xFF0C3A52) to Color(0xFFBAE6FD),
        Color(0xFF552410) to Color(0xFFFED7AA),
        Color(0xFF3B2370) to Color(0xFFDDD6FE),
    ),
)

/** The few Material parts in use, the sheet and the calendar, dressed in the same colours. */
internal fun scheme(colors: LoomisColors): ColorScheme = (if (colors.dark) darkColorScheme() else lightColorScheme()).copy(
    primary = colors.main,
    onPrimary = colors.onMain,
    secondaryContainer = colors.info.fill,
    onSecondaryContainer = colors.info.text,
    background = colors.ground,
    onBackground = colors.text,
    surface = colors.ground,
    onSurface = colors.text,
    surfaceVariant = colors.track,
    onSurfaceVariant = colors.quiet,
    surfaceContainerLow = colors.card,
    surfaceContainer = colors.card,
    surfaceContainerHigh = colors.card,
    surfaceContainerHighest = colors.track,
    error = colors.bad.mark,
    outline = colors.faint,
    outlineVariant = colors.line,
    scrim = Scrim,
)

/** Dark, on a sheet. */
internal val RaisedColors = DarkColors.copy(ground = Color(0xFF1A1A1F), card = Color(0xFF202026), soft = Color(0xFF26262D), line = Color(0xFF2B2B32), track = Color(0xFF141418))

/** A call: nearly black, so that pictures and who talks stand out. */
internal val NightColors = DarkColors.copy(card = Color(0xFF1C1C23), soft = Color(0xFF1C1C23), track = Color(0xFF26262C))
