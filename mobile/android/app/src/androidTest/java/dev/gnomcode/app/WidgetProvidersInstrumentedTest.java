package dev.gnomcode.app;

import static org.junit.Assert.*;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProviderInfo;
import android.content.Context;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.ProgressBar;
import android.widget.RemoteViews;
import android.widget.TextView;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;
import java.time.Instant;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.atomic.AtomicReference;
import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;

@RunWith(AndroidJUnit4.class)
public class WidgetProvidersInstrumentedTest {

    private Context targetContext() {
        return InstrumentationRegistry.getInstrumentation().getTargetContext();
    }

    private View inflate(Context ctx, RemoteViews views) {
        AtomicReference<View> holder = new AtomicReference<>();
        InstrumentationRegistry.getInstrumentation().runOnMainSync(() -> {
            FrameLayout parent = new FrameLayout(ctx);
            holder.set(views.apply(ctx, parent));
        });
        return holder.get();
    }

    @After
    public void clearWidgetPrefs() {
        targetContext().getSharedPreferences("gnomcode_widgets", Context.MODE_PRIVATE).edit().clear().commit();
    }

    @Test
    public void allWidgetProvidersAreRegistered() {
        Context ctx = targetContext();
        AppWidgetManager mgr = AppWidgetManager.getInstance(ctx);
        Set<String> classes = new HashSet<>();
        for (AppWidgetProviderInfo info : mgr.getInstalledProviders()) {
            if ("dev.gnomcode.app".equals(info.provider.getPackageName())) {
                classes.add(info.provider.getClassName());
            }
        }
        assertTrue(classes.contains(ActivityWidgetProvider.class.getName()));
        assertTrue(classes.contains(LimitsWidgetProvider.class.getName()));
        assertTrue(classes.contains(TodayWidgetProvider.class.getName()));
        assertTrue(classes.contains(WaitingWidgetProvider.class.getName()));
        assertTrue(classes.contains(JakeWidgetProvider.class.getName()));
    }

    @Test
    public void limitsWidgetShowsProfileScopeAndExpiredWithoutStalePct() throws Exception {
        Context ctx = targetContext();
        JSONObject snap = new JSONObject()
            .put("generated_at", Instant.now().toString())
            .put("host_name", "Oracle VM")
            .put("profile_name", "Work")
            .put("limits", new JSONArray()
                .put(new JSONObject()
                    .put("provider", "claude-code")
                    .put("expired", true)
                    .put("state", "expired")
                    .put("used_pct", JSONObject.NULL)
                    .put("basis", "api"))
                .put(new JSONObject()
                    .put("provider", "codex")
                    .put("expired", false)
                    .put("state", "ok")
                    .put("used_pct", 36)
                    .put("basis", "exact")));

        View root = inflate(ctx, LimitsWidgetProvider.buildViews(ctx, snap));
        TextView scope = root.findViewById(R.id.scope);
        TextView name0 = root.findViewById(R.id.name0);
        ProgressBar bar0 = root.findViewById(R.id.bar0);
        TextView detail0 = root.findViewById(R.id.detail0);
        TextView name1 = root.findViewById(R.id.name1);
        ProgressBar bar1 = root.findViewById(R.id.bar1);
        TextView detail1 = root.findViewById(R.id.detail1);
        View empty = root.findViewById(R.id.empty);

        assertEquals(View.VISIBLE, scope.getVisibility());
        assertEquals("Work", scope.getText().toString());
        assertEquals("Claude Code", name0.getText().toString());
        assertEquals(0, bar0.getProgress());
        assertEquals("Expired · Re-authenticate", detail0.getText().toString());
        assertEquals("Codex", name1.getText().toString());
        assertEquals(64, bar1.getProgress());
        assertTrue(detail1.getText().toString().contains("64% left"));
        assertEquals(View.GONE, empty.getVisibility());
    }

    @Test
    public void waitingWidgetRespectsRemoteOffAndShowsVmBadge() throws Exception {
        Context ctx = targetContext();
        JSONObject laptopOff = new JSONObject()
            .put("generated_at", Instant.now().toString())
            .put("host_name", "Home PC")
            .put("profile_name", "Personal")
            .put("remote_enabled", false)
            .put("headless", false)
            .put("waiting", new JSONArray());

        View offRoot = inflate(ctx, WaitingWidgetProvider.buildViews(ctx, laptopOff));
        assertEquals("Home PC · Personal", ((TextView) offRoot.findViewById(R.id.scope)).getText().toString());
        assertEquals("Remote is off", ((TextView) offRoot.findViewById(R.id.headline)).getText().toString());
        assertEquals("Home PC · Remote paused", ((TextView) offRoot.findViewById(R.id.detail)).getText().toString());

        JSONObject vmWaiting = new JSONObject()
            .put("generated_at", Instant.now().toString())
            .put("host_name", "Oracle VM")
            .put("profile_name", "Work")
            .put("remote_enabled", true)
            .put("headless", true)
            .put("waiting", new JSONArray()
                .put(new JSONObject()
                    .put("agent", "claude-code")
                    .put("project", "infra")
                    .put("host_name", "Oracle VM")
                    .put("profile_name", "Work")));

        View vmRoot = inflate(ctx, WaitingWidgetProvider.buildViews(ctx, vmWaiting));
        assertEquals("1 agent needs you", ((TextView) vmRoot.findViewById(R.id.headline)).getText().toString());
        assertEquals("[Oracle VM · Work] Claude Code · infra", ((TextView) vmRoot.findViewById(R.id.detail)).getText().toString());
    }

    private String text(View root, int id) {
        return ((TextView) root.findViewById(id)).getText().toString();
    }

    @Test
    public void jakeWidgetSaysHowHeIsAndThatHeWrote() throws Exception {
        Context ctx = targetContext();
        JSONObject jake = new JSONObject().put("mood", "working").put("outfit", "builder").put("working", 2).put("waiting", 0).put("next_reminder", JSONObject.NULL);
        JSONObject snap = new JSONObject().put("generated_at", Instant.now().toString()).put("jake", jake);
        View root = inflate(ctx, JakeWidgetProvider.buildViews(ctx, snap, false));
        assertEquals("Jake is working", text(root, R.id.headline));
        assertEquals("2 tasks in work", text(root, R.id.detail));
        jake.put("mood", "waiting").put("waiting", 1).put("working", 0);
        root = inflate(ctx, JakeWidgetProvider.buildViews(ctx, snap, false));
        assertEquals("Jake needs you", text(root, R.id.headline));
        assertEquals("1 waits for you", text(root, R.id.detail));
        assertEquals("Jake texted you", text(inflate(ctx, JakeWidgetProvider.buildViews(ctx, snap, true)), R.id.headline));
        snap.remove("jake");
        assertEquals("No news from him yet", text(inflate(ctx, JakeWidgetProvider.buildViews(ctx, snap, false)), R.id.detail));
        // Nothing read yet: never that the person is signed out.
        assertEquals("Not connected yet", text(inflate(ctx, JakeWidgetProvider.buildViews(ctx, null, false)), R.id.detail));
        assertEquals("Open Noyce while your computer is on", text(inflate(ctx, WaitingWidgetProvider.buildViews(ctx, null)), R.id.detail));
    }

    @Test
    public void todayAndActivityWidgetsRenderScopeAndHeatmapSafely() throws Exception {
        Context ctx = targetContext();
        JSONObject snap = new JSONObject()
            .put("generated_at", Instant.now().toString())
            .put("host_name", "Home PC")
            .put("profile_name", "Work")
            .put("remote_enabled", false)
            .put("headless", false)
            .put("today", new JSONObject()
                .put("tokens", 1_200_000L)
                .put("cost_usd", 12.4)
                .put("basis", "exact"))
            .put("heatmap", new JSONObject()
                .put("days", new JSONArray()
                    .put(new JSONObject().put("date", "2026-12-13").put("level", 2))
                    .put(new JSONObject().put("date", "2026-12-14").put("level", 4)))
                .put("stats", new JSONObject()
                    .put("total_tokens", 1_200_000L)
                    .put("current_streak", 5)))
            .put("waiting", new JSONArray());

        View todayRoot = inflate(ctx, TodayWidgetProvider.buildViews(ctx, snap));
        TextView todayScope = todayRoot.findViewById(R.id.scope);
        assertEquals(View.VISIBLE, todayScope.getVisibility());
        assertEquals("Home PC · Work", todayScope.getText().toString());
        assertEquals("$12.40", ((TextView) todayRoot.findViewById(R.id.cost)).getText().toString());
        assertEquals("1.2M tokens", ((TextView) todayRoot.findViewById(R.id.tokens)).getText().toString());
        assertEquals("Remote paused", ((TextView) todayRoot.findViewById(R.id.agents)).getText().toString());

        View activityRoot = inflate(ctx, ActivityWidgetProvider.buildViews(ctx, snap, 250, 140));
        TextView activityScope = activityRoot.findViewById(R.id.scope);
        assertEquals(View.VISIBLE, activityScope.getVisibility());
        assertEquals("Home PC · Work", activityScope.getText().toString());
        assertTrue(((TextView) activityRoot.findViewById(R.id.stats)).getText().toString().contains("day streak"));
        ImageView heatmap = activityRoot.findViewById(R.id.heatmap);
        assertNotNull(heatmap.getDrawable());

        // No known price is never a zero cost; a partly priced one says so.
        snap.getJSONObject("today").put("cost_usd", JSONObject.NULL).put("basis", "unknown");
        todayRoot = inflate(ctx, TodayWidgetProvider.buildViews(ctx, snap));
        assertEquals("--", ((TextView) todayRoot.findViewById(R.id.cost)).getText().toString());
        assertEquals("1.2M tokens, cost not known", ((TextView) todayRoot.findViewById(R.id.tokens)).getText().toString());
        snap.getJSONObject("today").put("cost_usd", 3.4);
        todayRoot = inflate(ctx, TodayWidgetProvider.buildViews(ctx, snap));
        assertEquals("~$3.40", ((TextView) todayRoot.findViewById(R.id.cost)).getText().toString());
        assertEquals("1.2M tokens, some unpriced", ((TextView) todayRoot.findViewById(R.id.tokens)).getText().toString());

        assertNotNull(inflate(ctx, LimitsWidgetProvider.buildViews(ctx, null)));
        assertNotNull(inflate(ctx, WaitingWidgetProvider.buildViews(ctx, null)));
        assertNotNull(inflate(ctx, TodayWidgetProvider.buildViews(ctx, null)));
        assertNotNull(inflate(ctx, ActivityWidgetProvider.buildViews(ctx, null, 250, 140)));
    }
}
