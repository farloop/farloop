package dev.farloop.android.ui

import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.EaseInOut
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.EaseInOutSine
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.SpringSpec
import androidx.compose.animation.core.TweenSpec
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.farloop.android.R

/**
 * Farloop's colour tokens: the "far loop" design language of docs/brand/concept. The iOS
 * and Mac apps use the same names and values. Far is pale and cool: the screen fades from
 * a sky at the top to warm paper at the bottom. There is one colour, [go], and it is only
 * for what is live. Buttons are ink. Nothing is taken from the wallpaper.
 */
@Immutable
class Palette(
    /** The top of the screen. */
    val sky: Color,
    /** The middle of the screen, at [midStop] of its height. */
    val mid: Color,
    val midStop: Float,
    /** The bottom of the screen. */
    val ground: Color,
    /** Text, the loop's line, primary buttons. */
    val ink: Color,
    /** Secondary text. */
    val ink2: Color,
    /** The dotted line, chevrons, what is disabled. */
    val ink3: Color,
    /** The label on a primary button. */
    val onInk: Color,
    /** Cards. */
    val surface: Color,
    /** Chips, secondary pills. */
    val tonal: Color,
    /** Dividers inside a card. */
    val hairline: Color,
    /** The lit point, and success. */
    val go: Color,
    /** The halo around the lit point, the success badge. */
    val goSoft: Color,
    /** Out of reach, and the last minute of a request. */
    val amber: Color,
    /** The warning box. */
    val amberSoft: Color,
    /** Destructive actions as text, and what failed. */
    val red: Color,
) {
    /** The one background of every screen: sky, mid, ground, from the top edge to the bottom edge. */
    val backdrop: Brush = Brush.verticalGradient(0f to sky, midStop to mid, 1f to ground)

    /** A card's colour as it looks over the middle of the screen, opaque: for what floats over a scrim. */
    val raised: Color = surface.compositeOver(mid)

    /** The badge of a sign-in that failed. */
    val redSoft: Color = red.copy(alpha = 0.14f)
}

private val Ink = Color(0xFF14161A)

private val LightPalette = Palette(
    sky = Color(0xFFE3EAF1),
    mid = Color(0xFFEEEDE8),
    midStop = 0.46f,
    ground = Color(0xFFF6F1E7),
    ink = Ink,
    ink2 = Color(0xFF575C64),
    ink3 = Color(0xFF9AA0A8),
    onInk = Color(0xFFF6F1E7),
    surface = Color.White.copy(alpha = 0.62f),
    tonal = Ink.copy(alpha = 0.07f),
    hairline = Ink.copy(alpha = 0.09f),
    go = Color(0xFF00A865),
    goSoft = Color(0xFF00A865).copy(alpha = 0.16f),
    amber = Color(0xFFA86200),
    amberSoft = Color(0xFFD68A00).copy(alpha = 0.16f),
    red = Color(0xFFC2331F),
)

private val DarkPalette = Palette(
    sky = Color(0xFF0B1220),
    mid = Color(0xFF111318),
    midStop = 0.5f,
    ground = Color(0xFF17130E),
    ink = Color(0xFFF2EFE8),
    ink2 = Color(0xFFA7A9AD),
    ink3 = Color(0xFF62666C),
    onInk = Ink,
    surface = Color.White.copy(alpha = 0.065f),
    tonal = Color.White.copy(alpha = 0.1f),
    hairline = Color.White.copy(alpha = 0.09f),
    go = Color(0xFF2FD08A),
    goSoft = Color(0xFF2FD08A).copy(alpha = 0.2f),
    amber = Color(0xFFF0B04A),
    amberSoft = Color(0xFFF0B04A).copy(alpha = 0.18f),
    red = Color(0xFFFF7A63),
)

private val LocalPalette = staticCompositionLocalOf { LightPalette }

/** True while the person has animations turned off in the system settings ("Remove animations"). */
internal val LocalStill = staticCompositionLocalOf { false }

/** The system's "Remove animations" setting, followed while the app is open. */
@Composable
private fun animationsRemoved(): Boolean {
    val resolver = LocalContext.current.contentResolver
    fun read() = Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    val removed by produceState(read(), resolver) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                value = read()
            }
        }
        resolver.registerContentObserver(Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), false, observer)
        value = read()
        awaitDispose { resolver.unregisterContentObserver(observer) }
    }
    return removed
}

/** The tokens of the theme in use: `palette.ink`. */
internal val palette: Palette
    @Composable
    @ReadOnlyComposable
    get() = LocalPalette.current

/**
 * The same tokens under Material's names, for what Material components colour themselves:
 * the dialog, the text cursor and selection, ripples. Every role is one of the tokens, so
 * nothing of Material's own palette shows.
 */
private fun Palette.scheme(dark: Boolean): ColorScheme {
    val base = if (dark) darkColorScheme() else lightColorScheme()
    return base.copy(
        primary = ink,
        onPrimary = onInk,
        primaryContainer = tonal,
        onPrimaryContainer = ink,
        inversePrimary = onInk,
        secondary = ink,
        onSecondary = onInk,
        secondaryContainer = tonal,
        onSecondaryContainer = ink,
        tertiary = ink,
        onTertiary = onInk,
        tertiaryContainer = tonal,
        onTertiaryContainer = ink,
        error = red,
        onError = onInk,
        errorContainer = redSoft,
        onErrorContainer = red,
        background = mid,
        onBackground = ink,
        surface = raised,
        onSurface = ink,
        surfaceVariant = raised,
        onSurfaceVariant = ink2,
        surfaceTint = Color.Transparent,
        inverseSurface = ink,
        inverseOnSurface = onInk,
        outline = ink3,
        outlineVariant = hairline,
        scrim = Color.Black,
        surfaceBright = raised,
        surfaceDim = mid,
        surfaceContainerLowest = raised,
        surfaceContainerLow = raised,
        surfaceContainer = raised,
        surfaceContainerHigh = raised,
        surfaceContainerHighest = raised,
    )
}

/**
 * Light or dark with the system setting. Material's part is small: the colour roles above,
 * for the few components of its own the app uses. The type, the shapes and the loop track
 * are Farloop's.
 */
@Composable
fun FarloopTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val tokens = if (dark) DarkPalette else LightPalette
    val still = animationsRemoved()
    Motion.removed = still
    CompositionLocalProvider(LocalPalette provides tokens, LocalStill provides still) {
        MaterialTheme(colorScheme = tokens.scheme(dark), content = content)
    }
}

/**
 * Motion: the names and numbers of decision 037, the same in the iOS and Mac apps. One
 * thing has motion of its own, the loop: its line draws, its point lights, it closes.
 * Everything else only makes room: it fades and settles, quickly and without bounce.
 *
 * Times are in milliseconds. With "Remove animations" on in the system settings every one
 * of them is nothing: what they time happens at once. Compose scales its animations with
 * that setting by itself, but was seen to stop following it once the activity had been
 * put together again (after a change of theme), so the app does not leave it to that:
 * [removed] is the setting as the theme reads it.
 */
internal object Motion {
    /** True while the person has animations removed. Kept up to date by [FarloopTheme]. */
    @Volatile
    var removed = false

    /** `press`: a control under the finger. 120 in, 220 out, ease-out. */
    fun <T> pressIn(): TweenSpec<T> = timed(PRESS_IN, EaseOut)
    fun <T> pressOut(): TweenSpec<T> = timed(PRESS_OUT, EaseOut)

    /** `swap`: words, a number or a colour replaced in place. A cross-fade of 200, ease-in-out. */
    fun <T> swap(): TweenSpec<T> = timed(SWAP, EaseInOut)

    /**
     * The words that leave in a `swap` are gone by its middle: what leaves is faster than
     * what enters, and two sentences are not read through each other.
     */
    fun <T> swapOut(): TweenSpec<T> = timed(SWAP / 2, EaseInOut)

    /** `reveal`: a block that appears, leaves or changes size inside a screen. 320, no overshoot. */
    fun <T> reveal(): TweenSpec<T> = timed(REVEAL, Settle)

    /** `move`: one stage of a screen replacing another. What leaves fades in 120, ease-out. */
    fun <T> leave(): TweenSpec<T> = timed(MOVE_OUT, EaseOut)

    /**
     * `move`: what enters takes 280, ease-out, and starts once what leaves has all but
     * gone, so that the two are never read at the same time.
     */
    fun <T> enter(): TweenSpec<T> = timed(MOVE_IN, EaseOut, after = MOVE_IN_AFTER)

    /** `draw`: the loop's line. 500 on its way out, 600 when it closes, ease-in-out. */
    fun <T> draw(closing: Boolean = false): TweenSpec<T> = timed(if (closing) DRAW_CLOSING else DRAW, EaseInOut)

    /**
     * `draw` for a line that only settles into another state and has less far to go (a
     * broken loop mends, a loop that lost its computer lets go): 350, as in the iPhone app.
     */
    fun <T> settle(): TweenSpec<T> = timed(DRAW_SETTLE, EaseInOut)

    /** The halo opening around the point that has just lit: as long as the line took, ease-out. */
    fun <T> open(): TweenSpec<T> = timed(DRAW, EaseOut)

    /**
     * `light`: the lit point and the check. A spring of 0.4 s with damping 0.6: the only
     * overshoot in the app. The loop does not use it with animations removed.
     */
    fun <T> light(): SpringSpec<T> = spring(dampingRatio = 0.6f, stiffness = 247f)

    /**
     * `breathe`: the halo while a sign-in is with the phone. 2.4 s a cycle, a sine: this
     * is half of one. The loop does not breathe with animations removed.
     */
    fun <T> breathe(): TweenSpec<T> = tween(BREATHE / 2, easing = EaseInOutSine)

    const val PRESS_IN = 120
    const val PRESS_OUT = 220
    const val SWAP = 200
    const val REVEAL = 320
    const val MOVE_OUT = 120
    const val MOVE_IN = 280
    const val MOVE_IN_AFTER = 100
    const val DRAW = 500
    const val DRAW_CLOSING = 600
    const val DRAW_SETTLE = 350
    const val BREATHE = 2400

    /** How far what enters rises while it fades in. */
    val Rise = 8.dp

    /** The curve of `reveal`: 0.2, 0, 0, 1. */
    private val Settle = CubicBezierEasing(0.2f, 0f, 0f, 1f)

    private fun <T> timed(millis: Int, easing: Easing, after: Int = 0): TweenSpec<T> =
        if (removed) tween(0) else tween(millis, after, easing)
}

// MARK: Type

/**
 * Archivo, the display typeface (res/font/archivo.ttf, SIL Open Font License; its text is
 * in assets/fonts). One file with a weight axis and a width axis: type stretches like the
 * loop, wide for short text and narrow for long addresses.
 */
private object Archivo {
    private val families = HashMap<Int, FontFamily>()

    fun family(width: Int, weight: Int): FontFamily = synchronized(families) {
        families.getOrPut(width * 1000 + weight) {
            FontFamily(
                Font(
                    R.font.archivo,
                    weight = FontWeight(weight),
                    variationSettings = FontVariation.Settings(FontVariation.weight(weight), FontVariation.width(width.toFloat())),
                )
            )
        }
    }
}

/**
 * Display type: Archivo at [width] (125 is wide, 75 narrow) and [weight]. For the sign-in
 * host, the one-line statements and the brand name, and nothing else. In scaled units, so
 * it follows the person's text size setting.
 */
internal fun display(size: Float, width: Int = 125, weight: Int = 640): TextStyle = TextStyle(
    fontFamily = Archivo.family(width, weight),
    fontWeight = FontWeight(weight),
    fontSize = size.sp,
    letterSpacing = when {
        width <= 75 -> (-0.01).em
        width <= 87 -> (-0.015).em
        else -> (-0.02).em
    },
    lineHeight = if (width <= 75) 1.06.em else 1.04.em,
    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
    platformStyle = PlatformTextStyle(includeFontPadding = false),
)

/**
 * Everything that is not display type: the system font, in scaled units. The sizes are
 * those of docs/brand/concept/board.html, points for scaled pixels.
 */
internal object Type {
    /** The word "Farloop" next to the mark. */
    val brand = display(22f, width = 112, weight = 680)

    /** The sentence under a statement, and the one that says who asks. Names in it are semibold. */
    val lede = TextStyle(fontSize = 20.sp, lineHeight = 26.4.sp, letterSpacing = (-0.005).em)

    /** The line under the home screen's statement. */
    val ledeSmall = TextStyle(fontSize = 18.sp, lineHeight = 23.8.sp, letterSpacing = (-0.005).em)

    val body = TextStyle(fontSize = 15.5.sp, lineHeight = 22.sp)

    /** Body text where it carries a screen: the first run, pairing. */
    val bodyLarge = TextStyle(fontSize = 16.5.sp, lineHeight = 23.4.sp)

    /** One of the three steps of the first run. */
    val step = TextStyle(fontSize = 16.sp, lineHeight = 21.6.sp)

    /** "Sign-in request". */
    val caption = TextStyle(fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.Medium)

    /** "Computers", "Recent", and the footer's size. */
    val section = TextStyle(fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.SemiBold)

    val footnote = TextStyle(fontSize = 13.sp, lineHeight = 18.sp)

    /** The first line of a row in a card. */
    val rowTitle = TextStyle(fontSize = 16.5.sp, lineHeight = 21.sp, fontWeight = FontWeight.SemiBold)

    /** The second line of a row, and the label of a fact. */
    val rowDetail = TextStyle(fontSize = 13.5.sp, lineHeight = 17.5.sp)

    /** Text in a warning box. */
    val note = TextStyle(fontSize = 14.5.sp, lineHeight = 20.3.sp)

    val button = TextStyle(fontSize = 17.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold)

    /** The label of a 44 pill. */
    val buttonSmall = TextStyle(fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold)

    /** Under an end of the loop track: its name, and one line about it. */
    val trackName = TextStyle(fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.SemiBold)
    val trackDetail = TextStyle(fontSize = 12.5.sp, lineHeight = 17.sp, fontWeight = FontWeight.Medium)

    /** "9:54 left", with digits of one width so the text does not shake as they change. */
    val time = TextStyle(fontSize = 12.5.sp, lineHeight = 16.sp, fontWeight = FontWeight.SemiBold, fontFeatureSettings = "tnum")

    /** A command in its chip. Monospace is for commands and codes only. */
    val code = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 14.5.sp, lineHeight = 18.sp, fontWeight = FontWeight.Medium)
}
