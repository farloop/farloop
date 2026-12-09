package dev.farloop.android

import uniffi.farloop_ffi.Outcome

// A machine with no screen (a server, a cloud machine) cannot show a pairing code. A
// computer that is already paired asks this phone to take it on instead, and the person
// agrees here. What the question holds and how its ending is worded is in this file; the
// engine decides everything else, and Link.kt moves it.

/** The question "add this machine?", as the screen shows it. */
data class MachineRequest(
    val attempt: String,
    /** The paired computer that asks. */
    val computer: String,
    /** The machine it wants added. */
    val name: String,
    /** When the question runs out, on the clock of `SystemClock.elapsedRealtime`. */
    val expiresAt: Long,
    /** The person tapped Add, and the computer has not said how it went yet. */
    val adding: Boolean = false,
)

enum class MachineEndKind { Added, Expired, Cancelled, NotAdded }

/** How a question about a machine ended. [detail] is in the computer's or the engine's own words. */
data class MachineEnding(val computer: String, val name: String, val kind: MachineEndKind, val detail: String = "")

/**
 * What the computer's last word on a question means here. [added] says whether the person
 * tapped Add on this phone: a computer that calls a machine added without that tap has
 * added nothing, and the screen does not say it has.
 */
internal fun machineEndKind(result: Outcome, added: Boolean): MachineEndKind = when (result) {
    Outcome.ACCEPTED -> if (added) MachineEndKind.Added else MachineEndKind.NotAdded
    Outcome.EXPIRED -> MachineEndKind.Expired
    Outcome.LISTENER_GONE -> MachineEndKind.Cancelled
    Outcome.DENIED, Outcome.REJECTED, Outcome.FAILED -> MachineEndKind.NotAdded
}

/**
 * The words for an ending: a headline, and under it either a sentence of the app's own
 * ([text], with [names] in it) or what the computer said ([said], shown as it is).
 */
internal data class MachineWords(val title: Int, val text: Int? = null, val names: String = "", val said: String? = null)

internal fun MachineEnding.words(): MachineWords = when (kind) {
    MachineEndKind.Added -> MachineWords(R.string.machine_added, R.string.machine_added_text, names = name)
    MachineEndKind.Expired -> MachineWords(R.string.machine_too_late, R.string.machine_too_late_text, names = computer)
    MachineEndKind.Cancelled -> MachineWords(R.string.machine_cancelled, R.string.machine_cancelled_text, names = computer)
    MachineEndKind.NotAdded -> MachineWords(R.string.machine_not_added, said = detail.trim().takeIf { it.isNotEmpty() })
}
