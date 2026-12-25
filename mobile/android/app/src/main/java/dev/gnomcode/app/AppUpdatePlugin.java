package dev.gnomcode.app;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import androidx.activity.result.ActivityResult;
import androidx.core.content.ContextCompat;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.ActivityCallback;
import com.getcapacitor.annotation.CapacitorPlugin;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.security.DigestInputStream;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Locale;

/** Downloads a new version of this app, checks it and hands it to Android's own installer (web/app-ui/ui/shell-update.ts). */
@CapacitorPlugin(name = "AppUpdate")
public class AppUpdatePlugin extends Plugin {
    private static final String RELEASES = "https://github.com/NoyceDev/noyce/releases/download/";
    private static final String TEST_SERVER = "http://localhost:";
    private static final String RESULT = "dev.gnomcode.app.UPDATE_RESULT";
    private static final String OTHER_SOURCE = "The installed Noyce comes from another source, so Android cannot update it. Get the app from noyce.dev/downloads.";
    private static final long MAX_BYTES = 128L * 1024 * 1024;

    private PluginCall installing;
    private BroadcastReceiver results;

    @Override
    public void load() {
        results = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) { answered(intent); }
        };
        ContextCompat.registerReceiver(getContext(), results, new IntentFilter(RESULT), ContextCompat.RECEIVER_NOT_EXPORTED);
    }

    @Override
    protected void handleOnDestroy() {
        if (results != null) getContext().unregisterReceiver(results);
        results = null;
    }

    /** The version of the installed app (the console it shows may be newer), and the key its updates are signed with. */
    @PluginMethod
    public void info(PluginCall call) {
        try {
            call.resolve(new JSObject().put("version", getContext().getPackageManager().getPackageInfo(getContext().getPackageName(), 0).versionName)
                .put("key", getContext().getString(R.string.noyce_update_key)));
        } catch (PackageManager.NameNotFoundException impossible) {
            call.reject("unknown version");
        }
    }

    private File apk() { return new File(getContext().getCacheDir(), "update.apk"); }

    static boolean allowedAddress(String url, boolean debug) {
        return url != null && (url.startsWith(RELEASES) || (debug && url.startsWith(TEST_SERVER)));
    }

    static String hex(byte[] bytes) {
        StringBuilder out = new StringBuilder(bytes.length * 2);
        for (byte b : bytes) out.append(String.format(Locale.ROOT, "%02x", b));
        return out.toString();
    }

    private static String sha256(File file) throws IOException, GeneralSecurityException {
        MessageDigest digest = MessageDigest.getInstance("SHA-256");
        try (InputStream in = new DigestInputStream(new FileInputStream(file), digest)) {
            byte[] buffer = new byte[64 * 1024];
            while (in.read(buffer) >= 0) { /* the digest reads along */ }
        }
        return hex(digest.digest());
    }

    @PluginMethod
    public void download(PluginCall call) {
        String url = call.getString("url");
        String expected = call.getString("sha256", "").trim().toLowerCase(Locale.ROOT);
        if (!allowedAddress(url, (getContext().getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0) || !expected.matches("[0-9a-f]{64}")) {
            call.reject("The update has an address Noyce does not trust.");
            return;
        }
        new Thread(() -> {
            File part = new File(getContext().getCacheDir(), "update.apk.part");
            try {
                if (apk().isFile() && sha256(apk()).equals(expected)) { call.resolve(); return; }
                fetch(url, part);
                if (!sha256(part).equals(expected)) throw new IOException("The download arrived damaged or changed, so it was thrown away. Try again.");
                if (!sameSigner(part)) throw new IOException(OTHER_SOURCE);
                if (!part.renameTo(apk())) throw new IOException("The update could not be saved. Check that the phone has free space.");
                call.resolve();
            } catch (IOException | GeneralSecurityException error) {
                call.reject(error.getMessage() == null ? "The download stopped. Try again." : error.getMessage());
            } finally {
                part.delete();
            }
        }, "noyce-update").start();
    }

    /** Android refuses an app with another signature too, but from Android 14 on it closes Noyce before it looks. */
    @SuppressWarnings("deprecation") // The replacement needs Android 9; Noyce also runs on 7 and 8.
    private boolean sameSigner(File file) {
        PackageManager packages = getContext().getPackageManager();
        String own = getContext().getPackageName();
        try {
            PackageInfo next = packages.getPackageArchiveInfo(file.getPath(), PackageManager.GET_SIGNATURES);
            PackageInfo now = packages.getPackageInfo(own, PackageManager.GET_SIGNATURES);
            return next != null && own.equals(next.packageName) && next.signatures != null && now.signatures != null
                && new HashSet<>(Arrays.asList(next.signatures)).equals(new HashSet<>(Arrays.asList(now.signatures)));
        } catch (PackageManager.NameNotFoundException impossible) {
            return false;
        }
    }

    private static void fetch(String url, File to) throws IOException {
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(20_000);
        connection.setReadTimeout(60_000);
        try {
            if (connection.getResponseCode() != 200) throw new IOException("The download answered " + connection.getResponseCode() + ". Try again later.");
            long total = 0;
            try (InputStream in = connection.getInputStream(); OutputStream out = new FileOutputStream(to)) {
                byte[] buffer = new byte[64 * 1024];
                for (int read = in.read(buffer); read >= 0; read = in.read(buffer)) {
                    total += read;
                    if (total > MAX_BYTES) throw new IOException("The download is larger than a Noyce update can be.");
                    out.write(buffer, 0, read);
                }
            }
        } finally {
            connection.disconnect();
        }
    }

    private boolean mayInstall() {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.O || getContext().getPackageManager().canRequestPackageInstalls();
    }

    /** Opens Android's switch "Allow from this source" for Noyce. */
    @PluginMethod
    public void allow(PluginCall call) {
        if (mayInstall()) { call.resolve(new JSObject().put("allowed", true)); return; }
        startActivityForResult(call, new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", getContext().getPackageName(), null)), "allowed");
    }

    @ActivityCallback
    private void allowed(PluginCall call, ActivityResult result) {
        if (call != null) call.resolve(new JSObject().put("allowed", mayInstall()));
    }

    @PluginMethod
    public void install(PluginCall call) {
        if (!mayInstall()) { call.resolve(new JSObject().put("needs", "allow")); return; }
        if (!apk().isFile()) { call.reject("The update is no longer on the phone. Check for updates again."); return; }
        PackageInstaller installer = getContext().getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(getContext().getPackageName());
        // Once Noyce has installed itself, newer Android versions no longer ask each time.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
        installing = call;
        new Thread(() -> {
            int id = -1;
            try {
                id = installer.createSession(params);
                try (PackageInstaller.Session session = installer.openSession(id)) {
                    try (InputStream in = new FileInputStream(apk()); OutputStream out = session.openWrite("noyce", 0, apk().length())) {
                        byte[] buffer = new byte[64 * 1024];
                        for (int read = in.read(buffer); read >= 0; read = in.read(buffer)) out.write(buffer, 0, read);
                        session.fsync(out);
                    }
                    int flags = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ? PendingIntent.FLAG_MUTABLE : 0);
                    Intent result = new Intent(RESULT).setPackage(getContext().getPackageName());
                    session.commit(PendingIntent.getBroadcast(getContext(), id, result, flags).getIntentSender());
                }
            } catch (IOException | RuntimeException error) {
                if (id >= 0) try { installer.abandonSession(id); } catch (RuntimeException gone) { /* it has ended */ }
                finish("Android could not take the update: " + error.getMessage());
            }
        }, "noyce-install").start();
    }

    private void answered(Intent intent) {
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent ask = intent.getParcelableExtra(Intent.EXTRA_INTENT);
            Activity activity = getActivity();
            if (ask != null && activity != null) activity.startActivity(ask);
            return;
        }
        // Success ends this process: Android opens nothing by itself, and the next open is the new version.
        finish(status == PackageInstaller.STATUS_SUCCESS ? null : why(status));
    }

    static String why(int status) {
        switch (status) {
            case PackageInstaller.STATUS_FAILURE_ABORTED: return "You closed Android's installer. Nothing was changed.";
            case PackageInstaller.STATUS_FAILURE_BLOCKED: return "This phone, or Play Protect on it, blocked the install. Nothing was changed.";
            case PackageInstaller.STATUS_FAILURE_STORAGE: return "The phone has too little free space. Free some and try again.";
            case PackageInstaller.STATUS_FAILURE_CONFLICT:
            case PackageInstaller.STATUS_FAILURE_INCOMPATIBLE: return OTHER_SOURCE;
            default: return "Android did not install the update. Nothing was changed; try again.";
        }
    }

    private void finish(String error) {
        PluginCall call = installing;
        installing = null;
        if (call == null) return;
        if (error == null) call.resolve(new JSObject()); else call.reject(error);
    }
}
