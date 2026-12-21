//! Sunucu ile cihazlar arasında giden veri.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::kripto;

pub const SURUM: &str = env!("CARGO_PKG_VERSION");
/// Sunucunun yerel ağ portu (yönetim paneli ve cihazlara içerik). KilitX 7877–7882'yi kullanır.
pub const SUNUCU_PORTU: u16 = 7890;
/// Cihazın yalnızca kendi içinde açtığı oynatıcı portu; HTML paketleri ayrı kökenden bir üst porttan verilir.
pub const OYNATICI_PORTU: u16 = 7892;
/// Komutun oluşturulduktan sonra uygulandığı süre (saat farkı dahil).
pub const KOMUT_SURESI_MS: i64 = 10 * 60 * 1000;
/// Firebase'e parça parça yüklenen dosyaların parça boyutu (şifrelemeden önce).
pub const PARCA: usize = 512 * 1024;

pub fn simdi_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Sıralanabilir benzersiz kimlik: zaman + rastgele.
pub fn sirali_kimlik() -> String {
    format!("{:013}{}", simdi_ms(), hex::encode(kripto::rastgele::<3>()))
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Tur {
    Resim,
    Video,
    /// Zip içinde `index.html` olan HTML uygulaması (çevrimdışı çalışır).
    Paket,
    /// Dış web adresi (internet gerekir).
    Adres,
}

/// Oynatma listesindeki bir öğe.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Oge {
    pub id: String,
    pub tur: Tur,
    #[serde(default)]
    pub ad: String,
    /// Resim, video ve paket için dosyanın SHA-256 özeti.
    #[serde(default)]
    pub dosya: String,
    /// Adres türü için web adresi.
    #[serde(default)]
    pub adres: String,
    /// Saniye. Videoda 0: sonuna kadar.
    #[serde(default)]
    pub sure: u32,
    /// Video sesi açık.
    #[serde(default)]
    pub ses: bool,
    /// Gösterim aralığı (Unix ms); boşsa her zaman.
    #[serde(default)]
    pub baslangic: Option<i64>,
    #[serde(default)]
    pub bitis: Option<i64>,
    /// Gösterildiği günler (1 = Pazartesi … 7 = Pazar); boşsa her gün.
    #[serde(default)]
    pub gunler: Vec<u8>,
    /// Günlük saat aralığı "08:00"–"17:00"; boşsa gün boyu.
    #[serde(default)]
    pub saat_bas: String,
    #[serde(default)]
    pub saat_bit: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Liste {
    pub id: String,
    pub ad: String,
    #[serde(default)]
    pub ogeler: Vec<Oge>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DosyaBilgi {
    pub ad: String,
    pub boyut: u64,
    pub tur: String,
    /// Firebase'e parça parça yüklendiyse parça sayısı (0: yalnızca yerel ağdan iner).
    #[serde(default)]
    pub parca: u32,
}

/// Yayınlanan içeriğin tamamı. Cihazlar en büyük `surum`u uygular.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Yayin {
    pub surum: i64,
    pub listeler: Vec<Liste>,
    /// Grup adı → liste kimliği.
    #[serde(default)]
    pub gruplar: BTreeMap<String, String>,
    /// Gruba atanmamış cihazların listesi.
    #[serde(default)]
    pub varsayilan: String,
    /// Cihaz kimliği → grup (panelden atanan; cihazın kendi ayarından önce gelir).
    #[serde(default)]
    pub cihazlar: BTreeMap<String, String>,
    #[serde(default)]
    pub dosyalar: BTreeMap<String, DosyaBilgi>,
    /// Ekranın kapalı (siyah) kalacağı saatler, ör. "19:00"–"07:30"; boşsa hep açık.
    #[serde(default)]
    pub kapali_bas: String,
    #[serde(default)]
    pub kapali_bit: String,
    /// Sunucunun kullandığı Firebase veritabanı (boş: yalnızca yerel ağ). Panelde değiştirilince imzalı yayınla
    /// ekranlara gider; ekranlar kanal kodunu kendiliğinden günceller, yeniden eşleştirme gerekmez.
    /// `None`: bu alanı bilmeyen eski sunucunun yayını (ekranın ayarı değişmez).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firebase: Option<String>,
}

impl Yayin {
    pub fn cihaz_grubu(&self, cihaz: &str, yerel: &str) -> String {
        self.cihazlar.get(cihaz).cloned().unwrap_or_else(|| yerel.to_string())
    }

    pub fn liste_kimligi(&self, grup: &str) -> String {
        self.gruplar.get(grup).filter(|l| !l.is_empty()).cloned().unwrap_or_else(|| self.varsayilan.clone())
    }

    pub fn liste(&self, id: &str) -> Option<&Liste> {
        self.listeler.iter().find(|l| l.id == id)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", content = "d", rename_all = "snake_case")]
pub enum Hedef {
    Hepsi,
    Grup(String),
    Cihaz(String),
}

impl Hedef {
    pub fn kapsar(&self, cihaz: &str, grup: &str) -> bool {
        match self {
            Hedef::Hepsi => true,
            Hedef::Grup(g) => g == grup,
            Hedef::Cihaz(c) => c == cihaz,
        }
    }
}

/// Anlık komut: ekranda hemen uygulanır, yayını değiştirmez.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Is {
    /// Oynatıcı sayfasını yeniden yükle.
    Yenile,
    /// Ekranın altında (ya da tam ekran) mesaj; `sure` saniye (0: yeni komuta kadar).
    Mesaj { metin: String, #[serde(default)] tam: bool, #[serde(default)] sure: u32 },
    /// Bir web adresini tam ekran göster.
    Adres { adres: String, #[serde(default)] sure: u32 },
    /// Başka bir oynatma listesine geç (0: sonraki yayına kadar).
    Liste { liste: String, #[serde(default)] sure: u32 },
    /// Ekranı karart.
    Karart { #[serde(default)] sure: u32 },
    /// Mesajı, adresi, listeyi ve karartmayı kaldır; yayına dön.
    Normal,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Komut {
    pub id: String,
    pub zaman: i64,
    pub hedef: Hedef,
    pub is: Is,
}

/// Cihazın sunucuya bildirdiği durum.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Nabiz {
    pub id: String,
    pub ad: String,
    #[serde(default)]
    pub grup: String,
    #[serde(default)]
    pub yayin: i64,
    #[serde(default)]
    pub surum: String,
    #[serde(default)]
    pub isletim: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub liste: String,
    /// İnmesi gereken ama henüz inmemiş dosya sayısı.
    #[serde(default)]
    pub eksik: u32,
    #[serde(default)]
    pub hata: String,
    pub zaman: i64,
    /// "ag" ya da "bulut" (sunucu doldurur).
    #[serde(default)]
    pub kaynak: String,
}

/// Cihazı kanala bağlayan kod. Kanal anahtarını içerir: gizli tutulmalıdır.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KanalKodu {
    /// Kanal kimliği (Firebase yolu).
    pub k: String,
    /// Kanal anahtarı (base64).
    pub a: String,
    /// Sunucunun açık imza anahtarı (base64).
    pub p: String,
    /// Yerel ağdaki sunucu adresi, ör. http://10.0.0.5:7890 (boş olabilir).
    #[serde(default)]
    pub s: String,
    /// Firebase Realtime Database sunucu adı (boş olabilir).
    #[serde(default)]
    pub f: String,
}

const KOD_ONEKI: &str = "PANO1:";

impl KanalKodu {
    pub fn metin(&self) -> String {
        format!("{KOD_ONEKI}{}", kripto::b64url(serde_json::to_string(self).expect("json").as_bytes()))
    }

    pub fn coz(metin: &str) -> Result<KanalKodu, String> {
        let m: String = metin.chars().filter(|c| !c.is_whitespace()).collect();
        let govde = m.strip_prefix(KOD_ONEKI).ok_or("kod PANO1: ile başlamalı")?;
        let kod: KanalKodu = serde_json::from_slice(&kripto::b64url_coz(govde)?).map_err(|e| format!("kod okunamadı: {e}"))?;
        kod.anahtar()?;
        kod.acik_anahtar()?;
        if !kimlik_gecerli(&kod.k) {
            return Err("kanal kimliği geçersiz".into());
        }
        Ok(kod)
    }

    pub fn anahtar(&self) -> Result<[u8; 32], String> {
        kripto::b64_coz(&self.a)?.try_into().map_err(|_| "kanal anahtarı 32 bayt olmalı".to_string())
    }

    pub fn acik_anahtar(&self) -> Result<Vec<u8>, String> {
        let p = kripto::b64_coz(&self.p)?;
        if p.len() != 32 {
            return Err("açık anahtar 32 bayt olmalı".into());
        }
        Ok(p)
    }
}

/// Firebase yolunda kullanılan kimliklerin biçimi (kuraldaki desenle aynı).
pub fn kimlik_gecerli(s: &str) -> bool {
    (22..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Panelde yazılan Firebase adresini sunucu adına indirger. Firebase adresi değilse `None`.
pub fn firebase_sunucusu(girdi: &str) -> Option<String> {
    let s = girdi.trim().to_ascii_lowercase();
    let s = s.strip_prefix("https://").unwrap_or(&s);
    let host = s.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Some(String::new());
    }
    let ad = host.strip_suffix(".firebaseio.com").or_else(|| host.strip_suffix(".firebasedatabase.app"))?;
    let ok = host.len() <= 120 && ad.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    ok.then(|| host.to_string())
}

/// Dosya adından tür ve MIME.
pub fn dosya_turu(ad: &str) -> Option<(Tur, &'static str)> {
    let uz = ad.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    Some(match uz.as_str() {
        "png" => (Tur::Resim, "image/png"),
        "jpg" | "jpeg" => (Tur::Resim, "image/jpeg"),
        "gif" => (Tur::Resim, "image/gif"),
        "webp" => (Tur::Resim, "image/webp"),
        "svg" => (Tur::Resim, "image/svg+xml"),
        "bmp" => (Tur::Resim, "image/bmp"),
        "mp4" | "m4v" => (Tur::Video, "video/mp4"),
        "webm" => (Tur::Video, "video/webm"),
        "ogv" => (Tur::Video, "video/ogg"),
        "zip" => (Tur::Paket, "application/zip"),
        _ => return None,
    })
}

/// Paket içindeki dosyalar için MIME.
pub fn mime(yol: &str) -> &'static str {
    let uz = yol.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match uz.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        _ => dosya_turu(yol).map(|(_, m)| m).unwrap_or("application/octet-stream"),
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn kanal_kodu_gidip_gelir() {
        let k = KanalKodu {
            k: kripto::yeni_kimlik(),
            a: kripto::b64(&[1; 32]),
            p: kripto::b64(&[2; 32]),
            s: "http://10.0.0.5:7890".into(),
            f: "okul-default-rtdb.europe-west1.firebasedatabase.app".into(),
        };
        let m = k.metin();
        assert_eq!(KanalKodu::coz(&m).unwrap(), k);
        // Satır sonu ve boşlukla yapıştırılsa da okunur.
        let bolunmus = format!("{}\n  {}", &m[..20], &m[20..]);
        assert_eq!(KanalKodu::coz(&bolunmus).unwrap(), k);
        assert!(KanalKodu::coz("PANO1:bozuk").is_err());
    }

    #[test]
    fn firebase_adresi() {
        assert_eq!(
            firebase_sunucusu("https://okul-default-rtdb.europe-west1.firebasedatabase.app/").as_deref(),
            Some("okul-default-rtdb.europe-west1.firebasedatabase.app")
        );
        assert_eq!(firebase_sunucusu("okul.firebaseio.com").as_deref(), Some("okul.firebaseio.com"));
        assert_eq!(firebase_sunucusu("https://kotu.example.com"), None);
        assert_eq!(firebase_sunucusu("").as_deref(), Some(""));
    }

    #[test]
    fn hedef_ve_liste_secimi() {
        let mut y = Yayin { varsayilan: "L0".into(), ..Default::default() };
        y.gruplar.insert("koridor".into(), "L1".into());
        y.cihazlar.insert("c1".into(), "koridor".into());
        assert_eq!(y.liste_kimligi(&y.cihaz_grubu("c1", "")), "L1");
        assert_eq!(y.liste_kimligi(&y.cihaz_grubu("c2", "kantin")), "L0");
        assert!(Hedef::Grup("koridor".into()).kapsar("c1", "koridor"));
        assert!(!Hedef::Cihaz("c2".into()).kapsar("c1", "koridor"));
    }
}
