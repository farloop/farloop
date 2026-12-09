package dev.farloop.android.ui

import android.text.format.DateUtils
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.farloop.android.EndKind
import dev.farloop.android.PairedComputer
import dev.farloop.android.R
import dev.farloop.android.Reach
import dev.farloop.android.RecentSignIn
import kotlinx.coroutines.delay

/** How many recent sign-ins the home screen shows, of the twenty that are kept. */
private const val RECENT_SHOWN = 5

/**
 * Where a computer stands, as the screens draw and say it. One that cannot be reached is
 * "connecting" for its first ten seconds and "out of reach" after: the same moment the
 * home screen's statement and the row's warning change.
 */
internal enum class Standing(val track: TrackState) {
    InReach(TrackState.Idle),
    Connecting(TrackState.Pairing),
    OutOfReach(TrackState.Broken),
}

internal val PairedComputer.standing: Standing
    get() = when {
        reach == Reach.Connected -> Standing.InReach
        stale -> Standing.OutOfReach
        else -> Standing.Connecting
    }

/** How a computer is reached, as the end of a line: "through its tunnel", or the relay's host. */
@Composable
internal fun PairedComputer.way(): String = if (hosted) stringResource(R.string.through_its_tunnel) else address

@Composable
internal fun HomeScreen(computers: List<PairedComputer>, recent: List<RecentSignIn>, nav: Nav, actions: Actions) {
    if (computers.isEmpty()) Welcome(nav) else Paired(computers, recent, nav, actions)
}

// MARK: Nothing paired yet

@Composable
private fun Welcome(nav: Nav) {
    ScreenFrame(
        bottom = {
            PrimaryButton(stringResource(R.string.scan_pairing_code), nav.scan)
            Spacer(Modifier.height(6.dp))
            PlainButton(stringResource(R.string.paste_instead), nav.paste, Modifier.fillMaxWidth())
        },
    ) {
        Brand()
        Spacer(Modifier.height(38.dp))
        Statement(stringResource(R.string.home_title), size = 38f, width = 112, modifier = Modifier.semantics { heading() })
        Spacer(Modifier.height(14.dp))
        Text(stringResource(R.string.home_body), style = Type.bodyLarge, color = palette.ink2)
        Spacer(Modifier.height(30.dp))
        // The loop, not joined yet: what pairing is about to close.
        LoopTrack(
            TrackState.Pairing,
            spoken = stringResource(R.string.track_pairing_none),
            left = TrackEnd(stringResource(R.string.your_computer)),
            right = TrackEnd(stringResource(R.string.this_phone)),
        )
        // The labels have one line here; the steps move up into the room of the second.
        Column(Modifier.offset(y = (-6).dp)) {
            listOf(R.string.step_1, R.string.step_2, R.string.step_3).forEachIndexed { index, text -> Step(index + 1, stringResource(text)) }
        }
    }
}

/** One numbered step: the number in display type, small, and its line. */
@Composable
private fun Step(number: Int, text: String) {
    val spoken = stringResource(R.string.step_number, number)
    Row(
        Modifier
            .padding(vertical = 9.dp)
            .semantics(mergeDescendants = true) {}
    ) {
        Text(
            number.toString(),
            style = display(13f, weight = 700),
            color = palette.ink2,
            modifier = Modifier
                .width(scaled(18))
                .alignByBaseline()
                .clearAndSetSemantics { contentDescription = spoken },
        )
        Spacer(Modifier.width(12.dp))
        RichText(
            pieces(text),
            style = Type.step,
            color = palette.ink,
            code = Type.code.copy(fontSize = 14.sp),
            modifier = Modifier
                .weight(1f)
                .alignByBaseline(),
        )
    }
}

// MARK: With computers

@Composable
private fun Paired(computers: List<PairedComputer>, recent: List<RecentSignIn>, nav: Nav, actions: Actions) {
    ScreenFrame {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Brand(Modifier.weight(1f))
            RoundButton(Glyph.Plus, stringResource(R.string.pair_a_computer), nav.scan)
        }
        Spacer(Modifier.height(36.dp))
        Status(computers)

        SectionHeader(stringResource(R.string.computers))
        Card {
            // A computer that is paired or forgotten while this is watched opens or gives up its room.
            Rows(computers, key = { it.id }) { computer, first ->
                Reveal(!first) { Hairline() }
                ComputerRow(computer, onOpen = { nav.computer(computer.id) }, onScan = nav.scan)
            }
        }

        SectionHeader(
            stringResource(R.string.recent),
            action = stringResource(R.string.clear).takeIf { recent.isNotEmpty() },
            actionSpoken = stringResource(R.string.clear_recent),
            onAction = actions.clearRecent,
        )
        Recent(recent.take(RECENT_SHOWN))

        Spacer(Modifier.height(26.dp))
        Text(stringResource(R.string.home_footer), style = Type.footnote, color = palette.ink2, modifier = Modifier.padding(horizontal = 4.dp))
    }
}

/**
 * The statement at the top: whether anything needs the person. A loop that has been open
 * for ten seconds comes first, then computers still being connected to; otherwise all is quiet.
 */
@Composable
private fun Status(computers: List<PairedComputer>) {
    val out = computers.filter { it.standing == Standing.OutOfReach }
    val (statement, line) = when {
        out.size == 1 -> stringResource(R.string.home_open_one) to stringResource(R.string.home_open_one_text, out[0].name)
        out.size > 1 -> pluralStringResource(R.plurals.home_open, out.size, out.size) to pluralStringResource(R.plurals.home_open_text, out.size, out.size)
        computers.any { it.standing == Standing.Connecting } -> stringResource(R.string.home_reaching) to stringResource(R.string.home_reaching_text)
        else -> stringResource(R.string.home_quiet) to stringResource(R.string.home_quiet_text)
    }
    Column(Modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }) {
        // When what it says changes, the words cross over, and what is under them slides
        // if they take more or fewer lines.
        Swap(statement to line) { (statement, line) ->
            Column {
                Statement(statement, size = 44f, modifier = Modifier.semantics { heading() })
                Spacer(Modifier.height(10.dp))
                Text(line, style = Type.ledeSmall, color = palette.ink2)
            }
        }
    }
}

@Composable
private fun SectionHeader(title: String, action: String? = null, actionSpoken: String? = null, onAction: () -> Unit = {}) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(start = 4.dp, end = 4.dp, top = 26.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            title,
            style = Type.section,
            color = palette.ink2,
            modifier = Modifier
                .weight(1f)
                .semantics { heading() },
        )
        // It comes and goes with what it acts on, by fading: it takes no room in the line.
        val last = remember { arrayOfNulls<String>(1) }
        if (action != null) last[0] = action
        AnimatedVisibility(action != null, enter = fadeIn(Motion.swap()), exit = fadeOut(Motion.swap())) {
            // A word in ink, touched over a larger area than it takes in the line.
            Text(
                last[0].orEmpty(),
                style = Type.section,
                color = palette.ink,
                modifier = Modifier
                    .outset(horizontal = 14.dp, vertical = 16.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .clickable(enabled = action != null, role = Role.Button, onClick = onAction)
                    .semantics { if (actionSpoken != null) contentDescription = actionSpoken }
                    .padding(horizontal = 14.dp, vertical = 16.dp),
            )
        }
    }
}

/**
 * One computer: the small track, its name, and where it stands with how it is reached.
 * A machine that showed no code of its own says, under its name, which computer asked to
 * add it. When it has been out of reach for a while the row grows a box that says what to do.
 */
@Composable
private fun ComputerRow(computer: PairedComputer, onOpen: () -> Unit, onScan: () -> Unit) {
    val standing = computer.standing
    val word = stringResource(
        when (standing) {
            Standing.InReach -> R.string.reach_in
            Standing.Connecting -> R.string.reach_connecting
            Standing.OutOfReach -> R.string.reach_out
        }
    )
    CardRow(onClick = onOpen) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            SmallTrack(standing.track)
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Text(computer.name, style = Type.rowTitle, color = palette.ink, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(2.dp))
                if (computer.addedBy != null) {
                    Text(
                        stringResource(R.string.added_by, computer.addedBy),
                        style = Type.rowDetail,
                        color = palette.ink2,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Spacer(Modifier.height(1.dp))
                }
                // Where it stands is said in words that cross over, colour and all.
                Swap(stringResource(R.string.row_line, word, computer.way()) to (standing == Standing.OutOfReach)) { (line, out) ->
                    Text(
                        line,
                        style = Type.rowDetail,
                        color = if (out) palette.amber else palette.ink2,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        // A change of the connection is announced.
                        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    )
                }
            }
            Spacer(Modifier.width(14.dp))
            Glyph(Glyph.Forward, palette.ink3, size = 14.dp)
        }
        // The box opens its room and what is under the row slides down; nothing jumps.
        Reveal(computer.stale) {
            Column {
                Spacer(Modifier.height(14.dp))
                WarningBox {
                    if (computer.hosted) {
                        RichText(pieces(stringResource(R.string.unreachable_tunnel)), style = Type.note, color = palette.ink, code = Type.code.copy(fontSize = 13.5.sp))
                        Spacer(Modifier.height(12.dp))
                        SmallPill(stringResource(R.string.scan_new_code), onScan, primary = true)
                    } else {
                        Text(stringResource(R.string.unreachable_relay), style = Type.note, color = palette.ink)
                    }
                }
                Spacer(Modifier.height(6.dp))
            }
        }
    }
}

// MARK: Recent sign-ins

@Composable
private fun Recent(recent: List<RecentSignIn>) {
    // "5 min ago" moves on while the screen is open.
    val now by produceState(System.currentTimeMillis()) {
        while (true) {
            value = System.currentTimeMillis()
            delay(20_000)
        }
    }
    Card {
        Reveal(recent.isEmpty()) {
            CardRow { Text(stringResource(R.string.recent_empty), style = Type.rowDetail, color = palette.ink2) }
        }
        // Cleared, the rows fade and give their room up; a new one opens its own at the top.
        Rows(recent, key = { it }) { entry, first ->
            Reveal(!first) { Hairline() }
            RecentRow(entry, now)
        }
    }
}

@Composable
private fun RecentRow(entry: RecentSignIn, now: Long) {
    // Signed in: the soft green with a green check. Failed or rejected: red. Denied,
    // expired or gone: a dash, with no colour.
    val (glyph, fill, tint, spoken) = when (entry.result) {
        EndKind.Accepted -> Outcome(Glyph.Check, palette.goSoft, palette.go, R.string.result_signed_in)
        EndKind.Rejected, EndKind.Failed, EndKind.Refused, EndKind.PortTaken -> Outcome(Glyph.Cross, palette.redSoft, palette.red, R.string.result_not_signed_in)
        EndKind.Denied -> Outcome(Glyph.Dash, palette.tonal, palette.ink2, R.string.result_denied)
        EndKind.Expired -> Outcome(Glyph.Dash, palette.tonal, palette.ink2, R.string.result_expired)
        EndKind.ListenerGone, EndKind.NoLongerOpen -> Outcome(Glyph.Dash, palette.tonal, palette.ink2, R.string.result_not_signed_in)
    }
    val result = stringResource(spoken)
    CardRow(Modifier.semantics(mergeDescendants = true) {}) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier
                    .size(30.dp)
                    .background(fill, CircleShape)
                    .semantics { contentDescription = result },
                contentAlignment = Alignment.Center,
            ) {
                Glyph(glyph, tint, size = 16.dp)
            }
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Text(entry.host, style = Type.rowTitle, color = palette.ink, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                Spacer(Modifier.height(2.dp))
                // "2 min ago" moves on by crossing over.
                Swap(stringResource(R.string.recent_line, entry.command, entry.computer, ago(entry.at, now))) { line ->
                    Text(withCode(line), style = Type.rowDetail, color = palette.ink2)
                }
            }
        }
    }
}

/** A short relative time: "just now", "2 min ago", "yesterday". */
@Composable
private fun ago(at: Long, now: Long): String {
    val minutes = ((now - at).coerceAtLeast(0) / DateUtils.MINUTE_IN_MILLIS).toInt()
    val hours = minutes / 60
    val days = hours / 24
    return when {
        minutes < 1 -> stringResource(R.string.just_now)
        minutes < 60 -> stringResource(R.string.minutes_ago, minutes)
        hours < 24 -> stringResource(R.string.hours_ago, hours)
        days < 2 -> stringResource(R.string.yesterday)
        days < 7 -> pluralStringResource(R.plurals.days_ago, days, days)
        else -> DateUtils.formatDateTime(LocalContext.current, at, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH)
    }
}

/** How one kind of ending is drawn in the list. */
private data class Outcome(val glyph: Glyph, val fill: Color, val tint: Color, val spoken: Int)
