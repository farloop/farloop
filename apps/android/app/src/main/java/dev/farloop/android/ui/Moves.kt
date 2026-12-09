package dev.farloop.android.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.ExperimentalAnimationApi
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import kotlinx.coroutines.flow.collectLatest

// How everything but the loop moves: decision 037's `move`, `swap`, `reveal` and `press`.
// None of it bounces, none of it keeps a tap waiting, and with animations removed in the
// system settings all of it happens at once (the times of `Motion` are then nothing).
// The loop's own motion is in Track.kt.

// MARK: move

/**
 * The stage a composable belongs to, and the stage that one is part of (the scanner's
 * stages are inside the scanner's screen). Null where there is none.
 */
private class Entering(val stage: AnimatedVisibilityScope, val outer: Entering?, val still: Boolean = false)

private val LocalEntering = compositionLocalOf<Entering?> { null }

/**
 * One stage of a screen replacing another: `move`. What leaves fades out in 120 ms. What
 * enters fades in over 280 ms, and what is [rises] in it comes up 8 while it does.
 *
 * Two states with the same [key] are one stage: what it shows changes in place. The stage
 * that is there when this first appears is simply there. While [still], one stage takes
 * another's place at once: the app is still behind its launch screen, and whatever it
 * comes out on should be simply there too.
 */
@Composable
internal fun <T> Stages(state: T, key: (T) -> Any?, modifier: Modifier = Modifier, still: Boolean = false, content: @Composable (T) -> Unit) {
    AnimatedContent(
        targetState = state,
        modifier = modifier,
        contentKey = key,
        transitionSpec = {
            if (still) EnterTransition.None togetherWith ExitTransition.None else fadeIn(Motion.enter()) togetherWith fadeOut(Motion.leave())
        },
        label = "stage",
    ) { shown ->
        CompositionLocalProvider(LocalEntering provides Entering(this, LocalEntering.current, still)) { content(shown) }
    }
}

/**
 * For what a stage says and offers, not its background: it rises 8 while its stage fades
 * in. A background that reaches the edges (the camera) only fades.
 */
@Composable
internal fun Modifier.rises(): Modifier {
    val rise = with(LocalDensity.current) { Motion.Rise.roundToPx() }
    var risen = this
    var entering = LocalEntering.current
    // Whichever of its stages is coming in carries it; one that already stands does nothing.
    while (entering != null) {
        if (!entering.still) {
            risen = with(entering.stage) { risen.animateEnterExit(enter = slideInVertically(Motion.enter()) { rise }, exit = ExitTransition.None, label = "rise") }
        }
        entering = entering.outer
    }
    return risen
}

// MARK: swap

/**
 * Words, a number or a sign replaced in place: `swap`, a cross-fade of 200 ms in which
 * the old one is gone by the middle. Where the new one takes more or less room, the room
 * changes with `reveal` and what is under it slides to its new place. A screen reader is
 * given the new one only.
 */
@OptIn(ExperimentalAnimationApi::class)
@Composable
internal fun <T> Swap(state: T, modifier: Modifier = Modifier, alignment: Alignment = Alignment.TopStart, content: @Composable (T) -> Unit) {
    AnimatedContent(
        targetState = state,
        modifier = modifier,
        transitionSpec = {
            fadeIn(Motion.swap()) togetherWith fadeOut(Motion.swapOut()) using SizeTransform(clip = false) { _, _ -> Motion.reveal() }
        },
        contentAlignment = alignment,
        label = "swap",
    ) { shown ->
        val leaving = transition.targetState == EnterExitState.PostExit
        Box(if (leaving) Modifier.clearAndSetSemantics {} else Modifier) { content(shown) }
    }
}

// MARK: reveal

/** A block coming in: its room opens from the top over 320 ms, and it fades in while it rises 8. */
@Composable
private fun revealIn(): EnterTransition {
    val rise = with(LocalDensity.current) { Motion.Rise.roundToPx() }
    return expandVertically(Motion.reveal(), expandFrom = Alignment.Top) + fadeIn(Motion.reveal()) + slideInVertically(Motion.reveal()) { rise }
}

/** A block going: it only fades, and faster, while its room closes and what is under it slides up. */
private fun revealOut(): ExitTransition = fadeOut(Motion.leave()) + shrinkVertically(Motion.reveal(), shrinkTowards = Alignment.Top)

/**
 * A block that appears or leaves inside a screen: `reveal`. Nothing under it jumps. One
 * that is there when the screen opens is simply there.
 */
@Composable
internal fun Reveal(visible: Boolean, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    AnimatedVisibility(visible, modifier, enter = revealIn(), exit = revealOut(), label = "reveal") { content() }
}

/** The same for a block that shows [value]: while it leaves, it goes on showing the last one. */
@Composable
internal fun <T : Any> Reveal(value: T?, modifier: Modifier = Modifier, content: @Composable (T) -> Unit) {
    val last = remember { arrayOfNulls<Any>(1) }
    if (value != null) last[0] = value
    Reveal(value != null, modifier) {
        @Suppress("UNCHECKED_CAST")
        (last[0] as T?)?.let { content(it) }
    }
}

/** One row of [Rows]: what it shows, and whether it is coming, staying or going. */
private class Row<T>(val key: Any, var item: T, val shown: MutableTransitionState<Boolean>) {
    var leaving = false

    /** No row that stays is above it: it has no divider. */
    var first = false
    val gone get() = shown.isIdle && !shown.currentState
}

/**
 * The rows of a list, in a column: a new one opens its room and fades in, one that is no
 * longer in [items] fades and gives its room up, and the rows under it slide (`reveal`).
 * Those in the list when it is first shown are simply there.
 *
 * [content] is told whether a row is the first of those that stay, so that it can leave
 * out its divider; that too is revealed and taken away, not cut.
 */
@Composable
internal fun <T> Rows(items: List<T>, key: (T) -> Any, content: @Composable (item: T, first: Boolean) -> Unit) {
    val rows = remember { ArrayList<Row<T>>().apply { items.forEach { add(Row(key(it), it, MutableTransitionState(true))) } } }
    rows.take(items, key)
    for (row in rows.toList()) {
        key(row.key) {
            // Read here, so that a change of either is seen by what draws the row.
            val item = row.item
            val first = row.first
            AnimatedVisibility(row.shown, enter = revealIn(), exit = revealOut(), label = "row") {
                Column { content(item, first) }
            }
        }
    }
}

/** Brings the rows in line with [items]: new ones come in at their place, missing ones stay where they were until they have left. */
private fun <T> ArrayList<Row<T>>.take(items: List<T>, key: (T) -> Any) {
    val order = items.map(key)
    val wanted = order.toHashSet()
    val known = associateBy { it.key }
    val next = ArrayList<Row<T>>(size + items.size)
    val placed = HashSet<Any>()
    var cursor = 0
    fun place(upTo: Any?) {
        while (cursor < order.size) {
            val at = order[cursor]
            val item = items[cursor]
            cursor++
            if (placed.add(at)) {
                val row = known[at] ?: Row(at, item, MutableTransitionState(false))
                row.item = item
                row.leaving = false
                row.shown.targetState = true
                next += row
            }
            if (at == upTo) break
        }
    }
    for (row in this) {
        if (row.key in wanted) {
            if (row.key !in placed) place(upTo = row.key)
        } else {
            row.leaving = true
            row.shown.targetState = false
            if (!row.gone) next += row
        }
    }
    place(upTo = null)
    clear()
    addAll(next)
    var above = false
    for (row in this) {
        if (row.leaving) continue
        row.first = !above
        above = true
    }
}

// MARK: press

/**
 * How far a control is pressed, from 0 to 1: `press`, 120 ms in and 220 ms out. A quick
 * tap is still seen: the way in is finished before the way out starts.
 */
@Composable
internal fun pressAmount(source: InteractionSource): State<Float> {
    val pressed = source.collectIsPressedAsState()
    val amount = remember { Animatable(0f) }
    LaunchedEffect(source) {
        var down = false
        snapshotFlow { pressed.value }.collectLatest { now ->
            if (now) {
                down = true
                amount.animateTo(1f, Motion.pressIn())
            } else if (down) {
                down = false
                val left = if (Motion.removed) 0 else (Motion.PRESS_IN * (1f - amount.value)).toInt()
                if (left > 0) amount.animateTo(1f, tween(left, easing = EaseOut))
                amount.animateTo(0f, Motion.pressOut())
            }
        }
    }
    return amount.asState()
}
