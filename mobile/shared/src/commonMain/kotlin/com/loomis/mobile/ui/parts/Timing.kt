package com.loomis.mobile.ui.parts

import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay


/** Minutes a timer counts for, as the server will say; null under a minute, which is not kept. */
internal fun savedMinutes(startedMs: Long, now: Long): Int? {
    val seconds = (now - startedMs) / 1000
    return if (seconds < 60) null else ((seconds + 30) / 60).toInt()
}

@Composable
fun elapsedSeconds(startedMs: Long?): Long {
    var now by remember(startedMs) { mutableLongStateOf(nowMs()) }
    LaunchedEffect(startedMs) {
        while (true) {
            now = nowMs()
            delay(1000 - (now - (startedMs ?: now)).mod(1000L))
        }
    }
    return ((now - (startedMs ?: now)) / 1000).coerceAtLeast(0)
}

/** The running clock as text. Screen readers get minutes, and not every second. */
@Composable
internal fun ClockText(seconds: Long, style: TextStyle, modifier: Modifier = Modifier, color: Color = Color.Unspecified, words: (Long) -> String = ::clock) = Text(
    words(seconds),
    modifier.clearAndSetSemantics { contentDescription = "Running for ${spokenDuration((seconds / 60).toInt())}" },
    color,
    TextAutoSize.StepBased(12.sp, style.fontSize, 1.sp),
    style = style,
    maxLines = 1,
    softWrap = false,
)
