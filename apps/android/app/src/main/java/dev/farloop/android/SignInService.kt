package dev.farloop.android

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import java.io.IOException

/**
 * Owns the loopback listener while the sign-in page is open, and keeps the process in the
 * foreground for it. Without a foreground service the system freezes the process about a
 * minute after the browser covers the app, and the page's last redirect is never answered
 * (measured in spikes/android-loopback).
 *
 * Its type is `dataSync`, not `shortService`: a short service is stopped after three
 * minutes, and a sign-in with a second factor can take longer than that. `dataSync` is
 * allowed six hours a day, far more than a login that expires after ten minutes can use.
 *
 * It is started only from the person's tap on Sign in, and stops when the tab closes.
 */
class SignInService : Service() {
    private var listener: LoopbackCapture? = null
    private var target: CaptureTarget? = null

    private val link get() = (application as FarloopApp).link

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // First of all: a service started this way must go to the foreground at once.
        try {
            startForeground(Notifications.LISTENING_ID, Notifications.listening(this), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } catch (_: RuntimeException) {
            link.captureTarget()?.let(link::serviceEnded)
            stopSelf()
            return START_NOT_STICKY
        }
        val target = link.captureTarget()
        if (target == null) {
            // The sign-in ended before the service came up.
            stopSelf()
            return START_NOT_STICKY
        }
        if (this.target === target) return START_NOT_STICKY
        listener?.stop()
        this.target = target
        target.serviceUp = true

        val capture = LoopbackCapture(
            port = target.port,
            isCallback = { requestTarget -> link.claim(target, requestTarget) },
            onCaptured = { requestTarget -> link.captured(target, requestTarget) },
        )
        try {
            capture.start()
            listener = capture
            link.listening(target)
        } catch (_: IOException) {
            // The port is taken on this phone: whoever holds it could receive the callback.
            link.portTaken(target)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        // The system's daily limit for this kind of service ran out.
        target?.let(link::serviceEnded)
        stopSelf()
    }

    override fun onDestroy() {
        listener?.stop()
        listener = null
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null
}
