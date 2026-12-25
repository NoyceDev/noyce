package dev.gnomcode.app;

import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.WebView;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsAnimationCompat;
import androidx.core.view.WindowInsetsCompat;
import com.getcapacitor.BridgeActivity;

public class MainActivity extends BridgeActivity {
    private static final int DEFAULT_BACKGROUND = 0xFF000000;
    private static final String AUTH_PAGE = "https://noyce.dev/auth";
    /** The page, while there is one: a push can ask it to fetch what is new. */
    private static java.lang.ref.WeakReference<MainActivity> open = new java.lang.ref.WeakReference<>(null);
    private static volatile java.util.concurrent.CountDownLatch waking;
    static volatile boolean onScreen;

    /** Lets the page save what is new, first what {@code url} opens. Holds the caller, and so the app, until it has or {@code seconds} pass. */
    static void wakePage(int seconds, String url) {
        MainActivity here = open.get();
        if (here == null) return;
        java.util.concurrent.CountDownLatch done = new java.util.concurrent.CountDownLatch(1);
        waking = done;
        here.runOnUiThread(() -> {
            WebView web = here.bridge == null ? null : here.bridge.getWebView();
            if (web == null) { done.countDown(); return; }
            web.evaluateJavascript("window.noyceWake ? (window.noyceWake(" + org.json.JSONObject.quote(url) + "), true) : false", (asked) -> { if (!"true".equals(asked)) done.countDown(); });
        });
        try {
            done.await(seconds, java.util.concurrent.TimeUnit.SECONDS);
        } catch (InterruptedException stopped) {
            Thread.currentThread().interrupt();
        }
    }

    /** The page has saved what is new. */
    static void woke() {
        java.util.concurrent.CountDownLatch done = waking;
        if (done != null) done.countDown();
    }

    /** Whether the person has on screen what {@code url} opens, so a notification would say nothing new. */
    static boolean shows(String url) {
        MainActivity here = open.get();
        if (here == null || !onScreen) return false;
        java.util.concurrent.CompletableFuture<Boolean> answer = new java.util.concurrent.CompletableFuture<>();
        here.runOnUiThread(() -> {
            WebView web = here.bridge == null ? null : here.bridge.getWebView();
            if (web == null) { answer.complete(false); return; }
            web.evaluateJavascript("window.noyceShows ? window.noyceShows(" + org.json.JSONObject.quote(url) + ") === true : false", (said) -> answer.complete("true".equals(said)));
        });
        try {
            return answer.get(700, java.util.concurrent.TimeUnit.MILLISECONDS);
        } catch (InterruptedException stopped) {
            Thread.currentThread().interrupt();
            return false;
        } catch (Exception late) {
            return false;
        }
    }

    /** Opens {@code url} in the page. The push plugin takes the tap from these two extras. */
    static android.app.PendingIntent opens(android.content.Context context, String url, String id) {
        Intent open = new Intent(context, MainActivity.class)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra("google.message_id", id)
            .putExtra("url", url);
        return android.app.PendingIntent.getActivity(context, id.hashCode(), open,
            android.app.PendingIntent.FLAG_UPDATE_CURRENT | android.app.PendingIntent.FLAG_IMMUTABLE);
    }

    @Override
    public void onCreate(Bundle savedInstanceState) {
        registerPlugin(WidgetBridgePlugin.class);
        registerPlugin(AppUpdatePlugin.class);
        // Read before anything below writes it: "bars" only exists if an earlier build already ran.
        boolean ranBefore = getSharedPreferences("bars", MODE_PRIVATE).contains("color");
        super.onCreate(savedInstanceState);
        open = new java.lang.ref.WeakReference<>(this);
        explainMoveOnce(ranBefore);
        // The last colors the page asked for, so a light theme does not start with dark bars.
        android.content.SharedPreferences saved = getSharedPreferences("bars", MODE_PRIVATE);
        int top = saved.getInt("color", DEFAULT_BACKGROUND);
        boolean topDark = saved.getBoolean("dark", true);
        paintSystemBars(this, top, topDark, saved.getInt("navColor", top), saved.getBoolean("navDark", topDark));
        keepClearOfSystemBars();
        askThePageBeforeLeaving();
        handleAuthReturn(getIntent());
    }

    /**
     * A swipe back closes what is open on the page, and from a chat goes to the chats. When the page
     * has nothing left to close the app goes to the background as it is: it is not closed, so it is
     * there at once the next time.
     */
    private void askThePageBeforeLeaving() {
        getOnBackPressedDispatcher().addCallback(this, new androidx.activity.OnBackPressedCallback(true) {
            @Override
            public void handleOnBackPressed() {
                WebView web = bridge == null ? null : bridge.getWebView();
                if (web == null) { moveTaskToBack(true); return; }
                web.evaluateJavascript("window.noyceBack ? window.noyceBack() : null", (closed) -> {
                    if ("true".equals(closed)) return;
                    // Not the console: signing in, or a page from before it could be asked.
                    if (!"false".equals(closed) && web.canGoBack()) web.goBack();
                    else moveTaskToBack(true);
                });
            }
        });
    }

    /**
     * Gnomcode builds loaded gnomcode.vercel.app; Noyce loads noyce.dev. Sign-in and the pairing key
     * live in the old origin's storage and cannot move (the key is not exportable), so the first launch
     * after the update opens the console once with ?moved=gnomcode and the page explains the re-pair.
     */
    private void explainMoveOnce(boolean ranBefore) {
        android.content.SharedPreferences rename = getSharedPreferences("noyce_rename", MODE_PRIVATE);
        if (rename.getBoolean("explained", false)) return;
        rename.edit().putBoolean("explained", true).apply();
        if (!ranBefore || bridge == null || bridge.getWebView() == null) return;
        bridge.getWebView().loadUrl("https://noyce.dev/console?moved=gnomcode");
    }

    /** Bar areas show the window background; match it to the page and pick readable icons. */
    static void paintSystemBars(android.app.Activity activity, int color, boolean dark, int navColor, boolean navDark) {
        activity.getSharedPreferences("bars", android.content.Context.MODE_PRIVATE).edit()
            .putInt("color", color).putBoolean("dark", dark).putInt("navColor", navColor).putBoolean("navDark", navDark).apply();
        android.view.Window window = activity.getWindow();
        // Edge to edge, the status and navigation bars show the window behind them: paint the top half
        // with the top color and the bottom half with the bottom color.
        android.graphics.drawable.GradientDrawable split = new android.graphics.drawable.GradientDrawable(
            android.graphics.drawable.GradientDrawable.Orientation.TOP_BOTTOM, new int[] { color, color, navColor, navColor });
        window.getDecorView().setBackground(split);
        window.setStatusBarColor(color);
        window.setNavigationBarColor(navColor);
        androidx.core.view.WindowInsetsControllerCompat bars = androidx.core.view.WindowCompat.getInsetsController(window, window.getDecorView());
        bars.setAppearanceLightStatusBars(!dark);
        bars.setAppearanceLightNavigationBars(!navDark);
    }

    /** Android 15+ draws edge to edge; keep the page out from under the status and navigation bars. */
    private void keepClearOfSystemBars() {
        if (bridge == null || bridge.getWebView() == null) return;
        View web = bridge.getWebView();
        // The keyboard must shrink the page exactly once. From Android 11 the window is told not to resize
        // and this margin does it; before that the window resizes itself and the margin leaves the keyboard
        // out. Capacitor's SystemBars inset handling is off in capacitor.config.json: it pads the window by
        // the keyboard too, and with this margin the page became a thin strip when a field was focused.
        final boolean marginHandlesKeyboard = android.os.Build.VERSION.SDK_INT >= 30;
        getWindow().setSoftInputMode(marginHandlesKeyboard
            ? android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING
            : android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        final int types = WindowInsetsCompat.Type.systemBars() | WindowInsetsCompat.Type.displayCutout()
            | (marginHandlesKeyboard ? WindowInsetsCompat.Type.ime() : 0);
        // While the keyboard moves the page follows it (web/app-ui/ui/touch-keyboard.ts) and is given its
        // new size once: at the end when the keyboard opens, at the start when it closes.
        final Insets[] wanted = { null };
        final boolean[] moving = { false };
        ViewCompat.setOnApplyWindowInsetsListener(web, (view, insets) -> {
            wanted[0] = insets.getInsets(types);
            if (!moving[0]) setMargins(view, wanted[0]);
            return WindowInsetsCompat.CONSUMED;
        });
        if (marginHandlesKeyboard) ViewCompat.setWindowInsetsAnimationCallback(web, new WindowInsetsAnimationCompat.Callback(WindowInsetsAnimationCompat.Callback.DISPATCH_MODE_STOP) {
            private WindowInsetsAnimationCompat keyboard;

            @Override
            public void onPrepare(WindowInsetsAnimationCompat animation) {
                if ((animation.getTypeMask() & WindowInsetsCompat.Type.ime()) == 0) return;
                keyboard = animation;
                moving[0] = true;
            }

            @Override
            public WindowInsetsAnimationCompat.BoundsCompat onStart(WindowInsetsAnimationCompat animation, WindowInsetsAnimationCompat.BoundsCompat bounds) {
                if (animation != keyboard || wanted[0] == null) return bounds;
                int by = wanted[0].bottom - ((ViewGroup.MarginLayoutParams) web.getLayoutParams()).bottomMargin;
                String call = String.format(java.util.Locale.ROOT, "window.noyceKeyboard ? window.noyceKeyboard(%.2f, %d, '%s') : false",
                    by / getResources().getDisplayMetrics().density, animation.getDurationMillis(), easing(animation.getInterpolator()));
                ((WebView) web).evaluateJavascript(call, (follows) -> {
                    if (animation == keyboard && (by < 0 || !"true".equals(follows))) setMargins(web, wanted[0]);
                });
                return bounds;
            }

            @Override
            public WindowInsetsCompat onProgress(WindowInsetsCompat insets, java.util.List<WindowInsetsAnimationCompat> running) {
                return insets;
            }

            @Override
            public void onEnd(WindowInsetsAnimationCompat animation) {
                if (animation != keyboard) return;
                keyboard = null;
                moving[0] = false;
                if (wanted[0] != null) setMargins(web, wanted[0]);
            }
        });
        ViewCompat.requestApplyInsets(web);
    }

    private static void setMargins(View view, Insets bars) {
        ViewGroup.MarginLayoutParams params = (ViewGroup.MarginLayoutParams) view.getLayoutParams();
        if (params.leftMargin == bars.left && params.topMargin == bars.top && params.rightMargin == bars.right && params.bottomMargin == bars.bottom) return;
        params.setMargins(bars.left, bars.top, bars.right, bars.bottom);
        view.setLayoutParams(params);
    }

    /** The curve this phone moves its keyboard with, as a CSS easing. */
    private static String easing(android.view.animation.Interpolator curve) {
        if (curve == null) return "linear";
        StringBuilder css = new StringBuilder("linear(0");
        for (int i = 1; i < 20; i++) css.append(String.format(java.util.Locale.ROOT, ", %.3f", curve.getInterpolation(i / 20f)));
        return css.append(", 1)").toString();
    }

    /**
     * Capacitor destroys its WebView only when the window detaches. A relaunch for a configuration
     * change the manifest does not list (font size, a new wallpaper's colors) keeps the window for the
     * new activity, so this activity's page would keep running out of sight: a second console that
     * holds the Remote link and asks the desktop to approve it as another phone. End it here.
     */
    @Override
    public void onDestroy() {
        WebView web = bridge == null ? null : bridge.getWebView();
        if (open.get() == this) {
            open.clear();
            // Its page held the link.
            StayConnectedService.show(this, null);
        }
        super.onDestroy();
        if (web == null) return;
        if (web.getParent() instanceof ViewGroup) ((ViewGroup) web.getParent()).removeView(web);
        web.destroy();
    }

    @Override
    public void onResume() {
        super.onResume();
        onScreen = true;
        WidgetData.jakeWrote(this, false);
    }

    @Override
    public void onPause() {
        onScreen = false;
        super.onPause();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        handleAuthReturn(intent);
    }

    /** The provider returns to dev.gnomcode.app://auth/callback?code=...; the web page exchanges the code (PKCE). */
    private void handleAuthReturn(Intent intent) {
        Uri data = intent == null ? null : intent.getData();
        if (data == null || !"dev.gnomcode.app".equals(data.getScheme()) || !"auth".equals(data.getHost())) return;
        String code = data.getQueryParameter("code");
        String error = data.getQueryParameter("error_description");
        Uri.Builder target = Uri.parse(AUTH_PAGE).buildUpon();
        if (code != null && code.length() <= 512) target.appendQueryParameter("code", code);
        else target.appendQueryParameter("error_description", error == null ? "Sign-in was cancelled." : error);
        if (bridge != null && bridge.getWebView() != null) bridge.getWebView().loadUrl(target.build().toString());
    }
}
