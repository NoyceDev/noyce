package dev.gnomcode.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;

import java.security.GeneralSecurityException;
import java.util.Base64;
import org.junit.Test;

public class SealedPushTest {
    /** The same bytes as in crates/core/src/remote_crypto.rs and web/test/push-seal.test.mjs. */
    private static final String BOX = "AQEBAQEBAQEBAQEBDcP93uTTiSzr9pZAG1JSHYqZe5BhtQExAV42EEbWQ9Ku1ijZ7zP35TpcanY0kSUe44oE/QSN/hP7rjDX";

    @Test
    public void opensWhatTheComputerSealed() throws Exception {
        byte[] box = Base64.getDecoder().decode(BOX);
        assertEquals("{\"title\":\"Jake\",\"body\":\"Your build is red.\"}", SealedPush.open(box, "07".repeat(32)));
        assertThrows(GeneralSecurityException.class, () -> SealedPush.open(box, "08".repeat(32)));
        assertThrows(GeneralSecurityException.class, () -> SealedPush.open(box, ""));
        assertThrows(GeneralSecurityException.class, () -> SealedPush.open(new byte[3], "07".repeat(32)));
    }

    /** As web/public/sw.js chooses: the key every computer gets never opens Jake's words once the phone has its key for him. */
    @Test
    public void whatJakeWroteOpensOnlyWithTheKeyMadeForHim() {
        String key = "07".repeat(32), his = "09".repeat(32);
        assertEquals(his, SealedPush.keyFor("/console#/jake", key, his));
        assertEquals(key, SealedPush.keyFor("/console#/chat/c1", key, his));
        assertEquals(key, SealedPush.keyFor("/console", key, his));
        // A phone without his key, or an account he is not in: as before.
        assertEquals(key, SealedPush.keyFor("/console#/jake", key, ""));
    }
}
