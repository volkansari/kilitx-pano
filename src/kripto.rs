//! Şifreleme ve imza.
//!
//! Yerel ağdan da Firebase'den de gelen her yayın ve komut aynı biçimdedir:
//!
//! - **İmza (Ed25519):** sunucu, yayını ve komutları kendi gizli anahtarıyla imzalar. Cihazlar yalnızca açık
//!   anahtarı bilir; ele geçirilen bir cihazdan başka cihazlara içerik gönderilemez.
//! - **Zarf (ChaCha20-Poly1305):** imzalı içerik kanal anahtarıyla şifrelenir. Firebase yalnızca bir posta
//!   kutusudur, ne gösterildiğini göremez. Biçim KilitX'in mobil bulutuyla aynıdır (`k`, `n`, `v`).
//! - **AAD:** `pano1|<tür>|<kanal>|<kimlik>`; bir kayıt başka bir yere taşınamaz.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const ZARF_SURUMU: &str = "pano1";

pub fn b64(b: &[u8]) -> String {
    STANDARD.encode(b)
}
pub fn b64_coz(s: &str) -> Result<Vec<u8>, String> {
    STANDARD.decode(s.trim()).map_err(|e| format!("base64: {e}"))
}
pub fn b64url(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}
pub fn b64url_coz(s: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD.decode(s.trim().trim_end_matches('=')).map_err(|e| format!("base64: {e}"))
}

pub fn rastgele<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).expect("rastgele sayı");
    b
}

/// 22 karakterlik (128 bit) rastgele kimlik; Firebase yolunda kullanılır.
pub fn yeni_kimlik() -> String {
    b64url(&rastgele::<16>())
}

pub fn sha256(b: &[u8]) -> [u8; 32] {
    let d = ring::digest::digest(&ring::digest::SHA256, b);
    let mut o = [0u8; 32];
    o.copy_from_slice(d.as_ref());
    o
}

pub fn sha256_hex(b: &[u8]) -> String {
    hex::encode(sha256(b))
}

/// Dosyanın SHA-256 özeti (büyük dosyalar belleğe alınmadan).
pub fn dosya_ozeti(yol: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(yol)?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(hex::encode(ctx.finish().as_ref()))
}

/// Yerel ağda cihazların sunucudan okurken gösterdiği belirteç (kanal anahtarından türetilir).
pub fn okuma_belirteci(anahtar: &[u8; 32]) -> String {
    let mut v = b"kilitx-pano-okuma|".to_vec();
    v.extend_from_slice(anahtar);
    sha256_hex(&v)
}

pub fn aad(tur: &str, kanal: &str, kimlik: &str) -> String {
    format!("{ZARF_SURUMU}|{tur}|{kanal}|{kimlik}")
}

/// Şifreli kayıt (KilitX mobil bulutuyla aynı alan adları).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Zarf {
    pub k: String,
    pub n: String,
    pub v: String,
}

impl Zarf {
    pub fn kapat(anahtar: &[u8; 32], aad: &str, duz: &[u8]) -> Zarf {
        let nonce = rastgele::<12>();
        let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, anahtar).expect("anahtar uzunluğu"));
        let mut veri = duz.to_vec();
        k.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad.as_bytes()), &mut veri)
            .expect("şifreleme");
        Zarf { k: ZARF_SURUMU.into(), n: b64(&nonce), v: b64(&veri) }
    }

    pub fn ac(&self, anahtar: &[u8; 32], aad: &str) -> Result<Vec<u8>, String> {
        if self.k != ZARF_SURUMU {
            return Err(format!("bilinmeyen zarf sürümü: {}", self.k));
        }
        let nonce = b64_coz(&self.n)?;
        let nonce = Nonce::try_assume_unique_for_key(&nonce).map_err(|_| "geçersiz nonce".to_string())?;
        let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, anahtar).expect("anahtar uzunluğu"));
        let mut buf = b64_coz(&self.v)?;
        let duz = k
            .open_in_place(nonce, Aad::from(aad.as_bytes()), &mut buf)
            .map_err(|_| "doğrulanamadı (anahtar yanlış ya da veri değiştirilmiş)".to_string())?;
        Ok(duz.to_vec())
    }
}

/// İmzalı içerik: `v` JSON metni, `i` imzası. İmza bağlamı türü de kapsar (komut yayın yerine geçemez).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Imzali {
    pub v: String,
    pub i: String,
}

fn imza_girdisi(tur: &str, kanal: &str, v: &str) -> Vec<u8> {
    format!("kilitx-pano imza v1|{tur}|{kanal}|").into_bytes().into_iter().chain(v.bytes()).collect()
}

pub struct Imzaci {
    cift: Ed25519KeyPair,
}

impl Imzaci {
    /// Yeni anahtar; PKCS#8 baytlarıyla birlikte (saklamak için).
    pub fn yeni() -> (Imzaci, Vec<u8>) {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("anahtar üretimi");
        let cift = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("anahtar");
        (Imzaci { cift }, pkcs8.as_ref().to_vec())
    }

    pub fn yukle(pkcs8: &[u8]) -> Result<Imzaci, String> {
        Ed25519KeyPair::from_pkcs8(pkcs8).map(|cift| Imzaci { cift }).map_err(|e| format!("imza anahtarı: {e}"))
    }

    pub fn acik_anahtar(&self) -> Vec<u8> {
        self.cift.public_key().as_ref().to_vec()
    }

    /// Ham Ed25519 imzası (64 bayt).
    pub fn imzala_ham(&self, mesaj: &[u8]) -> Vec<u8> {
        self.cift.sign(mesaj).as_ref().to_vec()
    }

    pub fn imzala<T: Serialize>(&self, tur: &str, kanal: &str, deger: &T) -> Imzali {
        let v = serde_json::to_string(deger).expect("json");
        let i = self.cift.sign(&imza_girdisi(tur, kanal, &v));
        Imzali { v, i: b64(i.as_ref()) }
    }
}

impl Imzali {
    pub fn dogrula<T: DeserializeOwned>(&self, acik: &[u8], tur: &str, kanal: &str) -> Result<T, String> {
        let imza = b64_coz(&self.i)?;
        UnparsedPublicKey::new(&ED25519, acik)
            .verify(&imza_girdisi(tur, kanal, &self.v), &imza)
            .map_err(|_| "imza geçersiz: içerik pano sunucusundan gelmiyor".to_string())?;
        serde_json::from_str(&self.v).map_err(|e| format!("içerik okunamadı: {e}"))
    }
}

/// İmzala ve şifrele.
pub fn muhurle<T: Serialize>(imzaci: &Imzaci, anahtar: &[u8; 32], tur: &str, kanal: &str, kimlik: &str, deger: &T) -> Zarf {
    let imzali = imzaci.imzala(tur, kanal, deger);
    Zarf::kapat(anahtar, &aad(tur, kanal, kimlik), serde_json::to_string(&imzali).expect("json").as_bytes())
}

/// Şifreyi çöz ve imzayı doğrula.
pub fn muhur_ac<T: DeserializeOwned>(
    zarf: &Zarf,
    acik: &[u8],
    anahtar: &[u8; 32],
    tur: &str,
    kanal: &str,
    kimlik: &str,
) -> Result<T, String> {
    let duz = zarf.ac(anahtar, &aad(tur, kanal, kimlik))?;
    let imzali: Imzali = serde_json::from_slice(&duz).map_err(|e| format!("zarf içeriği: {e}"))?;
    imzali.dogrula(acik, tur, kanal)
}

/// Yönetim şifresi: PBKDF2-HMAC-SHA256, `tuz$özet` (hex).
pub fn sifre_ozeti(sifre: &str) -> String {
    let tuz = rastgele::<16>();
    let mut out = [0u8; 32];
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, SIFRE_TUR, &tuz, sifre.as_bytes(), &mut out);
    format!("{}${}", hex::encode(tuz), hex::encode(out))
}

const SIFRE_TUR: std::num::NonZeroU32 = match std::num::NonZeroU32::new(120_000) {
    Some(n) => n,
    None => panic!(),
};

pub fn sifre_dogru(sifre: &str, kayit: &str) -> bool {
    let Some((tuz, ozet)) = kayit.split_once('$') else { return false };
    let (Ok(tuz), Ok(ozet)) = (hex::decode(tuz), hex::decode(ozet)) else { return false };
    ring::pbkdf2::verify(ring::pbkdf2::PBKDF2_HMAC_SHA256, SIFRE_TUR, &tuz, sifre.as_bytes(), &ozet).is_ok()
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn muhur_gidip_gelir() {
        let (imzaci, _) = Imzaci::yeni();
        let anahtar = rastgele::<32>();
        let z = muhurle(&imzaci, &anahtar, "yayin", "KANAL", "x", &vec![1, 2, 3]);
        let v: Vec<i32> = muhur_ac(&z, &imzaci.acik_anahtar(), &anahtar, "yayin", "KANAL", "x").unwrap();
        assert_eq!(v, vec![1, 2, 3]);
        // Başka kimlikle, başka türle ya da başka imzacıyla açılmaz.
        assert!(muhur_ac::<Vec<i32>>(&z, &imzaci.acik_anahtar(), &anahtar, "yayin", "KANAL", "y").is_err());
        assert!(muhur_ac::<Vec<i32>>(&z, &imzaci.acik_anahtar(), &anahtar, "komut", "KANAL", "x").is_err());
        let (baska, _) = Imzaci::yeni();
        assert!(muhur_ac::<Vec<i32>>(&z, &baska.acik_anahtar(), &anahtar, "yayin", "KANAL", "x").is_err());
    }

    #[test]
    fn imza_yeniden_yuklenir() {
        let (a, pkcs8) = Imzaci::yeni();
        let b = Imzaci::yukle(&pkcs8).unwrap();
        assert_eq!(a.acik_anahtar(), b.acik_anahtar());
    }

    #[test]
    fn sifre() {
        let k = sifre_ozeti("gizli");
        assert!(sifre_dogru("gizli", &k));
        assert!(!sifre_dogru("Gizli", &k));
        assert!(!sifre_dogru("gizli", "bozuk"));
    }

    #[test]
    fn nonce_firebase_kuralina_uyar() {
        // Firebase kuralı `n` uzunluğunu 16 karakter ister.
        let z = Zarf::kapat(&[7; 32], "a", b"b");
        assert_eq!(z.n.len(), 16);
    }
}
