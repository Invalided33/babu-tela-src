package com.babutela.app;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.os.Build;

import java.util.Locale;

/**
 * How an update went (MainActivity.installApk): when Android wants the
 * person to confirm it, its question is shown; when it went in, Android
 * closed the app to replace it, so a notification says so and opens the
 * new version with a tap.
 */
public class UpdateReceiver extends BroadcastReceiver {
    static final String STATUS = "com.babutela.app.INSTALL_STATUS";

    @Override
    public void onReceive(Context ctx, Intent intent) {
        boolean pt = Locale.getDefault().getLanguage().equals("pt");
        if (Intent.ACTION_MY_PACKAGE_REPLACED.equals(intent.getAction())) {
            MainActivity.post(ctx, pt ? "Babu Tela atualizado" : "Babu Tela updated",
                    pt ? "Toque para abrir a versão nova." : "Tap to open the new version.", "");
            return;
        }
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = Build.VERSION.SDK_INT >= 33
                    ? intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent.class)
                    : intent.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) {
                confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                try {
                    ctx.startActivity(confirm);
                } catch (Exception e) {
                    android.util.Log.w("babutela", "atualização: " + e);
                }
            }
        } else if (status != PackageInstaller.STATUS_SUCCESS) {
            android.util.Log.w("babutela", "atualização: " + status + " "
                    + intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE));
        }
    }
}
