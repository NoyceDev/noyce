package dev.gnomcode.app;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.Context;
import android.os.Bundle;
import android.view.View;
import android.widget.RemoteViews;

import org.json.JSONObject;

/** Activity heatmap sized to the widget, with today's tokens and cost, total tokens and streak. */
public class ActivityWidgetProvider extends AppWidgetProvider {
    @Override
    public void onUpdate(Context context, AppWidgetManager mgr, int[] ids) {
        updateAll(context, mgr, ids);
    }

    @Override
    public void onAppWidgetOptionsChanged(Context context, AppWidgetManager mgr, int id, Bundle options) {
        updateAll(context, mgr, new int[] {id});
    }

    static RemoteViews buildViews(Context context, JSONObject snap, int widthDp, int heightDp) {
        JSONObject heat = snap == null ? null : snap.optJSONObject("heatmap");
        JSONObject stats = heat == null ? null : heat.optJSONObject("stats");
        JSONObject today = snap == null ? null : snap.optJSONObject("today");
        String line;
        if (stats != null) {
            line = WidgetData.compact(stats.optLong("total_tokens")) + " tokens · " + stats.optInt("current_streak") + " day streak";
        } else {
            line = snap == null ? "Sign in to Noyce Remote" : "Turn on Account sync on your desktop";
        }
        String money = today == null ? "" : WidgetData.money(today);
        String todayLine = today == null ? "" : "Today " + WidgetData.compact(today.optLong("tokens")) + (money.isEmpty() ? "" : " · " + money) + WidgetData.costNote(today);
        String scope = WidgetData.scopeBadge(snap);
        float density = context.getResources().getDisplayMetrics().density;
        float pitch = Math.max(8f, Math.min(18f, (heightDp - 96) / 7f));
        int weeks = Math.max(8, (int) ((widthDp - 28) / pitch));
        RemoteViews v = new RemoteViews(context.getPackageName(), R.layout.widget_activity);
        v.setViewVisibility(R.id.scope, scope.isEmpty() ? View.GONE : View.VISIBLE);
        v.setTextViewText(R.id.scope, scope);
        v.setImageViewBitmap(R.id.heatmap, WidgetData.heatmap(heat == null ? null : heat.optJSONArray("days"), weeks, pitch, density));
        v.setTextViewText(R.id.today, todayLine);
        v.setTextViewText(R.id.stats, line);
        v.setTextViewText(R.id.updated, WidgetData.updatedLabel(snap));
        v.setOnClickPendingIntent(R.id.root, WidgetData.openApp(context));
        return v;
    }

    static void updateAll(Context context, AppWidgetManager mgr, int[] ids) {
        if (ids == null) return;
        JSONObject snap = WidgetData.load(context);
        for (int id : ids) {
            Bundle o = mgr.getAppWidgetOptions(id);
            // Portrait home screens report the minimum width and maximum height.
            int widthDp = Math.max(160, o.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 250));
            int heightDp = Math.max(110, o.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 140));
            mgr.updateAppWidget(id, buildViews(context, snap, widthDp, heightDp));
        }
    }
}
