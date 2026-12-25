package dev.gnomcode.app;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.Context;
import android.view.View;
import android.widget.RemoteViews;

import org.json.JSONArray;
import org.json.JSONObject;

/** Agents that need the user; tapping opens Remote. */
public class WaitingWidgetProvider extends AppWidgetProvider {
    @Override
    public void onUpdate(Context context, AppWidgetManager mgr, int[] ids) {
        updateAll(context, mgr, ids);
    }

    static RemoteViews buildViews(Context context, JSONObject snap) {
        JSONArray waiting = snap == null ? null : snap.optJSONArray("waiting");
        int n = waiting == null ? 0 : waiting.length();
        String scope = WidgetData.scopeBadge(snap);
        String headline;
        String detail;
        if (snap == null) {
            headline = "Not connected yet";
            detail = "Open Noyce while your computer is on";
        } else if (WidgetData.isRemoteOff(snap)) {
            String hostName = snap.optString("host_name", "").trim();
            if ("null".equals(hostName) || hostName.isEmpty()) hostName = "This computer";
            headline = "Remote is off";
            detail = hostName + " · Remote paused";
        } else if (n == 0) {
            headline = "All agents idle";
            detail = "Nothing needs you";
        } else {
            JSONObject first = waiting.optJSONObject(0);
            headline = n == 1 ? "1 agent needs you" : n + " agents need you";
            if (first == null) {
                detail = "";
            } else {
                String itemHost = first.optString("host_name", "").trim();
                if ("null".equals(itemHost)) itemHost = "";
                String itemProfile = first.optString("profile_name", "").trim();
                if ("null".equals(itemProfile)) itemProfile = "";
                String badge = (!itemHost.isEmpty() && !itemProfile.isEmpty())
                    ? itemHost + " · " + itemProfile
                    : (!itemHost.isEmpty() ? itemHost : itemProfile);
                String agentName = WidgetData.providerName(first.optString("agent"));
                String proj = first.optString("project", "").trim();
                String core = proj.isEmpty() ? agentName : agentName + " · " + proj;
                detail = badge.isEmpty() ? core : "[" + badge + "] " + core;
            }
        }
        RemoteViews v = new RemoteViews(context.getPackageName(), R.layout.widget_waiting);
        v.setViewVisibility(R.id.scope, scope.isEmpty() ? View.GONE : View.VISIBLE);
        v.setTextViewText(R.id.scope, scope);
        v.setTextViewText(R.id.headline, headline);
        v.setTextViewText(R.id.detail, detail);
        v.setTextViewText(R.id.updated, WidgetData.updatedLabel(snap));
        v.setOnClickPendingIntent(R.id.root, WidgetData.openApp(context));
        return v;
    }

    static void updateAll(Context context, AppWidgetManager mgr, int[] ids) {
        if (ids == null) return;
        JSONObject snap = WidgetData.load(context);
        for (int id : ids) {
            mgr.updateAppWidget(id, buildViews(context, snap));
        }
    }
}
