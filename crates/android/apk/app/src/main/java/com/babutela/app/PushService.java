package com.babutela.app;

import android.content.Context;

import com.google.firebase.messaging.FirebaseMessagingService;
import com.google.firebase.messaging.RemoteMessage;

import java.util.Locale;
import java.util.Map;

/**
 * Firebase's way in: a message that arrives while the app is closed (the
 * server only sends one to a session with no connection open, see the
 * Worker's push.rs). Android starts the app's process just for this, and it
 * shows the notification without loading the Rust app.
 *
 * The server cannot read the messages (they are encrypted on the sender's
 * device), so the notification says who wrote, not what.
 */
public class PushService extends FirebaseMessagingService {
    private static final String PREFS = "push";
    private static final String TOKEN = "token";

    /** Firebase's token for this install, as it last gave it ("" for none). */
    static String saved(Context ctx) {
        return ctx.getSharedPreferences(PREFS, MODE_PRIVATE).getString(TOKEN, "");
    }

    static void save(Context ctx, String token) {
        if (token != null && !token.isEmpty()) {
            ctx.getSharedPreferences(PREFS, MODE_PRIVATE).edit().putString(TOKEN, token).apply();
        }
    }

    @Override
    public void onNewToken(String token) {
        // The Rust app sends it to the server the next time it runs.
        save(this, token);
    }

    @Override
    public void onMessageReceived(RemoteMessage message) {
        Map<String, String> d = message.getData();
        String title = d.get("title");
        if (title == null || title.isEmpty()) {
            title = "Babu Tela";
        }
        boolean pt = Locale.getDefault().getLanguage().equals("pt");
        String body = "1".equals(d.get("files"))
                ? (pt ? "Enviou um arquivo" : "Sent a file")
                : (pt ? "Nova mensagem" : "New message");
        String launch = d.get("launch");
        MainActivity.post(this, title, body, launch == null ? "" : launch);
    }
}
