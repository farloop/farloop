package dev.farloop.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent

/** The two notifications the app has. Neither says anything about a login. */
internal object Notifications {
    private const val LISTENING_CHANNEL = "listening"
    private const val REQUEST_CHANNEL = "requests"
    const val LISTENING_ID = 1
    private const val REQUEST_ID = 2

    /** Shown by the foreground service while a sign-in page is open. */
    fun listening(context: Context): Notification {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(LISTENING_CHANNEL, context.getString(R.string.channel_listening), NotificationManager.IMPORTANCE_LOW)
        )
        return Notification.Builder(context, LISTENING_CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_farloop)
            .setContentTitle(context.getString(R.string.notification_listening_title))
            .setContentText(context.getString(R.string.notification_listening_text))
            .setContentIntent(open(context))
            .setOngoing(true)
            .build()
    }

    /** Posted when a push arrives. The push has no content; the app fetches the request when opened. */
    fun signInNeeded(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(REQUEST_CHANNEL, context.getString(R.string.channel_requests), NotificationManager.IMPORTANCE_HIGH)
        )
        val notification = Notification.Builder(context, REQUEST_CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_farloop)
            .setContentTitle(context.getString(R.string.notification_request_title))
            .setContentText(context.getString(R.string.notification_request_text))
            .setContentIntent(open(context))
            .setAutoCancel(true)
            .build()
        // Without the notification permission this does nothing.
        manager.notify(REQUEST_ID, notification)
    }

    fun clearSignInNeeded(context: Context) {
        context.getSystemService(NotificationManager::class.java).cancel(REQUEST_ID)
    }

    /** Brings the app's task forward as it is, a sign-in tab included. */
    private fun open(context: Context): PendingIntent {
        val intent = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?: Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    }
}
