package com.loomis.mobile.ui.parts

import androidx.compose.foundation.background
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.em
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.mono


private val INLINE = Regex("""`([^`\n]+)`|\*\*(\S(?:[^\n]*?\S)?)\*\*|(?<![\w*])[*_](\S(?:[^*_\n]*?\S)?)[*_](?![\w*])|\[([^]\n]+)]\([^)\s]+\)""")
private val HEADING = Regex("""^#{1,6} +""")
private val BULLET = Regex("""^(\s*)[-*] +(\[[ xX]] +)?""")

/**
 * The Markdown people type in descriptions and comments, without its signs.
 * ponytail: headings, lists, bold, italic, code and link names; tables and pictures stay as typed.
 */
internal fun marked(text: String, code: FontFamily?, codeGround: Color, link: Color): AnnotatedString = buildAnnotatedString {
    fun inline(line: String) {
        var at = 0
        INLINE.findAll(line).forEach { found ->
            append(line.substring(at, found.range.first))
            val (mono, bold, italic, name) = found.destructured
            when {
                mono.isNotEmpty() -> withStyle(SpanStyle(fontFamily = code, background = codeGround, fontSize = 0.92.em)) { append(mono) }
                bold.isNotEmpty() -> withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(bold) }
                italic.isNotEmpty() -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(italic) }
                else -> withStyle(SpanStyle(color = link)) { append(name) }
            }
            at = found.range.last + 1
        }
        append(line.substring(at))
    }
    text.lines().forEachIndexed { i, line ->
        if (i > 0) append('\n')
        val heading = HEADING.find(line)
        val bullet = BULLET.find(line)
        when {
            heading != null -> withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, fontSize = 1.1.em)) { inline(line.substring(heading.value.length)) }
            bullet != null -> {
                val (indent, box) = bullet.destructured
                append(indent + if (box.isBlank()) "•  " else if (box.contains('x', ignoreCase = true)) "☑  " else "☐  ")
                inline(line.substring(bullet.value.length))
            }
            else -> inline(line)
        }
    }
}

@Composable
internal fun marked(text: String): AnnotatedString =
    marked(text, mono, LoomisTheme.colors.track, LoomisTheme.colors.accent)
