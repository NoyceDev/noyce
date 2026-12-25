package dev.gnomcode.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.pm.PackageInstaller;
import org.junit.Test;

public class AppUpdatePluginTest {
    @Test
    public void downloadsOnlyFromTheReleasePage() {
        assertTrue(AppUpdatePlugin.allowedAddress("https://github.com/NoyceDev/noyce/releases/download/v2.5.3/noyce-android-2.5.3.apk", false));
        assertFalse(AppUpdatePlugin.allowedAddress("https://github.com/someone/noyce/releases/download/v2.5.3/noyce.apk", false));
        assertFalse(AppUpdatePlugin.allowedAddress("http://localhost:8099/noyce.apk", false));
        assertFalse(AppUpdatePlugin.allowedAddress(null, true));
    }

    @Test
    public void everyRefusalSaysWhatHappened() {
        assertTrue(AppUpdatePlugin.why(PackageInstaller.STATUS_FAILURE_ABORTED).contains("Nothing was changed"));
        assertTrue(AppUpdatePlugin.why(PackageInstaller.STATUS_FAILURE_STORAGE).contains("free space"));
        assertEquals("00ff", AppUpdatePlugin.hex(new byte[] { 0, -1 }));
    }
}
