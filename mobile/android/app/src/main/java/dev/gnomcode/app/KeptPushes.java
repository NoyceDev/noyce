package dev.gnomcode.app;

import android.content.Context;
import android.content.SharedPreferences;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Map;

/**
 * What notifications were about, sealed as they came, until the page puts it into the saved chats:
 * one per chat, ten at most, for a day. Only while the page says for whom, which is while chats are
 * saved on this phone. Never kept opened.
 */
final class KeptPushes {
    static final int MOST = 10;
    static final long MAX_AGE_MS = 24L * 60 * 60 * 1000;
    private static final String PREFS = "noyce_pushed";
    private static final String OWNER = "owner";
    /** Before the name of a chat, so that no chat is taken for the owner. */
    private static final String BOX = "box:";

    private KeptPushes() {}

    private static SharedPreferences prefs(Context context) {
        return context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    static String owner(Context context) {
        return prefs(context).getString(OWNER, "");
    }

    /** For whom it is kept from now on; nobody when empty. What was kept for another one goes. */
    static void keepFor(Context context, String owner) {
        if (!owner(context).equals(owner)) prefs(context).edit().clear().putString(OWNER, owner).apply();
    }

    static synchronized void add(Context context, String chat, String sealed) {
        if (owner(context).isEmpty()) return;
        write(context, with(all(context), chat, sealed, System.currentTimeMillis()));
    }

    /** Forgets one of them, or all when {@code sealed} is empty. */
    static synchronized void drop(Context context, String sealed) {
        Map<String, String> kept = all(context);
        if (sealed.isEmpty()) kept.clear();
        else kept.values().removeIf((it) -> it.endsWith(" " + sealed));
        write(context, kept);
    }

    /** By chat: when it came, a space, and the sealed box. */
    static Map<String, String> all(Context context) {
        Map<String, String> kept = new HashMap<>();
        for (Map.Entry<String, ?> it : prefs(context).getAll().entrySet()) {
            if (it.getKey().startsWith(BOX)) kept.put(it.getKey().substring(BOX.length()), String.valueOf(it.getValue()));
        }
        return kept;
    }

    private static void write(Context context, Map<String, String> kept) {
        SharedPreferences.Editor edit = prefs(context).edit();
        String owner = owner(context);
        edit.clear().putString(OWNER, owner);
        for (Map.Entry<String, String> it : kept.entrySet()) edit.putString(BOX + it.getKey(), it.getValue());
        // Written before the tap that may end this process and start the page.
        edit.commit();
    }

    static long at(String kept) {
        return Long.parseLong(kept.substring(0, kept.indexOf(' ')));
    }

    static Map<String, String> with(Map<String, String> kept, String chat, String sealed, long now) {
        Map<String, String> next = new HashMap<>(kept);
        next.values().removeIf((it) -> now - at(it) >= MAX_AGE_MS);
        next.put(chat, now + " " + sealed);
        while (next.size() > MOST) {
            next.remove(next.entrySet().stream().min(Comparator.comparingLong((it) -> at(it.getValue()))).get().getKey());
        }
        return next;
    }
}
