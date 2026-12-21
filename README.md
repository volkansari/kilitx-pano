# KilitX Pano — uzaktan yönetilen dijital tabela

Okul koridorundaki TV'lerde, kantin ekranında ya da laboratuvar bilgisayarlarında **resim, video ve HTML
uygulamalarından oluşan yayın akışını** gösterir. İçerik tek bir web panelinden hazırlanır, yerel ağdan ya da
okulun kendi Firebase veritabanından ekranlara gider. Duyuru, mesaj ve acil durum uyarıları anında gönderilir.

**KilitX'in eklentisidir ama ondan bağımsızdır.** KilitX'in kurulum paketlerine hiçbir şey eklemez; panoyu
kullanmak istemeyen okul hiçbir şey indirmez. KilitX olmadan da çalışır.

## Nasıl çalışır

```
                      ┌──────────────────────────────┐
  tarayıcı ──────────►│  kilitx-pano sunucu  :7890   │  web yönetim paneli, dosya kütüphanesi,
  (öğretmen/idare)    │  (okuldaki bir bilgisayar)   │  oynatma listeleri, imzalı yayın
                      └──────┬────────────────┬──────┘
           yerel ağ (HTTP)   │                │  HTTPS (isteğe bağlı)
                             │        ┌───────▼────────┐
                             │        │ okulun Firebase │  şifreli posta kutusu
                             │        └───────┬────────┘
               ┌─────────────▼────────────────▼──────────────┐
               │ kilitx-pano cihaz     (her ekranda, servis)  │  indir, özetini doğrula, sakla
               │   127.0.0.1:7892  oynatıcı (HTML/JS)         │
               │   127.0.0.1:7893  HTML paketleri (ayrı köken)│
               └─────────────▲───────────────────────────────┘
                             │
               Chromium / Edge tam ekran (kiosk)
```

- **Oynatıcı bir web sayfasıdır.** Ekranda tam ekran bir tarayıcı, cihazın kendi içindeki oynatıcıyı açar.
  Bu yüzden HTML/JS ile yazılmış her şey (menü, saat, hava durumu, sınav geri sayımı, slayt) gösterilebilir.
- **Çevrimdışı çalışır.** İçerik ekranın diskine iner; ağ ya da sunucu giderse ekran son yayını göstermeye devam eder.
- **Yayın ve anlık komut ayrıdır.** Listeler taslakta düzenlenir, **Yayınla** ile ekranlara gider. Mesaj,
  karartma, liste değiştirme gibi komutlar yayını değiştirmeden hemen uygulanır.

## Ekran türleri

| Ekran | Ne kurulur | Not |
|---|---|---|
| **Yalnızca pano olan bilgisayar** (TV arkasında mini PC, Raspberry Pi 4/5, eski bilgisayar) | Masaüstü olmayan Debian 12 / Pardus 23 / Raspberry Pi OS Lite + `kiosk-kur.sh` | Önerilen. Açılışta doğrudan pano gelir; masaüstü, oturum ve ekran koruyucu yoktur. |
| **Windows bilgisayar** | `kur.ps1 -Kod …` | Oturum açılınca Edge tam ekran açılır. |
| **Linux masaüstü** (Pardus, laboratuvar bilgisayarı) | `kilitx-pano` paketi + `eslestir` | Oturum açılınca Chromium tam ekran açılır. |
| **Android TV kutusu, akıllı TV, tablet** (Android 5+) | `kilitx-pano-android.apk` | Uygulama tam ekran oynatıcıdır; ana ekran (Home) uygulaması seçilirse cihaz doğrudan panoyla açılır. |

### Neden kendi işletim sistemi imajı değil?

FullPageOS gibi hazır imajlar Raspberry Pi'ye bağlıdır ve güncellemeleri imajı yeniden yazmayı gerektirir.
Pano bunun yerine resmi, minimal dağıtım kurulumunu kiosk'a çevirir:

- **cage**: yalnızca tek bir uygulamayı tam ekran çalıştıran küçük bir Wayland sunucusu. Masaüstü, pencere
  yöneticisi ya da oturum ekranı yoktur. Ekran, çıkılabilecek bir pencere değildir.
- **Chromium**: kiosk modunda, sesli videoların kendiliğinden başlamasına izin verilerek.
- Güvenlik güncellemeleri dağıtımdan (`apt`) gelmeye devam eder. Aynı betik x86 mini PC'de de Raspberry Pi'de de çalışır.

Raspberry Pi 4 (2 GB) 1080p video ve HTML için yeterlidir. 4K video için Pi 5 ya da x86 mini PC önerilir.

## Kurulum

### KilitX panelinden (önerilen)

KilitX 1.28 ve sonrasında yönetim panelinde **🧩 Eklentiler** penceresi vardır:

1. **💻 Bu bilgisayara sunucu olarak kur**: Pano sunucusunu yönetim bilgisayarına kurar (yönetici onayı istenir)
   ve web panelini açar. Panelde şifreyi belirleyin, **Ayarlar** bölümündeki kanal kodunu kopyalayın.
2. Kanal kodunu pencereye yapıştırın, grubu ve **📺 Tam ekran** seçeneğini belirleyin.
3. Ekran olacak öğrenci bilgisayarlarını seçip **⬇ Kur / güncelle**. Dosya bir kez GitHub'dan indirilir, bu deponun
   anahtarıyla doğrulanır ve yerel ağdan dağıtılır; KilitX servisi kurar ve eşleştirir.

Aynı pencereden ayarlar değiştirilir (**⚙ Ayarları uygula**, `kilitx-pano ayarla`) ve eklenti kaldırılır. Tam ekran
gösteren bilgisayarlar KilitX ana ekranında ayrı bir **📺 Pano ekranları** bölümünde görünür; "Hepsini Kilitle"
onlara dokunmaz. Eklentiyi kullanmayan okulun bilgisayarlarına hiçbir şey kurulmaz.

Sürümler bu deponun kendi Ed25519 anahtarıyla imzalanır (`SHA256SUMS.txt.sig`, GitHub gizli değeri
`PANO_IMZA_ANAHTARI`). KilitX bu anahtarın açık yarısını yalnızca bu eklenti için tanır; KilitX'in kendi imza
anahtarı burada kullanılmaz.

### Elle kurulum

#### 1. Sunucu (bir kez)

Okulda sürekli açık duran bir bilgisayarda (KilitX yönetim bilgisayarı olabilir):

- **Windows:** sürümdeki `kilitx-pano-windows-x64.zip` dosyasını açın, yönetici PowerShell'de:
  ```powershell
  powershell -ExecutionPolicy Bypass -File kur.ps1 -Sunucu
  ```
- **Linux:**
  ```sh
  sudo apt install ./kilitx-pano_amd64.deb
  sudo systemctl enable --now kilitx-pano-sunucu
  ```

Paneli **o bilgisayarda** `http://127.0.0.1:7890` adresinden açın ve şifre belirleyin. İlk şifre güvenlik için
yalnızca sunucunun kendisinden belirlenebilir; sonra ağdaki her bilgisayardan `http://<sunucu-ip>:7890`
adresiyle girilir.

#### 2. Ekranlar

Panelde **Ayarlar → Cihaz kodu** bölümündeki kodu kopyalayın (`PANO1:…`).

- **Yalnızca pano olan Linux bilgisayar** (masaüstüsüz Debian 12 / Pardus 23 / Raspberry Pi OS Lite):
  ```sh
  curl -fsSLO https://github.com/volkansari/kilitx-pano/releases/latest/download/kiosk-kur.sh
  sudo bash kiosk-kur.sh 'PANO1:…' Koridor-1 koridor
  sudo reboot
  ```
- **Windows:** `kur.ps1 -Kod "PANO1:…" -Ad Koridor-1 -Grup koridor`
- **Linux masaüstü:** `sudo apt install ./kilitx-pano_amd64.deb && sudo kilitx-pano eslestir 'PANO1:…' --ad Lab-1`
- **Android:** aşağıdaki [Android](#android) bölümü.

Ekran birkaç saniye içinde panelde **Ekranlar** sekmesinde görünür. Eşleştirilmemiş bir kiosk ekranı, ne
yapılacağını ve kendi IP adresini ekranda gösterir.

Bir laboratuvar bilgisayarı yalnızca anlık mesaj alsın ama tam ekran açılmasın istenirse:
`kilitx-pano eslestir 'PANO1:…' --tarayici hayir`.

### Android

Sürümdeki `kilitx-pano-android.apk` dosyasını cihaza kurun (USB bellek, dosya yöneticisi ya da tarayıcıyla
indirip; "bilinmeyen kaynaklardan yükleme" izni istenir). ARM (32/64 bit) TV kutularında ve x86_64 cihazlarda çalışır.

1. Uygulamayı açın. Eşleşmemiş ekran, aynı ağdaki bir bilgisayardan açılacak adresi gösterir
   (`http://<ekran-ip>:7894`). O sayfaya panelin cihaz kodunu yapıştırıp **Eşleştir**'e basın; kumandayla uzun
   kod yazmak gerekmez. Kod doğrudan uygulamaya da yapıştırılabilir. Sayfa eşleşince kapanır.
2. Açılışta panonun kendiliğinden gelmesi için cihazın ayarlarında **KilitX Pano**'yu ana ekran (Home) uygulaması
   seçin. Seçilmezse açılışta yalnızca eşitleme servisi başlar (Android 10+ arka plandan ekran açmaya izin vermez;
   uygulamanın ayarlarındaki "Açılışta otomatik başlatma izni" bunu açar).
3. Kiosk: geri tuşu oynatıcıyı kapatmaz. 3 saniye içinde 5 kez **Geri** (ya da kumandada **Menü**) ayarları açar:
   yenile, eşleştirmeyi kaldır, çık.

Ekran ajanı Linux/Windows'takiyle aynı Rust kodudur (`libpano.so`); oynatıcı yine cihazın kendi içinde
(`127.0.0.1:7892`) çalışır ve tam ekran WebView'da gösterilir. Sürümler bu deponun Android imza anahtarıyla
imzalanır (GitHub gizli değerleri `ANDROID_IMZA`, `ANDROID_IMZA_SIFRESI`); anahtar değişirse yeni sürüm eskisinin
üzerine kurulamaz.

## İçerik

| Tür | Dosya | Gösterim |
|---|---|---|
| Resim | PNG, JPG, GIF, WEBP, SVG | Ekrana sığdırılır, süre kadar |
| Video | MP4 (H.264), WEBM | Süre 0 ise sonuna kadar; sesi öğe başına açılır |
| HTML uygulaması | Kökünde (ya da tek klasörün içinde) `index.html` olan **ZIP** | Süre kadar; internetsiz çalışır |
| Web adresi | `https://…` | Süre kadar; internet gerekir, siteler gömülmeye izin vermeli |

**Zamanlama:** her öğe bir tarih aralığında, belirli günlerde ve saatlerde gösterilebilir (ör. yemek menüsü
yalnızca hafta içi 11:00–13:30). Saatler ekranın kendi saatine göre değerlendirilir.

**Gruplar:** ekranlar gruplara (koridor, kantin, 10-A…) atanır; her grup kendi listesini oynatır. Gruba
atanmamış ekranlar varsayılan listeyi oynatır. **Ekranın kapalı olduğu saatler** (ör. 19:00–07:30) ekranı
siyah tutar.

**Anlık komutlar** (tüm ekranlara, bir gruba ya da tek ekrana):

- Alt bant ya da tam ekran mesaj (süreli ya da kaldırılana kadar)
- Bir web adresini tam ekran gösterme
- Başka bir listeye geçme (ör. tören, sınav günü)
- Karartma, oynatıcıyı yenileme, normale dönme

### HTML paketi yazmak

Paket, `127.0.0.1:7893` adresinden ayrı bir kökende, `sandbox` içinde çalışır; oynatıcıya ve diğer
paketlere erişemez. Göreli yollar kullanın (`css/stil.css`, `img/logo.png`). Ekran çözünürlüğüne uyması
için `vw`/`vh` birimleri önerilir. İnternetten veri çeken paketler (hava durumu vb.) internet olunca çalışır.

## Firebase (isteğe bağlı)

Okul ağı dışındaki ekranlar ya da anında komut için herhangi bir Firebase projesinin Realtime Database'i
kullanılabilir. Bağlantı Pano'nun kendi panelinden kurulur: **Ayarlar → Firebase** bölümüne veritabanı adresini
yazın, **🔌 Bağlantıyı dene**, kaydedin. Güvenlik kuralları aynı bölümden kopyalanır. KilitX'in veritabanını
kullanmak zorunlu değildir (isterseniz o da olur). Ayrıntılar: [bulut/README.md](bulut/README.md).

Adres sonradan değiştirilirse yeni adres imzalı yayınla ekranlara gider; ekranlar yeni veritabanına
kendiliğinden geçer, yeniden eşleştirme gerekmez.

Her iki yol da açıksa ekran hangisinden önce alırsa onu uygular. Dosyalar önce yerel ağdan, olmazsa
Firebase'den iner.

## Güvenlik

- **İmzalı yayın:** sunucu, yayını ve komutları Ed25519 ile imzalar. Ekranlar yalnızca açık anahtarı bilir:
  ele geçirilen bir ekrandan ya da Firebase'e yazabilen birinden diğer ekranlara içerik gönderilemez.
- **Şifreli kanal:** yayın, komut, dosya parçaları ve ekran durumları Firebase'e ChaCha20-Poly1305 ile şifreli
  gider (KilitX mobil bulutuyla aynı biçim). Yerel ağda dosyalar şifresiz iner ama SHA-256 özetleri imzalı
  yayındadır; değiştirilmiş dosya reddedilir.
- **Cihaz kodu** kanal anahtarını içerir; yalnızca ekranları kuranlarla paylaşın. Linux'ta
  `/var/lib/kilitx-pano`, Windows'ta `%ProgramData%\KilitX-Pano` yalnızca yöneticiler ve servis tarafından okunur.
- **Panel**: PBKDF2 ile saklanan şifre, `HttpOnly; SameSite=Strict` oturum çerezi; değiştiren isteklerde özel
  başlık zorunludur (başka sitelerden istek gönderilemez). Panel trafiği yerel ağda şifresizdir (KilitX gibi):
  internete açmayın.
- **Oynatıcı** yalnızca `127.0.0.1`'i dinler; ağdan erişilemez. Zip paketleri dizin dışına çıkamaz.

## Portlar

| Port | Nerede | Ne |
|---|---|---|
| TCP 7890 | sunucu | web paneli, ekranlara yayın ve dosya |
| TCP 7892, 7893 | ekran, yalnızca 127.0.0.1 | oynatıcı ve HTML paketleri |
| TCP 7894 | eşleşmemiş Android ekran | eşleştirme sayfası (eşleşince kapanır) |
| HTTPS 443 | sunucu ve ekranlar | Firebase (açıksa) |

KilitX 7877–7882'yi kullanır; aynı bilgisayarda çakışmaz.

## Komut satırı

```
kilitx-pano sunucu [--adres 0.0.0.0:7890]
kilitx-pano kod                       # cihaz kodunu yazdır (sunucuda)
kilitx-pano eslestir <kod> [--ad …] [--grup …] [--tarayici evet|hayir]
kilitx-pano ayarla [--ad …] [--grup …] [--tarayici evet|hayir]   # kod gerekmez
kilitx-pano durum                     # sürüm ve eşleşme (JSON; KilitX okur)
kilitx-pano kur [--sunucu] | kaldir   # Windows: zamanlanmış görevleri kurar / kaldırır
kilitx-pano imzala SHA256SUMS.txt     # sürüm listesini imzalar (PANO_IMZA_ANAHTARI)
kilitx-pano cihaz                     # ekran ajanı
kilitx-pano tarayici [--zorla]        # tam ekran tarayıcı
kilitx-pano kurallar [database.rules.json]
```

Veri klasörü `KILITX_PANO_DATA` ortam değişkeniyle değiştirilebilir.

## Geliştirme

```sh
cargo test
KILITX_PANO_DATA=./veri cargo run -- sunucu
KILITX_PANO_DATA=./veri cargo run -- eslestir "$(KILITX_PANO_DATA=./veri cargo run -q -- kod)"
KILITX_PANO_DATA=./veri cargo run -- cihaz      # oynatıcı: http://127.0.0.1:7892
```

Android (NDK, `cargo install cargo-ndk`, JDK 17 ve Gradle 8.9+ gerekir):

```sh
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -P 21 -o android/app/src/main/jniLibs build --release --lib
gradle -p android assembleRelease    # imza: ANDROID_IMZA_DOSYASI, ANDROID_IMZA_SIFRESI (yoksa deneme anahtarı)
```

```
src/main.rs       komut satırı, veri klasörü
src/lib.rs        kütüphane (komut satırı ve Android ortak)
src/android.rs    Android uygulamasının JNI işlevleri
src/sunucu.rs     panel API'si, yayınlama, Firebase'e yükleme
src/panel.html    web yönetim paneli
src/cihaz.rs      ekran ajanı: eşitleme, indirme, yerel oynatıcı sunucusu, kiosk tarayıcı
src/oynatici.html oynatıcı (geçişler, zamanlama, mesaj bandı)
src/kripto.rs     imza (Ed25519), zarf (ChaCha20-Poly1305), şifre (PBKDF2)
src/firebase.rs   Realtime Database REST ve canlı akış
src/model.rs      yayın, liste, komut, cihaz kodu
paketleme/        systemd servisleri, kiosk-kur.sh, deb betikleri, Windows kur.ps1
bulut/            Firebase kuralları
android/          Android ekran uygulaması (WebView kiosk, ön plan servisi, açılışta başlatma)
```

## Lisans

MIT
