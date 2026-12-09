package dev.farloop.spike.loopback;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;

/**
 * Receives farloopspike://done from a plain Custom Tab and returns to MainActivity, which
 * removes the tab sitting on top of it.
 */
public class DoneActivity extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Spike.note("the custom-scheme redirect reached the app");
        startActivity(new Intent(this, MainActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
        finish();
    }
}
