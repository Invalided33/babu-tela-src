package com.babutela.app;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/**
 * Keeps the app running while it is in the background, so the connection
 * stays open and a message that arrives still makes its notification and
 * its sound. Android freezes, and soon closes, an app in the background
 * that has nothing like this; the price is a quiet notification of its own,
 * in a channel the person can hide in the system's settings.
 *
 * It ends with the app: swiped away from the recent apps, the app is gone,
 * and so is the service.
 */
public class MessagesService extends Service {
    private static final String CHANNEL = "conexao";
    private static final int ID = 1;

    /** Started by MainActivity while it is on screen (where Android allows it). */
    static void start(Context ctx) {
        try {
            Intent i = new Intent(ctx, MessagesService.class);
            if (Build.VERSION.SDK_INT >= 26) {
                ctx.startForegroundService(i);
            } else {
                ctx.startService(i);
            }
        } catch (Exception e) {
            android.util.Log.w("babutela", "MessagesService: " + e);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationChannel ch = new NotificationChannel(
                    CHANNEL, "Conexão em segundo plano", NotificationManager.IMPORTANCE_MIN);
            ch.setDescription("Mantém o Babu Tela recebendo mensagens com o app fechado na tela.");
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch);
        }
        Intent open = new Intent(this, MainActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent tap = PendingIntent.getActivity(this, 0, open,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder b = Build.VERSION.SDK_INT >= 26
                ? new Notification.Builder(this, CHANNEL)
                : new Notification.Builder(this);
        Notification n = b.setSmallIcon(R.drawable.ic_notificacao)
                .setContentTitle("Babu Tela")
                .setContentText("Recebendo mensagens")
                .setContentIntent(tap)
                .setOngoing(true)
                .setShowWhen(false)
                .build();
        try {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING);
            } else {
                startForeground(ID, n);
            }
        } catch (Exception e) {
            android.util.Log.w("babutela", "MessagesService: " + e);
            stopSelf();
            return START_NOT_STICKY;
        }
        // Not brought back on its own: without the app it would keep nothing.
        return START_NOT_STICKY;
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        stopSelf();
        super.onTaskRemoved(rootIntent);
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
