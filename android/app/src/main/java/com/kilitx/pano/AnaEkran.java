package com.kilitx.pano;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.text.InputType;
import android.util.TypedValue;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.json.JSONObject;

import java.io.File;

/**
 * Eşleşmemişse eşleştirme ekranı, eşleşmişse tam ekran oynatıcı (127.0.0.1:7892, Rust ajanı verir).
 * Kiosk: geri tuşu oynatıcıyı kapatmaz; 3 saniye içinde 5 kez geri (ya da Menü tuşu) ayarları açar.
 */
public class AnaEkran extends Activity {
    private static final String OYNATICI = "http://127.0.0.1:7892/";
    private final Handler h = new Handler(Looper.getMainLooper());
    private WebView web;
    private boolean eslesmis;
    private int geriSayisi;
    private long ilkGeri;

    private final Runnable denetle = new Runnable() {
        @Override
        public void run() {
            if (!eslesmis && durum().optBoolean("eslesmis")) goster();
            else if (!eslesmis) h.postDelayed(this, 2000);
        }
    };

    @Override
    protected void onCreate(Bundle b) {
        super.onCreate(b);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
                | WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
                | WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON);
        PanoServisi.baslat(this);
        Ajan.baslat(Ajan.dizin(this));
        goster();
    }

    @Override
    protected void onResume() {
        super.onResume();
        tamEkran();
        if (web != null) web.onResume();
    }

    @Override
    protected void onPause() {
        // Oynatıcı arka planda da sürmez; ses çakışmasın.
        if (web != null) web.onPause();
        super.onPause();
    }

    @Override
    public void onWindowFocusChanged(boolean odak) {
        super.onWindowFocusChanged(odak);
        if (odak) tamEkran();
    }

    @SuppressWarnings("deprecation")
    private void tamEkran() {
        getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_LAYOUT_STABLE);
    }

    private JSONObject durum() {
        try {
            return new JSONObject(Ajan.durum(Ajan.dizin(this)));
        } catch (Exception e) {
            return new JSONObject();
        }
    }

    private void goster() {
        h.removeCallbacks(denetle);
        JSONObject d = durum();
        eslesmis = d.optBoolean("eslesmis");
        if (eslesmis) oynatici();
        else kurulum(d);
    }

    // ---------------------------------------------------------------- Oynatıcı

    private void oynatici() {
        if (web != null) {
            web.loadUrl(OYNATICI);
            return;
        }
        web = new WebView(this);
        web.setBackgroundColor(Color.BLACK);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setLoadWithOverviewMode(true);
        s.setUseWideViewPort(true);
        s.setCacheMode(WebSettings.LOAD_NO_CACHE);
        web.setOnLongClickListener(v -> true);
        web.setLongClickable(false);
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public Bitmap getDefaultVideoPoster() {
                // Video başlarken gri "oynat" simgesi görünmesin.
                return Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888);
            }
        });
        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                return false;
            }

            @Override
            public void onReceivedError(WebView v, WebResourceRequest r, WebResourceError e) {
                // Ajan henüz açılmadıysa biraz sonra yeniden dene.
                if (r.isForMainFrame()) h.postDelayed(() -> v.loadUrl(OYNATICI), 2000);
            }

            @Override
            public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) {
                ((ViewGroup) v.getParent()).removeView(v);
                v.destroy();
                web = null;
                oynatici();
                return true;
            }
        });
        setContentView(web);
        web.loadUrl(OYNATICI);
    }

    // ---------------------------------------------------------------- Eşleştirme

    private String varsayilanAd() {
        String ad = null;
        if (Build.VERSION.SDK_INT >= 25) ad = Settings.Global.getString(getContentResolver(), Settings.Global.DEVICE_NAME);
        return ad == null || ad.trim().isEmpty() ? Build.MODEL : ad.trim();
    }

    private int dp(int v) {
        return (int) TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, getResources().getDisplayMetrics());
    }

    private TextView yazi(String m, int boyut) {
        TextView t = new TextView(this);
        t.setText(m);
        t.setTextSize(boyut);
        t.setTextColor(Color.WHITE);
        t.setPadding(0, dp(6), 0, dp(6));
        return t;
    }

    private void kurulum(JSONObject d) {
        if (web != null) {
            web.destroy();
            web = null;
        }
        String ad = varsayilanAd();
        Ajan.eslestirmeSayfasi(Ajan.dizin(this), ad);
        String ip = d.optString("ip", "");

        LinearLayout l = new LinearLayout(this);
        l.setOrientation(LinearLayout.VERTICAL);
        l.setPadding(dp(40), dp(28), dp(40), dp(28));
        l.setBackgroundColor(Color.rgb(16, 24, 40));
        l.addView(yazi("KilitX Pano", 30));
        l.addView(yazi("Bu ekran henüz bir pano kanalına bağlı değil.", 18));
        l.addView(yazi("En kolayı: aynı ağdaki bir bilgisayarda tarayıcıyla şu adresi açın ve pano panelindeki "
                + "Ayarlar → Cihaz kodu bölümündeki kodu yapıştırın:", 16));
        TextView adres = yazi("http://" + ip + ":7894", 26);
        adres.setTextColor(Color.rgb(120, 190, 255));
        l.addView(adres);
        l.addView(yazi("ya da kodu buraya yapıştırın:", 16));

        EditText kod = new EditText(this);
        kod.setHint("PANO1:…");
        kod.setTextColor(Color.WHITE);
        kod.setHintTextColor(Color.GRAY);
        kod.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        kod.setMaxLines(3);
        l.addView(kod);

        EditText adKutusu = new EditText(this);
        adKutusu.setText(ad);
        adKutusu.setTextColor(Color.WHITE);
        adKutusu.setInputType(InputType.TYPE_CLASS_TEXT);
        l.addView(yazi("Ekran adı:", 16));
        l.addView(adKutusu);

        TextView sonuc = yazi("", 16);
        LinearLayout dugmeler = new LinearLayout(this);
        dugmeler.setOrientation(LinearLayout.HORIZONTAL);
        Button yapistir = new Button(this);
        yapistir.setText("Kopyalananı yapıştır");
        yapistir.setOnClickListener(v -> {
            ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
            ClipData c = cm.getPrimaryClip();
            if (c != null && c.getItemCount() > 0 && c.getItemAt(0).getText() != null) kod.setText(c.getItemAt(0).getText());
        });
        Button eslestir = new Button(this);
        eslestir.setText("Eşleştir");
        eslestir.setOnClickListener(v -> {
            String k = kod.getText().toString().trim();
            int i = k.indexOf("PANO1:");
            if (i > 0) k = k.substring(i).split("['\"\\s]")[0];
            String r = Ajan.eslestir(Ajan.dizin(this), k, adKutusu.getText().toString());
            if (r == null || r.isEmpty()) goster();
            else sonuc.setText(r.replaceFirst("^HATA:", "⚠ "));
        });
        dugmeler.addView(eslestir);
        dugmeler.addView(yapistir);
        l.addView(dugmeler);
        l.addView(sonuc);
        l.addView(yazi("Sürüm " + d.optString("surum", "") + " · IP " + ip, 13));

        ScrollView sv = new ScrollView(this);
        sv.setBackgroundColor(Color.rgb(16, 24, 40));
        sv.addView(l);
        setContentView(sv);
        eslestir.requestFocus();
        h.postDelayed(denetle, 2000);
    }

    // ---------------------------------------------------------------- Kiosk ve ayarlar

    @Override
    @SuppressWarnings({"deprecation", "MissingSuperCall"})
    public void onBackPressed() {
        long simdi = System.currentTimeMillis();
        if (simdi - ilkGeri > 3000) {
            ilkGeri = simdi;
            geriSayisi = 0;
        }
        if (++geriSayisi >= 5) {
            geriSayisi = 0;
            ayarlar();
        }
    }

    @Override
    public boolean onKeyDown(int kod, KeyEvent e) {
        if (kod == KeyEvent.KEYCODE_MENU) {
            ayarlar();
            return true;
        }
        return super.onKeyDown(kod, e);
    }

    private void ayarlar() {
        JSONObject d = durum();
        String[] secenekler = {"Oynatıcıyı yenile", "Eşleştirmeyi kaldır", "Açılışta otomatik başlatma izni", "Uygulamadan çık"};
        new AlertDialog.Builder(this)
                .setTitle("KilitX Pano " + d.optString("surum", "") + (eslesmis ? " · " + d.optString("ad", "") : ""))
                .setItems(secenekler, (dlg, i) -> {
                    switch (i) {
                        case 0:
                            goster();
                            break;
                        case 1:
                            new AlertDialog.Builder(this)
                                    .setMessage("Bu ekranın eşleştirmesi kaldırılsın mı? Yeniden kodla eşleştirmeniz gerekir.")
                                    .setPositiveButton("Kaldır", (x, y) -> {
                                        File f = Ajan.ayarDosyasi(this);
                                        //noinspection ResultOfMethodCallIgnored
                                        f.delete();
                                        goster();
                                    })
                                    .setNegativeButton("Vazgeç", null)
                                    .show();
                            break;
                        case 2:
                            izinAc();
                            break;
                        default:
                            stopService(new Intent(this, PanoServisi.class));
                            finishAffinity();
                            System.exit(0);
                    }
                })
                .show();
    }

    private void izinAc() {
        if (Build.VERSION.SDK_INT < 23) return;
        try {
            startActivity(new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:" + getPackageName())));
        } catch (Exception e) {
            new AlertDialog.Builder(this)
                    .setMessage("Bu cihazda izin ekranı yok. Açılışta başlaması için KilitX Pano'yu ana ekran (Home) "
                            + "uygulaması olarak seçin: Ayarlar → Uygulamalar → Varsayılan uygulamalar → Ana ekran.")
                    .setPositiveButton("Tamam", null)
                    .show();
        }
    }

    @Override
    protected void onDestroy() {
        h.removeCallbacksAndMessages(null);
        if (web != null) web.destroy();
        super.onDestroy();
    }

}
