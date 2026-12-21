package com.kilitx.pano;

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
import android.os.PowerManager;
import android.util.Log;

/** Ekran ajanını uygulama ekranda değilken de (ör. açılışta) çalışır tutan ön plan servisi. */
public class PanoServisi extends Service {
    private static final String KANAL = "pano";
    private PowerManager.WakeLock kilit;

    static void baslat(Context c) {
        Intent i = new Intent(c, PanoServisi.class);
        try {
            if (Build.VERSION.SDK_INT >= 26) c.startForegroundService(i);
            else c.startService(i);
        } catch (Exception e) {
            Log.w("KilitXPano", "Servis başlatılamadı", e);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        Notification n = bildirim();
        if (Build.VERSION.SDK_INT >= 34) startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        else startForeground(1, n);
        if (kilit == null) {
            PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
            kilit = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "KilitXPano:esitleme");
            kilit.setReferenceCounted(false);
            kilit.acquire();
        }
        String h = Ajan.baslat(Ajan.dizin(this));
        if (h != null && !h.isEmpty()) Log.e("KilitXPano", h);
        return START_STICKY;
    }

    private Notification bildirim() {
        Notification.Builder b;
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            nm.createNotificationChannel(new NotificationChannel(KANAL, "KilitX Pano", NotificationManager.IMPORTANCE_MIN));
            b = new Notification.Builder(this, KANAL);
        } else {
            b = new Notification.Builder(this);
        }
        int bayrak = Build.VERSION.SDK_INT >= 23 ? PendingIntent.FLAG_IMMUTABLE : 0;
        PendingIntent ac = PendingIntent.getActivity(this, 0, new Intent(this, AnaEkran.class), bayrak);
        return b.setSmallIcon(R.drawable.ic_bildirim)
                .setContentTitle("KilitX Pano")
                .setContentText("Ekran içeriği eşitleniyor")
                .setOngoing(true)
                .setContentIntent(ac)
                .build();
    }

    @Override
    public void onDestroy() {
        if (kilit != null && kilit.isHeld()) kilit.release();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
