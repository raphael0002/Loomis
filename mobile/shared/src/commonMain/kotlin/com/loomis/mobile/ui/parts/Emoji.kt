package com.loomis.mobile.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Emoji
import com.loomis.mobile.ui.model.Tone
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

private const val OFTEN = "Often used"
private const val OWN = "This workspace"

/** How many rows of often used emoji the picker starts with, at most. */
private const val OFTEN_SHOWN = 24

/** How the tones are called. */
private val Tone.title: String
    get() = when (this) {
        Tone.None -> "Yellow"
        Tone.Light -> "Light"
        Tone.MediumLight -> "Medium light"
        Tone.Medium -> "Medium"
        Tone.MediumDark -> "Medium dark"
        Tone.Dark -> "Dark"
    }

/** How many reacted so, and whether you did. Held, it says who. */
@Composable
internal fun EmojiPill(emoji: String, count: Int, mine: Boolean, enabled: Boolean = true, onHold: (() -> Unit)? = null, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    // Without the right to react it still says who did.
    val acts = if (enabled || onHold == null) onClick else onHold
    Box(
        Modifier.press(acts, CircleShape, enabled || onHold != null, holdLabel = "Who reacted", onHold = onHold).semantics {
            contentDescription = "${ownName(emoji)?.replace('_', ' ') ?: emoji} $count"
            selected = mine
        }.sizeIn(minWidth = 48.dp, minHeight = 48.dp),
        Alignment.Center,
    ) {
        Box(
            Modifier.pops(true, atOnce = true).background(if (mine) colors.info.fill else colors.neutral.fill, round(10))
                .border(1.dp, if (mine) colors.accent else Clear, round(10)).heightIn(min = 32.dp).padding(horizontal = 10.dp),
            Alignment.Center,
        ) { PicturedText("$emoji $count", Modifier.clearAndSetSemantics { }, style = type(13.5f, Medium)) }
    }
}

/** A few reactions at the top of a sheet, and with [onMore] a way to all the others. */
@Composable
internal fun EmojiRow(emojis: List<Pair<String, Boolean>>, onMore: (() -> Unit)? = null, onPick: (String) -> Unit) {
    val colors = LoomisTheme.colors
    Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 18.dp, bottom = 12.dp), Arrangement.SpaceBetween) {
        emojis.forEach { (emoji, mine) ->
            Box(
                Modifier.press({ onPick(emoji) }, CircleShape).semantics {
                    contentDescription = "React with $emoji"
                    selected = mine
                }.size(48.dp).background(if (mine) colors.info.fill else colors.track, CircleShape).then(if (mine) Modifier.border(1.5.dp, colors.accent, CircleShape) else Modifier),
                Alignment.Center,
            ) { Glyph(emoji, 23.dp) }
        }
        if (onMore != null) {
            Box(
                Modifier.press(onMore, CircleShape).semantics { contentDescription = "More emoji" }.size(48.dp).background(colors.track, CircleShape),
                Alignment.Center,
            ) { Icon(Icons.Plus, null, Modifier.size(20.dp), tint = colors.text2) }
        }
    }
}

/** An emoji as a picture: as large as it is, whatever the size of the letters. */
@Composable
private fun Glyph(emoji: String, size: Dp) {
    val own = ownName(emoji)?.let { LocalOwnEmoji.current[it] }
    if (own != null) return OwnPicture(own, Modifier.size(size * 1.2f))
    val letters = with(LocalDensity.current) { size.toSp() }
    Text(emoji, Modifier.clearAndSetSemantics { }, fontSize = letters, lineHeight = letters)
}

/** The emoji this person uses most, once they are known. */
@Composable
internal fun oftenUsed(): List<String> {
    val loomis = LocalActions.current.loomis
    val often by produceState(emptyList<String>()) {
        value = loomis.call(Call.OftenUsed).read(ListSerializer(String.serializer())).orEmpty()
    }
    return often
}

/** Every emoji: by name, by group, in the skin tone that is chosen here once for all. The workspace's [own] come first where they show. */
@Composable
internal fun EmojiSheet(title: String, onPick: (String) -> Unit, own: Boolean = false, onClosed: () -> Unit) {
    val ours = if (own) LocalOwnEmoji.current.keys.toList() else emptyList()
    val loomis = LocalActions.current.loomis
    val haptics = LocalHaptics.current
    val still = LocalReducedMotion.current
    val scope = rememberCoroutineScope()
    val query = rememberTextFieldState()
    val grid = rememberLazyGridState()
    val book by loomis.emoji.collectAsStateWithLifecycle()
    val used = oftenUsed()
    var error by remember { mutableStateOf<String?>(null) }
    var toning by remember { mutableStateOf(false) }
    var asked by remember { mutableStateOf<Tone?>(null) }
    LaunchedEffect(asked) {
        error = loomis.readEmoji(asked)
    }
    val words = query.text.trim().toString()
    val found by produceState<List<Emoji>?>(null, words, book?.tone) {
        if (words.isEmpty()) {
            value = null
            return@produceState
        }
        delay(60)
        value = loomis.call(Call.FindEmoji(words)).read(ListSerializer(Emoji.serializer())).orEmpty().filter { own || ownName(it.glyph) == null }
    }
    Sheet(title, onClosed) { close ->
        val pick = { emoji: String ->
            haptics.tick()
            onPick(emoji)
            close()
        }
        Row(Modifier.padding(start = 20.dp, end = 12.dp, bottom = 6.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            SoftField(query, "Search emoji", Modifier.weight(1f), one = true)
            val tone = book?.tone ?: Tone.None
            Box(
                Modifier.press({ toning = !toning }, CircleShape).semantics { contentDescription = "Skin tone, ${tone.title}" }.size(48.dp),
                Alignment.Center,
            ) { Glyph(tone.hand, 24.dp) }
        }
        if (toning) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 6.dp), Arrangement.SpaceBetween) {
                Tone.entries.forEach { tone ->
                    val on = tone == book?.tone
                    Box(
                        Modifier.press({ haptics.tick(); asked = tone; toning = false }, CircleShape).semantics {
                            contentDescription = tone.title
                            selected = on
                        }.size(48.dp).background(if (on) LoomisTheme.colors.info.fill else Clear, CircleShape),
                        Alignment.Center,
                    ) { Glyph(tone.hand, 25.dp) }
                }
            }
        }
        // As tall as it gets from the start, so nothing jumps while someone types.
        Box(Modifier.height(420.dp)) {
            val all = book
            val hits = found
            if (all == null) {
                error?.let { Trouble(it, Modifier.padding(20.dp)) } ?: Loading()
                return@Box
            }
            if (words.isNotEmpty()) {
                if (hits?.isEmpty() == true) Quiet("Nothing matches “$words”.", Modifier.padding(22.dp), 15f)
                LazyVerticalGrid(GridCells.Adaptive(48.dp), contentPadding = PaddingValues(start = 14.dp, end = 14.dp, bottom = 22.dp)) {
                    items(hits.orEmpty(), key = { it.glyph }) { Cell(it.glyph, it.name, pick) }
                }
                return@Box
            }
            val names = remember(all) { all.groups.associate { group -> group.name to group.emoji } }
            val often = used.ifEmpty { all.often }.take(OFTEN_SHOWN)
            // Where each group begins in the grid: a heading, then its emoji.
            val starts = remember(all, often.size, ours.size) {
                var at = 0
                (listOf(OWN to ours.size, OFTEN to often.size).filter { it.first == OFTEN || it.second > 0 } + all.groups.map { it.name to it.emoji.size }).map { (name, size) -> (name to at).also { at += size + 1 } }
            }
            val here by remember(starts) { derivedStateOf { starts.last { it.second <= grid.firstVisibleItemIndex }.first } }
            LazyVerticalGrid(GridCells.Adaptive(48.dp), Modifier.padding(top = 50.dp), grid, PaddingValues(start = 14.dp, end = 14.dp, bottom = 22.dp)) {
                starts.forEach { (name) ->
                    item(name, { GridItemSpan(maxLineSpan) }) { Quiet(name, Modifier.padding(start = 8.dp, top = 10.dp, bottom = 4.dp), 13.5f) }
                    when (name) {
                        OWN -> items(ours) { Cell(":$it:", it.replace('_', ' '), pick) }
                        OFTEN -> items(often) { Cell(it, it, pick) }
                        else -> items(names.getValue(name)) { Cell(it.glyph, it.name, pick) }
                    }
                }
            }
            LazyRow(contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                items(starts, key = { it.first }) { (name, at) ->
                    ChipButton(name, name == here, { scope.launch { if (still) grid.scrollToItem(at) else grid.animateScrollToItem(at) } })
                }
            }
        }
    }
}

@Composable
private fun Cell(glyph: String, name: String, onPick: (String) -> Unit) =
    Box(Modifier.press({ onPick(glyph) }, CircleShape).semantics { contentDescription = name }.size(48.dp), Alignment.Center) { Glyph(glyph, 28.dp) }
