package dev.farloop.android

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import java.net.URI
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import uniffi.farloop_ffi.Outcome
import uniffi.farloop_ffi.Phone
import uniffi.farloop_ffi.PhoneEvent
import uniffi.farloop_ffi.PhoneException

// What the screens show. Apart from the list of recent sign-ins (History.kt), none of it is
// stored; it lives as long as the process.

/** The state of the WebSocket to the relay, or the tunnel, a computer is reached through. */
enum class Reach { Connected, Connecting, Unreachable }

data class PairedComputer(
    val id: String,
    val name: String,
    /** The computer is its own relay, behind a tunnel whose address can change. */
    val hosted: Boolean,
    /** The host name of the relay or the tunnel. */
    val address: String,
    val reach: Reach,
    /** Out of reach for about ten seconds: time to say what can be done about it. */
    val stale: Boolean,
    /** For a machine that showed no code of its own: the name of the computer that asked to add it. */
    val addedBy: String? = null,
)

sealed interface Pairing {
    /** The code was read; the computer has not answered yet. [slow] after a while without one. */
    data class Waiting(val computer: String, val slow: Boolean = false) : Pairing
    data class Failed(val reason: String) : Pairing

    /** [hosted]: the computer is reached through its own tunnel, so nothing can push to this phone. */
    data class Done(val computer: String, val hosted: Boolean) : Pairing
}

/**
 * A code that was scanned or pasted and that the engine did not take, in the engine's
 * words. Shown where the code was entered, which stays open. [serial] tells two refusals
 * with the same reason apart.
 */
data class CodeRefusal(val reason: String, val serial: Int)

/** Why a sign-in request is on the screen again after the person tapped Sign in. */
sealed interface Note {
    data object PageClosed : Note
    data object NoBrowser : Note
    data object CouldNotListen : Note
    data class NotTaken(val reason: String) : Note
}

/** Something a paired computer asks the person to do. */
sealed interface Prompt {
    val attempt: String
    val computer: String
    val cli: String
    val host: String

    /** When it runs out, on the clock of `SystemClock.elapsedRealtime`. */
    val expiresAt: Long

    /** How long it had left when it reached this phone, in milliseconds: the countdown's full length. */
    val lifetime: Long

    data class Login(
        override val attempt: String,
        override val computer: String,
        override val cli: String,
        override val host: String,
        override val expiresAt: Long,
        override val lifetime: Long,
        val note: Note? = null,
    ) : Prompt

    data class Code(
        override val attempt: String,
        override val computer: String,
        override val cli: String,
        override val host: String,
        override val expiresAt: Long,
        override val lifetime: Long,
        val userCode: String,
        val verificationUrl: String,
    ) : Prompt
}

/** The sign-in under way. [sent] once the callback was captured and left for the computer. */
data class SigningIn(val prompt: Prompt.Login, val sent: Boolean)

enum class EndKind { Accepted, Rejected, Failed, Denied, Expired, ListenerGone, Refused, PortTaken, NoLongerOpen }

/**
 * How a request ended. [command] is the program's short name. [detail] is the computer's
 * own words, or the port for [EndKind.PortTaken].
 */
data class Ending(val computer: String, val command: String, val host: String, val kind: EndKind, val detail: String = "")

data class LinkState(
    /** False until the stored state has been read. */
    val ready: Boolean = false,
    val computers: List<PairedComputer> = emptyList(),
    val pairing: Pairing? = null,
    val refusal: CodeRefusal? = null,
    val prompts: List<Prompt> = emptyList(),
    val signingIn: SigningIn? = null,
    val ending: Ending? = null,
    /** The machines paired computers ask to add, oldest first, and how the last such question ended. */
    val machines: List<MachineRequest> = emptyList(),
    val machineEnding: MachineEnding? = null,
    /** The last sign-ins that went through this phone, newest first. */
    val recent: List<RecentSignIn> = emptyList(),
)

/** The activity, as the link sees it: the only thing that can put a browser tab on screen. */
interface Browser {
    /** True while a tab can be opened: the activity is on screen. */
    fun canOpen(): Boolean

    /** Opens the sign-in page of this login in the system auth browser. */
    fun openSignIn(attempt: String)

    /** Brings the app back in front of a tab that did not close by itself. */
    fun closeTab()
}

/**
 * The loopback address a sign-in listens on while its browser tab is open. It holds no
 * part of the login itself: the engine keeps the sign-in page's address and what to expect.
 */
class CaptureTarget(val attempt: String, val host: String, val port: Int) {
    /** Set when a request was recognised as the callback, before it is answered. */
    val claimed = AtomicBoolean(false)

    @Volatile
    var serviceUp = false

    @Volatile
    var tabOpen = false

    /** The activity went out of sight while the tab was open, so the tab really came up. */
    @Volatile
    var covered = false
}

/**
 * The one engine, the WebSockets around it, and what the screens show.
 *
 * Everything the phone decides is in the Rust engine. This class moves text frames between
 * it and one WebSocket per relay, turns its events into [LinkState], and stores what it
 * asks to keep. All engine calls that change something run on one thread, in order.
 */
class Link(private val context: Context) {
    private val engine = Executors.newSingleThreadScheduledExecutor { task -> Thread(task, "farloop-engine") }
    private val main = Handler(Looper.getMainLooper())
    private val vault = Vault(context)
    private val history = History(context)

    // The ping notices a dead connection: without it a silent drop would look connected.
    private val http = OkHttpClient.Builder().pingInterval(20, TimeUnit.SECONDS).build()

    @Volatile
    private var phone: Phone? = null
    private val relays = LinkedHashMap<String, Relay>()
    private var visible = false

    /** The activity is on screen, as last told by it. */
    @Volatile
    var onScreen = false
        private set
    private var pairingPatience: ScheduledFuture<*>? = null
    private var refusals = 0

    /** Who asked, for each request on show: to word how it ended and to list it afterwards. */
    private class Asked(val computer: String, val command: String, val host: String)

    private val asked = LinkedHashMap<String, Asked>()

    /** The request the newest entry in the list of recent sign-ins is about, if it is from this run. */
    private var lastListed: String? = null

    @Volatile
    private var capture: CaptureTarget? = null

    // Touched on the main thread only.
    private var browser: Browser? = null
    private var wantsOpen: String? = null

    private val shown = MutableStateFlow(LinkState())
    val state: StateFlow<LinkState> = shown.asStateFlow()

    private class Relay(val url: String) {
        var socket: WebSocket? = null
        var open = false
        var failures = 0
        var retry: ScheduledFuture<*>? = null

        /** Since when it has not been open, on the clock of `SystemClock.elapsedRealtime`. */
        var downSince = SystemClock.elapsedRealtime()

        /** Frames taken from the engine while the socket was down, sent when it is up. */
        val held = ArrayDeque<String>()
    }

    private fun engineCall(): Phone = checkNotNull(phone) { "the engine has not started" }

    // MARK: Start and visibility

    fun start() = engine.execute {
        phone = Phone(vault.load())
        shown.update { it.copy(ready = true, recent = history.load()) }
        sync()
        Push.start(context, ::pushToken)
    }

    /** The app keeps its relay connections while it is on screen or a sign-in is under way. */
    fun visible(now: Boolean) {
        onScreen = now
        if (now) openIfWanted()
        engine.execute {
            visible = now
            if (now) {
                // The person is looking: try again now, whatever the backoff said.
                for (relay in relays.values) {
                    relay.failures = 0
                    if (relay.retry != null) connect(relay)
                }
                sync()
            } else {
                // Not at once: turning the phone restarts the activity within the second.
                engine.schedule({ if (!wanted()) sync() }, 2, TimeUnit.SECONDS)
            }
        }
    }

    private fun wanted() = visible || capture != null

    // MARK: Relay connections

    /** Opens and closes sockets so there is one per relay the engine names, while wanted. */
    private fun sync() {
        val phone = engineCall()
        val needed = if (wanted()) {
            // A relay is also kept until frames held for it are sent, such as the goodbye
            // to a forgotten computer's relay.
            (phone.relays() + relays.values.filter { it.held.isNotEmpty() }.map { it.url }).toSet()
        } else {
            emptySet()
        }
        for (relay in relays.values.toList()) {
            if (relay.url in needed) continue
            relay.retry?.cancel(false)
            relay.retry = null
            // Closing sends what was queued on the socket first.
            relay.socket?.close(1000, null)
            relay.socket = null
            relay.open = false
            if (relay.held.isEmpty()) relays.remove(relay.url)
        }
        for (url in needed) {
            val relay = relays.getOrPut(url) { Relay(url).also(::watch) }
            // One that is waiting to retry keeps to its backoff.
            if (relay.socket == null && relay.retry == null) connect(relay)
        }
        showComputers()
    }

    /** Looks again once a relay that is down has been down long enough to say so. */
    private fun watch(relay: Relay) {
        engine.schedule({ if (relays[relay.url] === relay && !relay.open) showComputers() }, STALE_MS + 100, TimeUnit.MILLISECONDS)
    }

    private fun connect(relay: Relay) {
        relay.retry?.cancel(false)
        relay.retry = null
        if (relay.socket != null) return
        val request = try {
            Request.Builder().url(relay.url).build()
        } catch (_: IllegalArgumentException) {
            return
        }
        relay.socket = http.newWebSocket(request, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) = engine.execute { opened(relay, webSocket) }
            override fun onMessage(webSocket: WebSocket, text: String) = engine.execute { heard(relay, webSocket, text) }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
            }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = engine.execute { lost(relay, webSocket) }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = engine.execute { lost(relay, webSocket) }
        })
    }

    private fun opened(relay: Relay, socket: WebSocket) {
        if (relay.socket !== socket) return
        relay.open = true
        relay.failures = 0
        engineCall().connected(relay.url)
        flush()
        showComputers()
        while (relay.held.isNotEmpty()) {
            if (!socket.send(relay.held.first())) break
            relay.held.removeFirst()
        }
        // A relay that was kept only for its held frames can go now.
        sync()
    }

    private fun heard(relay: Relay, socket: WebSocket, frame: String) {
        if (relay.socket !== socket) return
        val events = engineCall().received(relay.url, frame)
        flush()
        events.forEach(::handle)
    }

    private fun lost(relay: Relay, socket: WebSocket) {
        if (relay.socket !== socket) return
        relay.socket = null
        if (relay.open) {
            relay.open = false
            relay.downSince = SystemClock.elapsedRealtime()
            watch(relay)
        }
        if (relays[relay.url] === relay && wanted()) {
            relay.failures++
            val delay = minOf(30_000L, 1000L shl minOf(relay.failures - 1, 5))
            relay.retry = engine.schedule({
                relay.retry = null
                if (relays[relay.url] === relay && wanted()) connect(relay)
            }, delay, TimeUnit.MILLISECONDS)
        }
        showComputers()
    }

    /**
     * Sends what the engine has queued, each frame to its relay. Called after every engine
     * call that may queue something.
     *
     * A frame for a relay whose socket is down is held and sent when the socket opens.
     * [regenerated] is for calls that only queue what `connected` queues again at that
     * moment (starting a pairing, a new push address): holding those would send them twice.
     */
    private fun flush(regenerated: Boolean = false) {
        for (outgoing in engineCall().takeOutgoing()) {
            val relay = relays[outgoing.relay]
            if (relay?.open == true && relay.socket?.send(outgoing.frame) == true) continue
            if (regenerated) continue
            val held = (relay ?: Relay(outgoing.relay).also { relays[it.url] = it }).held
            held.addLast(outgoing.frame)
            if (held.size > MAX_HELD) held.removeFirst()
        }
    }

    /**
     * The paired computers, each with the state of the WebSocket it is reached through.
     * One that has been out of reach for about ten seconds is marked stale.
     */
    private fun showComputers() {
        val now = SystemClock.elapsedRealtime()
        val computers = engineCall().computers().map { computer ->
            val relay = relays[computer.relay]
            val reach = when {
                relay?.open == true -> Reach.Connected
                (relay?.failures ?: 0) > 0 -> Reach.Unreachable
                else -> Reach.Connecting
            }
            PairedComputer(
                id = computer.id,
                name = computer.name,
                hosted = computer.hosted,
                address = hostOf(computer.relay),
                reach = reach,
                stale = reach == Reach.Unreachable && relay != null && now - relay.downSince >= STALE_MS,
                addedBy = computer.addedBy,
            )
        }
        shown.update { it.copy(computers = computers) }
    }

    /** `relay.farloop.dev` out of `wss://relay.farloop.dev/v1`. */
    private fun hostOf(relay: String): String =
        runCatching { URI(relay).host }.getOrNull() ?: relay.substringAfter("://").substringBefore('/').substringBefore(':')

    // MARK: What the engine reports

    private fun handle(event: PhoneEvent) {
        when (event) {
            is PhoneEvent.Paired -> {
                save()
                pairingPatience?.cancel(false)
                Log.i(TAG, "paired with a computer")
                // The engine puts a new pairing, or one that replaces an old one, last.
                val hosted = engineCall().computers().lastOrNull { it.name == event.computer }?.hosted == true
                shown.update { it.copy(pairing = Pairing.Done(event.computer, hosted)) }
                sync()
            }

            is PhoneEvent.PairingFailed -> {
                pairingPatience?.cancel(false)
                shown.update { it.copy(pairing = Pairing.Failed(event.reason)) }
                sync()
            }

            is PhoneEvent.Request -> {
                val lifetime = lifetime(event.expiresInSeconds)
                val prompt = Prompt.Login(event.attempt, event.computer, event.cli, event.signInHost, SystemClock.elapsedRealtime() + lifetime, lifetime)
                add(prompt)
                // Debug builds only (see DebugHooks): the one sign-in that starts without a tap.
                if (DebugHooks.autoApprove) approveNow(event.attempt)
            }

            is PhoneEvent.Code -> {
                val lifetime = lifetime(event.expiresInSeconds)
                add(
                    Prompt.Code(
                        event.attempt, event.computer, event.cli, event.host, SystemClock.elapsedRealtime() + lifetime, lifetime,
                        userCode = event.userCode, verificationUrl = event.verificationUrl,
                    )
                )
            }

            is PhoneEvent.Refused -> {
                val signingIn = shown.value.signingIn?.takeIf { it.prompt.attempt == event.attempt } ?: return
                if (event.isFinal) {
                    // The request stays known: the computer may still say how it ended there.
                    val ending = ended(event.attempt, EndKind.Refused, event.reason, keep = true) ?: return
                    shown.update { it.copy(signingIn = null, ending = ending) }
                } else {
                    // The login is still open on the computer: the person can try again.
                    val again = signingIn.prompt.copy(note = Note.NotTaken(event.reason))
                    shown.update { it.copy(signingIn = null, prompts = listOf(again) + it.prompts) }
                }
            }

            is PhoneEvent.Introduction -> machineAsked(event)

            is PhoneEvent.Outcome -> {
                if (machineOutcome(event)) return
                // Only for a request that is on show and has not been ended on the phone.
                if (event.attempt !in asked) return
                // It ended with the sign-in page still open and nothing captured (it ran
                // out, or finished on the computer): the page is of no use any more. After
                // a capture the tab is already closing by itself.
                capture?.let { if (it.attempt == event.attempt && !it.claimed.get()) stopCapture(closeTab = true) }
                val kind = when (event.result) {
                    Outcome.ACCEPTED -> EndKind.Accepted
                    Outcome.REJECTED -> EndKind.Rejected
                    Outcome.FAILED -> EndKind.Failed
                    Outcome.DENIED -> EndKind.Denied
                    Outcome.EXPIRED -> EndKind.Expired
                    Outcome.LISTENER_GONE -> EndKind.ListenerGone
                }
                val ending = ended(event.attempt, kind, event.detail) ?: return
                // The host, the time and how it ended: all a log may hold.
                Log.i(TAG, "sign-in at ${ending.host} ended: $kind")
                shown.update { state ->
                    state.copy(
                        prompts = state.prompts.filter { it.attempt != event.attempt },
                        signingIn = state.signingIn?.takeUnless { it.prompt.attempt == event.attempt },
                        ending = ending,
                    )
                }
            }
        }
    }

    private fun lifetime(seconds: ULong) = seconds.toLong().coerceIn(0, 24 * 3600) * 1000

    private fun add(prompt: Prompt) {
        asked[prompt.attempt] = Asked(prompt.computer, History.shortName(prompt.cli), prompt.host)
        while (asked.size > MAX_ASKED) asked.remove(asked.keys.first())
        // A new request takes the place of an old result on the screen.
        shown.update { state -> state.copy(prompts = state.prompts.filter { it.attempt != prompt.attempt } + prompt, ending = null, machineEnding = null) }
        // The computer says when a request runs out. Should that never arrive (the relay
        // is out of reach), the request still leaves the screen once its time is up.
        engine.schedule({ ranOut(prompt.attempt) }, prompt.lifetime + EXPIRY_GRACE_MS, TimeUnit.MILLISECONDS)
    }

    /** Its time is up and the computer has not said so: a request still waiting for an answer ends here. */
    private fun ranOut(attempt: String) {
        if (shown.value.prompts.none { it.attempt == attempt }) return
        val ending = ended(attempt, EndKind.Expired) ?: return
        shown.update { state -> state.copy(prompts = state.prompts.filter { it.attempt != attempt }, ending = ending) }
    }

    /**
     * How a request on show ended, for the result screen, and one more line in the list of
     * recent sign-ins. Null when the request is not on show or was already ended.
     * With [keep] the request stays known, and a later ending replaces this one in the list.
     */
    private fun ended(attempt: String, kind: EndKind, detail: String = "", keep: Boolean = false): Ending? {
        val who = (if (keep) asked[attempt] else asked.remove(attempt)) ?: return null
        val entry = RecentSignIn(who.host, who.command, who.computer, kind, System.currentTimeMillis())
        val before = shown.value.recent
        val recent = (listOf(entry) + if (lastListed == attempt) before.drop(1) else before).take(History.KEPT)
        lastListed = attempt
        history.store(recent)
        shown.update { it.copy(recent = recent) }
        return Ending(who.computer, who.command, who.host, kind, detail)
    }

    fun clearRecent() = engine.execute {
        lastListed = null
        history.store(emptyList())
        shown.update { it.copy(recent = emptyList()) }
    }

    private fun save() {
        vault.store(engineCall().save())
    }

    // MARK: Pairing

    /**
     * Starts pairing from the text of the computer's QR code. A code the engine does not
     * take ends the pairing, or with [inline] is reported to the scanner or the paste
     * field that sent it, which stays open.
     */
    fun pair(code: String, inline: Boolean = false) = engine.execute {
        // One at a time: the camera can read the same code again before the scanner closes.
        if (shown.value.pairing is Pairing.Waiting) return@execute
        val phone = engineCall()
        val computer = try {
            phone.beginPairing(code.trim(), phoneName())
        } catch (refused: PhoneException.Refused) {
            shown.update {
                if (inline) it.copy(refusal = CodeRefusal(refused.reason, ++refusals)) else it.copy(pairing = Pairing.Failed(refused.reason))
            }
            return@execute
        }
        flush(regenerated = true)
        shown.update { it.copy(pairing = Pairing.Waiting(computer), refusal = null) }
        sync()
        pairingPatience?.cancel(false)
        pairingPatience = engine.schedule({
            shown.update { state -> if (state.pairing is Pairing.Waiting) state.copy(pairing = Pairing.Waiting(computer, slow = true)) else state }
        }, 20, TimeUnit.SECONDS)
    }

    /** The person gave up waiting for the computer's answer. */
    fun cancelPairing() = engine.execute {
        if (shown.value.pairing !is Pairing.Waiting) return@execute
        pairingPatience?.cancel(false)
        engineCall().cancelPairing()
        // What this queues ends a subscription on the open connection. With the connection
        // down there is none to end, so the frame is not held for later.
        flush(regenerated = true)
        shown.update { it.copy(pairing = null) }
        sync()
    }

    /** Leaves the screen that says how a pairing ended. */
    fun dismissPairing() = engine.execute { shown.update { if (it.pairing is Pairing.Waiting) it else it.copy(pairing = null) } }

    fun dismissRefusal() = engine.execute { shown.update { it.copy(refusal = null) } }

    fun forget(computerId: String) = engine.execute {
        engineCall().forget(computerId)
        flush()
        save()
        sync()
    }

    private fun phoneName(): String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.takeIf { it.isNotBlank() } ?: Build.MODEL

    /** A push address from Firebase. Only ever called when push is built in. */
    fun pushToken(token: String) = engine.execute {
        val phone = engineCall()
        val before = phone.save()
        phone.setPush("fcm", token, false)
        flush(regenerated = true)
        val after = phone.save()
        if (after != before) vault.store(after)
    }

    // MARK: A sign-in

    /** The person tapped Sign in. */
    fun approve(attempt: String) = engine.execute { approveNow(attempt) }

    private fun approveNow(attempt: String) {
        // One sign-in at a time. A finished one whose tab has not reported closed yet gives way.
        capture?.let { if (it.claimed.get()) stopCapture(closeTab = true) else return }
        val prompt = shown.value.prompts.firstOrNull { it.attempt == attempt } as? Prompt.Login ?: return
        val signIn = engineCall().signIn(attempt)
        if (signIn == null) {
            val ending = ended(attempt, EndKind.NoLongerOpen)
            shown.update { it.copy(prompts = it.prompts - prompt, ending = ending ?: it.ending) }
            return
        }
        val target = CaptureTarget(attempt, signIn.redirectHost, signIn.redirectPort.toInt())
        capture = target
        shown.update { it.copy(prompts = it.prompts - prompt, signingIn = SigningIn(prompt.copy(note = null), sent = false)) }
        // The relay link now stays up even while the browser covers the app.
        sync()
        try {
            context.startForegroundService(Intent(context, SignInService::class.java))
        } catch (_: IllegalStateException) {
            // The app left the screen between the tap and here.
            capture = null
            backToPrompt(target, Note.CouldNotListen)
        }
    }

    /** For the service: what to listen on, or null when no sign-in is under way. */
    fun captureTarget(): CaptureTarget? = capture

    /** The service is listening on both loopback addresses: the page can open. */
    fun listening(target: CaptureTarget) = engine.execute {
        if (capture !== target) {
            stopService()
            return@execute
        }
        main.post {
            wantsOpen = target.attempt
            openIfWanted()
        }
    }

    /** The service could not bind the port: another app holds it. The request is denied. */
    fun portTaken(target: CaptureTarget) = engine.execute {
        if (capture !== target) return@execute
        capture = null
        Log.i(TAG, "port ${target.port} is taken on this phone; the sign-in was denied")
        denyOnEngine(target.attempt)
        val ending = ended(target.attempt, EndKind.PortTaken, target.port.toString())
        shown.update { it.copy(signingIn = null, ending = ending ?: it.ending) }
        sync()
    }

    /** The service could not start, or the system stopped it. */
    fun serviceEnded(target: CaptureTarget) = engine.execute {
        if (capture !== target) return@execute
        stopCapture(closeTab = true)
        if (!target.claimed.get()) backToPrompt(target, Note.CouldNotListen)
    }

    private fun openIfWanted() {
        val browser = browser ?: return
        val attempt = wantsOpen ?: return
        if (!browser.canOpen()) return
        wantsOpen = null
        if (capture?.attempt == attempt) browser.openSignIn(attempt)
    }

    /**
     * The sign-in page's address, for the activity to hand to the browser. It is read from
     * the engine at that moment and kept nowhere in the app.
     */
    fun authorizeUrl(attempt: String): String? = phone?.signIn(attempt)?.authorizeUrl

    /** The activity asked the browser to show the page. */
    fun browserOpened(attempt: String) {
        capture?.takeIf { it.attempt == attempt }?.tabOpen = true
    }

    /** No browser could show the page. */
    fun browserFailed(attempt: String) = engine.execute {
        val target = capture?.takeIf { it.attempt == attempt } ?: return@execute
        stopCapture(closeTab = false)
        backToPrompt(target, Note.NoBrowser)
    }

    /** The person tapped Cancel while the page was opening, or stopped waiting for the answer. */
    fun cancelSignIn() = engine.execute {
        val target = capture
        if (target != null && !target.claimed.get()) {
            stopCapture(closeTab = true)
            backToPrompt(target, null)
        } else {
            // Only the wait for the computer's answer is left: stop showing it.
            shown.update { it.copy(signingIn = null) }
        }
    }

    /**
     * From a listener thread: is this request the login's callback? The engine decides,
     * from the address the browser asked for.
     */
    fun claim(target: CaptureTarget, requestTarget: String): Boolean {
        val phone = phone ?: return false
        if (capture !== target) return false
        if (phone.callbackProblem(target.attempt, callbackUrl(target, requestTarget)) != null) return false
        target.claimed.set(true)
        return true
    }

    /** From a listener thread, after the callback was answered: send it to the computer. */
    fun captured(target: CaptureTarget, requestTarget: String) = engine.execute {
        try {
            engineCall().sendCallback(target.attempt, callbackUrl(target, requestTarget))
        } catch (refused: PhoneException.Refused) {
            // The engine checks again as it sends; the login can have ended in between.
            if (capture === target) stopCapture(closeTab = true)
            if (shown.value.signingIn?.prompt?.attempt == target.attempt) {
                val ending = ended(target.attempt, EndKind.NoLongerOpen)
                shown.update { it.copy(signingIn = null, ending = ending ?: it.ending) }
            }
            return@execute
        }
        flush()
        shown.update { state ->
            state.copy(signingIn = state.signingIn?.let { if (it.prompt.attempt == target.attempt) it.copy(sent = true) else it })
        }
        // The answer to the callback closes the tab by itself. If the browser did not
        // follow it, the app comes forward, which removes the tab.
        engine.schedule({ if (capture === target && target.tabOpen) main.post { browser?.closeTab() } }, 2500, TimeUnit.MILLISECONDS)
        // The service has nothing left to keep alive once the callback is on its way.
        engine.schedule({ if (capture === target) stopCapture(closeTab = false) }, 30, TimeUnit.SECONDS)
    }

    private fun callbackUrl(target: CaptureTarget, requestTarget: String) = "http://${target.host}:${target.port}$requestTarget"

    /** The activity is out of sight. With a tab open, that means the tab is covering it. */
    fun covered() {
        capture?.let { if (it.tabOpen) it.covered = true }
    }

    /** The activity is back in front. After being covered by a tab, the tab is gone. */
    fun uncovered() {
        if (capture?.let { it.tabOpen && it.covered } == true) tabClosed()
    }

    /** The sign-in tab closed, for whatever reason: the listener and its service stop. */
    fun tabClosed() = engine.execute {
        val target = capture ?: return@execute
        if (!target.tabOpen) return@execute
        target.tabOpen = false
        stopCapture(closeTab = false)
        if (!target.claimed.get()) backToPrompt(target, Note.PageClosed)
    }

    /** Stops listening and lets the service go. */
    private fun stopCapture(closeTab: Boolean) {
        val target = capture ?: return
        capture = null
        // A service that has not come up yet finds no target when it does, and stops itself.
        if (target.serviceUp) stopService()
        if (closeTab && target.tabOpen) main.post { browser?.closeTab() }
        target.tabOpen = false
        main.post { if (wantsOpen == target.attempt) wantsOpen = null }
        engine.schedule({ if (!wanted()) sync() }, 2, TimeUnit.SECONDS)
    }

    private fun stopService() {
        context.stopService(Intent(context, SignInService::class.java))
    }

    /** Nothing was captured and the login is still open: the request is shown again. */
    private fun backToPrompt(target: CaptureTarget, note: Note?) {
        val prompt = shown.value.signingIn?.prompt?.takeIf { it.attempt == target.attempt } ?: return
        shown.update { it.copy(signingIn = null, prompts = listOf(prompt.copy(note = note)) + it.prompts) }
        if (SystemClock.elapsedRealtime() >= prompt.expiresAt + EXPIRY_GRACE_MS) ranOut(prompt.attempt)
    }

    // MARK: Deny, and the result

    fun deny(attempt: String) = engine.execute {
        val prompt = shown.value.prompts.firstOrNull { it.attempt == attempt } ?: return@execute
        denyOnEngine(attempt)
        // Ended here: the computer's own "denied" that follows is not shown a second time.
        val ending = ended(attempt, EndKind.Denied)
        shown.update { it.copy(prompts = it.prompts - prompt, ending = ending ?: it.ending) }
    }

    private fun denyOnEngine(attempt: String) {
        try {
            engineCall().deny(attempt)
        } catch (_: PhoneException.Refused) {
            // The login is already over.
        }
        flush()
    }

    fun dismissEnding() = engine.execute { shown.update { it.copy(ending = null) } }

    // MARK: A machine a paired computer asks to add

    /** Who asked about each machine, and whether this phone has taken it on. */
    private class MachineAsked(val computer: String, val name: String) {
        /** The person tapped Add, and the engine added the machine. */
        var added = false
    }

    private val machinesAsked = LinkedHashMap<String, MachineAsked>()

    /** A paired computer asks to add a machine. Nothing is added here: the question is shown. */
    private fun machineAsked(event: PhoneEvent.Introduction) {
        val lifetime = lifetime(event.expiresInSeconds)
        val request = MachineRequest(event.attempt, event.computer, event.name, SystemClock.elapsedRealtime() + lifetime)
        machinesAsked[event.attempt] = MachineAsked(event.computer, event.name)
        while (machinesAsked.size > MAX_ASKED) machinesAsked.remove(machinesAsked.keys.first())
        // A new question takes the place of an old result on the screen, as a sign-in request does.
        shown.update { state ->
            val waiting = state.machines.filter { it.attempt != request.attempt && it.attempt in machinesAsked }
            state.copy(machines = waiting + request, ending = null, machineEnding = null)
        }
        // The computer says when the question runs out. Should that never arrive, it
        // still leaves the screen once its time is up.
        engine.schedule({ machineRanOut(event.attempt) }, lifetime + EXPIRY_GRACE_MS, TimeUnit.MILLISECONDS)
    }

    /**
     * The person tapped Add. This is the only place a machine is added from, and the
     * screen's Add button the only thing that calls it.
     */
    fun addMachine(attempt: String) = engine.execute {
        if (shown.value.machines.none { it.attempt == attempt && !it.adding }) return@execute
        try {
            engineCall().acceptIntroduction(attempt)
        } catch (refused: PhoneException.Refused) {
            // The question is over on the computer, or this phone knows the machine already.
            flush()
            endMachine(attempt, MachineEndKind.NotAdded, refused.reason)
            return@execute
        }
        // The machine is a computer of this phone from now on: stored at once, as after a pairing.
        save()
        flush()
        machinesAsked[attempt]?.added = true
        Log.i(TAG, "added a machine a paired computer asked for")
        shown.update { state -> state.copy(machines = state.machines.map { if (it.attempt == attempt) it.copy(adding = true) else it }) }
        sync()
    }

    /** The person tapped Don't add: the computer is told, and the question closes at once. */
    fun declineMachine(attempt: String) = engine.execute {
        if (shown.value.machines.none { it.attempt == attempt && !it.adding }) return@execute
        machinesAsked.remove(attempt)
        denyOnEngine(attempt)
        shown.update { state -> state.copy(machines = state.machines.filter { it.attempt != attempt }) }
    }

    /** The person stopped waiting for the computer's answer after Add. What it says later is still shown. */
    fun stopWaitingForMachine(attempt: String) = engine.execute {
        shown.update { state -> state.copy(machines = state.machines.filterNot { it.attempt == attempt && it.adding }) }
    }

    /** The computer's last word on a question about a machine. False when [event] is about something else. */
    private fun machineOutcome(event: PhoneEvent.Outcome): Boolean {
        val asked = machinesAsked[event.attempt] ?: return false
        val kind = machineEndKind(event.result, asked.added)
        // The engine keeps a machine the computer confirms and forgets one it does not
        // (no key was made for it). Either way what it holds now is stored again, as it
        // asks, and the list of computers follows.
        if (asked.added) {
            save()
            sync()
        }
        Log.i(TAG, "a question about a machine ended: $kind")
        endMachine(event.attempt, kind, event.detail)
        return true
    }

    /** Its time is up and the computer has not said so: a question still waiting for an answer ends here. */
    private fun machineRanOut(attempt: String) {
        if (shown.value.machines.any { it.attempt == attempt && !it.adding }) endMachine(attempt, MachineEndKind.Expired)
    }

    /** A question about a machine is over: it leaves the screen, which then says how it ended. */
    private fun endMachine(attempt: String, kind: MachineEndKind, detail: String = "") {
        val asked = machinesAsked.remove(attempt)
        shown.update { state ->
            state.copy(
                machines = state.machines.filter { it.attempt != attempt },
                machineEnding = asked?.let { MachineEnding(it.computer, it.name, kind, detail) } ?: state.machineEnding,
            )
        }
    }

    fun dismissMachineEnding() = engine.execute { shown.update { it.copy(machineEnding = null) } }

    // MARK: The activity

    fun attach(activity: Browser) {
        browser = activity
        openIfWanted()
    }

    fun detach(activity: Browser) {
        if (browser === activity) browser = null
    }

    private companion object {
        const val TAG = "Farloop"
        const val MAX_HELD = 64
        const val MAX_ASKED = 32

        /** How long a computer is out of reach before its card says what to do. */
        const val STALE_MS = 10_000L

        /** How long past its time a request waits for the computer's own word that it ran out. */
        const val EXPIRY_GRACE_MS = 5_000L
    }
}
