package dev.farloop.android

import android.app.Activity
import android.content.Intent
import android.os.Bundle

/**
 * Receives farloop://done from a plain Custom Tab, the path used when the browser has no
 * Auth Tab, and returns to [MainActivity], which removes the tab sitting on top of it.
 * It reads nothing from the link that started it.
 */
class DoneActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
        finish()
    }
}
