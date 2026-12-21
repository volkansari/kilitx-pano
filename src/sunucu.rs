//! Pano sunucusu: web yönetim paneli, yerel ağdaki cihazlara içerik ve Firebase'e yayın.
//!
//! Panelde yapılan değişiklikler önce taslağa yazılır; **Yayınla** ile imzalanıp cihazlara gider.
//! Anlık komutlar (mesaj, liste değiştir, karart…) yayını değiştirmeden hemen uygulanır.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tiny_http::{Method, Request, Server};

use crate::firebase::Rtdb;
use crate::kripto::{self, Imzaci, Zarf};
use crate::model::*;
use crate::web::{self, Yanit};

const PANEL: &str = include_str!("panel.html");
const OTURUM_CEREZI: &str = "pano_oturum";
/// Panelden yüklenebilecek en büyük dosya.
const EN_BUYUK_DOSYA: u64 = 2 * 1024 * 1024 * 1024;
const VARSAYILAN_BULUT_SINIRI_MB: u64 = 25;

#[derive(Serialize, Deserialize, Default)]
struct Kayit {
    #[serde(default)]
    sifre: String,
    kanal: String,
    anahtar: String,
    imza: String,
    #[serde(default)]
    sunucu_adresi: String,
    #[serde(default)]
    firebase: String,
    #[serde(default)]
    bulut_siniri_mb: u64,
    /// Kütüphanedeki dosyalar (özet → bilgi).
    #[serde(default)]
    dosyalar: BTreeMap<String, DosyaBilgi>,
    /// Panelde düzenlenen, henüz yayınlanmamış hali (`surum` ve `dosyalar` kullanılmaz).
    #[serde(default)]
    taslak: Yayin,
    #[serde(default)]
    yayin: Option<Yayin>,
    #[serde(default)]
    cihazlar: BTreeMap<String, Nabiz>,
    /// Firebase'e parçaları yüklenmiş dosyalar ve hangi veritabanına yüklendikleri.
    #[serde(default)]
    bulutta: BTreeSet<String>,
    #[serde(default)]
    bulut_host: String,
    /// Firebase'e en son gönderilen yayının sürümü.
    #[serde(default)]
    bulut_yayin: i64,
}

pub struct Sunucu {
    dizin: PathBuf,
    kayit: Mutex<Kayit>,
    imzaci: Imzaci,
    anahtar: [u8; 32],
    kanal: String,
    oturumlar: Mutex<HashSet<String>>,
    /// Son 10 dakikanın komutları (yerel ağdaki cihazlar için).
    komutlar: Mutex<Vec<(String, Zarf)>>,
    bulut_durum: Mutex<String>,
    tetik: (Mutex<bool>, Condvar),
}

fn dosya_yolu(dizin: &Path, sha: &str) -> PathBuf {
    dizin.join("dosyalar").join(sha)
}

fn ozet_gecerli(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Sunucu {
    pub fn ac(dizin: PathBuf) -> Result<Arc<Sunucu>, String> {
        std::fs::create_dir_all(dizin.join("dosyalar")).map_err(|e| format!("{}: {e}", dizin.display()))?;
        let yol = dizin.join("sunucu.json");
        let mut kayit: Kayit = match std::fs::read(&yol) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", yol.display()))?,
            Err(_) => Kayit::default(),
        };
        if kayit.kanal.is_empty() {
            let (_, pkcs8) = Imzaci::yeni();
            kayit.kanal = kripto::yeni_kimlik();
            kayit.anahtar = kripto::b64(&kripto::rastgele::<32>());
            kayit.imza = kripto::b64(&pkcs8);
            kayit.bulut_siniri_mb = VARSAYILAN_BULUT_SINIRI_MB;
            kayit.taslak = ilk_taslak();
            println!("Yeni pano kanalı oluşturuldu: {}", kayit.kanal);
        }
        if kayit.sunucu_adresi.is_empty() {
            kayit.sunucu_adresi = format!("http://{}:{SUNUCU_PORTU}", yerel_ip());
        }
        let imzaci = Imzaci::yukle(&kripto::b64_coz(&kayit.imza)?)?;
        let anahtar: [u8; 32] = kripto::b64_coz(&kayit.anahtar)?.try_into().map_err(|_| "kanal anahtarı bozuk")?;
        let s = Sunucu {
            dizin,
            kanal: kayit.kanal.clone(),
            kayit: Mutex::new(kayit),
            imzaci,
            anahtar,
            oturumlar: Mutex::new(HashSet::new()),
            komutlar: Mutex::new(Vec::new()),
            bulut_durum: Mutex::new(String::new()),
            tetik: (Mutex::new(true), Condvar::new()),
        };
        s.kaydet(&s.kayit.lock().unwrap())?;
        Ok(Arc::new(s))
    }

    fn kaydet(&self, k: &Kayit) -> Result<(), String> {
        let yol = self.dizin.join("sunucu.json");
        let gecici = self.dizin.join("sunucu.json.yeni");
        std::fs::write(&gecici, serde_json::to_vec_pretty(k).expect("json")).map_err(|e| e.to_string())?;
        gizli_yap(&gecici);
        std::fs::rename(&gecici, &yol).map_err(|e| e.to_string())
    }

    pub fn kanal_kodu(&self) -> KanalKodu {
        let k = self.kayit.lock().unwrap();
        KanalKodu {
            k: self.kanal.clone(),
            a: k.anahtar.clone(),
            p: kripto::b64(&self.imzaci.acik_anahtar()),
            s: k.sunucu_adresi.clone(),
            f: k.firebase.clone(),
        }
    }

    fn yayin_zarfi(&self, y: &Yayin) -> Zarf {
        kripto::muhurle(&self.imzaci, &self.anahtar, "yayin", &self.kanal, "yayin", y)
    }

    fn bulutu_uyandir(&self) {
        *self.tetik.0.lock().unwrap() = true;
        self.tetik.1.notify_all();
    }

    // ------------------------------------------------------------ Yayın ve komut

    fn yayinla(&self) -> Result<i64, String> {
        let mut k = self.kayit.lock().unwrap();
        let mut y = k.taslak.clone();
        taslagi_denetle(&y, &k.dosyalar)?;
        y.dosyalar = kullanilan_dosyalar(&y).into_iter().filter_map(|sha| Some((sha.clone(), k.dosyalar.get(&sha)?.clone()))).collect();
        // Silinen cihazların grup ataması yayına girmez.
        y.cihazlar.retain(|_, g| !g.is_empty());
        let surum = yayini_damgala(&k, &mut y);
        k.yayin = Some(y);
        self.kaydet(&k)?;
        // Kütüphaneden silinip önceki yayında kaldığı için tutulan dosyalar artık gerekmez.
        if let Ok(rd) = std::fs::read_dir(self.dizin.join("dosyalar")) {
            for e in rd.flatten() {
                let ad = e.file_name().to_string_lossy().into_owned();
                let gerekli = k.dosyalar.contains_key(&ad) || k.yayin.as_ref().is_some_and(|y| y.dosyalar.contains_key(&ad));
                if ozet_gecerli(&ad) && !gerekli {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        drop(k);
        self.bulutu_uyandir();
        Ok(surum)
    }

    fn komut_gonder(self: &Arc<Self>, hedef: Hedef, is: Is) -> Result<String, String> {
        if let Is::Adres { adres, .. } = &is {
            adres_denetle(adres)?;
        }
        if let Is::Mesaj { metin, .. } = &is {
            if metin.chars().count() > 2000 {
                return Err("mesaj çok uzun".into());
            }
        }
        let komut = Komut { id: sirali_kimlik(), zaman: simdi_ms(), hedef, is };
        let zarf = kripto::muhurle(&self.imzaci, &self.anahtar, "komut", &self.kanal, &komut.id, &komut);
        {
            let mut v = self.komutlar.lock().unwrap();
            let sinir = simdi_ms() - KOMUT_SURESI_MS;
            v.retain(|(id, _)| id_zamani(id) > sinir);
            v.push((komut.id.clone(), zarf.clone()));
        }
        let host = self.kayit.lock().unwrap().firebase.clone();
        if !host.is_empty() {
            let (kanal, id) = (self.kanal.clone(), komut.id.clone());
            let s = self.clone();
            std::thread::spawn(move || {
                if let Err(e) = Rtdb::new(&host, &kanal).put(&format!("canli/komutlar/{id}"), &zarf) {
                    *s.bulut_durum.lock().unwrap() = format!("Komut Firebase'e gönderilemedi: {e}");
                }
            });
        }
        Ok(komut.id)
    }

    // ------------------------------------------------------------ Firebase

    pub fn bulut_dongusu(self: Arc<Self>) {
        let mut parcalar_temiz = 0i64;
        loop {
            {
                let (m, c) = &self.tetik;
                let mut t = m.lock().unwrap();
                if !*t {
                    t = c.wait_timeout(t, Duration::from_secs(60)).unwrap().0;
                }
                *t = false;
            }
            let (host, yayin) = {
                let mut k = self.kayit.lock().unwrap();
                if k.bulut_host != k.firebase {
                    // Yalnızca eski veritabanından alan ekranlar da yeni adresi öğrensin: yeni adresli yayın
                    // eski veritabanına bir kez yazılır (en iyi çaba).
                    if let (false, Some(y)) = (k.bulut_host.is_empty(), k.yayin.as_ref()) {
                        let eski = Rtdb::new(&k.bulut_host, &self.kanal);
                        let zarf = self.yayin_zarfi(y);
                        std::thread::spawn(move || {
                            let _ = eski.put("canli/yayin", &zarf);
                        });
                    }
                    k.bulut_host = k.firebase.clone();
                    k.bulutta.clear();
                    k.bulut_yayin = 0;
                    parcalar_temiz = 0;
                    let _ = self.kaydet(&k);
                }
                (k.firebase.clone(), k.yayin.clone())
            };
            if host.is_empty() {
                *self.bulut_durum.lock().unwrap() = String::new();
                continue;
            }
            let db = Rtdb::new(&host, &self.kanal);
            match self.bulutu_esitle(&db, yayin.as_ref(), &mut parcalar_temiz) {
                Ok(m) => *self.bulut_durum.lock().unwrap() = m,
                Err(e) => {
                    *self.bulut_durum.lock().unwrap() = format!("Hata: {e}");
                    std::thread::sleep(Duration::from_secs(20));
                    self.bulutu_uyandir();
                }
            }
        }
    }

    fn bulutu_esitle(&self, db: &Rtdb, yayin: Option<&Yayin>, parcalar_temiz: &mut i64) -> Result<String, String> {
        if let Some(y) = yayin {
            let bekleyen: Vec<(String, DosyaBilgi)> = {
                let k = self.kayit.lock().unwrap();
                y.dosyalar.iter().filter(|(s, b)| b.parca > 0 && !k.bulutta.contains(*s)).map(|(s, b)| (s.clone(), b.clone())).collect()
            };
            for (i, (sha, b)) in bekleyen.iter().enumerate() {
                *self.bulut_durum.lock().unwrap() =
                    format!("Firebase'e yükleniyor: {} ({}/{})", b.ad, i + 1, bekleyen.len());
                self.parcalari_yukle(db, sha)?;
                let mut k = self.kayit.lock().unwrap();
                k.bulutta.insert(sha.clone());
                self.kaydet(&k)?;
            }
            // Yayın, dosyaları yüklendikten sonra gönderilir: cihaz eksik parçayla karşılaşmaz.
            let gonderilen = self.kayit.lock().unwrap().bulut_yayin;
            if gonderilen != y.surum {
                db.put("canli/yayin", &self.yayin_zarfi(y))?;
                let mut k = self.kayit.lock().unwrap();
                k.bulut_yayin = y.surum;
                self.kaydet(&k)?;
            }
            // Artık kullanılmayan parçaları sil.
            if *parcalar_temiz != y.surum {
                let gerekli: BTreeSet<&String> = y.dosyalar.iter().filter(|(_, b)| b.parca > 0).map(|(s, _)| s).collect();
                for sha in db.anahtarlar("parcalar")? {
                    if !gerekli.contains(&sha) {
                        db.sil(&format!("parcalar/{sha}"))?;
                        self.kayit.lock().unwrap().bulutta.remove(&sha);
                    }
                }
                *parcalar_temiz = y.surum;
            }
        }
        // Eski komutlar.
        let sinir = simdi_ms() - KOMUT_SURESI_MS;
        for id in db.anahtarlar("canli/komutlar")? {
            if id_zamani(&id) < sinir {
                db.sil(&format!("canli/komutlar/{id}"))?;
            }
        }
        // Cihaz durumları.
        let durumlar: BTreeMap<String, Zarf> = db.get("cihazlar")?.unwrap_or_default();
        let mut k = self.kayit.lock().unwrap();
        for (id, z) in durumlar {
            let Ok(b) = z.ac(&self.anahtar, &kripto::aad("nabiz", &self.kanal, &id)) else { continue };
            let Ok(mut n) = serde_json::from_slice::<Nabiz>(&b) else { continue };
            if n.id != id {
                continue;
            }
            n.kaynak = "bulut".into();
            let yeni = k.cihazlar.get(&id).is_none_or(|e| e.zaman < n.zaman);
            if yeni {
                k.cihazlar.insert(id, n);
            }
        }
        Ok(format!("Firebase eşit ({})", saat_metni(simdi_ms())))
    }

    fn parcalari_yukle(&self, db: &Rtdb, sha: &str) -> Result<(), String> {
        let mut f = std::fs::File::open(dosya_yolu(&self.dizin, sha)).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; PARCA];
        let mut i = 0u32;
        loop {
            let n = tam_oku(&mut f, &mut buf).map_err(|e| e.to_string())?;
            if n == 0 && i > 0 {
                break;
            }
            let id = format!("{sha}/{i}");
            let z = Zarf::kapat(&self.anahtar, &kripto::aad("parca", &self.kanal, &id), &buf[..n]);
            db.put(&format!("parcalar/{id}"), &z)?;
            i += 1;
            if n < PARCA {
                break;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ HTTP

    pub fn calistir(self: Arc<Self>, adres: &str) -> Result<(), String> {
        let sunucu = Server::http(adres).map_err(|e| format!("{adres} dinlenemedi: {e}"))?;
        {
            let s = self.clone();
            std::thread::spawn(move || s.bulut_dongusu());
        }
        println!("KilitX Pano sunucusu: {}  (yönetim paneli)", self.kayit.lock().unwrap().sunucu_adresi);
        if self.kayit.lock().unwrap().sifre.is_empty() {
            println!("İlk kurulum: paneli bu bilgisayarda http://127.0.0.1:{SUNUCU_PORTU} adresinden açıp şifre belirleyin.");
        }
        for istek in sunucu.incoming_requests() {
            let s = self.clone();
            std::thread::spawn(move || s.isle(istek));
        }
        Ok(())
    }

    fn isle(self: Arc<Self>, mut istek: Request) {
        let yanit = self.yonlendir(&mut istek);
        let _ = istek.respond(yanit);
    }

    fn yonlendir(self: &Arc<Self>, istek: &mut Request) -> Yanit {
        let (yol, params) = web::ayir(istek.url());
        let yontem = istek.method().clone();
        // Cihazlar (kanal belirteciyle).
        if let Some(alt) = yol.strip_prefix("/api/kanal/") {
            if web::ust_bilgi(istek, "X-Pano") != Some(kripto::okuma_belirteci(&self.anahtar).as_str()) {
                return web::hata(403, "kanal belirteci yanlış");
            }
            return self.kanal_istegi(istek, &yontem, alt, &params);
        }
        match (&yontem, yol.as_str()) {
            (Method::Get, "/") => return web::html(PANEL),
            (Method::Post, "/api/giris") => return self.giris(istek),
            _ => {}
        }
        // Panel (oturum çereziyle). Değiştiren isteklerde özel başlık: başka sitelerden gönderilemez.
        let oturum = web::cerez(istek, OTURUM_CEREZI).is_some_and(|c| self.oturumlar.lock().unwrap().contains(c));
        if !oturum {
            return web::hata(401, "giriş gerekli");
        }
        if yontem != Method::Get && web::ust_bilgi(istek, "X-Pano-Panel") != Some("1") {
            return web::hata(403, "panel başlığı eksik");
        }
        let sonuc: Result<Yanit, String> = match (&yontem, yol.as_str()) {
            (Method::Get, "/api/durum") => Ok(web::json(&self.panel_durumu())),
            (Method::Post, "/api/cikis") => {
                if let Some(c) = web::cerez(istek, OTURUM_CEREZI) {
                    self.oturumlar.lock().unwrap().remove(c);
                }
                Ok(web::metin(200, "ok"))
            }
            (Method::Put, "/api/taslak") => self.taslak_kaydet(istek),
            (Method::Put, "/api/dosya") => self.dosya_yukle(istek, &params),
            (Method::Post, "/api/yayinla") => self.yayinla().map(|s| web::json(&s)),
            (Method::Post, "/api/komut") => self.komut_istegi(istek),
            (Method::Put, "/api/ayarlar") => self.ayar_kaydet(istek),
            (Method::Post, "/api/firebase-dene") => self.firebase_dene(istek),
            (Method::Get, "/api/kurallar") => Ok(web::metin(200, crate::kurallar::PANO_KURALLARI)),
            (Method::Get, y) if y.starts_with("/dosya/") => Ok(self.dosya_ver(istek, &y[7..])),
            (Method::Get, y) if y.starts_with("/onizle/") => Ok(self.paket_onizle(&y[8..])),
            (Method::Delete, y) if y.starts_with("/api/dosya/") => self.dosya_sil(&y[11..]),
            (Method::Delete, y) if y.starts_with("/api/cihaz/") => {
                let mut k = self.kayit.lock().unwrap();
                k.cihazlar.remove(&y[11..]);
                k.taslak.cihazlar.remove(&y[11..]);
                self.kaydet(&k).map(|_| web::metin(200, "ok"))
            }
            _ => Ok(web::hata(404, "bulunamadı")),
        };
        sonuc.unwrap_or_else(|e| web::hata(400, e))
    }

    fn giris(&self, istek: &mut Request) -> Yanit {
        #[derive(Deserialize)]
        struct G {
            sifre: String,
        }
        let Ok(g) = web::govde_json::<G>(istek, 4096) else { return web::hata(400, "geçersiz istek") };
        let yerel = istek.remote_addr().is_some_and(|a| a.ip().is_loopback());
        {
            let mut k = self.kayit.lock().unwrap();
            if k.sifre.is_empty() {
                // İlk şifre yalnızca sunucunun kendisinden belirlenir: ağdaki biri paneli ele geçiremesin.
                if !yerel {
                    return web::hata(403, "İlk şifre yalnızca sunucu bilgisayarından (127.0.0.1) belirlenebilir.");
                }
                if g.sifre.chars().count() < 6 {
                    return web::hata(400, "Şifre en az 6 karakter olmalı.");
                }
                k.sifre = kripto::sifre_ozeti(&g.sifre);
                if let Err(e) = self.kaydet(&k) {
                    return web::hata(500, e);
                }
            } else if !kripto::sifre_dogru(&g.sifre, &k.sifre) {
                drop(k);
                std::thread::sleep(Duration::from_millis(800));
                return web::hata(401, "Şifre yanlış.");
            }
        }
        let belirtec = hex::encode(kripto::rastgele::<24>());
        self.oturumlar.lock().unwrap().insert(belirtec.clone());
        web::metin(200, "ok").with_header(web::baslik(
            "Set-Cookie",
            &format!("{OTURUM_CEREZI}={belirtec}; Path=/; HttpOnly; SameSite=Strict"),
        ))
    }

    fn panel_durumu(&self) -> serde_json::Value {
        let kod = self.kanal_kodu().metin();
        let k = self.kayit.lock().unwrap();
        let yayinlanan = k.yayin.as_ref();
        let degisti = yayinlanan.is_none_or(|y| {
            y.listeler != k.taslak.listeler
                || y.gruplar != k.taslak.gruplar
                || y.varsayilan != k.taslak.varsayilan
                || y.kapali_bas != k.taslak.kapali_bas
                || y.kapali_bit != k.taslak.kapali_bit
                || y.cihazlar.iter().ne(k.taslak.cihazlar.iter().filter(|(_, g)| !g.is_empty()))
        });
        serde_json::json!({
            "surum": SURUM,
            "taslak": k.taslak,
            "dosyalar": k.dosyalar,
            "cihazlar": k.cihazlar,
            "yayin": yayinlanan.map(|y| y.surum).unwrap_or(0),
            "degisti": degisti,
            "simdi": simdi_ms(),
            "ayarlar": {
                "sunucu_adresi": k.sunucu_adresi,
                "firebase": k.firebase,
                "bulut_siniri_mb": k.bulut_siniri_mb,
            },
            "bulut": *self.bulut_durum.lock().unwrap(),
            "bulutta": k.bulutta,
            "kod": kod,
            "kanal": self.kanal,
        })
    }

    fn taslak_kaydet(&self, istek: &mut Request) -> Result<Yanit, String> {
        let mut t: Yayin = web::govde_json(istek, 4 * 1024 * 1024)?;
        let mut k = self.kayit.lock().unwrap();
        t.surum = 0;
        t.dosyalar.clear();
        t.firebase = None;
        taslagi_denetle(&t, &k.dosyalar)?;
        k.taslak = t;
        self.kaydet(&k)?;
        Ok(web::metin(200, "ok"))
    }

    fn ayar_kaydet(&self, istek: &mut Request) -> Result<Yanit, String> {
        #[derive(Deserialize)]
        struct A {
            sunucu_adresi: String,
            firebase: String,
            bulut_siniri_mb: u64,
            #[serde(default)]
            yeni_sifre: String,
        }
        let a: A = web::govde_json(istek, 64 * 1024)?;
        let host = firebase_sunucusu(&a.firebase).ok_or(FIREBASE_BICIMI)?;
        let adres = a.sunucu_adresi.trim().trim_end_matches('/').to_string();
        if !adres.is_empty() && !adres.starts_with("http://") && !adres.starts_with("https://") {
            return Err("Sunucu adresi http:// ile başlamalı".into());
        }
        let mut k = self.kayit.lock().unwrap();
        k.sunucu_adresi = adres;
        let sinir = a.bulut_siniri_mb.clamp(0, 500);
        let bulut_degisti = k.firebase != host || k.bulut_siniri_mb != sinir;
        k.firebase = host;
        k.bulut_siniri_mb = sinir;
        // Firebase değişince yayın yeni adresle yeniden imzalanır: ekranlar yeni veritabanına kendiliğinden
        // geçer, yeniden eşleştirme gerekmez. Listeler değişmez (taslak yayınlanmaz).
        if bulut_degisti {
            if let Some(mut y) = k.yayin.take() {
                yayini_damgala(&k, &mut y);
                k.yayin = Some(y);
            }
        }
        if !a.yeni_sifre.is_empty() {
            if a.yeni_sifre.chars().count() < 6 {
                return Err("Şifre en az 6 karakter olmalı.".into());
            }
            k.sifre = kripto::sifre_ozeti(&a.yeni_sifre);
        }
        self.kaydet(&k)?;
        drop(k);
        self.bulutu_uyandir();
        Ok(web::metin(200, "ok"))
    }

    /// Paneldeki Firebase adresini kaydetmeden dener: okuma ve (şifreli, hemen silinen) bir deneme yazısı.
    fn firebase_dene(&self, istek: &mut Request) -> Result<Yanit, String> {
        #[derive(Deserialize)]
        struct A {
            firebase: String,
        }
        let a: A = web::govde_json(istek, 4096)?;
        let host = firebase_sunucusu(&a.firebase).ok_or(FIREBASE_BICIMI)?;
        if host.is_empty() {
            return Err("Firebase adresi boş.".into());
        }
        let db = Rtdb::new(&host, &self.kanal);
        db.anahtarlar("canli").map_err(|e| format!("Okuma başarısız: {e}"))?;
        let id = kripto::yeni_kimlik();
        let z = Zarf::kapat(&self.anahtar, &kripto::aad("deneme", &self.kanal, &id), b"deneme");
        db.put(&format!("cihazlar/{id}"), &z).map_err(|e| format!("Yazma başarısız: {e}"))?;
        let _ = db.sil(&format!("cihazlar/{id}"));
        Ok(web::metin(200, &format!("{host}: okuma ve yazma başarılı.")))
    }

    fn komut_istegi(self: &Arc<Self>, istek: &mut Request) -> Result<Yanit, String> {
        #[derive(Deserialize)]
        struct K {
            hedef: Hedef,
            is: Is,
        }
        let k: K = web::govde_json(istek, 64 * 1024)?;
        self.komut_gonder(k.hedef, k.is).map(|id| web::json(&id))
    }

    /// Gövdeyi diske yazarken özetini hesaplar; büyük videolar belleğe alınmaz.
    fn dosya_yukle(&self, istek: &mut Request, params: &[(String, String)]) -> Result<Yanit, String> {
        let ad = web::temiz_ad(web::param(params, "ad").unwrap_or(""));
        let (tur, mime) = dosya_turu(&ad).ok_or("Desteklenen türler: PNG, JPG, GIF, WEBP, SVG, MP4, WEBM, ZIP (HTML paketi)")?;
        let gecici = self.dizin.join("dosyalar").join(format!(".yukleniyor-{}", hex::encode(kripto::rastgele::<8>())));
        let sonuc = (|| -> Result<(String, u64), String> {
            let mut f = std::fs::File::create(&gecici).map_err(|e| e.to_string())?;
            let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
            let mut okuyucu = istek.as_reader().take(EN_BUYUK_DOSYA + 1);
            let mut buf = vec![0u8; 256 * 1024];
            let mut boyut = 0u64;
            loop {
                let n = okuyucu.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                boyut += n as u64;
                if boyut > EN_BUYUK_DOSYA {
                    return Err("Dosya çok büyük (en fazla 2 GB).".into());
                }
                ctx.update(&buf[..n]);
                f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
            Ok((hex::encode(ctx.finish().as_ref()), boyut))
        })();
        let (sha, boyut) = match sonuc {
            Ok(v) => v,
            Err(e) => {
                let _ = std::fs::remove_file(&gecici);
                return Err(e);
            }
        };
        if boyut == 0 {
            let _ = std::fs::remove_file(&gecici);
            return Err("Dosya boş.".into());
        }
        if tur == Tur::Paket {
            if let Err(e) = paket_kokunu_bul(&gecici) {
                let _ = std::fs::remove_file(&gecici);
                return Err(e);
            }
        }
        std::fs::rename(&gecici, dosya_yolu(&self.dizin, &sha)).map_err(|e| e.to_string())?;
        let bilgi = DosyaBilgi { ad, boyut, tur: mime.into(), parca: 0 };
        let mut k = self.kayit.lock().unwrap();
        k.dosyalar.insert(sha.clone(), bilgi.clone());
        self.kaydet(&k)?;
        Ok(web::json(&serde_json::json!({ "sha": sha, "bilgi": bilgi, "tur": tur })))
    }

    fn dosya_sil(&self, sha: &str) -> Result<Yanit, String> {
        let mut k = self.kayit.lock().unwrap();
        let kullanan = k.taslak.listeler.iter().find(|l| l.ogeler.iter().any(|o| o.dosya == sha));
        if let Some(l) = kullanan {
            return Err(format!("Dosya \"{}\" listesinde kullanılıyor; önce listeden çıkarın.", l.ad));
        }
        let yayinda = k.yayin.as_ref().is_some_and(|y| y.dosyalar.contains_key(sha));
        k.dosyalar.remove(sha);
        self.kaydet(&k)?;
        // Yayındaki dosya, sonraki yayına kadar cihazlara verilmeye devam eder.
        if !yayinda && ozet_gecerli(sha) {
            let _ = std::fs::remove_file(dosya_yolu(&self.dizin, sha));
        }
        Ok(web::metin(200, "ok"))
    }

    fn dosya_ver(&self, istek: &Request, sha: &str) -> Yanit {
        if !ozet_gecerli(sha) {
            return web::hata(404, "dosya yok");
        }
        let tur = {
            let k = self.kayit.lock().unwrap();
            k.dosyalar
                .get(sha)
                .or_else(|| k.yayin.as_ref().and_then(|y| y.dosyalar.get(sha)))
                .map(|b| b.tur.clone())
                .unwrap_or_else(|| "application/octet-stream".into())
        };
        web::dosya(istek, &dosya_yolu(&self.dizin, sha), &tur, true)
    }

    /// Paneldeki önizleme: paket dosyaları zip'ten açılmadan verilir.
    fn paket_onizle(&self, yol: &str) -> Yanit {
        let (sha, ic) = yol.split_once('/').unwrap_or((yol, ""));
        if !ozet_gecerli(sha) {
            return web::hata(404, "yok");
        }
        let zip_yolu = dosya_yolu(&self.dizin, sha);
        let sonuc = (|| -> Result<(Vec<u8>, &'static str), String> {
            let kok = paket_kokunu_bul(&zip_yolu)?;
            let ic = if ic.is_empty() || ic.ends_with('/') { format!("{ic}index.html") } else { ic.to_string() };
            let hedef = format!("{kok}{ic}");
            let mut a = zip::ZipArchive::new(std::fs::File::open(&zip_yolu).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            let sira = (0..a.len())
                .find(|&i| a.name_for_index(i).and_then(zip_adi).as_deref() == Some(hedef.as_str()))
                .ok_or("paket içinde yok")?;
            let mut f = a.by_index(sira).map_err(|e| e.to_string())?;
            let mut v = Vec::new();
            f.read_to_end(&mut v).map_err(|e| e.to_string())?;
            Ok((v, mime(&ic)))
        })();
        match sonuc {
            Ok((v, m)) => web::ham(200, m, v),
            Err(e) => web::hata(404, e),
        }
    }

    // ------------------------------------------------------------ Cihaz istekleri (yerel ağ)

    fn kanal_istegi(&self, istek: &mut Request, yontem: &Method, alt: &str, params: &[(String, String)]) -> Yanit {
        match (yontem, alt) {
            (Method::Get, "surum") => {
                let yayin = self.kayit.lock().unwrap().yayin.as_ref().map(|y| y.surum).unwrap_or(0);
                let komut = self.komutlar.lock().unwrap().last().map(|(id, _)| id.clone()).unwrap_or_default();
                web::json(&serde_json::json!({ "yayin": yayin, "komut": komut }))
            }
            (Method::Get, "yayin") => match self.kayit.lock().unwrap().yayin.as_ref() {
                Some(y) => web::json(&self.yayin_zarfi(y)),
                None => web::hata(404, "henüz yayın yok"),
            },
            (Method::Get, "komutlar") => {
                let son = web::param(params, "son").unwrap_or("");
                let v: Vec<serde_json::Value> = self
                    .komutlar
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(id, _)| id.as_str() > son)
                    .map(|(id, z)| serde_json::json!({ "id": id, "z": z }))
                    .collect();
                web::json(&v)
            }
            (Method::Post, "nabiz") => {
                #[derive(Deserialize)]
                struct N {
                    id: String,
                    z: Zarf,
                }
                let ip = istek.remote_addr().map(|a| a.ip().to_string()).unwrap_or_default();
                let Ok(n) = web::govde_json::<N>(istek, 64 * 1024) else { return web::hata(400, "geçersiz") };
                let Ok(b) = n.z.ac(&self.anahtar, &kripto::aad("nabiz", &self.kanal, &n.id)) else {
                    return web::hata(403, "doğrulanamadı");
                };
                let Ok(mut nabiz) = serde_json::from_slice::<Nabiz>(&b) else { return web::hata(400, "geçersiz") };
                if nabiz.id != n.id || !kimlik_gecerli(&n.id) {
                    return web::hata(400, "kimlik uyuşmuyor");
                }
                nabiz.kaynak = "ag".into();
                if nabiz.ip.is_empty() {
                    nabiz.ip = ip;
                }
                nabiz.zaman = simdi_ms();
                let mut k = self.kayit.lock().unwrap();
                let yeni = !k.cihazlar.contains_key(&n.id);
                k.cihazlar.insert(n.id, nabiz);
                // Her nabızda diske yazılmaz; yalnızca yeni cihazda.
                if yeni {
                    let _ = self.kaydet(&k);
                }
                web::metin(200, "ok")
            }
            (Method::Get, d) if d.starts_with("dosya/") => {
                let sha = &d[6..];
                let yayinda = self.kayit.lock().unwrap().yayin.as_ref().is_some_and(|y| y.dosyalar.contains_key(sha));
                if !yayinda {
                    return web::hata(404, "yayında değil");
                }
                web::dosya(istek, &dosya_yolu(&self.dizin, sha), "application/octet-stream", false)
            }
            _ => web::hata(404, "bulunamadı"),
        }
    }
}

const FIREBASE_BICIMI: &str = "Firebase adresi …firebaseio.com ya da …firebasedatabase.app ile bitmeli";

/// Yayına yeni sürüm, Firebase adresi ve dosyaların Firebase parça sayısını verir; sürümü döndürür.
fn yayini_damgala(k: &Kayit, y: &mut Yayin) -> i64 {
    let onceki = k.yayin.as_ref().map(|y| y.surum).unwrap_or(0);
    y.surum = simdi_ms().max(onceki + 1);
    y.firebase = Some(k.firebase.clone());
    let sinir = k.bulut_siniri_mb.saturating_mul(1024 * 1024);
    let bulut_acik = !k.firebase.is_empty();
    for b in y.dosyalar.values_mut() {
        b.parca = if bulut_acik && b.boyut <= sinir { b.boyut.div_ceil(PARCA as u64).max(1) as u32 } else { 0 };
    }
    y.surum
}

fn ilk_taslak() -> Yayin {
    let id = kripto::yeni_kimlik();
    Yayin { listeler: vec![Liste { id: id.clone(), ad: "Ana liste".into(), ogeler: vec![] }], varsayilan: id, ..Default::default() }
}

fn kullanilan_dosyalar(y: &Yayin) -> BTreeSet<String> {
    y.listeler.iter().flat_map(|l| &l.ogeler).filter(|o| !o.dosya.is_empty()).map(|o| o.dosya.clone()).collect()
}

fn adres_denetle(a: &str) -> Result<(), String> {
    let a = a.trim();
    if !(a.starts_with("https://") || a.starts_with("http://")) || a.len() > 2000 || a.contains(char::is_whitespace) {
        return Err(format!("Geçersiz web adresi: {a}"));
    }
    Ok(())
}

fn saat_gecerli(s: &str) -> bool {
    s.is_empty()
        || s.split_once(':').is_some_and(|(h, m)| {
            h.len() == 2 && m.len() == 2 && h.parse::<u8>().is_ok_and(|h| h < 24) && m.parse::<u8>().is_ok_and(|m| m < 60)
        })
}

fn taslagi_denetle(y: &Yayin, dosyalar: &BTreeMap<String, DosyaBilgi>) -> Result<(), String> {
    if y.listeler.len() > 200 {
        return Err("En fazla 200 liste olabilir.".into());
    }
    let mut idler = HashSet::new();
    for l in &y.listeler {
        if !kimlik_gecerli(&l.id) || !idler.insert(&l.id) {
            return Err(format!("Liste kimliği geçersiz: {}", l.ad));
        }
        if l.ogeler.len() > 500 {
            return Err(format!("\"{}\" listesinde en fazla 500 öğe olabilir.", l.ad));
        }
        for o in &l.ogeler {
            match o.tur {
                Tur::Adres => adres_denetle(&o.adres)?,
                _ => {
                    if !dosyalar.contains_key(&o.dosya) {
                        return Err(format!("\"{}\" listesindeki \"{}\" dosyası kütüphanede yok.", l.ad, o.ad));
                    }
                }
            }
            if !saat_gecerli(&o.saat_bas) || !saat_gecerli(&o.saat_bit) {
                return Err(format!("\"{}\" öğesinde saat SS:DD biçiminde olmalı.", o.ad));
            }
            if o.gunler.iter().any(|g| !(1..=7).contains(g)) {
                return Err(format!("\"{}\" öğesinde gün 1–7 olmalı.", o.ad));
            }
        }
    }
    let var = |id: &String| id.is_empty() || idler.contains(id);
    if !var(&y.varsayilan) || !y.gruplar.values().all(var) {
        return Err("Gruba atanan liste bulunamadı.".into());
    }
    if !saat_gecerli(&y.kapali_bas) || !saat_gecerli(&y.kapali_bit) {
        return Err("Ekran kapalı saatleri SS:DD biçiminde olmalı.".into());
    }
    Ok(())
}

/// Paket kökü: `index.html` zip'in kökünde ya da tek bir üst klasörün içinde olmalı. Klasör önekini döndürür.
pub fn paket_kokunu_bul(zip_yolu: &Path) -> Result<String, String> {
    let f = std::fs::File::open(zip_yolu).map_err(|e| e.to_string())?;
    let a = zip::ZipArchive::new(f).map_err(|e| format!("Zip açılamadı: {e}"))?;
    let adlar: Vec<String> = a.file_names().filter_map(zip_adi).collect();
    if adlar.iter().any(|n| n == "index.html") {
        return Ok(String::new());
    }
    let mut adaylar: Vec<&str> = adlar
        .iter()
        .filter_map(|n| n.strip_suffix("index.html"))
        .filter(|p| p.ends_with('/') && p.matches('/').count() == 1)
        .collect();
    adaylar.sort();
    match adaylar.first() {
        Some(p) => Ok(p.to_string()),
        None => Err("HTML paketinin kökünde index.html olmalı.".into()),
    }
}

/// Zip içindeki adı `/` ayraçlı göreli yola çevirir. Windows'un `Compress-Archive` komutu ters bölü yazar.
/// Mutlak yol, sürücü harfi ya da `..` içeren adlar reddedilir.
pub fn zip_adi(ad: &str) -> Option<String> {
    let n = ad.replace('\\', "/");
    let n = n.trim_start_matches("./");
    let gecersiz = n.is_empty() || n.starts_with('/') || n.contains(':') || n.split('/').any(|p| p == ".." || p == ".");
    (!gecersiz).then(|| n.to_string())
}

fn tam_oku(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

pub fn id_zamani(id: &str) -> i64 {
    id.get(..13).and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn saat_metni(ms: i64) -> String {
    let s = (ms / 1000).rem_euclid(86400);
    format!("{:02}:{:02} UTC", s / 3600, s / 60 % 60)
}

/// Varsayılan ağ arayüzünün adresi (paket gönderilmez; yalnızca yönlendirme tablosuna bakılır).
pub fn yerel_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("10.255.255.255:9")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

/// Kanal anahtarını içeren dosyayı yalnızca sahibi okuyabilsin.
pub fn gizli_yap(yol: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(yol, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = yol;
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn yayin_firebase_ile_damgalanir() {
        let mut k = Kayit { firebase: "okul.firebaseio.com".into(), bulut_siniri_mb: 1, ..Default::default() };
        let mut y = Yayin::default();
        y.dosyalar.insert("a".into(), DosyaBilgi { boyut: 600 * 1024, ..Default::default() });
        y.dosyalar.insert("b".into(), DosyaBilgi { boyut: 2 * 1024 * 1024, ..Default::default() });
        let s1 = yayini_damgala(&k, &mut y);
        assert_eq!(y.firebase.as_deref(), Some("okul.firebaseio.com"));
        assert_eq!((y.dosyalar["a"].parca, y.dosyalar["b"].parca), (2, 0));
        k.yayin = Some(y.clone());
        k.firebase.clear();
        let s2 = yayini_damgala(&k, &mut y);
        assert!(s2 > s1);
        assert_eq!(y.firebase.as_deref(), Some(""));
        assert_eq!(y.dosyalar["a"].parca, 0);
    }

    fn oge(tur: Tur, dosya: &str) -> Oge {
        Oge {
            id: "o".into(),
            tur,
            ad: "x".into(),
            dosya: dosya.into(),
            adres: String::new(),
            sure: 10,
            ses: false,
            baslangic: None,
            bitis: None,
            gunler: vec![],
            saat_bas: String::new(),
            saat_bit: String::new(),
        }
    }

    #[test]
    fn taslak_denetimi() {
        let mut y = ilk_taslak();
        let mut d = BTreeMap::new();
        d.insert("a".repeat(64), DosyaBilgi::default());
        y.listeler[0].ogeler.push(oge(Tur::Resim, &"a".repeat(64)));
        assert!(taslagi_denetle(&y, &d).is_ok());
        y.listeler[0].ogeler.push(oge(Tur::Video, &"b".repeat(64)));
        assert!(taslagi_denetle(&y, &d).is_err());
        y.listeler[0].ogeler.pop();
        let mut a = oge(Tur::Adres, "");
        a.adres = "javascript:alert(1)".into();
        y.listeler[0].ogeler.push(a);
        assert!(taslagi_denetle(&y, &d).is_err());
        y.listeler[0].ogeler.pop();
        y.gruplar.insert("koridor".into(), "yok".into());
        assert!(taslagi_denetle(&y, &d).is_err());
    }

    #[test]
    fn saatler() {
        assert!(saat_gecerli("08:30"));
        assert!(saat_gecerli(""));
        assert!(!saat_gecerli("24:00"));
        assert!(!saat_gecerli("8:30"));
    }

    #[test]
    fn paket_koku() {
        let dizin = std::env::temp_dir().join(format!("pano-test-{}", hex::encode(kripto::rastgele::<4>())));
        std::fs::create_dir_all(&dizin).unwrap();
        let yol = dizin.join("p.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&yol).unwrap());
        let s = zip::write::SimpleFileOptions::default();
        z.start_file("uygulama/index.html", s).unwrap();
        z.write_all(b"<h1>merhaba</h1>").unwrap();
        z.start_file("uygulama/a/index.html", s).unwrap();
        z.finish().unwrap();
        assert_eq!(paket_kokunu_bul(&yol).unwrap(), "uygulama/");
        // Windows PowerShell'in Compress-Archive'ı ters bölü yazar.
        let yol2 = dizin.join("w.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&yol2).unwrap());
        z.start_file("menu\\index.html", s).unwrap();
        z.write_all(b"<h1>menu</h1>").unwrap();
        z.finish().unwrap();
        assert_eq!(paket_kokunu_bul(&yol2).unwrap(), "menu/");
        std::fs::remove_dir_all(&dizin).unwrap();
    }

    #[test]
    fn zip_adlari() {
        assert_eq!(zip_adi("a\\b\\c.css").as_deref(), Some("a/b/c.css"));
        assert_eq!(zip_adi("./index.html").as_deref(), Some("index.html"));
        assert_eq!(zip_adi("../x"), None);
        assert_eq!(zip_adi("a\\..\\..\\x"), None);
        assert_eq!(zip_adi("/etc/passwd"), None);
        assert_eq!(zip_adi("C:\\x"), None);
    }
}
