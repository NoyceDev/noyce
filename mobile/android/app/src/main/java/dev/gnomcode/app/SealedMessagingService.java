package dev.gnomcode.app;

import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.Context;
import android.graphics.BitmapFactory;
import android.os.Build;
import android.util.Base64;
import androidx.annotation.NonNull;
import androidx.core.app.NotificationCompat;
import androidx.core.content.ContextCompat;
import com.capacitorjs.plugins.pushnotifications.MessagingService;
import com.google.firebase.messaging.RemoteMessage;
import java.util.Map;
import org.json.JSONObject;

/**
 * Shows the notifications the paired computer sealed for this phone. The server and Firebase carry
 * them without being able to read them. Everything else goes to the push plugin as before.
 */
public class SealedMessagingService extends MessagingService {
    private static final String PREFS = "noyce_push";
    private static final String JAKE = "jake";
    /** Android gives an urgent push about 20 seconds. */
    private static final int WAKE_SECONDS = 12;

    /** Keeps the key the page made; the page gives it to the computer over the encrypted link. */
    static void keepKey(Context context, String key) {
        context.getSharedPreferences(PREFS, MODE_PRIVATE).edit().putString("key", key).apply();
    }

    /**
     * Keeps the key the page made for what Jake writes; the page gives it to a computer only
     * sealed with his key. Empty when this phone has no key of his.
     */
    static void keepJakeKey(Context context, String key) {
        context.getSharedPreferences(PREFS, MODE_PRIVATE).edit().putString("jake_key", key).apply();
    }

    @Override
    public void onMessageReceived(@NonNull RemoteMessage message) {
        Map<String, String> data = message.getData();
        String sealed = data.get("sealed");
        if (sealed == null) {
            super.onMessageReceived(message);
            return;
        }
        // What can be said without the key, when it is another one by now.
        String title = data.getOrDefault("title", "Noyce");
        String body = data.getOrDefault("body", "");
        String url = data.getOrDefault("url", "/console");
        try {
            android.content.SharedPreferences kept = getSharedPreferences(PREFS, MODE_PRIVATE);
            String key = SealedPush.keyFor(url, kept.getString("key", ""), kept.getString("jake_key", ""));
            JSONObject words = new JSONObject(SealedPush.open(Base64.decode(sealed, Base64.DEFAULT), key));
            title = words.getString("title");
            body = words.getString("body");
            // Before it is shown: the tap comes after. His conversation is named only by what opened as his.
            if (words.has("message") && JAKE.equals(words.getString("chat")) == SealedPush.jake(url)) KeptPushes.add(this, words.getString("chat"), sealed);
        } catch (Exception unreadable) {
            android.util.Log.w("Noyce", "A notification could not be opened");
        }
        if (!MainActivity.shows(url)) show(title, body, url, data.getOrDefault("tag", "noyce"), message.getMessageId());
        // Shown first; then what it is about is saved, so it is there when the person opens the app.
        MainActivity.wakePage(WAKE_SECONDS, url);
    }

    private void show(String title, String body, String url, String tag, String id) {
        boolean jake = SealedPush.jake(url);
        String channel = jake ? JAKE : "agents";
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(new NotificationChannel(channel, jake ? "Jake" : "Agents", NotificationManager.IMPORTANCE_HIGH));
        }
        NotificationCompat.Builder it = new NotificationCompat.Builder(this, channel)
            .setSmallIcon(R.drawable.ic_stat_gnomcode)
            .setColor(ContextCompat.getColor(this, R.color.notification_accent))
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(new NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setContentIntent(MainActivity.opens(this, url, id == null ? tag : id));
        if (jake) it.setLargeIcon(BitmapFactory.decodeResource(getResources(), R.drawable.jake));
        manager.notify(tag, 0, it.build());
        if (jake && !MainActivity.onScreen) WidgetData.jakeWrote(this, true);
    }
}
