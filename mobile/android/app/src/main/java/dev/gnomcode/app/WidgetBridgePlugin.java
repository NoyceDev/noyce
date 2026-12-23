package dev.gnomcode.app;

import android.graphics.Color;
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
