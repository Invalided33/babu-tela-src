package com.babutela.app;

import android.Manifest;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;

import androidx.core.content.FileProvider;

import com.google.androidgamesdk.GameActivity;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.concurrent.FutureTask;

/**
 * The whole interface is the Rust app (libbabutela.so, egui on Vulkan):
 * this is only what Android keeps to its Java side, called from Rust
 * through JNI (crates/app/src/android/mod.rs and crates/android/open, rfd).
 */
public class MainActivity extends GameActivity {
    private static final String CHANNEL = "mensagens";
    private static final String LAUNCH = "babutela.launch";
    private static final int PICK = 4242;
    private static final int PHOTO = 4243;
    private static final int CAMERA_ASK = 4244;
    /** Where the camera writes the photo being taken. */
    private File photo;

    /** What the notification that opened the app was about (takeLaunch). */
    private volatile String launch;

    /** Whether Firebase was asked for its token in this run (pushToken). */
    private volatile boolean askedToken;

    static {
        System.loadLibrary("babutela");
    }

    private native void notificationTapped(String launch);

    private native void filesPicked(String[] paths);

    private native void backPressed();

    /** Top, bottom, left and right, in pixels (onCreate keeps it current). */
    private volatile int[] insets = new int[4];

    @Override
    protected void onCreate(Bundle saved) {
        launch = launchOf(getIntent());
        super.onCreate(saved);
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationChannel ch = new NotificationChannel(
                    CHANNEL, "Mensagens", NotificationManager.IMPORTANCE_HIGH);
            getSystemService(NotificationManager.class).createNotificationChannel(ch);
        }
        // What the system bars and the keyboard cover (the app draws edge to
        // edge): Rust leaves that much room (safeInsets).
        getWindow().getDecorView().setOnApplyWindowInsetsListener((v, ins) -> {
            int top, bottom, left, right, keyboard = 0;
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets bars = ins.getInsets(
                        android.view.WindowInsets.Type.systemBars()
                                | android.view.WindowInsets.Type.displayCutout());
                keyboard = ins.getInsets(android.view.WindowInsets.Type.ime()).bottom;
                top = bars.top;
                bottom = bars.bottom;
                left = bars.left;
                right = bars.right;
            } else {
                top = ins.getSystemWindowInsetTop();
                bottom = ins.getSystemWindowInsetBottom();
                left = ins.getSystemWindowInsetLeft();
                right = ins.getSystemWindowInsetRight();
            }
            insets = new int[] {top, Math.max(bottom, keyboard), left, right};
            return v.onApplyWindowInsets(ins);
        });
        // Back goes to Rust, which steps back through the app's screens and
        // only at the first one sends the app to the background (toBack).
        getOnBackPressedDispatcher().addCallback(this,
                new androidx.activity.OnBackPressedCallback(true) {
                    @Override
                    public void handleOnBackPressed() {
                        backPressed();
                    }
                });
        ArrayList<String> ask = new ArrayList<>();
        ask.add(Manifest.permission.RECORD_AUDIO);
        if (Build.VERSION.SDK_INT >= 33) {
            ask.add(Manifest.permission.POST_NOTIFICATIONS);
        }
        ArrayList<String> missing = new ArrayList<>();
        for (String p : ask) {
            if (checkSelfPermission(p) != PackageManager.PERMISSION_GRANTED) {
                missing.add(p);
            }
        }
        if (!missing.isEmpty()) {
            requestPermissions(missing.toArray(new String[0]), 1);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        // On screen: where Android lets a service like this one start.
        MessagesService.start(this);
    }

    @Override
    protected void onDestroy() {
        stopService(new android.content.Intent(this, MessagesService.class));
        super.onDestroy();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        String l = launchOf(intent);
        if (l != null) {
            notificationTapped(l);
        }
    }

    private static String launchOf(Intent intent) {
        return intent == null ? null : intent.getStringExtra(LAUNCH);
    }

    // ------------------------------------------------------------ from Rust

    /** Hands an address to the browser, or a file to the app for its type. */
    public void openUri(String what) {
        runOnUiThread(() -> {
            try {
                Intent view = new Intent(Intent.ACTION_VIEW);
                if (what.startsWith("http://") || what.startsWith("https://")
                        || what.startsWith("mailto:")) {
                    // Straight to the browser (or the app set for it), each
                    // time in a new tab: a sign-in must not land in an old one.
                    view.setData(Uri.parse(what))
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            .putExtra("com.android.browser.application_id", what);
                    startActivity(view);
                    return;
                } else {
                    String path = what.startsWith("file://") ? what.substring(7) : what;
                    File file = new File(path);
                    Uri uri = FileProvider.getUriForFile(this, "com.babutela.app.files", file);
                    String ext = MimeTypeMap.getFileExtensionFromUrl(file.getName());
                    String type = ext == null ? null
                            : MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext.toLowerCase());
                    view.setDataAndType(uri, type == null ? "*/*" : type);
                    view.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                }
                view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(Intent.createChooser(view, null)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            } catch (Exception e) {
                android.util.Log.w("babutela", "openUri: " + e);
            }
        });
    }

    /** Runs on the UI thread and waits: the clipboard is the UI's. */
    private <T> T onUi(java.util.concurrent.Callable<T> f) {
        FutureTask<T> task = new FutureTask<>(f);
        runOnUiThread(task);
        try {
            return task.get();
        } catch (Exception e) {
            return null;
        }
    }

    public String clipboardText() {
        return onUi(() -> {
            ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
            ClipData clip = cm.getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) {
                return "";
            }
            CharSequence t = clip.getItemAt(0).coerceToText(this);
            return t == null ? "" : t.toString();
        });
    }

    public void setClipboardText(String text) {
        runOnUiThread(() -> {
            ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
            cm.setPrimaryClip(ClipData.newPlainText("Babu Tela", text));
        });
    }


    public int[] safeInsets() {
        return insets;
    }

    /** Back at the app's first screen: to the background, like Discord. */
    public void toBack() {
        runOnUiThread(() -> moveTaskToBack(true));
    }
    public String takeLaunch() {
        String l = launch;
        launch = null;
        return l == null ? "" : l;
    }

    public String downloadsDir() {
        File dir = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
        if (dir == null) {
            dir = new File(getFilesDir(), "Download");
        }
        dir.mkdirs();
        return dir.getAbsolutePath();
    }

    public void showNotification(String title, String body, String what) {
        post(this, title, body, what);
    }

    /** A message's notification, from the running app or from a push
     *  (PushService); one per conversation, the newest replacing the last. */
    static void post(Context ctx, String title, String body, String what) {
        NotificationManager nm = ctx.getSystemService(NotificationManager.class);
        if (Build.VERSION.SDK_INT >= 26) {
            nm.createNotificationChannel(new NotificationChannel(
                    CHANNEL, "Mensagens", NotificationManager.IMPORTANCE_HIGH));
        }
        Intent open = new Intent(ctx, MainActivity.class)
                .putExtra(LAUNCH, what)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent tap = PendingIntent.getActivity(ctx, what.hashCode(), open,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification.Builder b = Build.VERSION.SDK_INT >= 26
                ? new Notification.Builder(ctx, CHANNEL)
                : new Notification.Builder(ctx);
        Notification n = b.setSmallIcon(R.drawable.ic_notificacao)
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(new Notification.BigTextStyle().bigText(body))
                .setContentIntent(tap)
                .setAutoCancel(true)
                .build();
        nm.notify(what.hashCode(), n);
    }

    /** Firebase's token for this install, for the server (""
     *  when there is none yet, or the APK has no Firebase settings). Asks
     *  Firebase for it the first time; the answer comes on a later call. */
    public String pushToken() {
        String t = PushService.saved(this);
        if (t.isEmpty() && !askedToken) {
            askedToken = true;
            try {
                com.google.firebase.messaging.FirebaseMessaging.getInstance().getToken()
                        .addOnSuccessListener(tok -> PushService.save(this, tok))
                        .addOnFailureListener(e -> {
                            askedToken = false;
                            android.util.Log.w("babutela", "Firebase: " + e);
                        });
            } catch (Exception e) {
                // No Firebase settings in this APK: no push, nothing else changes.
                android.util.Log.i("babutela", "sem Firebase: " + e);
            }
        }
        return t;
    }

    // ------------------------------------------------------------ updates

    /** This install's versionCode (the app's update.rs). */
    public long appVersionCode() {
        try {
            android.content.pm.PackageInfo info =
                    getPackageManager().getPackageInfo(getPackageName(), 0);
            return Build.VERSION.SDK_INT >= 28 ? info.getLongVersionCode() : info.versionCode;
        } catch (Exception e) {
            return 0;
        }
    }

    /**
     * Installs a newer APK of this app, downloaded and checked by Rust,
     * through Android's installer. From Android 12 on, once Babu Tela has
     * installed itself one time, the next updates go in without asking;
     * before that Android asks (UpdateReceiver shows its question). The
     * copy into the installer runs apart, so the screen does not stop.
     */
    public boolean installApk(String path) {
        File apk = new File(path);
        if (!apk.isFile()) {
            return false;
        }
        new Thread(() -> {
            try {
                android.content.pm.PackageInstaller installer =
                        getPackageManager().getPackageInstaller();
                android.content.pm.PackageInstaller.SessionParams params =
                        new android.content.pm.PackageInstaller.SessionParams(
                                android.content.pm.PackageInstaller.SessionParams.MODE_FULL_INSTALL);
                params.setAppPackageName(getPackageName());
                params.setSize(apk.length());
                if (Build.VERSION.SDK_INT >= 31) {
                    params.setRequireUserAction(android.content.pm.PackageInstaller
                            .SessionParams.USER_ACTION_NOT_REQUIRED);
                }
                int id = installer.createSession(params);
                android.content.pm.PackageInstaller.Session session = installer.openSession(id);
                try (InputStream in = new java.io.FileInputStream(apk);
                     OutputStream out = session.openWrite("babutela.apk", 0, apk.length())) {
                    byte[] buf = new byte[1 << 16];
                    int n;
                    while ((n = in.read(buf)) > 0) {
                        out.write(buf, 0, n);
                    }
                    session.fsync(out);
                }
                Intent status = new Intent(this, UpdateReceiver.class)
                        .setAction(UpdateReceiver.STATUS);
                PendingIntent answer = PendingIntent.getBroadcast(this, id, status,
                        PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_MUTABLE);
                session.commit(answer.getIntentSender());
                session.close();
            } catch (Exception e) {
                android.util.Log.w("babutela", "installApk: " + e);
            }
        }, "atualizar").start();
        return true;
    }

    /** Android's document picker; the answer goes to filesPicked. */
    public void pickFiles(String mimes, boolean many) {
        runOnUiThread(() -> {
            Intent pick = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, many);
            String[] types = mimes.split(",");
            if (!(types.length == 1 && types[0].equals("*/*"))) {
                pick.putExtra(Intent.EXTRA_MIME_TYPES, types);
            }
            try {
                startActivityForResult(pick, PICK);
            } catch (Exception e) {
                filesPicked(new String[0]);
            }
        });
    }

    /** The camera: one photo, answered through filesPicked like a pick. Asks
     *  for the camera first when it was not granted yet. */
    public void takePhoto() {
        runOnUiThread(() -> {
            if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(new String[] {Manifest.permission.CAMERA}, CAMERA_ASK);
                return;
            }
            openCamera();
        });
    }

    private void openCamera() {
        try {
            File dir = new File(getCacheDir(), "fotos");
            dir.mkdirs();
            photo = new File(dir, "foto-" + System.currentTimeMillis() + ".jpg");
            Uri uri = FileProvider.getUriForFile(this, "com.babutela.app.files", photo);
            Intent shoot = new Intent(android.provider.MediaStore.ACTION_IMAGE_CAPTURE)
                    .putExtra(android.provider.MediaStore.EXTRA_OUTPUT, uri)
                    .addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            startActivityForResult(shoot, PHOTO);
        } catch (Exception e) {
            android.util.Log.w("babutela", "takePhoto: " + e);
            filesPicked(new String[0]);
        }
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request != CAMERA_ASK) {
            return;
        }
        if (results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED) {
            openCamera();
        } else {
            filesPicked(new String[0]);
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == PHOTO) {
            File taken = photo;
            photo = null;
            boolean ok = result == RESULT_OK && taken != null && taken.length() > 0;
            filesPicked(ok ? new String[] {taken.getAbsolutePath()} : new String[0]);
            return;
        }
        if (request != PICK) {
            return;
        }
        ArrayList<Uri> uris = new ArrayList<>();
        if (result == RESULT_OK && data != null) {
            if (data.getClipData() != null) {
                for (int i = 0; i < data.getClipData().getItemCount(); i++) {
                    uris.add(data.getClipData().getItemAt(i).getUri());
                }
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        // Copied into the cache, where Rust reads them as plain files.
        new Thread(() -> {
            ArrayList<String> paths = new ArrayList<>();
            File dir = new File(getCacheDir(), "escolhidos/" + System.nanoTime());
            dir.mkdirs();
            for (Uri uri : uris) {
                File out = new File(dir, nameOf(uri));
                try (InputStream in = getContentResolver().openInputStream(uri);
                     OutputStream o = new FileOutputStream(out)) {
                    byte[] buf = new byte[1 << 16];
                    int n;
                    while ((n = in.read(buf)) > 0) {
                        o.write(buf, 0, n);
                    }
                    paths.add(out.getAbsolutePath());
                } catch (Exception e) {
                    android.util.Log.w("babutela", "pickFiles: " + e);
                }
            }
            filesPicked(paths.toArray(new String[0]));
        }, "escolher-arquivos").start();
    }

    private String nameOf(Uri uri) {
        try (Cursor c = getContentResolver().query(uri, null, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                int i = c.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (i >= 0 && c.getString(i) != null) {
                    return c.getString(i).replace('/', '_');
                }
            }
        } catch (Exception ignored) {
        }
        return "arquivo";
    }
}
