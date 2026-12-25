package dev.gnomcode.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import java.util.HashMap;
import java.util.Map;
import org.junit.Test;

public class KeptPushesTest {
    @Test
    public void keepsTheNewestOfAChatAndNeverMoreThanTen() {
        Map<String, String> kept = new HashMap<>();
        for (int i = 0; i < 12; i++) kept = KeptPushes.with(kept, "chat-" + i, "box" + i, 1000 + i);
        assertEquals(KeptPushes.MOST, kept.size());
        assertFalse(kept.containsKey("chat-1"));
        kept = KeptPushes.with(kept, "chat-5", "newer", 2000);
        assertEquals(KeptPushes.MOST, kept.size());
        assertEquals("2000 newer", kept.get("chat-5"));
    }

    @Test
    public void forgetsWhatIsADayOld() {
        Map<String, String> kept = KeptPushes.with(new HashMap<>(), "old", "box", 1000);
        kept = KeptPushes.with(kept, "new", "box", 1000 + KeptPushes.MAX_AGE_MS);
        assertFalse(kept.containsKey("old"));
        assertTrue(kept.containsKey("new"));
    }
}
