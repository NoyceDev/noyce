package dev.gnomcode.app;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.Context;
import android.widget.RemoteViews;

import org.json.JSONObject;

/** Jake: what he is doing. Tapping opens him. */
public class JakeWidgetProvider extends AppWidgetProvider {
    @Override
    public void onUpdate(Context context, AppWidgetManager mgr, int[] ids) {
        updateAll(context, mgr, ids);
    }

    static RemoteViews buildViews(Context context, JSONObject snap, boolean wrote) {
        JSONObject jake = snap == null ? null : snap.optJSONObject("jake");
        String mood = jake == null ? "" : jake.optString("mood");
        int working = jake == null ? 0 : jake.optInt("working");
        int waiting = jake == null ? 0 : jake.optInt("waiting");
        String reminder = jake == null ? "" : WidgetData.timeLabel(jake.optString("next_reminder", ""));
        String headline;
        if (wrote) headline = "Jake texted you";
        else if ("waiting".equals(mood)) headline = "Jake needs you";
        else if ("working".equals(mood)) headline = "Jake is working";
        else if ("done".equals(mood)) headline = "Jake is done";
        else headline = "Jake";
        String detail;
        if (snap == null) detail = "Not connected yet";
        else if (wrote) detail = "Tap to read it";
        else if (jake == null) detail = "No news from him yet";
        else if (waiting > 0) detail = working > 0 ? waiting + " waiting, " + working + " in work" : waiting + (waiting == 1 ? " waits for you" : " wait for you");
        else if (working > 0) detail = working + (working == 1 ? " task" : " tasks") + " in work";
        else if (!reminder.isEmpty()) detail = "Next reminder " + reminder;
        else detail = "Ready when you are";
        RemoteViews v = new RemoteViews(context.getPackageName(), R.layout.widget_jake);
        v.setImageViewResource(R.id.face, face(jake == null ? "" : jake.optString("outfit")));
        v.setTextViewText(R.id.headline, headline);
        v.setTextViewText(R.id.detail, detail);
        v.setTextViewText(R.id.updated, WidgetData.updatedLabel(snap));
        v.setOnClickPendingIntent(R.id.root, MainActivity.opens(context, "/console#/jake", "jake-widget"));
        return v;
    }

    /** What he wears, as on the computer. */
    private static int face(String outfit) {
        switch (outfit) {
            case "builder": return R.drawable.jake_builder;
            case "detective": return R.drawable.jake_detective;
            case "reviewer": return R.drawable.jake_reviewer;
            case "night": return R.drawable.jake_night;
            case "secretary": return R.drawable.jake_secretary;
            case "bouncer": return R.drawable.jake_bouncer;
            case "morning": return R.drawable.jake_morning;
            default: return R.drawable.jake_plain;
        }
    }

    static void updateAll(Context context, AppWidgetManager mgr, int[] ids) {
        if (ids == null) return;
        JSONObject snap = WidgetData.load(context);
        for (int id : ids) {
            mgr.updateAppWidget(id, buildViews(context, snap, WidgetData.jakeWrote(context)));
        }
    }
}
