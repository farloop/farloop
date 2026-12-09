package dev.farloop.android.ui

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.farloop.android.R
import java.util.Locale
import kotlin.coroutines.cancellation.CancellationException

// The measures of the design language, shared with the iOS and Mac apps. The board was
// drawn at 390 by 844 points; points are density-independent pixels here, one to one.

/** The margin of every screen. */
internal val ScreenMargin = 24.dp

/** A length that grows with the person's text size, for marks that sit next to text. */
@Composable
internal fun scaled(size: Int): Dp = with(LocalDensity.current) { size.sp.toDp() }

/** The engine's and the computer's reasons come as a clause: "the code is not valid". Shown as a sentence. */
internal fun sentence(reason: String): String {
    val text = reason.trim().replaceFirstChar { it.uppercase(Locale.getDefault()) }
    return if (text.isEmpty() || text.last() in ".!?…") text else "$text."
}

/**
 * True when the person has turned animations off in the system settings. Nothing then
 * travels, springs, breathes or rolls; what `Motion` times happens at once by itself, and
 * this is for the rest: delays, and motion that repeats.
 */
@Composable
@ReadOnlyComposable
internal fun reducedMotion(): Boolean = LocalStill.current

/**
 * Makes what follows it [horizontal] and [vertical] larger on each side than the room it
 * takes in the layout: a button drawn at 44 that is touched over 48, or a word that is.
 */
internal fun Modifier.outset(horizontal: Dp, vertical: Dp = horizontal): Modifier = layout { measurable, constraints ->
    val dx = horizontal.roundToPx()
    val dy = vertical.roundToPx()
    val placeable = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0))
    layout((placeable.width - 2 * dx).coerceAtLeast(0), (placeable.height - 2 * dy).coerceAtLeast(0)) { placeable.place(-dx, -dy) }
}

// MARK: The mark

/**
 * The mark of docs/brand/mark.svg, drawn as a vector: a loop pulled far, with a lit point
 * at its far end. On its 32 by 32 grid the loop is a stadium from (4, 9), 22.5 by 14, drawn
 * with a line of 2.8; it stops short of the point, a disc of radius 4.1 at (26.5, 16) with
 * a clear ring out to 5.6. The whole is turned 30 degrees, so it points up and away.
 */
@Composable
internal fun Mark(size: Dp, modifier: Modifier = Modifier, ink: Color = palette.ink, point: Color = palette.go) {
    Canvas(modifier.size(size)) {
        val unit = this.size.minDimension / 32f
        val far = Offset(26.5f * unit, 16f * unit)
        rotate(-30f) {
            val gap = Path().apply { addOval(Rect(far, 5.6f * unit)) }
            clipPath(gap, clipOp = ClipOp.Difference) {
                drawRoundRect(ink, Offset(4f * unit, 9f * unit), Size(22.5f * unit, 14f * unit), CornerRadius(7f * unit), style = Stroke(2.8f * unit))
            }
            drawCircle(point, 4.1f * unit, far)
        }
    }
}

/** The mark at 30 and the name, at the top left of the home screens. */
@Composable
internal fun Brand(modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Mark(scaled(30))
        Spacer(Modifier.width(8.dp))
        Text(stringResource(R.string.app_name), style = Type.brand, color = palette.ink)
    }
}

// MARK: Glyphs

/** The few signs the app draws itself, all with one round-ended line on a 24 grid. */
internal enum class Glyph { Plus, Back, Forward, Check, Cross, Dash, Close }

@Composable
internal fun Glyph(glyph: Glyph, color: Color, modifier: Modifier = Modifier, size: Dp = 24.dp) {
    Canvas(modifier.size(size)) {
        val unit = this.size.minDimension / 24f
        fun stroke(width: Float) = Stroke(width * unit, cap = StrokeCap.Round, join = StrokeJoin.Round)
        fun line(x0: Float, y0: Float, x1: Float, y1: Float, width: Float) =
            drawLine(color, Offset(x0 * unit, y0 * unit), Offset(x1 * unit, y1 * unit), width * unit, StrokeCap.Round)
        fun bend(x0: Float, y0: Float, x1: Float, y1: Float, x2: Float, y2: Float, width: Float) {
            val path = Path().apply {
                moveTo(x0 * unit, y0 * unit)
                lineTo(x1 * unit, y1 * unit)
                lineTo(x2 * unit, y2 * unit)
            }
            drawPath(path, color, style = stroke(width))
        }
        when (glyph) {
            Glyph.Plus -> {
                line(12f, 5.5f, 12f, 18.5f, 1.7f)
                line(5.5f, 12f, 18.5f, 12f, 1.7f)
            }
            Glyph.Back -> bend(14f, 6.5f, 8.5f, 12f, 14f, 17.5f, 1.9f)
            Glyph.Forward -> bend(9f, 4.5f, 16f, 12f, 9f, 19.5f, 2.6f)
            // The check of the board: M5 12.5 l4.5 4.5 L19 7.5, line 2.8.
            Glyph.Check -> bend(5f, 12.5f, 9.5f, 17f, 19f, 7.5f, 2.8f)
            Glyph.Cross -> {
                line(7f, 7f, 17f, 17f, 2.8f)
                line(17f, 7f, 7f, 17f, 2.8f)
            }
            Glyph.Dash -> line(6.5f, 12f, 17.5f, 12f, 2.8f)
            Glyph.Close -> {
                line(6.5f, 6.5f, 17.5f, 17.5f, 2f)
                line(17.5f, 6.5f, 6.5f, 17.5f, 2f)
            }
        }
    }
}

// MARK: Buttons

/**
 * A pill's shape. Its corners tighten while it is pressed, from half its height to three
 * tenths: the shape change of Material 3 Expressive's buttons, which the Compose Material 3
 * of this project does not offer on `Button` yet. It moves with `press` and does not
 * bounce: only the loop does.
 */
@Composable
private fun pillShape(source: InteractionSource): Shape {
    val press by pressAmount(source)
    return RoundedCornerShape(PillCorner(0.5f - 0.2f * press))
}

/** A corner as a share of the shape's shorter side, which need not be a whole per cent. */
private data class PillCorner(val share: Float) : CornerSize {
    override fun toPx(shapeSize: Size, density: Density): Float = shapeSize.minDimension * share
}

/** A button's label. When the words change (Copy, Copied) they cross over and the button takes its new width: `swap`. */
@Composable
private fun ButtonLabel(text: String, style: TextStyle, maxLines: Int = Int.MAX_VALUE) {
    Swap(text, alignment = Alignment.Center) { Text(it, style = style, textAlign = TextAlign.Center, maxLines = maxLines) }
}

/** An ink pill, full width, 58 high. One per screen, at the bottom. */
@Composable
internal fun PrimaryButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    val source = remember { MutableInteractionSource() }
    // Whether it can be used is a change of colour in place: `swap`.
    val fill by animateColorAsState(if (enabled) palette.ink else palette.tonal, Motion.swap(), label = "fill")
    val label by animateColorAsState(if (enabled) palette.onInk else palette.ink3, Motion.swap(), label = "label")
    Button(
        onClick = onClick,
        enabled = enabled,
        shape = pillShape(source),
        colors = ButtonDefaults.buttonColors(containerColor = fill, contentColor = label, disabledContainerColor = fill, disabledContentColor = label),
        contentPadding = PaddingValues(horizontal = 24.dp, vertical = 12.dp),
        interactionSource = source,
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 58.dp),
    ) {
        ButtonLabel(text, Type.button)
    }
}

/** Text only, in ink, 50 high, under the primary button. [color] is red for an action that removes something. */
@Composable
internal fun PlainButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, color: Color = palette.ink) {
    TextButton(
        onClick = onClick,
        shape = CircleShape,
        colors = ButtonDefaults.textButtonColors(contentColor = color),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 10.dp),
        modifier = modifier.heightIn(min = 50.dp),
    ) {
        ButtonLabel(text, Type.button)
    }
}

/** A full-width pill in the tonal fill with an ink label, 58 high: "Scan a new code". */
@Composable
internal fun TonalButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val source = remember { MutableInteractionSource() }
    Button(
        onClick = onClick,
        shape = pillShape(source),
        colors = ButtonDefaults.buttonColors(containerColor = palette.tonal, contentColor = palette.ink),
        contentPadding = PaddingValues(horizontal = 24.dp, vertical = 12.dp),
        interactionSource = source,
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 58.dp),
    ) {
        ButtonLabel(text, Type.button)
    }
}

/**
 * A small pill, 44 high and as wide as its label: tonal ("Copy"), or in ink for the one
 * action inside a warning box ("Scan new code"). It is touched over 48.
 */
@Composable
internal fun SmallPill(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, primary: Boolean = false) {
    val source = remember { MutableInteractionSource() }
    Button(
        onClick = onClick,
        shape = pillShape(source),
        colors = ButtonDefaults.buttonColors(
            containerColor = if (primary) palette.ink else palette.tonal,
            contentColor = if (primary) palette.onInk else palette.ink,
        ),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 8.dp),
        interactionSource = source,
        modifier = modifier.heightIn(min = 44.dp),
    ) {
        ButtonLabel(text, Type.buttonSmall, maxLines = 1)
    }
}

/** A round button, drawn 44 wide in the card colour and touched over 48: "+" on home, back on a screen. */
@Composable
internal fun RoundButton(glyph: Glyph, label: String, onClick: () -> Unit, modifier: Modifier = Modifier, fill: Color = palette.surface, tint: Color = palette.ink) {
    Box(
        modifier
            .outset(2.dp)
            .size(48.dp)
            .clip(CircleShape)
            .clickable(onClickLabel = label, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .size(44.dp)
                .background(fill, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Glyph(glyph, tint)
        }
    }
}

// MARK: Cards and boxes

/** The card colour, corner radius 28, no outline, no shadow. Its rows are [CardRow]s with a [Hairline] between them. */
@Composable
internal fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(28.dp))
            .background(palette.surface)
            .padding(vertical = 6.dp),
        content = content,
    )
}

/** One row of a card. With [onClick] the whole row is a button. */
@Composable
internal fun CardRow(modifier: Modifier = Modifier, onClick: (() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(role = Role.Button, onClick = onClick) else Modifier)
            .padding(horizontal = 20.dp, vertical = 15.dp),
        content = content,
    )
}

/** The divider between two rows of a card. */
@Composable
internal fun Hairline() {
    Box(
        Modifier
            .padding(horizontal = 20.dp)
            .fillMaxWidth()
            .height(1.dp)
            .background(palette.hairline)
    )
}

/** A warning inside a row or a screen: the soft amber, corner radius 20, text in ink. */
@Composable
internal fun WarningBox(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier
            .fillMaxWidth()
            .background(palette.amberSoft, RoundedCornerShape(20.dp))
            .padding(horizontal = 16.dp, vertical = 14.dp),
        content = content,
    )
}

// MARK: Text with commands and names in it

/** A run of a sentence: plain, a name to bring out, or a command for a chip. */
internal class Piece(val text: String, val kind: Kind) {
    enum class Kind { Plain, Strong, Code }
}

/**
 * Reads a sentence from strings.xml in which `backticks` mark a command and *asterisks* a
 * name. [args] go where the template says `%1$s`, `%2$s`, after the marks have been read:
 * a computer's name or a command can hold any character.
 */
internal fun pieces(template: String, vararg args: String): List<Piece> {
    val pieces = ArrayList<Piece>()
    val run = StringBuilder()
    var kind = Piece.Kind.Plain
    fun end() {
        if (run.isEmpty()) return
        pieces += Piece(Argument.replace(run) { args.getOrNull(it.groupValues[1].toInt() - 1).orEmpty() }, kind)
        run.clear()
    }
    for (char in template) {
        when {
            char == '`' -> {
                end()
                kind = if (kind == Piece.Kind.Code) Piece.Kind.Plain else Piece.Kind.Code
            }
            char == '*' && kind != Piece.Kind.Code -> {
                end()
                kind = if (kind == Piece.Kind.Strong) Piece.Kind.Plain else Piece.Kind.Strong
            }
            else -> run.append(char)
        }
    }
    end()
    return pieces
}

private val Argument = Regex("%(\\d)\\$[sd]")

/** Text of one kind, as it is: what the computer said is never read for marks. */
internal fun plain(text: String) = listOf(Piece(text, Piece.Kind.Plain))

/**
 * A sentence with its commands as chips and its names brought out.
 *
 * A command chip is the tonal fill with corner radius 9 around monospaced text, set in the
 * line like a word. One that is too long for a line stands on lines of its own, two at
 * most, with its middle left out: the program and the end of its arguments stay.
 */
@Composable
internal fun RichText(
    pieces: List<Piece>,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    strong: Color = palette.ink,
    code: TextStyle = Type.code,
    codeColor: Color = palette.ink,
    chip: Color = palette.tonal,
    textAlign: TextAlign = TextAlign.Start,
) {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(modifier) {
        val width = constraints.maxWidth
        val padX = with(density) { 9.dp.roundToPx() }
        val padY = with(density) { 4.dp.roundToPx() }

        // The sentence as paragraphs, with a chip that needs lines of its own between them.
        val blocks = ArrayList<@Composable () -> Unit>()
        var text = AnnotatedString.Builder()
        var inline = HashMap<String, InlineTextContent>()
        fun endParagraph() {
            val paragraph = text.toAnnotatedString()
            val content = inline
            text = AnnotatedString.Builder()
            inline = HashMap()
            if (paragraph.isBlank()) return
            // A chip on lines of its own takes the place of the space next to it.
            val shown = paragraph.subSequence(paragraph.indexOfFirst { !it.isWhitespace() }, paragraph.indexOfLast { !it.isWhitespace() } + 1)
            blocks += { Text(shown, style = style, color = color, textAlign = textAlign, inlineContent = content, modifier = Modifier.fillMaxWidth()) }
        }
        for (piece in pieces) {
            when (piece.kind) {
                Piece.Kind.Plain -> text.append(piece.text)
                Piece.Kind.Strong -> text.withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, color = strong)) { append(piece.text) }
                Piece.Kind.Code -> {
                    val size = measurer.measure(piece.text, code, softWrap = false, maxLines = 1).size
                    if (size.width + 2 * padX <= width) {
                        val id = "code${inline.size}"
                        // The command is what a screen reader says in the chip's place.
                        text.appendInlineContent(id, piece.text)
                        inline[id] = InlineTextContent(
                            Placeholder(
                                with(density) { (size.width + 2 * padX + 1).toSp() },
                                with(density) { (size.height + 2 * padY).toSp() },
                                PlaceholderVerticalAlign.TextCenter,
                            )
                        ) {
                            Box(
                                Modifier
                                    .fillMaxSize()
                                    .background(chip, RoundedCornerShape(9.dp))
                                    .clearAndSetSemantics {},
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(piece.text, style = code, color = codeColor, maxLines = 1, softWrap = false)
                            }
                        }
                    } else {
                        endParagraph()
                        blocks += { CommandChip(piece.text, style = code, color = codeColor, fill = chip) }
                    }
                }
            }
        }
        endParagraph()

        if (blocks.size == 1) {
            blocks[0]()
        } else {
            Column(Modifier.fillMaxWidth()) {
                blocks.forEachIndexed { index, block ->
                    if (index > 0) Spacer(Modifier.height(6.dp))
                    block()
                }
            }
        }
    }
}

/** A command on lines of its own, in the monospaced font. Past two lines its middle is left out. */
@Composable
internal fun CommandChip(command: String, modifier: Modifier = Modifier, style: TextStyle = Type.code, color: Color = palette.ink, fill: Color = palette.tonal) {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(
        modifier
            .background(fill, RoundedCornerShape(9.dp))
            .padding(horizontal = 9.dp, vertical = 4.dp)
            .semantics { contentDescription = command }
    ) {
        val width = constraints.maxWidth
        val shown = remember(command, style, width, density) {
            cutInTheMiddle(command, lines = 2) { measurer.measure(it, style, constraints = Constraints(maxWidth = width)).lineCount }
        }
        Text(shown, style = style, color = color, maxLines = 2, modifier = Modifier.clearAndSetSemantics {})
    }
}

/** [text] when it takes at most [lines] lines; otherwise as much of its start and its end as does, around an ellipsis. */
internal fun cutInTheMiddle(text: String, lines: Int, lineCount: (String) -> Int): String {
    if (lineCount(text) <= lines) return text
    fun kept(count: Int) = text.take((count + 1) / 2).trimEnd() + "…" + text.takeLast(count / 2).trimStart()
    var low = 0
    var high = text.length - 1
    while (low < high) {
        val middle = (low + high + 1) / 2
        if (lineCount(kept(middle)) <= lines) low = middle else high = middle - 1
    }
    return kept(low)
}

/**
 * Text in which `backticks` mark a short command that stays part of the line: those parts
 * are set in the monospaced font, without a chip. For the one-line rows of a list.
 */
internal fun withCode(text: String): AnnotatedString = buildAnnotatedString {
    text.split('`').forEachIndexed { index, part ->
        if (index % 2 == 1) {
            withStyle(SpanStyle(fontFamily = FontFamily.Monospace, fontSize = 0.96.em)) { append(part) }
        } else {
            append(part)
        }
    }
}

// MARK: Display type

/** One try of a fit rule: a size in scaled pixels at a width of the typeface. */
internal class Fit(val size: Float, val width: Int)

/**
 * The fit rule of the sign-in host. It must stand on one line and never be cut: the first
 * of these that fits the width is taken. Wide when it is short, narrow when it is long.
 */
internal val HostFits = listOf(Fit(50f, 125), Fit(48f, 112), Fit(46f, 100), Fit(42f, 87), Fit(38f, 75), Fit(34f, 75), Fit(30f, 75))

/** A computer's name as the title of its screen: 40 at the normal width, shrinking to fit. */
internal val NameFits = listOf(Fit(40f, 100), Fit(36f, 100), Fit(34f, 87), Fit(32f, 87), Fit(30f, 75), Fit(27f, 75), Fit(24f, 75))

/**
 * [text] in display type on one line, at the first of [fits] that fits the width. When
 * even the last does not fit, it is set at the last and wraps after dots: nothing is cut.
 */
@Composable
internal fun FittedDisplay(text: String, fits: List<Fit>, modifier: Modifier = Modifier, color: Color = palette.ink) {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val width = constraints.maxWidth
        val fit = remember(text, fits, width, density) {
            fits.firstOrNull { measurer.measure(text, display(it.size, it.width), softWrap = false, maxLines = 1).size.width <= width }
        }
        if (fit != null) {
            Text(text, style = display(fit.size, fit.width), color = color, maxLines = 1, softWrap = false, modifier = modifier)
        } else {
            val last = fits.last()
            Text(
                text.replace(".", ".​"),
                style = display(last.size, last.width),
                color = color,
                // Read out as it is, without the invisible places where it may break.
                modifier = modifier.clearAndSetSemantics { contentDescription = text },
            )
        }
    }
}

/**
 * A statement or a headline in display type, which may wrap between words. When a word is
 * wider than the screen (a long name, a large text size) the size comes down until it
 * fits, to six tenths; past that the word breaks, and still nothing is cut.
 */
@Composable
internal fun Statement(text: String, size: Float, modifier: Modifier = Modifier, width: Int = 125, color: Color = palette.ink) {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val room = constraints.maxWidth
        val fitted = remember(text, size, width, room, density) {
            val words = text.split(' ').filter { it.isNotEmpty() }
            val steps = listOf(1f, 0.92f, 0.84f, 0.76f, 0.68f, 0.6f).map { size * it }
            steps.firstOrNull { step -> words.all { measurer.measure(it, display(step, width), softWrap = false, maxLines = 1).size.width <= room } } ?: steps.last()
        }
        Text(text, style = display(fitted, width), color = color, modifier = modifier)
    }
}

// MARK: Screen shapes

/**
 * How far the foot of a screen stays from the bottom edge: 30, and clear of the system's
 * navigation. With the keyboard up, just above the keyboard.
 */
@Composable
internal fun footPadding(): Dp {
    val density = LocalDensity.current
    val keyboard = with(density) { WindowInsets.ime.getBottom(density).toDp() }
    val system = with(density) { WindowInsets.systemBars.union(WindowInsets.displayCutout).getBottom(density).toDp() }
    return if (keyboard > system) keyboard + 12.dp else maxOf(30.dp, system + 10.dp)
}

/**
 * The shape of a screen: what it says scrolls, starting [top] under the status bar, and
 * its buttons stay at the foot. The background is the app's one gradient, drawn behind
 * every screen by [FarloopScreen].
 */
@Composable
internal fun ScreenFrame(
    modifier: Modifier = Modifier,
    top: Dp = 22.dp,
    bottom: (@Composable ColumnScope.() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        modifier
            .fillMaxSize()
            .rises()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
    ) {
        Column(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = ScreenMargin)
        ) {
            Spacer(Modifier.height(top))
            content()
            Spacer(Modifier.height(if (bottom != null) 16.dp else footPadding()))
        }
        if (bottom != null) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = ScreenMargin)
                    .padding(bottom = footPadding()),
                horizontalAlignment = Alignment.CenterHorizontally,
                content = bottom,
            )
        }
    }
}

/**
 * Goes back from a screen inside the app. With gesture navigation the screen follows the
 * swipe (predictive back, the system's own motion): it shrinks a little as the finger
 * moves, and goes when let go, fading from where it is. A swipe that is taken back lets
 * the screen settle where it was, as a control does when the finger leaves it.
 */
@Composable
internal fun BackGesture(onBack: () -> Unit, content: @Composable () -> Unit) {
    var pulled by remember { mutableFloatStateOf(0f) }
    PredictiveBackHandler { events ->
        try {
            events.collect { pulled = it.progress }
            onBack()
        } catch (_: CancellationException) {
            // The swipe was taken back.
            pulled = 0f
        }
    }
    // Under the finger it follows at once; let go, it settles without a bounce.
    val shown by animateFloatAsState(pulled, if (pulled == 0f) Motion.pressOut() else snap(), label = "back")
    Box(
        Modifier
            .fillMaxSize()
            .graphicsLayer {
                val scale = 1f - 0.08f * shown
                scaleX = scale
                scaleY = scale
                shape = RoundedCornerShape((28 * shown).dp)
                clip = shown > 0f
            }
    ) { content() }
}
