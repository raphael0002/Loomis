package com.loomis.mobile.ui.theme

import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType


/** Touch feedback by meaning. The phone's own setting still decides whether anything is felt; [on] is asked every time. */
class Haptics(private val feedback: HapticFeedback?, private val on: () -> Boolean = { true }) {
    fun confirm() = play(HapticFeedbackType.Confirm)
    fun reject() = play(HapticFeedbackType.Reject)
    fun toggle(on: Boolean) = play(if (on) HapticFeedbackType.ToggleOn else HapticFeedbackType.ToggleOff)
    fun dragStart() = play(HapticFeedbackType.LongPress)
    fun dragEnd() = play(HapticFeedbackType.GestureEnd)
    fun tick() = play(HapticFeedbackType.SegmentTick)
    fun threshold() = play(HapticFeedbackType.GestureThresholdActivate)

    private fun play(type: HapticFeedbackType) {
        if (on()) feedback?.performHapticFeedback(type)
    }
}

val LocalHaptics = staticCompositionLocalOf { Haptics(null) }
