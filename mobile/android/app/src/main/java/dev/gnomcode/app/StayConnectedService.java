package dev.gnomcode.app;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import androidx.core.app.NotificationCompat;
import androidx.core.app.ServiceCompat;
import androidx.core.content.ContextCompat;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * "Stay connected": while its small notification is there Android keeps the app running, so the page
 * holds its link to the computer. The page says when it starts, what it says and when it ends
 * (web/lib/phone-status.ts). From Android 16 it is a live update, which phones show next to the clock.
 */
public class StayConnectedService extends Service {
    private static final String CHANNEL = "status";
    private static final String STATUS = "status";
    private static final int ID = 7;
    private static volatile boolean running;

    /** Shows {@code json}, or ends with null. False when Android does not let it begin now. */
    static boolean show(Context context, String json) {
        Intent service = new Intent(context, StayConnectedService.class);
        if (json == null) {
            running = false;
            context.stopService(service);
            return false;
        }
        try {
            if (running) context.getSystemService(NotificationManager.class).notify(ID, build(context, json));
            else context.startService(service.putExtra(STATUS, json));
            return true;
        } catch (IllegalStateException | JSONException refused) {
            // It can only begin while the app is on screen.
            return false;
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        try {
            int type = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ? ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING : 0;
            ServiceCompat.startForeground(this, ID, build(this, intent.getStringExtra(STATUS)), type);
            running = true;
        } catch (IllegalStateException | JSONException refused) {
            stopSelf();
        }
        // Without the page there is no link to keep, so Android does not bring it back alone.
        return START_NOT_STICKY;
    }

    /** The person closed the app. */
    @Override
    public void onTaskRemoved(Intent intent) {
        stopSelf();
    }

    @Override
    public void onDestroy() {
        running = false;
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private static Notification build(Context context, String json) throws JSONException {
        JSONObject it = new JSONObject(json);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            // Silent, but not "minimized": Android leaves those out of the status bar.
            context.getSystemService(NotificationManager.class)
                .createNotificationChannel(new NotificationChannel(CHANNEL, "Agents at work", NotificationManager.IMPORTANCE_LOW));
        }
        String face = it.getString("face");
        int icon = face.equals("waiting") ? R.drawable.ic_jake_waiting : face.equals("working") ? R.drawable.ic_jake_working : R.drawable.ic_jake_watching;
        NotificationCompat.Builder shown = new NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(icon)
            .setColor(ContextCompat.getColor(context, R.color.notification_accent))
            .setContentTitle(it.getString("title"))
            .setContentText(it.getString("text"))
            .setContentIntent(MainActivity.opens(context, it.getString("url"), CHANNEL))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            // The name of a chat can say what somebody works on: not on a locked screen.
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE);
        if (it.getBoolean("live")) shown.setRequestPromotedOngoing(true).setShortCriticalText(it.getString("chip"));
        int of = it.optInt("of");
        if (of > 0) {
            shown.setStyle(new NotificationCompat.ProgressStyle()
                .addProgressSegment(new NotificationCompat.ProgressStyle.Segment(of))
                .setProgress(it.optInt("done")));
        }
        return shown.build();
    }
}
