package com.loomis.mobile.ui.parts

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.em

/** The workspace's own emoji: the picture of each, by its name. */
val LocalOwnEmoji = compositionLocalOf<Map<String, String>> { emptyMap() }

private val Written = Regex(":([a-z0-9_]{2,32}):")

/** The name in ":name:". */
internal fun ownName(emoji: String): String? = Written.matchEntire(emoji)?.groupValues?.get(1)

/** This text in parts, those that stand for an emoji of the workspace's [own] with its name. */
internal fun String.withOwn(own: Map<String, String>): List<Pair<String, String?>> = buildList {
    var from = 0
    var at = if (own.isEmpty()) null else Written.find(this@withOwn)
    while (at != null) {
        val name = at.groupValues[1]
        if (name in own) {
            if (at.range.first > from) add(this@withOwn.substring(from, at.range.first) to null)
            add(at.value to name)
            from = at.range.last + 1
        }
        // The colon after a word that is none can begin the next one.
        at = Written.find(this@withOwn, if (name in own) from else at.range.last)
    }
    if (from < this@withOwn.length) add(this@withOwn.substring(from) to null)
}

/** Adds [text], with room for the emoji of the workspace's [own] in it. */
internal fun AnnotatedString.Builder.pictured(text: String, own: Map<String, String>) =
    text.withOwn(own).forEach { (part, name) -> if (name == null) append(part) else appendInlineContent(name, part) }

/** What fills the room that [pictured] leaves. */
@Composable
internal fun ownPictures(): Map<String, InlineTextContent> {
    val own = LocalOwnEmoji.current
    return remember(own) {
        own.mapValues { (_, picture) -> InlineTextContent(Placeholder(1.35.em, 1.35.em, PlaceholderVerticalAlign.TextCenter)) { OwnPicture(picture) } }
    }
}

/** A text of one kind in which the workspace's own emoji show. */
@Composable
internal fun PicturedText(text: String, modifier: Modifier = Modifier, color: Color = Color.Unspecified, style: TextStyle, maxLines: Int = Int.MAX_VALUE) {
    val own = LocalOwnEmoji.current
    val words = remember(text, own) { buildAnnotatedString { pictured(text, own) } }
    Text(words, modifier, color, style = style, maxLines = maxLines, overflow = TextOverflow.Ellipsis, inlineContent = ownPictures())
}

/** The picture of an emoji, as large as its room. Whoever draws it says its name. */
@Composable
internal fun OwnPicture(id: String, modifier: Modifier = Modifier) {
    val picture = LocalPictures.current?.picture(id)
    Box(modifier.fillMaxSize()) { if (picture != null) Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
}
