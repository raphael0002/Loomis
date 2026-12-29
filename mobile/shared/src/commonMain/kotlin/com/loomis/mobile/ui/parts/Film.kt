package com.loomis.mobile.ui.parts

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.loomis.mobile.ui.model.Show

/** Whose camera or shared screen a [Film] is. */
data class Reel(val user: String, val show: Show)

/** A camera or a shared screen as it runs. It is sent here only while it is drawn somewhere. */
interface Film {
    /** All of the picture within [modifier] when [whole], or as much of it as fills that. */
    @Composable
    fun Picture(whole: Boolean, modifier: Modifier)
}
