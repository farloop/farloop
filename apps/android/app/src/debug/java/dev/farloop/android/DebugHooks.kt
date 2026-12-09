package dev.farloop.android

import android.content.Intent
import android.os.SystemClock
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Debug builds only: lets a computer drive the app over adb.
 *
 *     adb shell am start -n dev.farloop.android/.MainActivity --es pairing_code '<code>'
 *     adb shell am start -n dev.farloop.android/.MainActivity --ez auto_approve true
 *     adb shell am start -n dev.farloop.android/.MainActivity --ez plain_custom_tab true
 *     adb shell am start -n dev.farloop.android/.MainActivity --ez hold_browser true
 *     adb shell am start -n dev.farloop.android/.MainActivity --ez hold_pairing true
 *     adb shell am start -n dev.farloop.android/.MainActivity --es show pairing_failed
 *
 * `pairing_code` pairs at launch. `auto_approve` acts as a tap on Continue to sign in when
 * a request arrives. `plain_custom_tab` opens sign-in pages in a Custom Tab even when the
 * browser has Auth Tab, to try that path. `hold_browser` starts a sign-in without opening
 * its page, so the screen that sits behind the browser can be looked at. `hold_pairing`
 * keeps a scanned or pasted code from reaching the engine, so the scanner can be looked at
 * with a code in view. Those four hold until the app's process ends or they are set to false.
 *
 * `show` puts a made-up state on the screen, for the ones that are hard to produce: see
 * [sample] for the names; `--es show none` returns to the real state. Nothing of it reaches
 * the engine, and the buttons on such a screen do nothing.
 *
 * None of these answers "add this machine?": a machine is added by a tap on Add and by
 * nothing else, in a debug build too. A recording taps the button through adb.
 *
 * The release build has an empty version of this object (src/release), so none of this
 * exists there.
 */
internal object DebugHooks {
    @Volatile
    var autoApprove = false
        private set

    @Volatile
    var plainCustomTab = false
        private set

    @Volatile
    var holdBrowser = false
        private set

    @Volatile
    var holdPairing = false
        private set

    private val shown = MutableStateFlow<LinkState?>(null)

    /** A made-up state to show in place of the real one, or null. */
    val preview: StateFlow<LinkState?> = shown

    fun handle(intent: Intent?, link: Link) {
        if (intent == null) return
        if (intent.hasExtra("plain_custom_tab")) plainCustomTab = intent.getBooleanExtra("plain_custom_tab", false)
        if (intent.hasExtra("auto_approve")) autoApprove = intent.getBooleanExtra("auto_approve", false)
        if (intent.hasExtra("hold_browser")) holdBrowser = intent.getBooleanExtra("hold_browser", false)
        if (intent.hasExtra("hold_pairing")) holdPairing = intent.getBooleanExtra("hold_pairing", false)
        intent.getStringExtra("show")?.let { name ->
            intent.removeExtra("show")
            shown.value = sample(name, link.state.value)
        }
        intent.getStringExtra("pairing_code")?.let { code ->
            // Once: turning the phone hands the same intent to the new activity.
            intent.removeExtra("pairing_code")
            link.pair(code)
        }
    }

    private fun sample(name: String, real: LinkState): LinkState? {
        val base = real.copy(
            ready = true, pairing = null, refusal = null, prompts = emptyList(), signingIn = null, ending = null,
            machines = emptyList(), machineEnding = null,
        )
        val minutes = 10 * 60_000L
        // The samples speak of a computer that is paired, when there is one.
        val computer = real.computers.lastOrNull()?.name ?: "studio-mac"
        val login = Prompt.Login(
            attempt = "sample", computer = computer, cli = "claude auth login", host = "claude.com",
            expiresAt = SystemClock.elapsedRealtime() + minutes, lifetime = minutes,
        )
        fun ending(kind: EndKind, detail: String = "") = base.copy(ending = Ending(computer, "claude", "claude.com", kind, detail))
        // A machine a computer asks to add, and the computer that asks: one that was paired
        // by its own code. The question lasts five minutes.
        val asks = real.computers.lastOrNull { it.addedBy == null }?.name ?: "studio-mac"
        val machine = MachineRequest(attempt = "sample-machine", computer = asks, name = "build-box", expiresAt = SystemClock.elapsedRealtime() + 5 * 60_000L)
        fun machineEnding(kind: MachineEndKind, detail: String = "") = base.copy(machineEnding = MachineEnding(asks, "build-box", kind, detail))
        return when (name) {
            "pairing_failed" -> base.copy(pairing = Pairing.Failed("the computer's answer was not valid; scan a new code"))
            "pairing_waiting" -> base.copy(pairing = Pairing.Waiting(computer))
            "pairing_slow" -> base.copy(pairing = Pairing.Waiting(computer, slow = true))
            "paired_tunnel" -> base.copy(pairing = Pairing.Done(computer, hosted = true))
            "request_long" -> base.copy(
                prompts = listOf(
                    login.copy(
                        host = "login.accounts.very-long-company-name.example.com",
                        cli = "node /Users/someone/projects/tools/node_modules/.bin/some-very-long-cli login --profile production --region eu-west-1 --no-open",
                        computer = "Someone's MacBook Pro (16-inch, 2026)",
                    )
                )
            )
            // A host of 25 characters: the narrow end of the fit rule, still on one line.
            "request_long_host" -> base.copy(prompts = listOf(login.copy(host = "login.microsoftonline.com", cli = "az login")))
            "request_soon" -> base.copy(prompts = listOf(login.copy(expiresAt = SystemClock.elapsedRealtime() + 45_000)))
            // A few seconds before the last minute starts, to see the time turn amber.
            "request_minute" -> base.copy(prompts = listOf(login.copy(attempt = "sample-minute", expiresAt = SystemClock.elapsedRealtime() + 64_000)))
            "note_page_closed" -> base.copy(prompts = listOf(login.copy(note = Note.PageClosed)))
            "note_no_browser" -> base.copy(prompts = listOf(login.copy(note = Note.NoBrowser)))
            "note_could_not_listen" -> base.copy(prompts = listOf(login.copy(note = Note.CouldNotListen)))
            "note_not_taken" -> base.copy(prompts = listOf(login.copy(note = Note.NotTaken("the CLI's listener is busy"))))
            "code" -> base.copy(
                prompts = listOf(
                    Prompt.Code(
                        attempt = "sample", computer = computer, cli = "gh auth login --web", host = "github.com",
                        expiresAt = SystemClock.elapsedRealtime() + minutes, lifetime = minutes,
                        userCode = "1A2B-3C4D", verificationUrl = "https://github.com/login/device",
                    )
                )
            )
            "signing_sent" -> base.copy(signingIn = SigningIn(login, sent = true))
            "result_accepted" -> ending(EndKind.Accepted)
            "result_denied" -> ending(EndKind.Denied)
            "result_expired" -> ending(EndKind.Expired, "nobody signed in within 10 minutes")
            "result_listener_gone" -> ending(EndKind.ListenerGone, "the CLI stopped waiting: it finished in the local browser, or gave up")
            "result_rejected" -> ending(EndKind.Rejected, "the CLI's listener answered 400")
            "result_failed" -> ending(EndKind.Failed, "the CLI's listener did not answer")
            "result_refused" -> ending(EndKind.Refused, "this login was already used")
            "result_port_taken" -> ending(EndKind.PortTaken, "1455")
            "result_no_longer_open" -> ending(EndKind.NoLongerOpen)
            "machine" -> base.copy(machines = listOf(machine))
            "machine_long" -> base.copy(
                machines = listOf(machine.copy(attempt = "sample-machine-long", name = "ci-runner-eu-west-1-production-0042", computer = "Someone's MacBook Pro (16-inch, 2026)"))
            )
            "machine_adding" -> base.copy(machines = listOf(machine.copy(adding = true)))
            "machine_added" -> machineEnding(MachineEndKind.Added, "the machine was added")
            "machine_too_late" -> machineEnding(MachineEndKind.Expired, "the phone did not answer in time. Open Farloop on the phone and try again")
            "machine_cancelled" -> machineEnding(MachineEndKind.Cancelled, "it was cancelled on the computer")
            "machine_not_added" -> machineEnding(MachineEndKind.NotAdded, "no key could be made")
            else -> null
        }
    }
}
