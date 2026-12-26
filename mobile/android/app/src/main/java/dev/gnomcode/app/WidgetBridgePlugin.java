package dev.gnomcode.app;

import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import androidx.core.app.NotificationManagerCompat;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

/** Receives the content-free widget snapshot from the Remote page (ADR 0066). */
@CapacitorPlugin(name = "WidgetBridge")
public class WidgetBridgePlugin extends Plugin {
    @PluginMethod
    public void setSnapshot(PluginCall call) {
        String json = call.getString("json");
        if (json == null || json.length() > 200_000) {
            call.reject("invalid snapshot");
            return;
        }
        WidgetData.save(getContext(), json);
        WidgetData.refreshAll(getContext());
        call.resolve();
    }

    /** Keeps the key that opens this phone's notifications, for when the page is not running. */
    @PluginMethod
    public void setPushKey(PluginCall call) {
        String key = call.getString("key", "");
        if (!key.matches("[0-9a-f]{64}")) {
            call.reject("invalid key");
            return;
        }
        SealedMessagingService.keepKey(getContext(), key);
        call.resolve();
    }

    /** Keeps the key that opens what Jake wrote in a notification. An empty one forgets it. */
    @PluginMethod
    public void setJakePushKey(PluginCall call) {
        String key = call.getString("key", "");
        if (!key.isEmpty() && !key.matches("[0-9a-f]{64}")) {
            call.reject("invalid key");
            return;
        }
        SealedMessagingService.keepJakeKey(getContext(), key);
        call.resolve();
    }

    /** From now on what notifications are about is kept for this account; without one nothing is. */
    @PluginMethod
    public void keepPushed(PluginCall call) {
        KeptPushes.keepFor(getContext(), call.getString("owner", ""));
        call.resolve();
    }

    /** What is kept, sealed: the page has the key too, and puts it into the saved chats. */
    @PluginMethod
    public void pushed(PluginCall call) {
        com.getcapacitor.JSArray boxes = new com.getcapacitor.JSArray();
        KeptPushes.all(getContext()).forEach((chat, kept) -> boxes.put(new JSObject()
            .put("chat", chat).put("at", KeptPushes.at(kept)).put("sealed", kept.substring(kept.indexOf(' ') + 1))));
        call.resolve(new JSObject().put("owner", KeptPushes.owner(getContext())).put("boxes", boxes));
    }

    @PluginMethod
    public void dropPushed(PluginCall call) {
        KeptPushes.drop(getContext(), call.getString("sealed", ""));
        call.resolve();
    }

    /** Shows what the agents do while "Stay connected" is on; without json it ends. */
    @PluginMethod
    public void setStatus(PluginCall call) {
        String json = call.getString("json");
        if (json != null && json.length() > 4_000) {
            call.reject("invalid status");
            return;
        }
        call.resolve(new JSObject().put("on", StayConnectedService.show(getContext(), json)));
    }

    /** The page has fetched what a push was about. */
    @PluginMethod
    public void woke(PluginCall call) {
        MainActivity.woke();
        call.resolve();
    }

    /** Whether this phone could show live updates next to the clock and the person turned them off for Noyce. */
    @PluginMethod
    public void liveUpdates(PluginCall call) {
        boolean blocked = Build.VERSION.SDK_INT >= 36 && !NotificationManagerCompat.from(getContext()).canPostPromotedNotifications();
        call.resolve(new JSObject().put("blocked", blocked));
    }

    /** Opens the phone's own page for Noyce: battery use, or live updates. */
    @PluginMethod
    public void openSettings(PluginCall call) {
        Intent details = new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", getContext().getPackageName(), null));
        try {
            if ("live".equals(call.getString("page"))) {
                getActivity().startActivity(new Intent("android.settings.APP_NOTIFICATION_PROMOTION_SETTINGS")
                    .putExtra(Settings.EXTRA_APP_PACKAGE, getContext().getPackageName()));
            } else {
                getActivity().startActivity(details);
            }
        } catch (ActivityNotFoundException missing) {
            getActivity().startActivity(details);
        }
        call.resolve();
    }

    /** Paints the area behind the status and navigation bars with the page background. */
    @PluginMethod
    public void setSystemBars(PluginCall call) {
        String color = call.getString("color", "");
        boolean dark = Boolean.TRUE.equals(call.getBoolean("dark", true));
        // The navigation bar follows the bottom of the page; older pages send one color for both.
        String navColor = call.getString("navColor", color);
        boolean navDark = Boolean.TRUE.equals(call.getBoolean("navDark", dark));
        if (!color.matches("#[0-9a-fA-F]{6}") || !navColor.matches("#[0-9a-fA-F]{6}")) {
            call.reject("invalid color");
            return;
        }
        getActivity().runOnUiThread(() -> {
            MainActivity.paintSystemBars(getActivity(), Color.parseColor(color), dark, Color.parseColor(navColor), navDark);
            call.resolve();
        });
    }
}
