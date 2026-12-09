package dev.farloop.spike.loopback;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;

import java.io.File;
import java.io.FileWriter;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * The run's log and result, kept for the whole process and mirrored to two files so a
 * computer can read them over USB: files/log.txt and files/captured.txt.
 */
final class Spike {
    static final String TAG = "FarloopSpike";
    static final String SCHEME = "farloopspike";
    static final Handler main = new Handler(Looper.getMainLooper());
    static final List<String> log = new ArrayList<>();
    static String captured;
    static Runnable onChange;

    private static long startedAt = SystemClock.elapsedRealtime();
    private static File directory;

    static void init(Context context) {
        directory = context.getFilesDir();
    }

    static void reset() {
        log.clear();
        captured = null;
        startedAt = SystemClock.elapsedRealtime();
        new File(directory, "log.txt").delete();
        new File(directory, "captured.txt").delete();
    }

    /** Safe from any thread; lines are added in order on the main thread. */
    static void note(String text) {
        double at = (SystemClock.elapsedRealtime() - startedAt) / 1000.0;
        main.post(() -> {
            String line = String.format(Locale.US, "%5.1fs  %s", at, text);
            log.add(line);
            Log.i(TAG, line);
            write("log.txt", line + "\n", true);
            if (onChange != null) onChange.run();
        });
    }

    static void setCaptured(String url) {
        captured = url;
        // The app's private directory, not logcat: the URL carries an authorization code.
        write("captured.txt", url + "\n", false);
    }

    private static void write(String name, String text, boolean append) {
        if (directory == null) return;
        try (FileWriter writer = new FileWriter(new File(directory, name), append)) {
            writer.write(text);
        } catch (IOException ignored) {
        }
    }
}
