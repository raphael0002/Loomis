package com.loomis.mobile.ui.theme

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.loomis.mobile.res.Res
import com.loomis.mobile.res.geist_medium
import com.loomis.mobile.res.geist_mono_medium
import com.loomis.mobile.res.geist_mono_regular
import com.loomis.mobile.res.geist_regular
import com.loomis.mobile.res.geist_semibold
import org.jetbrains.compose.resources.Font

enum class Look { System, Light, Dark }

private val LocalColors = staticCompositionLocalOf { LightColors }
private val LocalMono = staticCompositionLocalOf<FontFamily> { FontFamily.Monospace }

/** True when the phone removes animations: things fade in place instead of moving. */
val LocalReducedMotion = staticCompositionLocalOf { false }

object LoomisTheme {
    val colors: LoomisColors
        @Composable @ReadOnlyComposable get() = LocalColors.current
}

/** Geist Mono, for ids. */
internal val mono: FontFamily
    @Composable @ReadOnlyComposable get() = LocalMono.current

/** A size, a weight and a tightness of the one family everything is written in. */
@Composable
@ReadOnlyComposable
internal fun type(size: Float, weight: FontWeight = FontWeight.Normal, tight: Float = 0f, line: Float = 1.4f, figures: Boolean = false): TextStyle =
    LocalTextStyle.current.copy(
        fontSize = size.sp,
        fontWeight = weight,
        letterSpacing = tight.em,
        lineHeight = line.em,
        fontFeatureSettings = if (figures) "tnum" else null,
    )

@Composable
fun LoomisTheme(look: Look, reducedMotion: Boolean, content: @Composable () -> Unit) {
    val dark = when (look) {
        Look.System -> isSystemInDarkTheme()
        Look.Light -> false
        Look.Dark -> true
    }
    val colors = if (dark) DarkColors else LightColors
    val geist = FontFamily(
        Font(Res.font.geist_regular, FontWeight.Normal),
        Font(Res.font.geist_medium, FontWeight.Medium),
        Font(Res.font.geist_semibold, FontWeight.SemiBold),
    )
    val mono = FontFamily(
        Font(Res.font.geist_mono_regular, FontWeight.Normal),
        Font(Res.font.geist_mono_medium, FontWeight.Medium),
    )
    val base = TextStyle(
        fontFamily = geist,
        fontSize = 15.sp,
        lineHeight = 1.4.em,
        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
    )
    MaterialTheme(
        colorScheme = scheme(colors),
        motionScheme = if (reducedMotion) FadesOnly else Glides,
        typography = Typography(geist),
    ) {
        CompositionLocalProvider(
            LocalColors provides colors,
            LocalMono provides mono,
            LocalReducedMotion provides reducedMotion,
            LocalContentColor provides colors.text,
            LocalTextStyle provides base,
            content = content,
        )
    }
}

/** The only corners in use, besides fully round ones and small marks. */
internal object Corners {
    val Small = RoundedCornerShape(12.dp)
    val Control = RoundedCornerShape(18.dp)
    val Card = RoundedCornerShape(24.dp)
    val Sheet = RoundedCornerShape(topStart = 30.dp, topEnd = 30.dp)
}

/** Lands with a small bounce: what a finger let go of, or what was just chosen. */
@Composable
@ReadOnlyComposable
internal fun MotionScheme.bouncySpec(): FiniteAnimationSpec<Float> = if (LocalReducedMotion.current) snap() else spring(0.5f, 700f)

/** The curve everything moves on. */
internal val Glide = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)
/** Starts softer: a sheet is seen to rise. */
private val SheetGlide = CubicBezierEasing(0.32f, 0.72f, 0f, 1f)

private object Glides : MotionScheme {
    override fun <T> defaultSpatialSpec(): FiniteAnimationSpec<T> = tween(440, easing = SheetGlide)
    override fun <T> fastSpatialSpec(): FiniteAnimationSpec<T> = tween(220, easing = Glide)
    override fun <T> slowSpatialSpec(): FiniteAnimationSpec<T> = tween(420, easing = Glide)
    override fun <T> defaultEffectsSpec(): FiniteAnimationSpec<T> = tween(200)
    override fun <T> fastEffectsSpec(): FiniteAnimationSpec<T> = tween(150)
    override fun <T> slowEffectsSpec(): FiniteAnimationSpec<T> = tween(320)
}

/** Movement lands at once; only colour and transparency take time. */
private object FadesOnly : MotionScheme {
    override fun <T> defaultSpatialSpec(): FiniteAnimationSpec<T> = snap()
    override fun <T> fastSpatialSpec(): FiniteAnimationSpec<T> = snap()
    override fun <T> slowSpatialSpec(): FiniteAnimationSpec<T> = snap()
    override fun <T> defaultEffectsSpec(): FiniteAnimationSpec<T> = tween(150)
    override fun <T> fastEffectsSpec(): FiniteAnimationSpec<T> = tween(100)
    override fun <T> slowEffectsSpec(): FiniteAnimationSpec<T> = tween(200)
}

/** Short names for the times every movement and fade takes. */
val moving: MotionScheme
    @Composable @ReadOnlyComposable get() = MaterialTheme.motionScheme

internal val Medium = FontWeight.Medium
internal val Strong = FontWeight.SemiBold
