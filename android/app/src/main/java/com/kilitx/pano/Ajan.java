package com.kilitx.pano;

import android.content.Context;

import java.io.File;

/** Rust ekran ajanı (libpano.so; kaynak: src/android.rs). Dönen metin boşsa başarılı, "HATA:" ile başlıyorsa hata. */
final class Ajan {
    static {
        System.loadLibrary("pano");
    }

    private Ajan() {}

    static native String baslat(String dizin);

    static native String eslestir(String dizin, String kod, String ad);

    static native String eslestirmeSayfasi(String dizin, String ad);

    /** {"eslesmis":…, "ad":…, "kanal":…, "ip":…, "surum":…} */
    static native String durum(String dizin);

    static String dizin(Context c) {
        File d = new File(c.getFilesDir(), "cihaz");
        //noinspection ResultOfMethodCallIgnored
        d.mkdirs();
        return d.getAbsolutePath();
    }

    static File ayarDosyasi(Context c) {
        return new File(dizin(c), "cihaz.json");
    }
}
