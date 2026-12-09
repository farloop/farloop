package dev.farloop.android.ui

import android.os.SystemClock
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.AnimationVector1D
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalLocale
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import dev.farloop.android.R
import kotlin.math.PI
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch

/**
 * The loop track: the one part of the design that is Farloop's own. A sign-in leaves the
 * computer, goes far, and comes back to where it started, and this shows where it is.
 *
 * A stadium between two stations. The left station is always the computer, the right one
 * this phone. The upper edge is the way out, the lower edge the way back. Everything is
 * drawn here, from the numbers of docs/brand/concept/board.html (its `track()` function);
 * nothing is a stock progress component.
 */
internal enum class TrackState {
    /** In reach, nothing under way: both edges solid, the phone lit. */
    Idle,

    /** A sign-in is with the phone: the way back is dotted, the lit point has a halo. */
    Out,

    /** The result was sent and the computer has not answered: the way back grows from the right. */
    Returning,

    /** Signed in: both edges solid, a check on the computer. */
    Closed,

    /** Denied, expired, not signed in: the way back stays dotted, nothing is lit. */
    Ended,

    /** Out of reach: the line breaks off past the middle, the phone's ring is amber. */
    Broken,

    /** Not joined yet, or connecting: all dotted, the phone's ring dashed. */
    Pairing,
}

/** What is written under one end of the track: a name, and one line about it. */
internal class TrackEnd(val name: String, val detail: String = "", val warn: Boolean = false)

/** The measures of one size of track, as in `track()`. The stations sit [inset] from the sides. */
private class Measures(val radius: Dp, val line: Dp, val station: Dp, val inset: Dp, val above: Dp, val height: Dp)

/** As wide as the content, 60 high, line 3, stations of radius 9. */
private val Full = Measures(radius = 30.dp, line = 3.dp, station = 9.dp, inset = 12.dp, above = 12.dp, height = 84.dp)

/** For rows in lists: 58 wide, 20 high, line 2.3, stations of radius 4. */
private val Small = Measures(radius = 10.dp, line = 2.3.dp, station = 4.dp, inset = 7.dp, above = 12.dp, height = 46.dp)

/** Before the loop moves on a screen that is coming in: by then the screen has arrived, near enough. */
private const val ENTER_DELAY_MS = 300L

/** After the point starts to light, before its halo opens. */
private const val HALO_AFTER_MS = 150L

/**
 * How far the way back grows while the computer has not answered, and in what time: it
 * sets out fast and slows, since nobody knows how long the computer takes. Its answer
 * draws the rest.
 */
private const val RETURN_REACH = 0.9f
private const val RETURN_MS = 6000
private val ReturnCurve = CubicBezierEasing(0.1f, 0.7f, 0.2f, 1f)

/** One step of the dots that travel while this phone waits for the computer. */
private const val TRAVEL_MS = 900

/**
 * How far the way back had grown on the screen before. The screen that says how a sign-in
 * ended opens on the loop as it was, and this is where its lower edge had come to.
 */
private object Carried {
    var lower = 0f
}

/**
 * The track at full size, with the two ends named under it when [left] and [right] are given.
 *
 * [spoken] says the state in words: to a screen reader the track is one element. With
 * [expiresAt] (on the clock of `SystemClock.elapsedRealtime`) the [TrackState.Out] state
 * carries the time left on its lower edge.
 *
 * The track is the one thing in the app with motion of its own, and it moves the way the
 * iPhone app's does. When [state] changes while it is on screen, each part moves to its
 * new place: a line draws or withdraws, the point lights with a small spring, a ring or
 * the dots cross over. A track that appears shows its state as it stands, with two
 * exceptions. With [arrive], a request has just come in: the upper edge draws from the
 * computer to this phone, then the point lights and its halo opens. With [from], it opens
 * on that state and moves on to [state] from there: the loop that closes or stays open on
 * the screen that says how a sign-in ended, the first loop after pairing.
 *
 * With [searching] the dots travel round the loop: this phone is waiting for the computer.
 * [onLanded] is called at the moment a move shows how things ended: when the check springs
 * in on a closed loop, when the point goes out on one that stayed open.
 *
 * With animations removed in the system settings nothing draws, springs, breathes or
 * travels: a state is replaced by the next at once.
 */
@Composable
internal fun LoopTrack(
    state: TrackState,
    spoken: String,
    modifier: Modifier = Modifier,
    left: TrackEnd? = null,
    right: TrackEnd? = null,
    expiresAt: Long? = null,
    from: TrackState? = null,
    arrive: Boolean = false,
    searching: Boolean = false,
    onLanded: () -> Unit = {},
) {
    val seconds = if (expiresAt != null && state == TrackState.Out) secondsLeft(expiresAt) else null
    // A screen reader hears the minutes, not every second, and is told when the last minute starts.
    val urgent = seconds != null && seconds < 60
    val said = when {
        seconds == null -> spoken
        urgent -> spoken + " " + stringResource(R.string.time_left_soon)
        else -> spoken + " " + pluralStringResource(R.plurals.time_left_minutes, (seconds + 59) / 60, (seconds + 59) / 60)
    }
    // The computer is on the left and the phone on the right in every language.
    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
        Column(
            modifier
                .fillMaxWidth()
                .clearAndSetSemantics {
                    contentDescription = said
                    if (urgent) liveRegion = LiveRegionMode.Polite
                }
        ) {
            TrackDrawing(
                state,
                Full,
                seconds,
                from,
                arrive,
                searching,
                onLanded,
                Modifier
                    .fillMaxWidth()
                    .height(Full.height),
            )
            // The board's track stands 4 clear of what follows it, with labels (126 high) or without (86).
            if (left != null && right != null) Labels(left, right) else Spacer(Modifier.height(6.dp))
        }
    }
}

/** The small track of a row in a list: idle, broken or pairing, without labels. The row's text says the state. */
@Composable
internal fun SmallTrack(state: TrackState, modifier: Modifier = Modifier) {
    TrackDrawing(state, Small, null, null, false, false, {}, modifier.size(58.dp, Small.height))
}

/** A name in ink over one line in the secondary colour, under each end. */
@Composable
private fun Labels(left: TrackEnd, right: TrackEnd) {
    Row(
        Modifier
            .fillMaxWidth()
            // The name's baseline comes 30 under the lower edge, as on the board.
            .padding(start = 2.dp, end = 2.dp, top = 5.dp, bottom = 7.dp)
    ) {
        Column(Modifier.weight(1f)) { Label(left, Alignment.TopStart) }
        Spacer(Modifier.width(16.dp))
        Column(horizontalAlignment = Alignment.End) { Label(right, Alignment.TopEnd) }
    }
}

/** When what is said under an end changes ("in reach", "out of reach") the words cross over: `swap`. */
@Composable
private fun Label(end: TrackEnd, alignment: Alignment) {
    Swap(end.name, alignment = alignment) { name ->
        Text(name, style = Type.trackName, color = palette.ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    Swap(end.detail to end.warn, alignment = alignment) { (detail, warn) ->
        // Kept when empty, so the track is as tall with one line as with two.
        Text(detail.ifEmpty { " " }, style = Type.trackDetail, color = if (warn) palette.amber else palette.ink2, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The seconds a request has left, ticking with the clock. */
@Composable
private fun secondsLeft(expiresAt: Long): Int {
    fun millisLeft() = (expiresAt - SystemClock.elapsedRealtime()).coerceAtLeast(0)
    val seconds by produceState(((millisLeft() + 999) / 1000).toInt(), expiresAt) {
        while (true) {
            val left = millisLeft()
            value = ((left + 999) / 1000).toInt()
            if (left <= 0) break
            // Until the next second ticks over.
            delay((left - 1) % 1000 + 1)
        }
    }
    return seconds
}

// MARK: What is drawn in a state

/**
 * One state as numbers, each of which can move by itself. The lines are shares of an edge
 * on which 0.5 is the place the loop breaks off when the phone is out of reach, whatever
 * the track's width.
 */
private class Look(state: TrackState) {
    /** How far the upper edge is a line, from the computer. */
    var top = 1f

    /** The part of the lower edge that is a line, counted from the phone. */
    var lowFrom = 0f
    var lowTo = 1f
    var topDots = 0f
    var lowDots = 0f

    /** 1 when the dots are those of the broken loop, which start past its break. */
    var mix = 0f
    var leftRing = 1f

    /** The phone's station as a ring: in ink, in amber, or dashed. */
    var rightInk = 0f
    var rightAmber = 0f
    var rightDashed = 0f

    /** The lit point at the phone's end, and its halo. */
    var lit = 0f
    var halo = 0f

    /** The disc with a check where the loop started. */
    var check = 0f

    /** The time left, on the lower edge. */
    var pill = 0f

    init {
        when (state) {
            TrackState.Idle -> lit = 1f
            TrackState.Out -> {
                lowTo = 0f
                lowDots = 1f
                lit = 1f
                halo = 1f
                pill = 1f
            }
            TrackState.Returning -> {
                lowTo = 0f
                lowDots = 1f
                lit = 1f
            }
            TrackState.Closed -> {
                leftRing = 0f
                rightInk = 1f
                check = 1f
            }
            TrackState.Ended -> {
                lowTo = 0f
                lowDots = 1f
                rightInk = 1f
            }
            TrackState.Broken -> {
                top = 0.5f
                lowFrom = 0.5f
                topDots = 1f
                lowDots = 1f
                mix = 1f
                rightAmber = 1f
            }
            TrackState.Pairing -> {
                top = 0f
                lowTo = 0f
                topDots = 1f
                lowDots = 1f
                rightDashed = 1f
            }
        }
    }
}

private typealias Part = Animatable<Float, AnimationVector1D>

/** A part goes to its place, unless it is there. */
private suspend fun Part.go(target: Float, spec: AnimationSpec<Float>) {
    if (value != target) animateTo(target, spec)
}

/**
 * The track as it is drawn now: every part of a [Look] as a value that moves, and the
 * moves from one state to the next. The moves are those of the iPhone app's track (its
 * `begin()` and `move(to:)`), timed with the tokens of [Motion]: a line with `draw`, the
 * point and the check with `light`, what only changes its look with `swap`.
 *
 * Two things are done differently from the iPhone app. A loop that goes from all dots to
 * broken grows its lower line out of the computer's station, where the iPhone app lets a
 * loose piece of line travel along the edge. And a point that lights at the end of a line
 * waits until the line has reached it.
 */
private class Loop(first: Look, var at: TrackState) {
    val top = Animatable(first.top)
    val lowFrom = Animatable(first.lowFrom)
    val lowTo = Animatable(first.lowTo)
    val topDots = Animatable(first.topDots)
    val lowDots = Animatable(first.lowDots)
    val mix = Animatable(first.mix)
    val leftRing = Animatable(first.leftRing)
    val rightInk = Animatable(first.rightInk)
    val rightAmber = Animatable(first.rightAmber)
    val rightDashed = Animatable(first.rightDashed)
    val lit = Animatable(first.lit)
    val halo = Animatable(first.halo)
    val check = Animatable(first.check)
    val pill = Animatable(first.pill)

    /** The halo's breathing, 0 to 1 and back, and how far the travelling dots are into their step. */
    val breath = Animatable(0f)
    val travel = Animatable(0f)

    /** Everything at its place in [state], at once. */
    suspend fun set(state: TrackState) {
        at = state
        snap(Look(state).also { if (state == TrackState.Returning) it.lowTo = RETURN_REACH })
    }

    private suspend fun snap(look: Look) {
        top.snapTo(look.top)
        lowFrom.snapTo(look.lowFrom)
        lowTo.snapTo(look.lowTo)
        topDots.snapTo(look.topDots)
        lowDots.snapTo(look.lowDots)
        mix.snapTo(look.mix)
        leftRing.snapTo(look.leftRing)
        rightInk.snapTo(look.rightInk)
        rightAmber.snapTo(look.rightAmber)
        rightDashed.snapTo(look.rightDashed)
        lit.snapTo(look.lit)
        halo.snapTo(look.halo)
        check.snapTo(look.check)
        pill.snapTo(look.pill)
    }

    /** Parts that only change their look cross over together: `swap`. */
    private fun CoroutineScope.fade(vararg parts: Pair<Part, Float>) {
        for ((part, target) in parts) if (part.value != target) launch { part.animateTo(target, Motion.swap()) }
    }

    /**
     * A request has come in: the way out draws from the computer to this phone, then the
     * point lights up and its halo opens around it.
     */
    suspend fun arrive() = coroutineScope {
        top.go(1f, Motion.draw())
        launch { lit.animateTo(1f, Motion.light()) }
        delay(HALO_AFTER_MS)
        halo.go(1f, Motion.open())
    }

    /** From whatever is drawn now to [to]. [landed] is called when the move shows how things ended. */
    suspend fun move(to: TrackState, landed: () -> Unit) {
        val look = Look(to)
        at = to
        // A line that is not there yet has no place. It grows out of a station: the
        // computer's when the loop is broken, the phone's otherwise.
        val growsFromComputer = look.lowFrom > 0f
        if (lowTo.value <= lowFrom.value) {
            val station = if (growsFromComputer) 1f else 0f
            lowFrom.snapTo(station)
            lowTo.snapTo(station)
        }
        coroutineScope {
            when {
                to == TrackState.Closed -> {
                    // The way back draws from the phone to the computer, then the check
                    // springs in where the loop started.
                    fade(halo to 0f, pill to 0f, topDots to 0f, rightAmber to 0f, rightDashed to 0f)
                    launch { top.go(1f, Motion.draw(closing = true)) }
                    launch { lowFrom.go(0f, Motion.draw(closing = true)) }
                    lowTo.go(1f, Motion.draw(closing = true))
                    landed()
                    launch { check.animateTo(1f, Motion.light()) }
                    fade(leftRing to 0f, lit to 0f, rightInk to 1f, lowDots to 0f)
                }
                to == TrackState.Returning -> {
                    fade(
                        topDots to 0f, lowDots to 1f, mix to 0f, leftRing to 1f, rightInk to 0f, rightAmber to 0f, rightDashed to 0f,
                        halo to 0f, check to 0f, pill to 0f,
                    )
                    launch { top.go(1f, Motion.draw()) }
                    launch { lowFrom.go(0f, Motion.draw()) }
                    launch { if (lit.value < 1f) lit.animateTo(1f, Motion.light()) }
                    // The line that waits for the computer's answer.
                    lowTo.go(RETURN_REACH, tween(RETURN_MS, easing = ReturnCurve))
                }
                to == TrackState.Idle && top.value < 0.25f -> {
                    // Joined: the loop closes for the first time, out and back.
                    fade(halo to 0f, pill to 0f, check to 0f, leftRing to 1f)
                    launch { lowFrom.go(0f, Motion.draw()) }
                    top.go(1f, Motion.draw())
                    topDots.snapTo(0f)
                    launch { lit.animateTo(1f, Motion.light()) }
                    fade(rightInk to 0f, rightAmber to 0f, rightDashed to 0f)
                    lowTo.go(1f, Motion.draw())
                    lowDots.snapTo(0f)
                }
                else -> {
                    if (to == TrackState.Ended) landed()
                    // A line that goes withdraws into the station it still holds on to.
                    val goes = look.lowTo <= look.lowFrom
                    val intoComputer = goes && lowFrom.value > 0.01f
                    val lines = listOf(
                        launch { top.go(look.top, Motion.settle()) },
                        launch { lowFrom.go(if (intoComputer) 1f else look.lowFrom, Motion.settle()) },
                        launch { lowTo.go(if (intoComputer) 1f else look.lowTo, Motion.settle()) },
                    )
                    // Dots a line is about to cover are covered by it; the others cross over.
                    val coversTop = look.topDots == 0f && look.top >= top.value
                    val coversLow = look.lowDots == 0f
                    if (!coversTop) fade(topDots to look.topDots)
                    if (!coversLow) fade(lowDots to look.lowDots)
                    if (look.topDots > 0f || look.lowDots > 0f) fade(mix to look.mix)
                    fade(leftRing to look.leftRing, halo to look.halo, check to look.check, pill to look.pill)
                    if (look.lit > lit.value) {
                        // The point lights when the line has reached it.
                        lines.joinAll()
                        launch { lit.animateTo(look.lit, Motion.light()) }
                    } else {
                        fade(lit to look.lit)
                    }
                    fade(rightInk to look.rightInk, rightAmber to look.rightAmber, rightDashed to look.rightDashed)
                }
            }
        }
        // Where every part has come to rest is exactly the state, as it is drawn when a screen opens on it.
        if (to != TrackState.Returning) snap(look)
    }
}

/** The track, drawn, with the motion that belongs to it. */
@Composable
private fun TrackDrawing(
    state: TrackState,
    measures: Measures,
    seconds: Int?,
    from: TrackState?,
    arrive: Boolean,
    searching: Boolean,
    onLanded: () -> Unit,
    modifier: Modifier,
) {
    val colors = palette
    val still = reducedMotion()
    val full = measures === Full
    // A request that has just come in. One that is back after a try, or has a state to
    // open on, does not arrive.
    val arrives = arrive && state == TrackState.Out && from == null
    val loop = remember {
        val first = Look(if (still) state else from ?: state)
        when {
            still -> if (state == TrackState.Returning) first.lowTo = RETURN_REACH
            arrives -> {
                first.top = 0f
                first.lit = 0f
                first.halo = 0f
            }
            from != null -> {
                // The time left belonged to the screen before.
                first.pill = 0f
                if (from == TrackState.Returning) first.lowTo = Carried.lower
            }
        }
        Loop(first, from ?: state)
    }
    val landed by rememberUpdatedState(onLanded)
    val opened = remember { booleanArrayOf(false) }
    LaunchedEffect(state, still) {
        val first = !opened[0]
        opened[0] = true
        val moves = loop.at != state
        when {
            still -> {
                loop.set(state)
                if (moves && (state == TrackState.Closed || state == TrackState.Ended)) landed()
            }
            first && arrives -> {
                delay(ENTER_DELAY_MS)
                loop.arrive()
            }
            moves -> {
                if (first) delay(ENTER_DELAY_MS)
                loop.move(state) { landed() }
            }
            // The line that waits goes on waiting on a screen that opens on it.
            state == TrackState.Returning -> loop.move(state) {}
        }
    }
    // While a sign-in is with the phone the halo breathes, 2.4 seconds a cycle. Nothing
    // runs while nothing happens: it stops with the state, and never starts with
    // animations removed.
    LaunchedEffect(state == TrackState.Out, still) {
        if (state == TrackState.Out && !still) {
            loop.breath.animateTo(1f, infiniteRepeatable(Motion.breathe(), RepeatMode.Reverse))
        } else {
            loop.breath.go(0f, Motion.swap())
        }
    }
    // While this phone waits for the computer the dots travel round the loop.
    LaunchedEffect(searching, still) {
        if (searching && !still) {
            loop.travel.animateTo(1f, infiniteRepeatable(tween(TRAVEL_MS, easing = LinearEasing)))
        } else {
            loop.travel.snapTo(0f)
        }
    }

    val measurer = rememberTextMeasurer()
    val locale = LocalLocale.current.platformLocale
    // The time goes on showing its last value while it fades with the state it belonged to.
    val kept = remember { arrayOfNulls<Int>(1) }
    if (seconds != null) kept[0] = seconds
    val shown = seconds ?: kept[0]
    val time = shown?.let { measurer.measure(stringResource(R.string.time_left, String.format(locale, "%d:%02d", it / 60, it % 60)), Type.time) }
    // A digit that changes rolls: the new one comes down into its place as the old one
    // leaves it (`swap`). The figures are of one width, so nothing around them shifts.
    val times = remember { arrayOfNulls<TextLayoutResult>(2) }
    if (times[0]?.layoutInput?.text != time?.layoutInput?.text) {
        times[1] = times[0]
        times[0] = time
    }
    val before = times[1]
    val roll = remember(time?.layoutInput?.text) { Animatable(if (before != null && time != null && !still) 0f else 1f) }
    LaunchedEffect(roll) { roll.go(1f, Motion.swap()) }
    // Under one minute the time is amber.
    val timeColor = animateColorAsState(if (shown != null && shown < 60) colors.amber else colors.ink, Motion.swap(), label = "time")

    Spacer(
        modifier.drawWithCache {
            val shapes = Shapes(size, measures, this)
            onDrawBehind {
                if (full && loop.at == TrackState.Returning) Carried.lower = loop.lowTo.value
                drawTrack(shapes, loop, colors, searching, time, before, roll.value, timeColor.value)
            }
        }
    )
}

/** The paths of a track of one size, in pixels, each with the means to draw a part of it. */
private class Shapes(size: Size, m: Measures, density: Density) {
    val r = with(density) { m.radius.toPx() }
    val line = with(density) { m.line.toPx() }
    val station = with(density) { m.station.toPx() }
    val x0 = with(density) { m.inset.toPx() }
    val x1 = size.width - x0
    val y = with(density) { m.above.toPx() } + r

    /** Where the line breaks off when the phone is out of reach. */
    val cut = x0 + (x1 - x0) * 0.55f

    /** Dots are round: a dash of nearly nothing, then three times the line's thickness. */
    val dotStart = with(density) { 0.05.dp.toPx() }
    val dotPeriod = line * 3 + with(density) { 0.1.dp.toPx() }

    /** The dashes of the ring that is not joined yet. */
    val dashes: PathEffect = with(density) { PathEffect.dashPathEffect(floatArrayOf(2.5.dp.toPx(), 4.dp.toPx())) }

    /** One unit of the check's 24 grid, drawn 22 wide, and the 4 the closed loop's disc stands in from its station. */
    val checkUnit = with(density) { 22.dp.toPx() } / 24f
    val discShift = with(density) { 4.dp.toPx() }
    val litExtra = with(density) { 0.5.dp.toPx() }
    val pillWidth = with(density) { 88.dp.toPx() }
    val pillHeight = with(density) { 24.dp.toPx() }
    val pillPad = with(density) { 12.dp.toPx() }
    val margin = with(density) { 28.dp.toPx() }

    private val leftArc = Rect(x0, y - r, x0 + 2 * r, y + r)
    private val rightArc = Rect(x1 - 2 * r, y - r, x1, y + r)

    /** The way out: from the computer over the top to the phone. */
    val upper = Path().apply {
        moveTo(x0, y)
        arcTo(leftArc, 180f, 90f, false)
        lineTo(x1 - r, y - r)
        arcTo(rightArc, 270f, 90f, false)
    }

    /** The way back: from the phone along the bottom to the computer. */
    val lower = Path().apply {
        moveTo(x1, y)
        arcTo(rightArc, 0f, 90f, false)
        lineTo(x0 + r, y + r)
        arcTo(leftArc, 90f, 90f, false)
    }

    val upperMeasure = PathMeasure().apply { setPath(upper, false) }
    val lowerMeasure = PathMeasure().apply { setPath(lower, false) }
    val upperLength = upperMeasure.length
    val lowerLength = lowerMeasure.length

    /** How far along each edge the break is: a quarter circle, then the straight part to [cut]. */
    private val quarter = (PI / 2).toFloat() * r
    val cutUpper = (quarter + cut - x0 - r).coerceIn(0f, upperLength)
    val cutLower = (quarter + x1 - r - cut).coerceIn(0f, lowerLength)

    /** A share of an edge as a length along it: 0.5 is the break, 1 the whole edge. */
    fun upperAt(share: Float) = along(share, cutUpper, upperLength)
    fun lowerAt(share: Float) = along(share, cutLower, lowerLength)

    private fun along(share: Float, cut: Float, length: Float): Float {
        val at = share.coerceIn(0f, 1f)
        return if (at <= 0.5f) at * 2f * cut else cut + (at - 0.5f) * 2f * (length - cut)
    }
}

private fun DrawScope.drawTrack(
    s: Shapes,
    loop: Loop,
    colors: Palette,
    searching: Boolean,
    time: TextLayoutResult?,
    timeBefore: TextLayoutResult?,
    roll: Float,
    timeColor: Color,
) {
    val left = Offset(s.x0, s.y)
    val right = Offset(s.x1, s.y)
    val stroke = Stroke(s.line, cap = StrokeCap.Round, join = StrokeJoin.Round)
    // Where the lines end, as lengths along their edges.
    val topEnd = s.upperAt(loop.top.value)
    val lowFrom = s.lowerAt(loop.lowFrom.value)
    val lowTo = s.lowerAt(loop.lowTo.value)
    val pill = loop.pill.value.coerceIn(0f, 1f)

    /** The part of an edge between two lengths along it, as a line in ink. */
    fun solid(path: Path, measure: PathMeasure, from: Float, to: Float) {
        if (to <= from) return
        if (from <= 0f && to >= measure.length) {
            drawPath(path, colors.ink, style = stroke)
        } else {
            val part = Path()
            measure.getSegment(from, to, part, true)
            drawPath(part, colors.ink, style = stroke)
        }
    }

    // A dot that would touch a station is left out: nothing of the line shows at its rim.
    val clear = s.station + s.line

    /** One round dot at a length along an edge, unless the line is there. */
    fun dot(upper: Boolean, at: Float, alpha: Float) {
        if (alpha <= 0f) return
        if (upper) {
            if (at < topEnd || at > s.upperLength) return
        } else if (at > s.lowerLength || (lowTo > lowFrom && at >= lowFrom && at < lowTo)) {
            return
        }
        val place = (if (upper) s.upperMeasure else s.lowerMeasure).getPosition(at)
        val away = minOf((place - left).getDistance(), (place - right).getDistance())
        if (away < clear) return
        // A travelling dot grows as it sets out from a station and shrinks as it arrives at one.
        val size = if (searching) ((away - clear) / (0.45f * s.dotPeriod)).coerceIn(0f, 1f) else 1f
        drawCircle(colors.ink3, s.line / 2 * size, place, alpha)
    }

    val timePill = time?.let {
        val width = maxOf(s.pillWidth, it.size.width + 2 * s.pillPad)
        val height = maxOf(s.pillHeight, it.size.height + s.pillPad / 2)
        Rect(Offset(size.width / 2 - width / 2, s.y + s.r - height / 2), Size(width, height))
    }

    // The lines, in a layer of their own, so that what stands on them can be cut out of
    // them: the loop's line does not show through a station, nor behind the time.
    val canvas = drawContext.canvas
    canvas.saveLayer(Rect(-s.margin, -s.margin, size.width + s.margin, size.height + s.margin), Paint())
    val topDots = loop.topDots.value.coerceIn(0f, 1f)
    val lowDots = loop.lowDots.value.coerceIn(0f, 1f)
    val mix = loop.mix.value.coerceIn(0f, 1f)
    if (mix < 1f) {
        // The dots of the whole loop. They keep their places on an edge whatever part of
        // it is a line, and move along it only while they travel.
        val first = s.dotStart + if (searching) (loop.travel.value - 1f) * s.dotPeriod else 0f
        var at = first
        while (at <= s.upperLength) {
            if (at >= 0f) dot(true, at, topDots * (1f - mix))
            at += s.dotPeriod
        }
        at = first
        while (at <= s.lowerLength) {
            if (at >= 0f) dot(false, at, lowDots * (1f - mix))
            at += s.dotPeriod
        }
    }
    if (mix > 0f) {
        // The dots of the broken loop: from just past the break on the upper edge, round
        // the phone's end, to just before the break on the lower edge.
        val start = s.cutUpper + s.line * 3
        val onUpper = s.upperLength - start
        val whole = onUpper + s.cutLower - s.line * 3
        var at = s.dotStart
        while (at <= whole) {
            if (at <= onUpper) dot(true, start + at, topDots * mix) else dot(false, at - onUpper, lowDots * mix)
            at += s.dotPeriod
        }
    }
    solid(s.upper, s.upperMeasure, 0f, topEnd)
    solid(s.lower, s.lowerMeasure, lowFrom, lowTo)
    // A ring hides the line under it. The lit point and the check stand on the line's end.
    val leftHole = loop.leftRing.value.coerceIn(0f, 1f)
    val rightHole = maxOf(loop.rightInk.value, loop.rightAmber.value, loop.rightDashed.value).coerceIn(0f, 1f)
    if (leftHole > 0f) drawCircle(Color.Black, s.station, left, leftHole, blendMode = BlendMode.DstOut)
    if (rightHole > 0f) drawCircle(Color.Black, s.station, right, rightHole, blendMode = BlendMode.DstOut)
    if (timePill != null && pill > 0f) {
        // As the time fades, the dots behind it come through.
        drawRoundRect(Color.Black, timePill.topLeft, timePill.size, CornerRadius(timePill.height / 2), alpha = pill, blendMode = BlendMode.DstOut)
    }
    canvas.restore()

    if (time != null && timePill != null && pill > 0f) {
        drawTime(time, timeBefore, roll, timeColor, pill, Offset(timePill.center.x - time.size.width / 2f, timePill.center.y - time.size.height / 2f))
    }

    fun ring(center: Offset, color: Color, alpha: Float, dashed: Boolean = false) {
        if (alpha <= 0f) return
        drawCircle(color, s.station, center, alpha.coerceAtMost(1f), style = Stroke(s.line, pathEffect = if (dashed) s.dashes else null))
    }

    // The computer's station: a ring, or on a closed loop a disc with a white check.
    ring(left, colors.ink, loop.leftRing.value)
    val check = loop.check.value
    if (check > 0f) {
        val alpha = (check * 4f).coerceIn(0f, 1f)
        val center = Offset(s.x0 + s.discShift, s.y)
        drawCircle(colors.go, s.station * 1.9f * check, center, alpha)
        val unit = s.checkUnit * check
        val sign = Path().apply {
            moveTo(center.x - 7f * unit, center.y + 0.5f * unit)
            lineTo(center.x - 2.5f * unit, center.y + 5f * unit)
            lineTo(center.x + 7f * unit, center.y - 4.5f * unit)
        }
        drawPath(sign, Color.White, alpha, style = Stroke(2.8f * unit, cap = StrokeCap.Round, join = StrokeJoin.Round))
    }

    // This phone's station: a ring in ink, in amber or dashed, or the lit point, the one
    // thing in colour, with a halo that breathes while a sign-in is with the phone.
    ring(right, colors.ink, loop.rightInk.value)
    ring(right, colors.amber, loop.rightAmber.value)
    ring(right, colors.ink3, loop.rightDashed.value, dashed = true)
    val halo = loop.halo.value
    if (halo > 0f) {
        val breath = loop.breath.value
        drawCircle(colors.goSoft, s.station * 1.9f * halo * (1f + 0.2f * breath), right, halo.coerceAtMost(1f) * (1f - 0.5f * breath))
    }
    val lit = loop.lit.value
    if (lit > 0f) drawCircle(colors.go, (s.station + s.litExtra) * lit, right, (lit * 4f).coerceIn(0f, 1f))
}

/**
 * The time left. While a second ticks over ([roll] from 0 to 1) each figure that changes
 * rolls down: the old one leaves its place downwards as the new one comes into it from
 * above, both cut at the line. The rest of the text does not move.
 */
private fun DrawScope.drawTime(now: TextLayoutResult, before: TextLayoutResult?, roll: Float, color: Color, alpha: Float, topLeft: Offset) {
    if (before == null || roll >= 1f) {
        drawText(now, color, topLeft, alpha)
        return
    }
    val new = now.layoutInput.text.text
    val old = before.layoutInput.text.text
    if (new.length != old.length) {
        // A figure more or less (10:00 to 9:59): the two texts cross over as wholes.
        val center = topLeft + Offset(now.size.width / 2f, now.size.height / 2f)
        drawText(before, color, center - Offset(before.size.width / 2f, before.size.height / 2f), alpha * (1f - roll))
        drawText(now, color, topLeft, alpha * roll)
        return
    }
    val height = now.size.height.toFloat()
    val travel = height * 0.45f
    var start = 0
    while (start < new.length) {
        val same = new[start] == old[start]
        var end = start + 1
        while (end < new.length && (new[end] == old[end]) == same) end++
        // The run from start to end: the first and the last may draw past their boxes.
        val from = if (start == 0) -height else now.getBoundingBox(start).left
        val to = if (end == new.length) now.size.width + height else now.getBoundingBox(end - 1).right
        clipRect(topLeft.x + from, topLeft.y, topLeft.x + to, topLeft.y + height) {
            if (same) {
                drawText(now, color, topLeft, alpha)
            } else {
                translate(top = -travel * (1f - roll)) { drawText(now, color, topLeft, alpha * roll) }
                translate(top = travel * roll) { drawText(before, color, topLeft, alpha * (1f - roll)) }
            }
        }
        start = end
    }
}
