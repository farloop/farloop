package dev.farloop.android

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PersistableBundle
import android.os.Process
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.browser.auth.AuthTabIntent
import androidx.browser.customtabs.CustomTabsClient
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.core.net.toUri
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import dev.farloop.android.ui.Actions
import dev.farloop.android.ui.FarloopScreen
import dev.farloop.android.ui.FarloopTheme
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * The app's one activity, and the only place a browser tab is opened from.
 *
 * There is no WebView here or anywhere else. A sign-in page is handed to the system auth
 * browser and never touched: Farloop opens the page and catches its last redirect.
 */
class MainActivity : ComponentActivity(), Browser {
    private val link get() = (application as FarloopApp).link
    private lateinit var authTab: ActivityResultLauncher<Intent>
    private lateinit var notificationPermission: ActivityResultLauncher<String>
    private var started = false

    /**
     * When this activity was made, when what is stored was seen to be read, and when a
     * paired computer was first in reach. For the launch screen.
     */
    private var created = 0L
    private var read = 0L
    private var reached = 0L

    /**
     * True from a cold start until the launch screen has gone. Under it the screens take
     * each other's place without motion, so the app comes out on things as they stand.
     */
    private val opening = mutableStateOf(false)
    private var leaving = false

    override fun onCreate(savedInstanceState: Bundle?) {
        // The launch screen (the mark on the screen background) gives way to Theme.Farloop.
        val launchScreen = installSplashScreen()
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        created = SystemClock.uptimeMillis()
        // Opened from cold, the app first finds out what there is to show.
        val cold = savedInstanceState == null && SystemClock.elapsedRealtime() - Process.getStartElapsedRealtime() < COLD_START_MS
        if (cold) {
            opening.value = true
            launchScreen.setKeepOnScreenCondition {
                val stays = findingOut()
                if (!stays) launchScreenLeaves()
                stays
            }
            lifecycleScope.launch {
                link.state.first { state -> state.computers.any { it.reach == Reach.Connected } }
                reached = SystemClock.uptimeMillis()
            }
            // Whatever happens to the launch screen, motion is back after this long.
            window.decorView.postDelayed(::launchScreenLeaves, LAUNCH_HOLD_MS + LAUNCH_FADE_MS)
        }
        // However an Auth Tab ends (the farloop:// redirect, the close button, back), this runs.
        authTab = AuthTabIntent.registerActivityResultLauncher(this) { link.tabClosed() }
        notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {}
        link.attach(this)

        val actions = Actions(
            // From the scanner or the paste field: a code that is not taken is said there.
            // (Debug builds can hold codes back, to look at the scanner with one in view.)
            pair = { code -> if (!DebugHooks.holdPairing) link.pair(code, inline = true) },
            dismissRefusal = link::dismissRefusal,
            clipboardText = ::clipboardText,
            openSettings = ::openSettings,
            cancelPairing = link::cancelPairing,
            dismissPairing = link::dismissPairing,
            forget = link::forget,
            clearRecent = link::clearRecent,
            signIn = link::approve,
            deny = link::deny,
            cancelSignIn = link::cancelSignIn,
            copyCode = ::copyCode,
            openPage = ::openPage,
            done = link::dismissEnding,
            addMachine = link::addMachine,
            declineMachine = link::declineMachine,
            stopWaitingForMachine = link::stopWaitingForMachine,
            machineDone = link::dismissMachineEnding,
        )
        setContent {
            val real by link.state.collectAsStateWithLifecycle()
            // Debug builds can put a made-up state on the screen (see DebugHooks); never in release.
            val preview by DebugHooks.preview.collectAsStateWithLifecycle()
            val shown = preview ?: real
            FarloopTheme { FarloopScreen(shown, actions, opening = opening.value) }
            // A push can only be shown with this permission, so it is asked for once a
            // computer is paired, and only when push is built in.
            val paired = shown.computers.isNotEmpty()
            LaunchedEffect(paired) { if (paired && Push.AVAILABLE) askForNotifications() }
        }
        if (savedInstanceState == null) DebugHooks.handle(intent, link)
    }

    /**
     * Whether the launch screen stays a moment longer. A sign-in that waits on a computer
     * reaches this phone a moment after the computer's relay does, and the home screen
     * opened in between would say "All quiet" for an instant before the request took its
     * place. So the launch screen stays until a request is here (or a machine a computer
     * asks to add), or a computer has been in reach for [SETTLE_MS] without one, or none
     * can be reached. It never stays longer than [LAUNCH_HOLD_MS], and it holds nothing
     * back: the link works meanwhile.
     */
    private fun findingOut(): Boolean {
        val now = SystemClock.uptimeMillis()
        if (now - created > LAUNCH_HOLD_MS || DebugHooks.preview.value != null) return false
        val state = link.state.value
        if (!state.ready) return true
        if (state.prompts.isNotEmpty() || state.signingIn != null || state.ending != null || state.pairing != null) return false
        // A machine a computer asks to add is waited for, and shown, like a sign-in request.
        if (state.machines.isNotEmpty() || state.machineEnding != null) return false
        // The paired computers are listed a moment after what is stored has been read.
        if (read == 0L) read = now
        if (state.computers.isEmpty()) return now - read < LISTING_MS
        if (state.computers.none { it.reach == Reach.Connected }) return state.computers.any { it.reach == Reach.Connecting }
        return now - (if (reached != 0L) reached else now) < SETTLE_MS
    }

    /** The launch screen fades away over a moment. Once it has, screens move again. */
    private fun launchScreenLeaves() {
        if (leaving) return
        leaving = true
        window.decorView.postDelayed({ opening.value = false }, LAUNCH_FADE_MS)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        DebugHooks.handle(intent, link)
    }

    override fun onStart() {
        super.onStart()
        started = true
        link.visible(true)
        Notifications.clearSignInNeeded(this)
    }

    override fun onResume() {
        super.onResume()
        // Back in front after a tab covered the app: the tab is gone. This is how a plain
        // Custom Tab's end is noticed; an Auth Tab also reports through its launcher.
        link.uncovered()
    }

    override fun onStop() {
        started = false
        link.covered()
        link.visible(false)
        super.onStop()
    }

    override fun onDestroy() {
        link.detach(this)
        super.onDestroy()
    }

    // MARK: The browser

    override fun canOpen() = started

    override fun openSignIn(attempt: String) {
        // Debug builds only: the page stays closed, so the screen behind the browser can be seen.
        if (DebugHooks.holdBrowser) return
        // Held in this variable only until the browser has it.
        val url = link.authorizeUrl(attempt)
        if (url == null) {
            link.browserFailed(attempt)
            return
        }
        try {
            val browser = CustomTabsClient.getPackageName(this, emptyList())
            val authTabs = browser != null && CustomTabsClient.isAuthTabSupported(this, browser) && !DebugHooks.plainCustomTab
            Log.i("Farloop", if (authTabs) "opening the sign-in page in an Auth Tab" else "opening the sign-in page in a Custom Tab")
            if (authTabs) {
                // The browser itself watches for farloop:// and closes the tab on it.
                AuthTabIntent.Builder().build().launch(authTab, url.toUri(), LoopbackCapture.DONE_SCHEME)
            } else {
                // No Auth Tab: a Custom Tab, or any browser. farloop://done then arrives
                // at DoneActivity, which returns here and so removes the tab.
                CustomTabsIntent.Builder().build().launchUrl(this, url.toUri())
            }
            link.browserOpened(attempt)
        } catch (_: ActivityNotFoundException) {
            link.browserFailed(attempt)
        }
    }

    override fun closeTab() {
        try {
            startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
        } catch (_: RuntimeException) {
            // The system did not let the app come forward. The tab stays until the person closes it.
        }
    }

    /** The page where a device code is typed. Nothing comes back from it. */
    private fun openPage(url: String) {
        try {
            CustomTabsIntent.Builder().build().launchUrl(this, url.toUri())
        } catch (_: ActivityNotFoundException) {
        }
    }

    // MARK: Pairing

    /** Where the camera permission can be given after it was refused. */
    private fun openSettings() {
        try {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        } catch (_: ActivityNotFoundException) {
        }
    }

    private fun clipboardText(): String? =
        getSystemService(ClipboardManager::class.java).primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString()

    /** The one thing Farloop ever puts on the clipboard, and only from the person's tap on Copy. */
    private fun copyCode(code: String) {
        val clip = ClipData.newPlainText(getString(R.string.code_label), code)
        // Keeps the code out of the clipboard preview and keyboard suggestions.
        clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
        getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
    }

    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT < 33) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    private companion object {
        /** A process younger than this was started to show this activity. */
        const val COLD_START_MS = 3000L

        /** The longest the launch screen is kept while the app finds out what to show. */
        const val LAUNCH_HOLD_MS = 1200L

        /** How long the list of paired computers may take to appear once the store is read. */
        const val LISTING_MS = 150L

        /** How long a computer that was just reached is given to hand over a sign-in. */
        const val SETTLE_MS = 300L

        /** How long the launch screen takes to fade away, roughly. */
        const val LAUNCH_FADE_MS = 250L
    }
}
