package dev.farloop.android

import android.content.Intent
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** The release build has no debug hooks: a sign-in starts only from a tap on Continue to sign in. */
internal object DebugHooks {
    const val autoApprove = false
    const val plainCustomTab = false
    const val holdBrowser = false
    const val holdPairing = false

    /** Always empty here: the screens show the real state. */
    val preview: StateFlow<LinkState?> = MutableStateFlow(null)

    @Suppress("UNUSED_PARAMETER")
    fun handle(intent: Intent?, link: Link) = Unit
}
