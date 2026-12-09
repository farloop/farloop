package dev.farloop.android.ui

import android.os.Build
import android.view.HapticFeedbackConstants
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.farloop.android.EndKind
import dev.farloop.android.Ending
import dev.farloop.android.Note
import dev.farloop.android.Prompt
import dev.farloop.android.R
import dev.farloop.android.SigningIn
import kotlinx.coroutines.delay

/**
 * What every request starts with: the caption, who asks (the command in its chip and the
 * computer), and the site in display type, on one line by the fit rule.
 */
@Composable
private fun ColumnScope.Asks(prompt: Prompt, lede: Int) {
    Text(
        stringResource(R.string.request_label),
        style = Type.caption,
        color = palette.ink2,
        modifier = Modifier.semantics { heading() },
    )
    Spacer(Modifier.height(14.dp))
    RichText(pieces(stringResource(lede), prompt.cli, prompt.computer), style = Type.lede, color = palette.ink)
    Spacer(Modifier.height(12.dp))
    // The one thing the person checks before signing in. Wide when it is short, narrow
    // when it is long, and never cut.
    FittedDisplay(prompt.host, HostFits)
}

// MARK: Sign-in request

@Composable
internal fun RequestScreen(prompt: Prompt.Login, arrives: Boolean, actions: Actions) {
    ScreenFrame(
        bottom = {
            PrimaryButton(stringResource(R.string.continue_sign_in), onClick = { actions.signIn(prompt.attempt) })
            Spacer(Modifier.height(6.dp))
            PlainButton(stringResource(R.string.deny), onClick = { actions.deny(prompt.attempt) }, Modifier.fillMaxWidth())
        },
    ) {
        // Why the request is here a second time, when it is.
        val note = when (val note = prompt.note) {
            null -> null
            Note.PageClosed -> stringResource(R.string.note_page_closed)
            Note.NoBrowser -> stringResource(R.string.note_no_browser)
            Note.CouldNotListen -> stringResource(R.string.note_could_not_listen)
            is Note.NotTaken -> stringResource(R.string.note_not_taken, prompt.computer, note.reason)
        }
        Reveal(note) { words ->
            Column {
                WarningBox(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) { Text(words, style = Type.note, color = palette.ink) }
                Spacer(Modifier.height(18.dp))
            }
        }
        Asks(prompt, R.string.request_lede)
        Spacer(Modifier.height(30.dp))
        // The sign-in has left the computer and is with this phone; the way back is still open.
        LoopTrack(
            TrackState.Out,
            spoken = stringResource(R.string.track_out, prompt.computer),
            left = TrackEnd(prompt.computer, stringResource(R.string.waiting_for_result)),
            right = TrackEnd(stringResource(R.string.this_phone), stringResource(R.string.with_you)),
            expiresAt = prompt.expiresAt,
            // A request arrives once. One that is back after a try is simply there.
            arrive = arrives && prompt.note == null,
        )
        Spacer(Modifier.height(8.dp))
        Text(stringResource(R.string.request_check), style = Type.body, color = palette.ink2)
    }
}

// MARK: While the browser is up

/** What sits behind the browser during the sign-in, and waits for the computer afterwards. */
@Composable
internal fun SigningInScreen(signingIn: SigningIn, actions: Actions) {
    val prompt = signingIn.prompt
    val sent = signingIn.sent
    ScreenFrame(
        top = 150.dp,
        bottom = { PlainButton(stringResource(if (sent) R.string.stop_waiting else R.string.cancel), actions.cancelSignIn, Modifier.fillMaxWidth()) },
    ) {
        // Still with the phone while the page is open; on its way back once the page's
        // last step was caught and sent.
        LoopTrack(
            if (sent) TrackState.Returning else TrackState.Out,
            spoken = stringResource(if (sent) R.string.track_returning else R.string.track_out, prompt.computer),
            left = TrackEnd(prompt.computer, stringResource(if (sent) R.string.taking_result else R.string.waiting_for_result)),
            right = TrackEnd(stringResource(R.string.this_phone), stringResource(if (sent) R.string.sent else R.string.with_you)),
            expiresAt = prompt.expiresAt.takeIf { !sent },
        )
        Spacer(Modifier.height(22.dp))
        // Once the result is sent, what this says crosses over to the new words.
        Swap(sent) { sent ->
            Column {
                Statement(
                    if (sent) stringResource(R.string.signing_sent, prompt.computer) else stringResource(R.string.signing_title),
                    size = 34f,
                    width = 112,
                    modifier = Modifier.semantics {
                        heading()
                        liveRegion = LiveRegionMode.Polite
                    },
                )
                Spacer(Modifier.height(14.dp))
                Text(
                    if (sent) stringResource(R.string.signing_sent_text) else stringResource(R.string.signing_text, prompt.computer),
                    style = Type.bodyLarge,
                    color = palette.ink2,
                )
            }
        }
    }
}

// MARK: Device code

@Composable
internal fun CodeScreen(prompt: Prompt.Code, arrives: Boolean, actions: Actions) {
    var copied by remember(prompt.attempt) { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(2_000)
            copied = false
        }
    }
    ScreenFrame(
        bottom = {
            PrimaryButton(stringResource(R.string.open_host, prompt.host), onClick = { actions.openPage(prompt.verificationUrl) })
            Spacer(Modifier.height(6.dp))
            PlainButton(stringResource(R.string.deny), onClick = { actions.deny(prompt.attempt) }, Modifier.fillMaxWidth())
        },
    ) {
        Asks(prompt, R.string.code_lede)
        Spacer(Modifier.height(24.dp))
        // The code, very large, with the one button that copies it. It can be selected too.
        Row(
            Modifier
                .fillMaxWidth()
                .background(palette.surface, RoundedCornerShape(28.dp))
                .padding(start = 20.dp, end = 20.dp, top = 22.dp, bottom = 18.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) { SelectionContainer { CodeText(prompt.userCode) } }
            Spacer(Modifier.width(12.dp))
            SmallPill(
                stringResource(if (copied) R.string.copied else R.string.copy),
                onClick = {
                    actions.copyCode(prompt.userCode)
                    copied = true
                },
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        Spacer(Modifier.height(22.dp))
        LoopTrack(
            TrackState.Out,
            spoken = stringResource(R.string.track_out_code, prompt.computer),
            left = TrackEnd(prompt.computer, stringResource(R.string.waiting_to_finish)),
            right = TrackEnd(stringResource(R.string.this_phone), stringResource(R.string.enter_the_code)),
            expiresAt = prompt.expiresAt,
            arrive = arrives,
        )
        Spacer(Modifier.height(8.dp))
        Text(stringResource(R.string.code_text), style = Type.body, color = palette.ink2)
    }
}

/** The device code: monospaced, 34, on one line. A long code or a large text size brings the size down, never a cut. */
@Composable
private fun CodeText(code: String) {
    val style = TextStyle(fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold, letterSpacing = 0.06.em, color = palette.ink)
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val width = constraints.maxWidth
        val size = remember(code, width, density) {
            var size = 34f
            while (size > 16f && measurer.measure(code, style.copy(fontSize = size.sp), softWrap = false, maxLines = 1).size.width > width) size -= 1f
            size
        }
        Text(code, style = style.copy(fontSize = size.sp, lineHeight = (size * 1.2f).sp))
    }
}

// MARK: Result

/**
 * A light tap on the hand when a sign-in, or a question about a machine, ends: one kind
 * for done ([good]), one for not. It comes with the loop: for done as the check springs
 * in on the closed loop, for not as the lit point goes out.
 */
@Composable
internal fun endingTap(good: Boolean): () -> Unit {
    val view = LocalView.current
    return {
        val kind = when {
            Build.VERSION.SDK_INT < 30 -> HapticFeedbackConstants.VIRTUAL_KEY
            good -> HapticFeedbackConstants.CONFIRM
            else -> HapticFeedbackConstants.REJECT
        }
        view.performHapticFeedback(kind)
    }
}

@Composable
internal fun ResultScreen(ending: Ending, from: TrackState?, actions: Actions) {
    BackHandler(onBack = actions.done)
    val signedIn = ending.kind == EndKind.Accepted
    val title = when (ending.kind) {
        EndKind.Accepted -> R.string.result_signed_in
        EndKind.Denied -> R.string.result_denied
        EndKind.Expired -> R.string.result_expired
        else -> R.string.result_not_signed_in
    }
    // What the computer said, when it said something.
    val said = ending.detail.takeIf { it.isNotBlank() }?.let(::sentence)
    // One or two sentences: the app's own where it knows more than the computer told it,
    // and the reason the computer gave. What the computer said is shown as it is.
    val (first, second) = when (ending.kind) {
        EndKind.Accepted -> pieces(stringResource(R.string.end_accepted), ending.command, ending.computer) to null
        EndKind.Denied -> plain(stringResource(R.string.end_denied, ending.computer)) to null
        EndKind.Expired -> plain(said ?: stringResource(R.string.end_expired, ending.computer)) to null
        EndKind.ListenerGone -> plain(said ?: stringResource(R.string.end_listener_gone)) to null
        EndKind.Rejected -> pieces(stringResource(R.string.end_rejected), ending.command, ending.computer) to said
        EndKind.Failed -> plain(said ?: stringResource(R.string.end_failed)) to null
        EndKind.Refused -> plain(stringResource(R.string.end_refused, ending.computer)) to said
        EndKind.PortTaken -> plain(stringResource(R.string.end_port_taken, ending.computer, ending.detail)) to null
        EndKind.NoLongerOpen -> plain(stringResource(R.string.end_no_longer_open)) to null
    }
    // Whatever did not end with a sign-in starts the same way: the loop stayed open.
    val lede = if (signedIn) first else plain(stringResource(R.string.end_open) + " ") + first

    val tap = endingTap(signedIn)

    ScreenFrame(top = 170.dp, bottom = { PrimaryButton(stringResource(R.string.done), actions.done) }) {
        LoopTrack(
            if (signedIn) TrackState.Closed else TrackState.Ended,
            spoken = if (signedIn) stringResource(R.string.track_closed, ending.computer) else stringResource(R.string.track_ended),
            // The loop as it was a moment before: with the phone, or on its way back.
            from = from,
            onLanded = tap,
        )
        Spacer(Modifier.height(26.dp))
        Statement(
            stringResource(title),
            size = if (signedIn) 54f else 46f,
            modifier = Modifier.semantics {
                heading()
                liveRegion = LiveRegionMode.Polite
            },
        )
        Spacer(Modifier.height(14.dp))
        RichText(lede, style = Type.lede, color = palette.ink2, strong = palette.ink2)
        if (second != null) {
            Spacer(Modifier.height(12.dp))
            Text(second, style = Type.body, color = palette.ink2)
        }
    }
}
