package dev.farloop.android

import android.content.Context
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

/**
 * Push through Firebase Cloud Messaging. This source set is compiled only when
 * app/google-services.json exists (see app/build.gradle.kts).
 */
internal object Push {
    const val AVAILABLE = true

    /**
     * Asks Firebase for this phone's push address and hands it over when it is known.
     *
     * This is the registration token. Firebase Messaging 26 marks it deprecated in favour
     * of addressing a phone by its Firebase installation ID (`register()` and
     * `onRegistered`, switched on by a manifest flag). Which of the two the relay's sender
     * will use is not decided, so the token stays until that sender exists.
     */
    @Suppress("UNUSED_PARAMETER", "DEPRECATION")
    fun start(context: Context, onToken: (String) -> Unit) {
        FirebaseMessaging.getInstance().token.addOnSuccessListener { token -> onToken(token) }
    }
}

class PushService : FirebaseMessagingService() {
    private val link get() = (application as FarloopApp).link

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onNewToken(token: String) {
        link.pushToken(token)
    }

    /**
     * The relay's push carries nothing: it only means "open the app". The request itself
     * is fetched and opened by the engine once the app is on screen.
     */
    override fun onMessageReceived(message: RemoteMessage) {
        if (!link.onScreen) Notifications.signInNeeded(this)
    }
}
