package dev.farloop.spike.loopback;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/**
 * Does nothing but keep the process in the foreground while the browser tab covers the
 * app, so the system does not freeze the loopback listener. Whether that is needed is one
 * of the things the spike measures (the checkbox turns it off).
 */
public class KeepAliveService extends Service {
    private static final String CHANNEL = "signin";

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, "Sign-in in progress", NotificationManager.IMPORTANCE_LOW));
        Notification notification = new Notification.Builder(this, CHANNEL)
                .setContentTitle("Waiting for the sign-in to finish")
                .setSmallIcon(android.R.drawable.stat_notify_sync)
                .build();
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE);
        } else {
            startForeground(1, notification);
        }
        Spike.note("foreground service running");
        return START_NOT_STICKY;
    }

    @Override
    public void onTimeout(int startId) {
        // A short service gets about three minutes. A real app needs a type without that limit.
        Spike.note("foreground service reached the system's time limit and stopped");
        stopSelf();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
