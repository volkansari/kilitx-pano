//! Ekran cihazı ajanı.
//!
//! - Yayını ve komutları yerel ağdaki pano sunucusundan (5 sn'de bir) ve/veya Firebase'den (canlı akış) alır.
//!   Her ikisi de açıksa hangisi önce getirirse o uygulanır; ikisi de imzalıdır.
//! - Dosyaları indirir, özetini doğrular; HTML paketlerini açar. İnmiş içerik bağlantı kopsa da gösterilir.
//! - Oynatıcıyı yalnızca bu bilgisayardan erişilebilen `127.0.0.1:7892` adresinde verir. HTML paketleri ayrı
//!   kökenden (`127.0.0.1:7893`) gelir: bir paket oynatıcının verisine erişemez.
//! - `tarayici` alt komutu oynatıcıyı tam ekran (kiosk) tarayıcıda açar ve kapanırsa yeniden açar.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tiny_http::{Method, Request, Server};

use crate::firebase::{olayi_uygula, Rtdb};
use crate::kripto::{self, Zarf};
use crate::model::*;
use crate::web;

const OYNATICI: &str = include_str!("oynatici.html");

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CihazAyari {
    pub kod: KanalKodu,
    pub id: String,
    pub ad: String,
    /// Panelde grup atanmadıysa kullanılan grup.
    #[serde(default)]
    pub grup: String,
    /// Oturum açılınca oynatıcı tam ekran tarayıcıda açılsın.
    #[serde(default = "evet")]
    pub tarayici: bool,
}

fn evet() -> bool {
    true
}

#[derive(Default)]
struct Gecici {
    mesaj: Option<(String, bool, i64)>,
    adres: Option<(String, i64)>,
    /// (liste, bitiş, uygulandığı yayın): 0 bitiş = sonraki yayına kadar.
    liste: Option<(String, i64, i64)>,
    karart: Option<i64>,
}

fn suresi_gecti(bitis: i64, simdi: i64) -> bool {
    bitis != 0 && simdi >= bitis
}

#[derive(Default)]
struct Durum {
    ayar: Option<CihazAyari>,
    yayin: Option<Yayin>,
    hazir: HashSet<String>,
    /// Yayında olup henüz inmemiş dosya sayısı.
    eksik: u32,
    islenen: HashMap<String, i64>,
    son_komut_ag: String,
    gecici: Gecici,
    yenile: u64,
    ag: String,
    bulut: String,
    indirme: String,
}

pub struct Cihaz {
    dizin: PathBuf,
    durum: Mutex<Durum>,
    /// Ayar değişince artar; eski eşitleme döngüleri kendiliğinden biter.
    nesil: AtomicU64,
    indir_tetik: (Mutex<bool>, Condvar),
}

pub fn ayar_yolu(dizin: &Path) -> PathBuf {
    dizin.join("cihaz.json")
}

pub fn ayar_oku(dizin: &Path) -> Option<CihazAyari> {
    serde_json::from_slice(&std::fs::read(ayar_yolu(dizin)).ok()?).ok()
}

/// `eslestir` alt komutu: kodu ayar dosyasına yazar. Çalışan ajan birkaç saniye içinde fark eder.
pub fn eslestir(dizin: &Path, kod: &str, ad: Option<String>, grup: Option<String>, tarayici: Option<bool>) -> Result<CihazAyari, String> {
    let kod = KanalKodu::coz(kod)?;
    std::fs::create_dir_all(dizin).map_err(|e| format!("{}: {e}", dizin.display()))?;
    let eski = ayar_oku(dizin);
    let ayar = CihazAyari {
        kod,
        id: eski.as_ref().map(|a| a.id.clone()).unwrap_or_else(kripto::yeni_kimlik),
        ad: ad.or_else(|| eski.as_ref().map(|a| a.ad.clone())).unwrap_or_else(bilgisayar_adi),
        grup: grup.or_else(|| eski.as_ref().map(|a| a.grup.clone())).unwrap_or_default(),
        tarayici: tarayici.or_else(|| eski.as_ref().map(|a| a.tarayici)).unwrap_or(true),
    };
    ayar_yaz(dizin, &ayar)?;
    Ok(ayar)
}

/// `ayarla` alt komutu: eşleşmiş cihazın adını, grubunu ya da tam ekran seçeneğini değiştirir (kod gerekmez;
/// KilitX Eklentiler penceresi bunu kullanır). Verilmeyen değer olduğu gibi kalır.
pub fn ayarla(dizin: &Path, ad: Option<String>, grup: Option<String>, tarayici: Option<bool>) -> Result<CihazAyari, String> {
    let mut ayar = ayar_oku(dizin).ok_or("Bu cihaz eşleşmemiş; önce: kilitx-pano eslestir PANO1:…")?;
    if let Some(ad) = ad.filter(|a| !a.trim().is_empty()) {
        ayar.ad = ad.trim().to_string();
    }
    if let Some(g) = grup {
        ayar.grup = g.trim().to_string();
    }
    if let Some(t) = tarayici {
        ayar.tarayici = t;
    }
    ayar_yaz(dizin, &ayar)?;
    Ok(ayar)
}

fn ayar_yaz(dizin: &Path, ayar: &CihazAyari) -> Result<(), String> {
    let yol = ayar_yolu(dizin);
    std::fs::write(&yol, serde_json::to_vec_pretty(ayar).expect("json")).map_err(|e| format!("{}: {e}", yol.display()))?;
    crate::sunucu::gizli_yap(&yol);
    sahibini_esitle(dizin, &yol);
    Ok(())
}

/// İmzalı yayındaki Firebase adresi ekranın kodundakinden farklıysa güncellenmiş ayar (yeniden eşleştirme
/// gerekmez). Yerel ağ adresi olmayan ekranın Firebase'i boşaltılmaz: içerik alacak yolu kalmazdı.
fn firebase_guncel(ayar: &CihazAyari, y: &Yayin) -> Option<CihazAyari> {
    let f = y.firebase.as_ref()?;
    if *f == ayar.kod.f || firebase_sunucusu(f).as_ref() != Some(f) || (f.is_empty() && ayar.kod.s.is_empty()) {
        return None;
    }
    let mut yeni = ayar.clone();
    yeni.kod.f = f.clone();
    Some(yeni)
}

/// Eşleştirme sayfasının yerel ağ portu (yalnızca eşleşmemiş Android ekranda, eşleşene kadar açık).
pub const ESLESTIRME_PORTU: u16 = 7894;

const ESLESTIRME_SAYFASI: &str = r#"<!DOCTYPE html><html lang="tr"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>KilitX Pano eşleştirme</title><style>body{font:16px system-ui,sans-serif;max-width:640px;margin:40px auto;padding:0 16px;color:#1b2430}
textarea,input{width:100%;box-sizing:border-box;font:inherit;padding:8px;margin:6px 0 14px;border:1px solid #c8d0dc;border-radius:6px}
textarea{height:110px;font-family:Consolas,monospace;font-size:13px}button{font:inherit;padding:9px 18px;border:0;border-radius:6px;background:#2459c9;color:#fff;cursor:pointer}
#s{margin-top:14px}</style></head><body><h2>KilitX Pano: ekranı eşleştir</h2>
<p>Pano panelinde <b>Ayarlar → Cihaz kodu</b> bölümündeki <code>PANO1:…</code> kodunu yapıştırın.</p>
<label>Cihaz kodu<textarea id="k" placeholder="PANO1:…"></textarea></label>
<label>Ekran adı<input id="a" value="__AD__"></label>
<button id="b">Eşleştir</button><div id="s"></div>
<script>
document.getElementById("b").onclick=async()=>{const k=document.getElementById("k").value,m=k.match(/PANO1:[A-Za-z0-9_-]+/),s=document.getElementById("s");
const r=await fetch("/eslestir",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({kod:m?m[0]:k,ad:document.getElementById("a").value})}).catch(e=>null);
s.textContent=!r?"Ekrana ulaşılamadı.":r.ok?"✔ Eşleştirildi. Ekran birkaç saniye içinde yayını gösterir; bu sayfa kapanır.":"⚠ "+await r.text();};
</script></body></html>"#;

/// Eşleşmemiş ekranın yerel ağdaki eşleştirme sayfası: kumandayla uzun kod yazmak yerine kod bir
/// bilgisayardan yapıştırılır. Ekran eşleşince (sayfadan ya da başka yoldan) kapanır.
pub fn eslestirme_sayfasi(dizin: &Path, adres: &str, varsayilan_ad: &str) -> Result<(), String> {
    if ayar_oku(dizin).is_some() {
        return Ok(());
    }
    let sunucu = Server::http(adres).map_err(|e| format!("{adres}: {e}"))?;
    let sayfa = ESLESTIRME_SAYFASI.replace("__AD__", &varsayilan_ad.replace(['"', '<', '>', '&'], ""));
    while ayar_oku(dizin).is_none() {
        let Ok(Some(mut istek)) = sunucu.recv_timeout(Duration::from_secs(1)) else { continue };
        let (yol, _) = web::ayir(istek.url());
        let yanit = match (istek.method(), yol.as_str()) {
            (Method::Get, "/") => web::html(&sayfa),
            (Method::Post, "/eslestir") => {
                #[derive(Deserialize)]
                struct E {
                    kod: String,
                    #[serde(default)]
                    ad: String,
                    /// KilitX Eklentiler penceresi (ADB ile kurulum) gönderir.
                    #[serde(default)]
                    grup: String,
                }
                let dolu = |s: String| Some(s.trim().to_string()).filter(|s| !s.is_empty());
                match web::govde_json::<E>(&mut istek, 16 * 1024).and_then(|e| eslestir(dizin, &e.kod, dolu(e.ad), dolu(e.grup), Some(true)))
                {
                    Ok(a) => web::metin(200, &a.ad),
                    Err(e) => web::hata(400, e),
                }
            }
            _ => web::hata(404, "yok"),
        };
        let _ = istek.respond(yanit);
    }
    Ok(())
}

/// root ile yazılan ayar dosyası, servisin kullanıcısına ait klasördeyse ona devredilir.
fn sahibini_esitle(dizin: &Path, yol: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(m) = std::fs::metadata(dizin) {
            let _ = std::os::unix::fs::chown(yol, Some(m.uid()), Some(m.gid()));
        }
    }
    #[cfg(not(unix))]
    let _ = (dizin, yol);
}

pub fn bilgisayar_adi() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ekran".into())
}

impl Cihaz {
    pub fn ac(dizin: PathBuf) -> Result<Arc<Cihaz>, String> {
        for alt in ["dosyalar", "paketler"] {
            std::fs::create_dir_all(dizin.join(alt)).map_err(|e| format!("{}: {e}", dizin.display()))?;
        }
        let c = Arc::new(Cihaz {
            dizin,
            durum: Mutex::new(Durum::default()),
            nesil: AtomicU64::new(0),
            indir_tetik: (Mutex::new(true), Condvar::new()),
        });
        // Önceden inmiş içerik: ağ yokken de hemen gösterilsin.
        if let Some(ayar) = ayar_oku(&c.dizin) {
            let zarf: Option<Zarf> = std::fs::read(c.dizin.join("yayin.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
            let mut d = c.durum.lock().unwrap();
            if let Some(z) = zarf {
                if let Ok(y) = yayini_ac(&ayar, &z) {
                    d.yayin = Some(y);
                }
            }
            d.ayar = Some(ayar);
            c.hazirlari_tara(&mut d);
        }
        Ok(c)
    }

    fn hazirlari_tara(&self, d: &mut Durum) {
        d.hazir.clear();
        let Some(y) = &d.yayin else { return };
        for (sha, b) in &y.dosyalar {
            let tamam = if b.tur == "application/zip" {
                self.dizin.join("paketler").join(sha).join(".tamam").exists()
            } else {
                std::fs::metadata(self.dizin.join("dosyalar").join(sha)).is_ok_and(|m| m.len() == b.boyut)
            };
            if tamam {
                d.hazir.insert(sha.clone());
            }
        }
        d.eksik = (y.dosyalar.len() - d.hazir.len()) as u32;
    }

    pub fn calistir(self: Arc<Self>) -> Result<(), String> {
        let oynatici = Server::http(("127.0.0.1", OYNATICI_PORTU)).map_err(|e| format!("127.0.0.1:{OYNATICI_PORTU}: {e}"))?;
        let paketler = Server::http(("127.0.0.1", OYNATICI_PORTU + 1)).map_err(|e| format!("127.0.0.1:{}: {e}", OYNATICI_PORTU + 1))?;
        {
            let c = self.clone();
            std::thread::spawn(move || {
                for istek in paketler.incoming_requests() {
                    let c = c.clone();
                    std::thread::spawn(move || c.paket_istegi(istek));
                }
            });
        }
        {
            let c = self.clone();
            std::thread::spawn(move || {
                for istek in oynatici.incoming_requests() {
                    let c = c.clone();
                    std::thread::spawn(move || c.oynatici_istegi(istek));
                }
            });
        }
        {
            let c = self.clone();
            std::thread::spawn(move || c.indirme_dongusu());
        }
        println!("KilitX Pano cihazı: oynatıcı http://127.0.0.1:{OYNATICI_PORTU}  veri: {}", self.dizin.display());
        // Ayar dosyasını izle; değişince eşitlemeyi yeniden başlat.
        let mut son: Option<SystemTime> = None;
        let mut ilk = true;
        loop {
            let zaman = std::fs::metadata(ayar_yolu(&self.dizin)).and_then(|m| m.modified()).ok();
            if zaman != son || ilk {
                son = zaman;
                ilk = false;
                let ayar = ayar_oku(&self.dizin);
                let nesil = self.nesil.fetch_add(1, Ordering::SeqCst) + 1;
                {
                    let mut d = self.durum.lock().unwrap();
                    let kanal_degisti = d.ayar.as_ref().map(|a| &a.kod.k) != ayar.as_ref().map(|a| &a.kod.k);
                    if kanal_degisti && d.ayar.is_some() {
                        d.yayin = None;
                        d.hazir.clear();
                        d.islenen.clear();
                    }
                    d.son_komut_ag.clear();
                    d.ayar = ayar.clone();
                    d.ag.clear();
                    d.bulut.clear();
                }
                match &ayar {
                    None => println!("Cihaz eşleştirilmemiş: kilitx-pano eslestir <kod>"),
                    Some(a) => {
                        println!("Kanal {} ({}{}{})", a.kod.k, a.kod.s, if a.kod.s.is_empty() || a.kod.f.is_empty() { "" } else { " + " }, a.kod.f);
                        if !a.kod.s.is_empty() {
                            let c = self.clone();
                            std::thread::spawn(move || c.ag_dongusu(nesil));
                        }
                        if !a.kod.f.is_empty() {
                            let c = self.clone();
                            std::thread::spawn(move || c.bulut_dongusu(nesil));
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    fn gecerli(&self, nesil: u64) -> bool {
        self.nesil.load(Ordering::SeqCst) == nesil
    }

    fn ayar(&self) -> Option<CihazAyari> {
        self.durum.lock().unwrap().ayar.clone()
    }

    // ------------------------------------------------------------ Yayın ve komut uygulama

    fn yayini_uygula(&self, zarf: &Zarf) -> Result<bool, String> {
        let ayar = self.ayar().ok_or("eşleştirilmemiş")?;
        let y = yayini_ac(&ayar, zarf)?;
        let yeni_ayar = firebase_guncel(&ayar, &y);
        let mut d = self.durum.lock().unwrap();
        if d.yayin.as_ref().is_some_and(|e| e.surum >= y.surum) {
            return Ok(false);
        }
        println!("Yeni yayın: {} ({} liste, {} dosya)", y.surum, y.listeler.len(), y.dosyalar.len());
        d.yayin = Some(y);
        if d.gecici.liste.as_ref().is_some_and(|(_, bitis, _)| *bitis == 0) {
            d.gecici.liste = None;
        }
        self.hazirlari_tara(&mut d);
        drop(d);
        let _ = std::fs::write(self.dizin.join("yayin.json"), serde_json::to_vec(zarf).expect("json"));
        // Ayar izleyicisi dosyanın değiştiğini birkaç saniye içinde görür ve bağlantıları yeniden kurar.
        if let Some(a) = yeni_ayar {
            match ayar_yaz(&self.dizin, &a) {
                Ok(()) => println!("Firebase adresi yayınla güncellendi: {}", if a.kod.f.is_empty() { "(kapalı)" } else { &a.kod.f }),
                Err(e) => eprintln!("Firebase adresi kaydedilemedi: {e}"),
            }
        }
        *self.indir_tetik.0.lock().unwrap() = true;
        self.indir_tetik.1.notify_all();
        Ok(true)
    }

    fn komutu_uygula(&self, id: &str, zarf: &Zarf) {
        let Some(ayar) = self.ayar() else { return };
        if self.durum.lock().unwrap().islenen.contains_key(id) {
            return;
        }
        let komut: Komut = match ayar
            .kod
            .acik_anahtar()
            .and_then(|p| kripto::muhur_ac(zarf, &p, &ayar.kod.anahtar()?, "komut", &ayar.kod.k, id))
        {
            Ok(k) => k,
            Err(e) => {
                eprintln!("Komut {id} reddedildi: {e}");
                self.durum.lock().unwrap().islenen.insert(id.to_string(), simdi_ms());
                return;
            }
        };
        let simdi = simdi_ms();
        let mut d = self.durum.lock().unwrap();
        d.islenen.insert(id.to_string(), simdi);
        d.islenen.retain(|_, t| simdi - *t < 3 * KOMUT_SURESI_MS);
        if komut.id != id || (simdi - komut.zaman).abs() > KOMUT_SURESI_MS {
            return;
        }
        let grup = d.yayin.as_ref().map(|y| y.cihaz_grubu(&ayar.id, &ayar.grup)).unwrap_or_else(|| ayar.grup.clone());
        if !komut.hedef.kapsar(&ayar.id, &grup) {
            return;
        }
        let bitis = |sure: u32| if sure == 0 { 0 } else { komut.zaman + sure as i64 * 1000 };
        let surum = d.yayin.as_ref().map(|y| y.surum).unwrap_or(0);
        println!("Komut: {:?}", komut.is);
        match komut.is {
            Is::Yenile => d.yenile += 1,
            Is::Mesaj { metin, tam, sure } => d.gecici.mesaj = Some((metin, tam, bitis(sure))),
            Is::Adres { adres, sure } => d.gecici.adres = Some((adres, bitis(sure))),
            Is::Liste { liste, sure } => d.gecici.liste = Some((liste, bitis(sure), surum)),
            Is::Karart { sure } => d.gecici.karart = Some(bitis(sure)),
            Is::Normal => d.gecici = Gecici::default(),
        }
    }

    fn nabiz(&self) -> Option<Nabiz> {
        let d = self.durum.lock().unwrap();
        let a = d.ayar.as_ref()?;
        let grup = d.yayin.as_ref().map(|y| y.cihaz_grubu(&a.id, &a.grup)).unwrap_or_else(|| a.grup.clone());
        let liste = d.yayin.as_ref().map(|y| y.liste_kimligi(&grup)).unwrap_or_default();
        let hata = [&d.ag, &d.bulut, &d.indirme].iter().filter(|s| !s.is_empty()).map(|s| s.as_str()).collect::<Vec<_>>().join(" · ");
        Some(Nabiz {
            id: a.id.clone(),
            ad: a.ad.clone(),
            grup,
            yayin: d.yayin.as_ref().map(|y| y.surum).unwrap_or(0),
            surum: SURUM.into(),
            isletim: std::env::consts::OS.into(),
            ip: String::new(),
            liste,
            eksik: d.eksik,
            hata,
            zaman: simdi_ms(),
            kaynak: String::new(),
        })
    }

    // ------------------------------------------------------------ Yerel ağ

    fn ag_dongusu(self: Arc<Self>, nesil: u64) {
        let Some(ayar) = self.ayar() else { return };
        let Ok(anahtar) = ayar.kod.anahtar() else { return };
        let belirtec = kripto::okuma_belirteci(&anahtar);
        let ajan = ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).build();
        let taban = ayar.kod.s.trim_end_matches('/').to_string();
        let al = |yol: &str| ajan.get(&format!("{taban}/api/kanal/{yol}")).set("X-Pano", &belirtec).call().map_err(|e| e.to_string());
        let mut son_nabiz = 0i64;
        let mut son_yayin = -1i64;
        while self.gecerli(nesil) {
            let sonuc = (|| -> Result<(), String> {
                let s: Value = al("surum").map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
                let yayin = s["yayin"].as_i64().unwrap_or(0);
                let yerel = self.durum.lock().unwrap().yayin.as_ref().map(|y| y.surum).unwrap_or(0);
                if yayin > yerel && yayin != son_yayin {
                    let z: Zarf = al("yayin").map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
                    self.yayini_uygula(&z)?;
                    son_yayin = yayin;
                }
                let komut = s["komut"].as_str().unwrap_or("");
                let son = self.durum.lock().unwrap().son_komut_ag.clone();
                if !komut.is_empty() && komut > son.as_str() {
                    let v: Vec<Value> = ajan
                        .get(&format!("{taban}/api/kanal/komutlar"))
                        .query("son", &son)
                        .set("X-Pano", &belirtec)
                        .call()
                        .map_err(|e| e.to_string())?
                        .into_json()
                        .map_err(|e| e.to_string())?;
                    for k in v {
                        let (Some(id), Ok(z)) = (k["id"].as_str(), serde_json::from_value::<Zarf>(k["z"].clone())) else { continue };
                        self.komutu_uygula(id, &z);
                    }
                    self.durum.lock().unwrap().son_komut_ag = komut.to_string();
                }
                if simdi_ms() - son_nabiz > 60_000 {
                    if let Some(n) = self.nabiz() {
                        let z = Zarf::kapat(&anahtar, &kripto::aad("nabiz", &ayar.kod.k, &n.id), &serde_json::to_vec(&n).expect("json"));
                        ajan.post(&format!("{taban}/api/kanal/nabiz"))
                            .set("X-Pano", &belirtec)
                            .send_json(json!({ "id": n.id, "z": z }))
                            .map_err(|e| e.to_string())?;
                        son_nabiz = simdi_ms();
                    }
                }
                Ok(())
            })();
            let bekle = match sonuc {
                Ok(()) => {
                    self.durum.lock().unwrap().ag.clear();
                    5
                }
                Err(e) => {
                    self.durum.lock().unwrap().ag = format!("Pano sunucusu: {e}");
                    15
                }
            };
            std::thread::sleep(Duration::from_secs(bekle));
        }
    }

    // ------------------------------------------------------------ Firebase

    fn bulut_dongusu(self: Arc<Self>, nesil: u64) {
        let Some(ayar) = self.ayar() else { return };
        let Ok(anahtar) = ayar.kod.anahtar() else { return };
        let db = Rtdb::new(&ayar.kod.f, &ayar.kod.k);
        let mut bekleme = 5u64;
        while self.gecerli(nesil) {
            let mut agac = Value::Null;
            let mut son_nabiz = 0i64;
            let sonuc = db.dinle("canli", |tur, yol, veri| {
                if tur != "keep-alive" {
                    olayi_uygula(&mut agac, tur, yol, veri);
                    if let Ok(z) = serde_json::from_value::<Zarf>(agac["yayin"].clone()) {
                        if let Err(e) = self.yayini_uygula(&z) {
                            eprintln!("Firebase yayını reddedildi: {e}");
                        }
                    }
                    if let Some(o) = agac["komutlar"].as_object() {
                        for (id, z) in o {
                            if let Ok(z) = serde_json::from_value::<Zarf>(z.clone()) {
                                self.komutu_uygula(id, &z);
                            }
                        }
                    }
                    self.durum.lock().unwrap().bulut.clear();
                }
                if simdi_ms() - son_nabiz > 5 * 60_000 {
                    if let Some(mut n) = self.nabiz() {
                        n.ip = crate::sunucu::yerel_ip();
                        let z = Zarf::kapat(&anahtar, &kripto::aad("nabiz", &ayar.kod.k, &n.id), &serde_json::to_vec(&n).expect("json"));
                        let db2 = Rtdb::new(&ayar.kod.f, &ayar.kod.k);
                        let id = n.id.clone();
                        std::thread::spawn(move || {
                            let _ = db2.put(&format!("cihazlar/{id}"), &z);
                        });
                        son_nabiz = simdi_ms();
                    }
                }
                self.gecerli(nesil)
            });
            match sonuc {
                Ok(()) => bekleme = 5,
                Err(e) => {
                    self.durum.lock().unwrap().bulut = format!("Firebase: {e}");
                    bekleme = (bekleme * 2).min(120);
                }
            }
            std::thread::sleep(Duration::from_secs(bekleme));
        }
    }

    // ------------------------------------------------------------ İndirme

    fn indirme_dongusu(self: Arc<Self>) {
        loop {
            {
                let (m, c) = &self.indir_tetik;
                let mut t = m.lock().unwrap();
                if !*t {
                    t = c.wait_timeout(t, Duration::from_secs(30)).unwrap().0;
                }
                *t = false;
            }
            let (ayar, yayin, hazir) = {
                let d = self.durum.lock().unwrap();
                (d.ayar.clone(), d.yayin.clone(), d.hazir.clone())
            };
            let (Some(ayar), Some(yayin)) = (ayar, yayin) else { continue };
            // Önce bu ekranın listesindeki dosyalar.
            let grup = yayin.cihaz_grubu(&ayar.id, &ayar.grup);
            let oncelikli: HashSet<String> = yayin
                .liste(&yayin.liste_kimligi(&grup))
                .map(|l| l.ogeler.iter().map(|o| o.dosya.clone()).collect())
                .unwrap_or_default();
            let mut eksikler: Vec<(&String, &DosyaBilgi)> = yayin.dosyalar.iter().filter(|(s, _)| !hazir.contains(*s)).collect();
            eksikler.sort_by_key(|(s, _)| !oncelikli.contains(*s));
            let mut hata = String::new();
            for (i, (sha, b)) in eksikler.iter().enumerate() {
                self.durum.lock().unwrap().indirme = format!("İniyor: {} ({}/{})", b.ad, i + 1, eksikler.len());
                match self.indir(&ayar, sha, b) {
                    Ok(()) => {
                        let mut d = self.durum.lock().unwrap();
                        if d.yayin.as_ref().is_some_and(|y| y.surum == yayin.surum) {
                            d.hazir.insert(sha.to_string());
                            d.eksik = d.eksik.saturating_sub(1);
                        }
                    }
                    Err(e) => {
                        eprintln!("{} indirilemedi: {e}", b.ad);
                        hata = format!("{} indirilemedi: {e}", b.ad);
                    }
                }
            }
            self.durum.lock().unwrap().indirme = hata;
            self.temizle(&yayin);
        }
    }

    fn indir(&self, ayar: &CihazAyari, sha: &str, b: &DosyaBilgi) -> Result<(), String> {
        let gecici = self.dizin.join("dosyalar").join(format!(".{sha}.iniyor"));
        let mut hatalar = Vec::new();
        let mut tamam = false;
        if !ayar.kod.s.is_empty() {
            match self.agdan_indir(ayar, sha, &gecici) {
                Ok(()) => tamam = true,
                Err(e) => hatalar.push(e),
            }
        }
        if !tamam && !ayar.kod.f.is_empty() && b.parca > 0 {
            match self.buluttan_indir(ayar, sha, b.parca, &gecici) {
                Ok(()) => tamam = true,
                Err(e) => hatalar.push(e),
            }
        }
        if !tamam {
            let _ = std::fs::remove_file(&gecici);
            return Err(if hatalar.is_empty() { "kaynak yok (Firebase sınırını aşan dosya yalnızca yerel ağdan iner)".into() } else { hatalar.join("; ") });
        }
        let ozet = kripto::dosya_ozeti(&gecici).map_err(|e| e.to_string())?;
        if ozet != sha {
            let _ = std::fs::remove_file(&gecici);
            return Err("özet uyuşmuyor".into());
        }
        let hedef = self.dizin.join("dosyalar").join(sha);
        std::fs::rename(&gecici, &hedef).map_err(|e| e.to_string())?;
        if b.tur == "application/zip" {
            let sonuc = paketi_ac(&hedef, &self.dizin.join("paketler").join(sha));
            // Zip açıldıktan sonra yer kaplamasın.
            let _ = std::fs::remove_file(&hedef);
            sonuc?;
        }
        Ok(())
    }

    fn agdan_indir(&self, ayar: &CihazAyari, sha: &str, hedef: &Path) -> Result<(), String> {
        let belirtec = kripto::okuma_belirteci(&ayar.kod.anahtar()?);
        let yanit = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(60))
            .build()
            .get(&format!("{}/api/kanal/dosya/{sha}", ayar.kod.s.trim_end_matches('/')))
            .set("X-Pano", &belirtec)
            .call()
            .map_err(|e| format!("yerel ağ: {e}"))?;
        let mut f = std::fs::File::create(hedef).map_err(|e| e.to_string())?;
        std::io::copy(&mut yanit.into_reader(), &mut f).map_err(|e| format!("yerel ağ: {e}"))?;
        Ok(())
    }

    fn buluttan_indir(&self, ayar: &CihazAyari, sha: &str, parca: u32, hedef: &Path) -> Result<(), String> {
        let anahtar = ayar.kod.anahtar()?;
        let db = Rtdb::new(&ayar.kod.f, &ayar.kod.k);
        let mut f = std::fs::File::create(hedef).map_err(|e| e.to_string())?;
        for i in 0..parca {
            let id = format!("{sha}/{i}");
            let z: Zarf = db.get(&format!("parcalar/{id}"))?.ok_or("Firebase'de parça henüz yok")?;
            let v = z.ac(&anahtar, &kripto::aad("parca", &ayar.kod.k, &id))?;
            f.write_all(&v).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Yayında olmayan dosyaları ve paketleri siler.
    fn temizle(&self, yayin: &Yayin) {
        for alt in ["dosyalar", "paketler"] {
            let Ok(rd) = std::fs::read_dir(self.dizin.join(alt)) else { continue };
            for e in rd.flatten() {
                let ad = e.file_name().to_string_lossy().into_owned();
                if ad.starts_with('.') || yayin.dosyalar.contains_key(&ad) {
                    continue;
                }
                let yol = e.path();
                let _ = if yol.is_dir() { std::fs::remove_dir_all(&yol) } else { std::fs::remove_file(&yol) };
            }
        }
    }

    // ------------------------------------------------------------ Oynatıcı

    fn oynatici_istegi(&self, mut istek: Request) {
        let (yol, _) = web::ayir(istek.url());
        let yanit = match (istek.method(), yol.as_str()) {
            (Method::Get, "/") => web::html(OYNATICI),
            (Method::Get, "/api/oynat") => web::json(&self.oynatma_durumu()),
            (Method::Get, y) if y.starts_with("/d/") => {
                let sha = &y[3..];
                let tur = {
                    let d = self.durum.lock().unwrap();
                    d.hazir.contains(sha).then(|| d.yayin.as_ref().and_then(|y| y.dosyalar.get(sha)).map(|b| b.tur.clone())).flatten()
                };
                match tur {
                    Some(t) => web::dosya(&istek, &self.dizin.join("dosyalar").join(sha), &t, true),
                    None => web::hata(404, "yok"),
                }
            }
            _ => web::hata(404, "yok"),
        };
        let _ = web::govde(&mut istek, 0);
        let _ = istek.respond(yanit);
    }

    fn paket_istegi(&self, istek: Request) {
        let (yol, _) = web::ayir(istek.url());
        let yanit = (|| {
            let govde = yol.strip_prefix("/p/")?;
            let (sha, ic) = govde.split_once('/').unwrap_or((govde, ""));
            if !self.durum.lock().unwrap().hazir.contains(sha) {
                return None;
            }
            let ic = if ic.is_empty() || ic.ends_with('/') { format!("{ic}index.html") } else { ic.to_string() };
            let goreli = Path::new(&ic);
            if goreli.components().any(|c| !matches!(c, Component::Normal(_))) {
                return None;
            }
            let dosya = self.dizin.join("paketler").join(sha).join(goreli);
            Some(web::dosya(&istek, &dosya, mime(&ic), false))
        })()
        .unwrap_or_else(|| web::hata(404, "yok"));
        let _ = istek.respond(yanit);
    }

    fn oynatma_durumu(&self) -> Value {
        let simdi = simdi_ms();
        let mut d = self.durum.lock().unwrap();
        let g = &mut d.gecici;
        if g.mesaj.as_ref().is_some_and(|m| suresi_gecti(m.2, simdi)) {
            g.mesaj = None;
        }
        if g.adres.as_ref().is_some_and(|m| suresi_gecti(m.1, simdi)) {
            g.adres = None;
        }
        if g.liste.as_ref().is_some_and(|m| suresi_gecti(m.1, simdi)) {
            g.liste = None;
        }
        if g.karart.is_some_and(|b| suresi_gecti(b, simdi)) {
            g.karart = None;
        }
        let Some(ayar) = d.ayar.clone() else {
            return json!({ "eslesmis": false, "ad": bilgisayar_adi(), "ip": crate::sunucu::yerel_ip() });
        };
        let durum_metni = [&d.ag, &d.bulut, &d.indirme].iter().filter(|s| !s.is_empty()).map(|s| s.as_str()).collect::<Vec<_>>().join(" · ");
        let Some(y) = d.yayin.as_ref() else {
            return json!({ "eslesmis": true, "ad": ayar.ad, "tarayici": ayar.tarayici, "yayin": 0, "durum": durum_metni, "yenile": d.yenile });
        };
        let grup = y.cihaz_grubu(&ayar.id, &ayar.grup);
        let liste_id = d.gecici.liste.as_ref().map(|l| l.0.clone()).unwrap_or_else(|| y.liste_kimligi(&grup));
        let paket_koku = format!("http://127.0.0.1:{}", OYNATICI_PORTU + 1);
        let ogeler: Vec<Value> = y
            .liste(&liste_id)
            .map(|l| {
                l.ogeler
                    .iter()
                    .filter(|o| o.tur == Tur::Adres || d.hazir.contains(&o.dosya))
                    .map(|o| {
                        let src = match o.tur {
                            Tur::Adres => o.adres.clone(),
                            Tur::Paket => format!("{paket_koku}/p/{}/", o.dosya),
                            _ => format!("/d/{}", o.dosya),
                        };
                        json!({
                            "id": o.id, "tur": o.tur, "src": src, "sure": o.sure, "ses": o.ses,
                            "baslangic": o.baslangic, "bitis": o.bitis, "gunler": o.gunler,
                            "saat_bas": o.saat_bas, "saat_bit": o.saat_bit,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let g = &d.gecici;
        json!({
            "eslesmis": true,
            "ad": ayar.ad,
            "tarayici": ayar.tarayici,
            "yayin": y.surum,
            "liste": liste_id,
            "ogeler": ogeler,
            "kapali_bas": y.kapali_bas,
            "kapali_bit": y.kapali_bit,
            "mesaj": g.mesaj.as_ref().map(|m| json!({ "metin": m.0, "tam": m.1 })),
            "adres": g.adres.as_ref().map(|a| a.0.clone()),
            "karart": g.karart.is_some(),
            "yenile": d.yenile,
            "eksik": d.eksik,
            "durum": durum_metni,
        })
    }
}

fn yayini_ac(ayar: &CihazAyari, z: &Zarf) -> Result<Yayin, String> {
    kripto::muhur_ac(z, &ayar.kod.acik_anahtar()?, &ayar.kod.anahtar()?, "yayin", &ayar.kod.k, "yayin")
}

/// HTML paketini açar: yalnızca paket kökünün altındaki dosyalar, dizin dışına çıkmadan.
fn paketi_ac(zip_yolu: &Path, hedef: &Path) -> Result<(), String> {
    let kok = crate::sunucu::paket_kokunu_bul(zip_yolu)?;
    let gecici = hedef.with_extension("aciliyor");
    let _ = std::fs::remove_dir_all(&gecici);
    let _ = std::fs::remove_dir_all(hedef);
    let mut a = zip::ZipArchive::new(std::fs::File::open(zip_yolu).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut toplam = 0u64;
    for i in 0..a.len() {
        let mut f = a.by_index(i).map_err(|e| e.to_string())?;
        let Some(ad) = crate::sunucu::zip_adi(f.name()) else { continue };
        let Some(goreli) = ad.strip_prefix(kok.as_str()) else { continue };
        if f.is_dir() || goreli.is_empty() || goreli.ends_with('/') {
            continue;
        }
        let goreli = Path::new(goreli);
        if goreli.components().any(|c| !matches!(c, Component::Normal(_))) {
            continue;
        }
        let yol = gecici.join(goreli);
        if let Some(ust) = yol.parent() {
            std::fs::create_dir_all(ust).map_err(|e| e.to_string())?;
        }
        let mut cikti = std::fs::File::create(&yol).map_err(|e| e.to_string())?;
        // Zip bombasına karşı: açılmış boyut en fazla 4 GB.
        let mut sinirli = (&mut f).take(4 * 1024 * 1024 * 1024 - toplam);
        toplam += std::io::copy(&mut sinirli, &mut cikti).map_err(|e| e.to_string())?;
        if toplam >= 4 * 1024 * 1024 * 1024 {
            return Err("paket açılınca çok büyük".into());
        }
    }
    std::fs::write(gecici.join(".tamam"), b"").map_err(|e| e.to_string())?;
    std::fs::rename(&gecici, hedef).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- Kiosk tarayıcı

/// Oynatıcıyı tam ekran tarayıcıda açar, kapanırsa yeniden açar.
/// `zorla`: ayardaki "tarayıcı" seçeneğine bakmadan aç (kiosk ekranında `cage` içinde).
pub fn tarayici(zorla: bool) -> Result<(), String> {
    let adres = format!("http://127.0.0.1:{OYNATICI_PORTU}/");
    let ajan = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
    let mut bekleme = 0;
    loop {
        match ajan.get(&format!("{adres}api/oynat")).call().ok().and_then(|r| r.into_json::<Value>().ok()) {
            Some(v) => {
                // Masaüstü oturumunda yalnızca eşleştirilmiş ve "tarayıcı" açık cihazda tam ekran açılır:
                // paketi kurulu ama eşleştirilmemiş bir bilgisayar kullanıcıyı kilitlemesin.
                let acik = v["eslesmis"].as_bool() == Some(true) && v["tarayici"].as_bool().unwrap_or(true);
                if zorla || acik {
                    break;
                }
                return Ok(());
            }
            None if !zorla && bekleme >= 120 => return Err("KilitX Pano cihaz servisi çalışmıyor".into()),
            None => {}
        }
        bekleme += 2;
        std::thread::sleep(Duration::from_secs(2));
    }
    let (program, argumanlar) = tarayici_bul(&adres).ok_or("Chromium, Chrome, Edge ya da Firefox bulunamadı")?;
    println!("Tarayıcı: {}", program.display());
    loop {
        let baslangic = std::time::Instant::now();
        match std::process::Command::new(&program).args(&argumanlar).status() {
            Ok(s) => eprintln!("Tarayıcı kapandı ({s}); yeniden açılıyor"),
            Err(e) => eprintln!("Tarayıcı açılamadı: {e}"),
        }
        // Hemen kapanıyorsa makineyi yormasın.
        let bekle = if baslangic.elapsed() < Duration::from_secs(10) { 10 } else { 2 };
        std::thread::sleep(Duration::from_secs(bekle));
    }
}

fn tarayici_bul(adres: &str) -> Option<(PathBuf, Vec<String>)> {
    let profil = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("kilitx-pano").join("tarayici");
    let chromium = |p: PathBuf| {
        let a = vec![
            "--kiosk".to_string(),
            "--noerrdialogs".into(),
            "--disable-infobars".into(),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-session-crashed-bubble".into(),
            "--disable-features=Translate,TranslateUI".into(),
            "--autoplay-policy=no-user-gesture-required".into(),
            "--check-for-update-interval=31536000".into(),
            "--overscroll-history-navigation=0".into(),
            "--disable-pinch".into(),
            "--password-store=basic".into(),
            "--ozone-platform-hint=auto".into(),
            "--incognito".into(),
            format!("--user-data-dir={}", profil.display()),
            adres.to_string(),
        ];
        (p, a)
    };
    let mut adaylar: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        for kok in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(k) = std::env::var_os(kok) {
                let k = PathBuf::from(k);
                adaylar.push(k.join("Microsoft\\Edge\\Application\\msedge.exe"));
                adaylar.push(k.join("Google\\Chrome\\Application\\chrome.exe"));
                adaylar.push(k.join("Chromium\\Application\\chrome.exe"));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let yollar = std::env::var_os("PATH").unwrap_or_default();
        for ad in ["chromium", "chromium-browser", "google-chrome", "google-chrome-stable", "microsoft-edge", "brave-browser"] {
            adaylar.extend(std::env::split_paths(&yollar).map(|d| d.join(ad)));
        }
    }
    if let Some(p) = adaylar.into_iter().find(|p| p.is_file()) {
        return Some(chromium(p));
    }
    // Son çare Firefox: kiosk çalışır, sesli video otomatik başlamayabilir.
    #[cfg(not(windows))]
    let ff: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join("firefox")).collect();
    #[cfg(windows)]
    let ff: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|k| PathBuf::from(k).join("Mozilla Firefox\\firefox.exe"))
        .collect();
    ff.into_iter().find(|p| p.is_file()).map(|p| (p, vec!["--kiosk".into(), "--private-window".into(), adres.into()]))
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn eslestirme_sayfasi_eslestirir_ve_kapanir() {
        let dizin = std::env::temp_dir().join(format!("pano-eslestirme-{}", kripto::yeni_kimlik()));
        std::fs::create_dir_all(&dizin).unwrap();
        let kod = KanalKodu { k: kripto::yeni_kimlik(), a: kripto::b64(&[1; 32]), p: kripto::b64(&[2; 32]), s: String::new(), f: String::new() };
        let d2 = dizin.clone();
        let t = std::thread::spawn(move || eslestirme_sayfasi(&d2, "127.0.0.1:17894", "TV-1"));
        std::thread::sleep(Duration::from_millis(300));
        let sayfa = ureq::get("http://127.0.0.1:17894/").call().unwrap().into_string().unwrap();
        assert!(sayfa.contains("value=\"TV-1\""));
        assert!(ureq::post("http://127.0.0.1:17894/eslestir").send_json(json!({"kod": "PANO1:bozuk"})).is_err());
        ureq::post("http://127.0.0.1:17894/eslestir").send_json(json!({"kod": kod.metin(), "ad": "Kantin", "grup": "kantin"})).unwrap();
        t.join().unwrap().unwrap();
        let a = ayar_oku(&dizin).unwrap();
        assert_eq!((a.ad.as_str(), a.grup.as_str(), a.kod.k.as_str()), ("Kantin", "kantin", kod.k.as_str()));
        let _ = std::fs::remove_dir_all(&dizin);
    }

    #[test]
    fn firebase_adresi_yayindan_alinir() {
        let kod = KanalKodu { k: kripto::yeni_kimlik(), a: String::new(), p: String::new(), s: "http://10.0.0.5:7890".into(), f: String::new() };
        let ayar = CihazAyari { kod, id: "c".into(), ad: "e".into(), grup: String::new(), tarayici: true };
        let yeni = "okul-default-rtdb.europe-west1.firebasedatabase.app".to_string();
        let mut y = Yayin { firebase: Some(yeni.clone()), ..Default::default() };
        let a = firebase_guncel(&ayar, &y).unwrap();
        assert_eq!(a.kod.f, yeni);
        // Aynı adres, eski sunucunun yayını, geçersiz adres: değişiklik yok.
        assert!(firebase_guncel(&a, &y).is_none());
        y.firebase = None;
        assert!(firebase_guncel(&ayar, &y).is_none());
        y.firebase = Some("kotu.example.com".into());
        assert!(firebase_guncel(&ayar, &y).is_none());
        // Kapatma: yerel ağ adresi varsa uygulanır, yoksa ekran yolsuz kalmasın diye uygulanmaz.
        y.firebase = Some(String::new());
        assert_eq!(firebase_guncel(&a, &y).unwrap().kod.f, "");
        let mut yalniz_bulut = a.clone();
        yalniz_bulut.kod.s.clear();
        assert!(firebase_guncel(&yalniz_bulut, &y).is_none());
    }

    #[test]
    fn paket_dizin_disina_cikmaz() {
        let dizin = std::env::temp_dir().join(format!("pano-cihaz-{}", hex::encode(kripto::rastgele::<4>())));
        std::fs::create_dir_all(&dizin).unwrap();
        let zip_yolu = dizin.join("p.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_yolu).unwrap());
        let s = zip::write::SimpleFileOptions::default();
        z.start_file("index.html", s).unwrap();
        z.write_all(b"<p>x</p>").unwrap();
        z.start_file("css/a.css", s).unwrap();
        z.write_all(b"p{}").unwrap();
        z.start_file("../kacak.txt", s).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        let hedef = dizin.join("paketler").join("abc");
        std::fs::create_dir_all(hedef.parent().unwrap()).unwrap();
        paketi_ac(&zip_yolu, &hedef).unwrap();
        assert!(hedef.join("index.html").is_file());
        assert!(hedef.join("css/a.css").is_file());
        assert!(!dizin.join("paketler/kacak.txt").exists());
        assert!(!dizin.join("kacak.txt").exists());
        std::fs::remove_dir_all(&dizin).unwrap();
    }

    #[test]
    fn eslestirme_kimligi_korur() {
        let dizin = std::env::temp_dir().join(format!("pano-esles-{}", hex::encode(kripto::rastgele::<4>())));
        let kod = KanalKodu {
            k: kripto::yeni_kimlik(),
            a: kripto::b64(&[1; 32]),
            p: kripto::b64(&[2; 32]),
            s: "http://10.0.0.5:7890".into(),
            f: String::new(),
        };
        let a = eslestir(&dizin, &kod.metin(), Some("Koridor".into()), None, None).unwrap();
        let b = eslestir(&dizin, &kod.metin(), None, Some("giris".into()), Some(false)).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(b.ad, "Koridor");
        assert_eq!(b.grup, "giris");
        assert!(!b.tarayici);
        // ayarla kodu ve kimliği korur, yalnızca verilenleri değiştirir.
        let c = ayarla(&dizin, None, Some("koridor".into()), Some(true)).unwrap();
        assert_eq!((c.id.as_str(), c.ad.as_str(), c.grup.as_str(), c.tarayici), (a.id.as_str(), "Koridor", "koridor", true));
        assert_eq!(c.kod.k, kod.k);
        assert!(ayarla(&dizin.join("yok"), None, None, None).is_err());
        std::fs::remove_dir_all(&dizin).unwrap();
    }
}
