package dev.gnomcode.app;

import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;
import com.getcapacitor.BridgeActivity;

public class MainActivity extends BridgeActivity {
    private static final int DEFAULT_BACKGROUND = 0xFF0D1015;
    private static final String AUTH_PAGE = "https://gnomcode.vercel.app/auth";

    @Override
    public void onCreate(Bundle savedInstanceState) {
        registerPlugin(WidgetBridgePlugin.class);
        super.onCreate(savedInstanceState);
        // The last colors the page asked for, so a light theme does not start with dark bars.
        android.content.SharedPreferences saved = getSharedPreferences("bars", MODE_PRIVATE);
        int top = saved.getInt("color", DEFAULT_BACKGROUND);
        boolean topDark = saved.getBoolean("dark", true);
        paintSystemBars(this, top, topDark, saved.getInt("navColor", top), saved.getBoolean("navDark", topDark));
        keepClearOfSystemBars();
        handleAuthReturn(getIntent());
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
        ViewCompat.setOnApplyWindowInsetsListener(web, (view, insets) -> {
            Insets bars = insets.getInsets(types);
            ViewGroup.MarginLayoutParams params = (ViewGroup.MarginLayoutParams) view.getLayoutParams();
            params.setMargins(bars.left, bars.top, bars.right, bars.bottom);
            view.setLayoutParams(params);
            return WindowInsetsCompat.CONSUMED;
        });
        ViewCompat.requestApplyInsets(web);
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
