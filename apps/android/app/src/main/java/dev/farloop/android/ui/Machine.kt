package dev.farloop.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.farloop.android.MachineEndKind
import dev.farloop.android.MachineEnding
import dev.farloop.android.MachineRequest
import dev.farloop.android.R
import dev.farloop.android.words

// A paired computer asks to add a machine that has no screen to show a pairing code on.
// The question is shown the way a sign-in request is: it leaves the computer, is with
// this phone, and the answer goes back along the loop.

// MARK: The question

/**
 * "Add build-box?" Who asks is said first and in semibold: the person checks that it is
 * the computer in front of them. Only the tap on Add adds the machine.
 */
@Composable
internal fun MachineScreen(request: MachineRequest, arrives: Boolean, actions: Actions) {
    // After the tap on Add the answer is on its way to the computer, which says how it went.
    val adding = request.adding
    ScreenFrame(
        bottom = {
            PrimaryButton(
                stringResource(if (adding) R.string.machine_adding else R.string.machine_add),
                onClick = { actions.addMachine(request.attempt) },
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                enabled = !adding,
            )
            Spacer(Modifier.height(6.dp))
            PlainButton(
                stringResource(if (adding) R.string.stop_waiting else R.string.machine_dont_add),
                onClick = { if (adding) actions.stopWaitingForMachine(request.attempt) else actions.declineMachine(request.attempt) },
                Modifier.fillMaxWidth(),
            )
        },
    ) {
        Spacer(Modifier.height(22.dp))
        // The machine's name stays in one piece where it has a hyphen, as long as it can
        // stand on one line. A longer one goes on to the next line after a hyphen.
        val name = if (request.name.length <= ONE_LINE) request.name.replace('-', '\u2011') else request.name
        Statement(
            stringResource(R.string.machine_title, name),
            size = 44f,
            width = 112,
            modifier = Modifier.semantics { heading() },
        )
        Spacer(Modifier.height(14.dp))
        RichText(pieces(stringResource(R.string.machine_text), request.computer), style = Type.lede, color = palette.ink2)
        Spacer(Modifier.height(30.dp))
        // The question has left the computer and is with this phone; once answered, the
        // answer is on its way back.
        LoopTrack(
            if (adding) TrackState.Returning else TrackState.Out,
            spoken = stringResource(if (adding) R.string.track_returning_answer else R.string.track_out_question, request.computer),
            left = TrackEnd(request.computer, if (adding) stringResource(R.string.answering) else ""),
            right = TrackEnd(stringResource(R.string.this_phone), stringResource(if (adding) R.string.sent else R.string.with_you)),
            expiresAt = request.expiresAt.takeIf { !adding },
            arrive = arrives,
        )
        Spacer(Modifier.height(8.dp))
        Text(stringResource(R.string.machine_caution), style = Type.body, color = palette.ink2)
    }
}

/** The longest name that fits on one line of the headline at its smallest size, on a narrow phone. */
private const val ONE_LINE = 18

// MARK: How it ended

@Composable
internal fun MachineResultScreen(ending: MachineEnding, from: TrackState?, actions: Actions) {
    BackHandler(onBack = actions.machineDone)
    val added = ending.kind == MachineEndKind.Added
    val words = ending.words()
    // The app's own sentence, or what the computer said, as a sentence.
    val text = words.text?.let { stringResource(it, words.names) } ?: words.said?.let(::sentence)
    val tap = endingTap(added)

    ScreenFrame(top = 170.dp, bottom = { PrimaryButton(stringResource(R.string.done), actions.machineDone) }) {
        LoopTrack(
            if (added) TrackState.Closed else TrackState.Ended,
            spoken = if (added) stringResource(R.string.track_closed_answer, ending.computer) else stringResource(R.string.track_ended),
            // The loop as it was a moment before: with the phone, or on its way back.
            from = from,
            onLanded = tap,
        )
        Spacer(Modifier.height(26.dp))
        Statement(
            stringResource(words.title),
            size = if (added) 54f else 46f,
            modifier = Modifier.semantics {
                heading()
                liveRegion = LiveRegionMode.Polite
            },
        )
        if (text != null) {
            Spacer(Modifier.height(14.dp))
            Text(text, style = Type.lede, color = palette.ink2)
        }
    }
}
