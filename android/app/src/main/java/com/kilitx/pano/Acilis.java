package com.kilitx.pano;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.provider.Settings;

/**
 * Cihaz açılınca (ve uygulama güncellenince) ajanı başlatır ve panoyu öne getirir. Android 10+ arka plandan
 * ekran açmaya yalnızca "diğer uygulamaların üzerinde göster" izniyle izin verir; en sağlamı KilitX Pano'yu
 * ana ekran (Home) uygulaması seçmektir.
 */
public class Acilis extends BroadcastReceiver {
    @Override
    public void onReceive(Context c, Intent intent) {
        PanoServisi.baslat(c);
        try {
            if (Build.VERSION.SDK_INT < 29 || Settings.canDrawOverlays(c)) {
                c.startActivity(new Intent(c, AnaEkran.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            }
        } catch (Exception ignored) {
        }
    }
}
