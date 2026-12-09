package dev.farloop.android

import android.content.Context

/**
 * Push, when it is not built in: there is no app/google-services.json. The app then works
 * when opened by hand. The Firebase version of this object is in src/push.
 */
internal object Push {
    const val AVAILABLE = false

    @Suppress("UNUSED_PARAMETER")
    fun start(context: Context, onToken: (String) -> Unit) = Unit
}
