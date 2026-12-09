package dev.farloop.spike.loopback;

import android.app.ActivityManager;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.text.InputType;
import android.util.Base64;
import android.util.Log;
import android.view.View;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.activity.ComponentActivity;
import androidx.activity.result.ActivityResultLauncher;
import androidx.browser.auth.AuthTabIntent;
import androidx.browser.customtabs.CustomTabsClient;
import androidx.browser.customtabs.CustomTabsIntent;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Collections;
import java.util.Random;
import java.util.UUID;

/** Runs one sign-in: loopback listener up, browser tab open, capture, tab closed. */
public class MainActivity extends ComponentActivity {
    private static final class Target {
        final String host;
        final int port;
        final String path;

        Target(String host, int port, String path) {
            this.host = host;
            this.port = port;
            this.path = path;
        }
    }

    private EditText urlField;
    private CheckBox authTabBox, keepAliveBox, schemeBox, ephemeralBox;
    private TextView capturedView, logView;
    private ActivityResultLauncher<Intent> authTabLauncher;
    private LoopbackCapture capture;
    private boolean tabOpen;
    private boolean coveredByTab;
    private boolean autotest;
    private String onlyFamily;
    private volatile boolean ticking;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Spike.init(this);
        authTabLauncher = AuthTabIntent.registerActivityResultLauncher(this, this::authTabFinished);
        setContentView(buildUi());
        Spike.onChange = this::refresh;
        refresh();
        if (state == null) handle(getIntent());
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        handle(intent);
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (tabOpen) coveredByTab = true;
    }

    @Override
    protected void onResume() {
        super.onResume();
        // Coming back to the front after the tab covered the app means the tab is gone.
        if (tabOpen && coveredByTab) {
            Spike.note(Spike.captured == null ? "back in the app; the tab closed before anything was captured"
                    : "back in the app; the tab is closed");
            finishRun();
        }
    }

    // MARK: Entry points

    /**
     * Spike-only test hooks, so a computer can drive the app over USB:
     * --es authorize_b64 starts a real sign-in; --ez autotest true runs the self-test.
     */
    private void handle(Intent intent) {
        if (intent == null || tabOpen) return;
        if (intent.hasExtra("mode")) authTabBox.setChecked(!"customtab".equals(intent.getStringExtra("mode")));
        if (intent.hasExtra("keepalive")) keepAliveBox.setChecked(intent.getBooleanExtra("keepalive", true));
        if (intent.hasExtra("scheme")) schemeBox.setChecked(intent.getBooleanExtra("scheme", true));
        if (intent.hasExtra("ephemeral")) ephemeralBox.setChecked(intent.getBooleanExtra("ephemeral", false));
        if (intent.hasExtra("only")) onlyFamily = intent.getStringExtra("only");

        String authorize = decode(intent.getStringExtra("authorize_b64"));
        String start = decode(intent.getStringExtra("start_b64"));
        if (authorize != null) {
            urlField.setText(authorize);
            startFromText();
        } else if (intent.getBooleanExtra("autotest", false)) {
            autotest = true;
            if (start != null) {
                start(Uri.parse(start), new Target("localhost", intent.getIntExtra("port", 0), "/callback"));
            } else {
                selfTest();
            }
        }
    }

    private static String decode(String base64) {
        return base64 == null ? null : new String(Base64.decode(base64, Base64.URL_SAFE), StandardCharsets.UTF_8);
    }

    /** Where the authorize URL says the browser will end up, if that is a loopback address. */
    private static Target target(Uri authorize) {
        String raw = authorize.getQueryParameter("redirect_uri");
        if (raw == null) return null;
        Uri redirect = Uri.parse(raw);
        String host = redirect.getHost() == null ? "" : redirect.getHost().toLowerCase();
        if (!"http".equals(redirect.getScheme()) || redirect.getPort() <= 0) return null;
        if (!Arrays.asList("localhost", "127.0.0.1", "::1", "[::1]").contains(host)) return null;
        String path = redirect.getPath();
        return new Target(host, redirect.getPort(), path == null || path.isEmpty() ? "/" : path);
    }

    private void startFromText() {
        Uri url = Uri.parse(urlField.getText().toString().trim());
        if (!"https".equals(url.getScheme())) {
            reset("That is not an https URL.");
            return;
        }
        Target target = target(url);
        if (target == null) {
            reset("No http://localhost (or 127.0.0.1) redirect_uri in that URL, so there is nothing to capture.");
            return;
        }
        start(url, target);
    }

    /**
     * No account needed: a public redirector plays the identity provider and bounces the
     * tab from an https page to http://localhost:PORT/callback, like a real login does.
     */
    private void selfTest() {
        int port = 49152 + new Random().nextInt(11848);
        String last = "http://localhost:" + port + "/callback?code=SELFTEST&state=" + UUID.randomUUID();
        start(Uri.parse("https://postman-echo.com/redirect-to?url=" + Uri.encode(last)),
                new Target("localhost", port, "/callback"));
    }

    // MARK: One run

    private void reset(String message) {
        Spike.reset();
        Spike.note(message);
    }

    private void start(Uri url, Target target) {
        if (tabOpen) return;
        reset("expecting " + url.getHost() + " to end on http://" + target.host + ":" + target.port + target.path);

        String browser = CustomTabsClient.getPackageName(this, Collections.emptyList());
        String version = "?";
        try {
            version = getPackageManager().getPackageInfo(browser, 0).versionName;
        } catch (Exception ignored) {
        }
        boolean authTabSupported = browser != null && CustomTabsClient.isAuthTabSupported(this, browser);
        Spike.note("Android " + Build.VERSION.RELEASE + " (API " + Build.VERSION.SDK_INT + ") on "
                + Build.MANUFACTURER + " " + Build.MODEL + "; browser " + browser + " " + version
                + "; Auth Tab supported: " + authTabSupported);

        capture = new LoopbackCapture(target.port, target.path,
                schemeBox.isChecked() ? Spike.SCHEME + "://done" : null, onlyFamily,
                new LoopbackCapture.Events() {
                    @Override
                    public void event(String text) {
                        Spike.note(text);
                    }

                    @Override
                    public void hit(LoopbackCapture.Hit hit) {
                        int importance = importance();
                        Spike.main.post(() -> captured(hit, target, importance));
                    }
                });
        capture.start();
        if (keepAliveBox.isChecked()) startForegroundService(new Intent(this, KeepAliveService.class));
        watchForPauses();

        tabOpen = true;
        boolean ephemeral = ephemeralBox.isChecked();
        if (authTabBox.isChecked()) {
            AuthTabIntent.Builder builder = new AuthTabIntent.Builder();
            if (ephemeral) builder.setEphemeralBrowsingEnabled(true);
            builder.build().launch(authTabLauncher, url, Spike.SCHEME);
        } else {
            CustomTabsIntent.Builder builder = new CustomTabsIntent.Builder();
            if (ephemeral) builder.setEphemeralBrowsingEnabled(true);
            builder.build().launchUrl(this, url);
        }
        Spike.note((authTabBox.isChecked() ? "Auth Tab" : "Custom Tab") + " requested ("
                + (ephemeral ? "ephemeral" : "shared with the browser") + ", foreground service "
                + (keepAliveBox.isChecked() ? "on" : "off") + ", finish="
                + (schemeBox.isChecked() ? "302 to custom scheme" : "page, then bring the app forward") + ")");
    }

    private void captured(LoopbackCapture.Hit hit, Target target, int importance) {
        if (Spike.captured != null) {
            Spike.note("extra request ignored: " + hit.method + " on " + hit.family);
            return;
        }
        Spike.setCaptured("http://" + target.host + ":" + target.port + hit.target);
        Spike.note("CAPTURED over " + hit.family + ": " + hit.method + " " + target.path + " params="
                + Uri.parse(hit.target).getQueryParameterNames() + " Host=" + hit.host
                + " process importance=" + importance);

        // The 302 should close the tab by itself. If it has not, bring the app forward.
        Spike.main.postDelayed(() -> {
            if (!tabOpen) return;
            Spike.note(schemeBox.isChecked() ? "the custom-scheme redirect did NOT close the tab; bringing the app forward"
                    : "bringing the app forward to close the tab");
            try {
                startActivity(new Intent(this, MainActivity.class)
                        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
            } catch (RuntimeException error) {
                Spike.note("could not start the activity: " + error);
            }
            Spike.main.postDelayed(() -> {
                if (!tabOpen) return;
                Spike.note("the app could not come forward by itself; the tab stays open");
                finishRun();
            }, 2500);
        }, schemeBox.isChecked() ? 2500 : 700);
    }

    private void authTabFinished(AuthTabIntent.AuthResult result) {
        if (result.resultCode == AuthTabIntent.RESULT_OK) {
            Spike.note("Auth Tab closed itself on the " + (result.resultUri == null ? "?" : result.resultUri.getScheme()) + ":// redirect");
        } else {
            Spike.note("Auth Tab ended with result code " + result.resultCode
                    + (result.resultCode == AuthTabIntent.RESULT_CANCELED ? " (closed or cancelled)" : ""));
        }
        finishRun();
    }

    private void finishRun() {
        if (!tabOpen) return;
        tabOpen = false;
        coveredByTab = false;
        ticking = false;
        if (capture != null) capture.stop();
        capture = null;
        stopService(new Intent(this, KeepAliveService.class));
        Spike.note(Spike.captured == null ? "RESULT: nothing captured" : "RESULT: captured the localhost redirect");
        if (autotest) {
            autotest = false;
            Spike.main.postDelayed(() -> Log.i(Spike.TAG, "SPIKE-RESULT " + (Spike.captured == null ? "nothing" : "captured")), 300);
        }
    }

    // MARK: Diagnostics

    /** 100 = foreground, 125 = foreground service, 200 = visible, 400 = cached. */
    private static int importance() {
        ActivityManager.RunningAppProcessInfo info = new ActivityManager.RunningAppProcessInfo();
        ActivityManager.getMyMemoryState(info);
        return info.importance;
    }

    /** A frozen process cannot say so while it is frozen; it can notice the gap afterwards. */
    private void watchForPauses() {
        ticking = true;
        new Thread(() -> {
            long last = SystemClock.elapsedRealtime();
            int lastImportance = importance();
            while (ticking) {
                SystemClock.sleep(500);
                long now = SystemClock.elapsedRealtime();
                if (now - last > 3000) {
                    Spike.note(String.format("the process did not run for %.1f s (frozen or asleep)", (now - last) / 1000.0));
                }
                int current = importance();
                if (current != lastImportance) Spike.note("process importance " + lastImportance + " -> " + current);
                lastImportance = current;
                last = now;
            }
        }, "pause-watch").start();
    }

    // MARK: Screen

    private View buildUi() {
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        int pad = (int) (16 * getResources().getDisplayMetrics().density);
        column.setPadding(pad, pad, pad, pad);

        urlField = new EditText(this);
        urlField.setHint("Authorize URL from the CLI");
        urlField.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        urlField.setMaxLines(4);
        column.addView(urlField);
        column.addView(button("Paste from clipboard", view -> {
            ClipData clip = getSystemService(ClipboardManager.class).getPrimaryClip();
            if (clip != null && clip.getItemCount() > 0) urlField.setText(clip.getItemAt(0).coerceToText(this));
        }));

        authTabBox = box(column, "Use an Auth Tab (off: plain Custom Tab)", true);
        keepAliveBox = box(column, "Hold a foreground service while the tab is open", true);
        schemeBox = box(column, "Close the tab with a 302 to a custom scheme", true);
        ephemeralBox = box(column, "Ephemeral session (no cookies shared with the browser)", false);

        column.addView(button("Start sign-in", view -> startFromText()));
        column.addView(button("Run self-test (no account needed)", view -> selfTest()));

        capturedView = new TextView(this);
        capturedView.setTextIsSelectable(true);
        capturedView.setPadding(0, pad, 0, 0);
        column.addView(capturedView);
        column.addView(button("Copy captured URL", view -> copy(Spike.captured)));

        logView = new TextView(this);
        logView.setTypeface(Typeface.MONOSPACE);
        logView.setTextSize(11);
        logView.setTextIsSelectable(true);
        logView.setPadding(0, pad, 0, 0);
        column.addView(logView);
        column.addView(button("Copy log", view -> copy(String.join("\n", Spike.log))));

        ScrollView scroll = new ScrollView(this);
        scroll.setFitsSystemWindows(true);
        scroll.addView(column);
        return scroll;
    }

    private Button button(String title, View.OnClickListener action) {
        Button button = new Button(this);
        button.setText(title);
        button.setAllCaps(false);
        button.setOnClickListener(action);
        return button;
    }

    private CheckBox box(LinearLayout parent, String title, boolean checked) {
        CheckBox box = new CheckBox(this);
        box.setText(title);
        box.setChecked(checked);
        parent.addView(box);
        return box;
    }

    private void copy(String text) {
        if (text == null) return;
        getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Farloop spike", text));
    }

    private void refresh() {
        capturedView.setText(Spike.captured == null ? "Nothing captured yet." : "Captured callback URL:\n" + Spike.captured);
        logView.setText(String.join("\n", Spike.log));
    }
}
