package dev.gnomcode.app;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.Context;
import android.view.View;
import android.widget.RemoteViews;

import org.json.JSONArray;
import org.json.JSONObject;

/** Today at a glance: cost, tokens and agents waiting. */
public class TodayWidgetProvider extends AppWidgetProvider {
    @Override
    public void onUpdate(Context context, AppWidgetManager mgr, int[] ids) {
        updateAll(context, mgr, ids);
    }

    static RemoteViews buildViews(Context context, JSONObject snap) {
        JSONObject today = snap == null ? null : snap.optJSONObject("today");
        JSONArray waiting = snap == null ? null : snap.optJSONArray("waiting");
        int n = waiting == null ? 0 : waiting.length();
        String scope = WidgetData.scopeBadge(snap);
        String money = today == null ? "" : WidgetData.money(today);
        String cost = money.isEmpty() ? "--" : money;
        String tokens = today == null ? (snap == null ? "Open Noyce while your computer is on" : "No usage yet today") : WidgetData.compact(today.optLong("tokens")) + " tokens" + WidgetData.costNote(today);
        String agents = snap == null
            ? ""
            : WidgetData.isRemoteOff(snap) && n == 0
                ? "Remote paused"
                : n == 0 ? "All agents idle" : n == 1 ? "1 agent needs you" : n + " agents need you";
        RemoteViews v = new RemoteViews(context.getPackageName(), R.layout.widget_today);
        v.setViewVisibility(R.id.scope, scope.isEmpty() ? View.GONE : View.VISIBLE);
        v.setTextViewText(R.id.scope, scope);
        v.setTextViewText(R.id.cost, cost);
        v.setTextViewText(R.id.tokens, tokens);
        v.setTextViewText(R.id.agents, agents);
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
