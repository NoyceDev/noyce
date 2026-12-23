package dev.gnomcode.app;

import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/** Opens what the paired computer sealed for this phone: 12 bytes of nonce, then AES-256-GCM. */
final class SealedPush {
    private static final int NONCE = 12;
    private static final byte[] FOR = "noyce-push-v1".getBytes(StandardCharsets.UTF_8);

    private SealedPush() {}

    static String open(byte[] box, String key) throws GeneralSecurityException {
        if (box.length <= NONCE || !key.matches("[0-9a-f]{64}")) throw new GeneralSecurityException("not a sealed notification");
        byte[] secret = new byte[32];
        for (int i = 0; i < secret.length; i++) secret[i] = (byte) Integer.parseInt(key.substring(2 * i, 2 * i + 2), 16);
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, new SecretKeySpec(secret, "AES"), new GCMParameterSpec(128, Arrays.copyOf(box, NONCE)));
        cipher.updateAAD(FOR);
        return new String(cipher.doFinal(box, NONCE, box.length - NONCE), StandardCharsets.UTF_8);
    }
}
