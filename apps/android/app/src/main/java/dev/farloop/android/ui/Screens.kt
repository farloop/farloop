package dev.farloop.android.ui

import android.content.pm.PackageManager
import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import dev.farloop.android.CodeRefusal
import dev.farloop.android.Ending
import dev.farloop.android.LinkState
import dev.farloop.android.MachineEnding
import dev.farloop.android.MachineRequest
import dev.farloop.android.PairedComputer
import dev.farloop.android.Pairing
import dev.farloop.android.Prompt
import dev.farloop.android.Reach
import dev.farloop.android.RecentSignIn
import dev.farloop.android.SigningIn
import kotlinx.coroutines.delay

/** What the screens can ask for. The activity and the link do each of them. */
class Actions(
    /** A code from the scanner or the paste field. */
    val pair: (code: String) -> Unit,
    val dismissRefusal: () -> Unit,
    val clipboardText: () -> String?,
    val openSettings: () -> Unit,
    val cancelPairing: () -> Unit,
    val dismissPairing: () -> Unit,
    val forget: (computerId: String) -> Unit,
    val clearRecent: () -> Unit,
    val signIn: (attempt: String) -> Unit,
    val deny: (attempt: String) -> Unit,
    val cancelSignIn: () -> Unit,
    val copyCode: (code: String) -> Unit,
    val openPage: (url: String) -> Unit,
    val done: () -> Unit,
    /** The person's answer to "add this machine?". Only the Add button calls [addMachine]. */
    val addMachine: (attempt: String) -> Unit,
    val declineMachine: (attempt: String) -> Unit,
    val stopWaitingForMachine: (attempt: String) -> Unit,
    val machineDone: () -> Unit,
)

/** Where the person can go from the home screen, and back. */
internal class Nav(
    /** The scanner, or the paste field on a device with no camera. */
    val scan: () -> Unit,
    val paste: () -> Unit,
    val computer: (id: String) -> Unit,
    val back: () -> Unit,
)

private const val SCAN = "scan"
private const val PASTE = "paste"
private const val COMPUTER = "computer:"

/** What is on the screen. [key] names the screen; what it shows can change without leaving it. */
private sealed interface Screen {
    val key: String

    data class Home(val computers: List<PairedComputer>, val recent: List<RecentSignIn>) : Screen {
        // The first run and the home screen are two screens: one replaces the other.
        override val key = if (computers.isEmpty()) "welcome" else "home"
    }

    data class Scanner(val refusal: CodeRefusal?) : Screen {
        override val key = SCAN
    }

    data class Paste(val refusal: CodeRefusal?) : Screen {
        override val key = PASTE
    }

    data class Computer(val computer: PairedComputer) : Screen {
        override val key = COMPUTER + computer.id
    }

    data class PairingStep(val pairing: Pairing, val computers: List<PairedComputer>) : Screen {
        override val key = "pairing:" + pairing::class.simpleName
    }

    data class Request(val prompt: Prompt.Login) : Screen {
        override val key = "request:" + prompt.attempt
    }

    data class Code(val prompt: Prompt.Code) : Screen {
        override val key = "code:" + prompt.attempt
    }

    data class Signing(val signingIn: SigningIn) : Screen {
        override val key = "signing:" + signingIn.prompt.attempt
    }

    data class Result(val ending: Ending) : Screen {
        // Another ending is another screen: its loop closes, or stays open, in its turn.
        override val key = "result:" + ending.hashCode()
    }

    /** "Add this machine?", and the wait for the computer after Add: one screen. */
    data class Machine(val request: MachineRequest) : Screen {
        override val key = "machine:" + request.attempt
    }

    data class MachineResult(val ending: MachineEnding) : Screen {
        override val key = "machine-result:" + ending.hashCode()
    }
}

/**
 * What the loop looked like on the screen before this one, for a screen that opens on
 * that and moves on: still with the phone, or already on its way back.
 */
private class Trail {
    private var now: Screen? = null
    var before: Screen? = null
        private set

    fun see(screen: Screen) {
        if (now?.key != screen.key) before = now
        now = screen
    }

    /** The sign-in's loop as it last stood. */
    val loop get() = if ((before as? Screen.Signing)?.signingIn?.sent == true) TrackState.Returning else TrackState.Out

    /** The loop of a question about a machine as it last stood: with the phone, or the answer on its way back. */
    val machineLoop get() = if ((before as? Screen.Machine)?.request?.adding == true) TrackState.Returning else TrackState.Out
}

/**
 * A computer that has just been reached may be about to hand over a sign-in that was
 * waiting there: it comes a moment after the connection. Until a computer has been in
 * reach for [SETTLE_MS] it is still shown as being connected to, so that the home screen
 * does not say "All quiet" for an instant before a request takes its place. A computer
 * that is in reach when the screen is first put together is shown as it is.
 */
@Composable
private fun unhurried(computers: List<PairedComputer>): List<PairedComputer> {
    // The computers seen out of reach, and when each of them was reached again.
    val away = remember { mutableSetOf<String>() }
    val reached = remember { mutableMapOf<String, Long>() }
    // Counted up when a wait is over, so that this is worked out again then.
    var waited by remember { mutableIntStateOf(0) }
    val now = SystemClock.uptimeMillis()
    reached.keys.retainAll(computers.map { it.id }.toSet())
    for (computer in computers) {
        if (computer.reach != Reach.Connected) {
            away += computer.id
            reached -= computer.id
        } else if (away.remove(computer.id)) {
            reached[computer.id] = now
        }
    }
    reached.values.removeAll { now - it >= SETTLE_MS }
    val first = reached.values.minOrNull()
    if (waited >= 0 && first != null) {
        LaunchedEffect(first) {
            delay(first + SETTLE_MS - SystemClock.uptimeMillis())
            waited++
        }
    }
    return if (reached.isEmpty()) computers else computers.map { if (it.id in reached) it.copy(reach = Reach.Connecting) else it }
}

/** How long a computer that was just reached is given to hand over a sign-in. */
private const val SETTLE_MS = 700L

/**
 * One screen at a time, the most pressing first: a sign-in under way, then a request
 * waiting for an answer (it comes up over whatever is on screen), then how the last one
 * ended, then a machine a computer asks to add, then a pairing, then where the person
 * went from the home screen.
 *
 * A question about a machine waits under a result: what the person has just done is
 * answered first ("Denied.", then back to the question). One that arrives takes an old
 * result's place all the same, because the link clears the result then.
 */
@Composable
fun FarloopScreen(state: LinkState, actions: Actions, opening: Boolean = false) {
    // Where the person went from the home screen, oldest first. It survives a restart of
    // the activity; it holds screen names and a computer's ID, nothing of a login.
    var path by rememberSaveable { mutableStateOf(listOf<String>()) }
    val context = LocalContext.current
    val hasCamera = remember(context) { context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    val nav = remember(hasCamera) {
        Nav(
            scan = { path = path - SCAN - PASTE + if (hasCamera) SCAN else PASTE },
            paste = { path = path - PASTE + PASTE },
            computer = { id -> path = path + (COMPUTER + id) },
            back = { path = path.dropLast(1) },
        )
    }
    val top = path.lastOrNull()
    val computers = unhurried(state.computers)
    val computer = top?.takeIf { it.startsWith(COMPUTER) }?.let { name -> computers.firstOrNull { COMPUTER + it.id == name } }

    // The engine took the code: the scanner and the paste field have done their work.
    val pairingStarted = state.pairing is Pairing.Waiting
    LaunchedEffect(pairingStarted) { if (pairingStarted) path = path - SCAN - PASTE }
    // A computer that was forgotten has no detail to show.
    LaunchedEffect(top, computer == null, state.ready) {
        if (state.ready && computer == null && top?.startsWith(COMPUTER) == true) path = path.dropLast(1)
    }
    // What was said about one code is not said again somewhere else.
    LaunchedEffect(top) { actions.dismissRefusal() }

    val prompt = state.prompts.firstOrNull()
    val machine = state.machines.firstOrNull()
    val screen: Screen = when {
        state.signingIn != null -> Screen.Signing(state.signingIn)
        prompt is Prompt.Login -> Screen.Request(prompt)
        prompt is Prompt.Code -> Screen.Code(prompt)
        state.ending != null -> Screen.Result(state.ending)
        state.machineEnding != null -> Screen.MachineResult(state.machineEnding)
        machine != null -> Screen.Machine(machine)
        state.pairing != null -> Screen.PairingStep(state.pairing, state.computers)
        top == SCAN -> Screen.Scanner(state.refusal)
        top == PASTE -> Screen.Paste(state.refusal)
        computer != null -> Screen.Computer(computer)
        else -> Screen.Home(computers, state.recent)
    }

    // The two things that move when a screen opens are events: a request arriving, and
    // the screen that says how something ended. Each is played once. A screen that is
    // put together again (the phone was turned, the theme changed) opens on things as
    // they stand, so what has been played is kept with the activity's state: as numbers
    // made from it, which say nothing of a login.
    val trail = remember { Trail() }
    if (state.ready) trail.see(screen)
    var arrived by rememberSaveable { mutableStateOf(listOf<Int>()) }
    var told by rememberSaveable { mutableStateOf<Int?>(null) }
    // A request arrives once, however often its screen comes back.
    val arrives: @Composable (String) -> Boolean = { attempt ->
        val mark = attempt.hashCode()
        LaunchedEffect(mark) { if (mark !in arrived) arrived = (arrived + mark).takeLast(16) }
        remember(mark) { mark !in arrived }
    }
    // An ending is told once: true the first time the screen that tells it is shown.
    val event: @Composable (String) -> Boolean = { what ->
        val mark = what.hashCode()
        LaunchedEffect(mark) { told = mark }
        remember(mark) { told != mark }
    }
    val eventful = screen is Screen.Result || screen is Screen.MachineResult || screen is Screen.PairingStep
    LaunchedEffect(eventful) { if (!eventful) told = null }

    // The one background of every screen: sky to paper, fixed behind whatever is shown,
    // from the top edge to the bottom edge and so under the system bars.
    Box(
        Modifier
            .fillMaxSize()
            .background(palette.backdrop)
    ) {
        CompositionLocalProvider(LocalContentColor provides palette.ink) {
            // Until the pairings are read there is only the background. The screen the app
            // then opens on is simply there, as things stand; every later one replaces the
            // one before it with `move`: that one fades out, the new one fades in while
            // what it says rises a little. With animations removed it is a cut.
            if (state.ready) {
                // While the launch screen is still up (`opening`), a screen replaces another
                // at once: the app comes out from behind it on things as they stand.
                Stages(screen, key = { it.key }, still = opening) { shown ->
                    when (shown) {
                        is Screen.Home -> HomeScreen(shown.computers, shown.recent, nav, actions)
                        is Screen.Scanner -> ScannerScreen(shown.refusal, nav, actions)
                        is Screen.Paste -> PasteScreen(shown.refusal, nav, actions)
                        is Screen.Computer -> ComputerScreen(shown.computer, nav, actions)
                        is Screen.PairingStep -> PairingScreen(shown.pairing, shown.computers, event("pairing:" + shown.pairing), nav, actions)
                        is Screen.Request -> RequestScreen(shown.prompt, arrives(shown.prompt.attempt), actions)
                        is Screen.Code -> CodeScreen(shown.prompt, arrives(shown.prompt.attempt), actions)
                        is Screen.Signing -> SigningInScreen(shown.signingIn, actions)
                        is Screen.Result -> {
                            val first = event("result:" + shown.ending)
                            // It opens on the loop as it was a moment before, and moves on from there.
                            val from = remember { trail.loop }
                            ResultScreen(shown.ending, from.takeIf { first }, actions)
                        }
                        is Screen.Machine -> MachineScreen(shown.request, arrives(shown.request.attempt), actions)
                        is Screen.MachineResult -> {
                            val first = event("machine-result:" + shown.ending)
                            val from = remember { trail.machineLoop }
                            MachineResultScreen(shown.ending, from.takeIf { first }, actions)
                        }
                    }
                }
            }
        }
    }
}
