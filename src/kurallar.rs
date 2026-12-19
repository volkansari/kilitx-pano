//! Firebase güvenlik kuralları.
//!
//! Pano ayrı bir Firebase projesinde de, KilitX'in mobil bulutuyla aynı veritabanında da çalışır. Bir
//! veritabanının tek kural dosyası olduğu için, aynı veritabanında `kilitx-pano kurallar <ana.json>` KilitX'in
//! kurallarına `pano` bölümünü ekler; KilitX'in kendi kurallarına dokunmaz.

use serde_json::Value;

pub const PANO_KURALLARI: &str = include_str!("../bulut/pano.rules.json");

/// Tek başına kullanılacak kurallar (pano için ayrı veritabanı).
pub fn yalniz() -> String {
    PANO_KURALLARI.to_string()
}

/// Var olan kural dosyasına `rules.pano` bölümünü ekler (varsa günceller).
pub fn birlestir(ana: &str) -> Result<String, String> {
    let mut ana: Value = serde_json::from_str(ana).map_err(|e| format!("kural dosyası okunamadı: {e}"))?;
    let pano: Value = serde_json::from_str(PANO_KURALLARI).expect("gömülü kurallar");
    let kurallar = ana.get_mut("rules").and_then(Value::as_object_mut).ok_or("kural dosyasında \"rules\" yok")?;
    kurallar.insert("pano".into(), pano["rules"]["pano"].clone());
    Ok(serde_json::to_string_pretty(&ana).expect("json"))
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn ana_kurallar_korunur() {
        let ana = r#"{"rules": {".read": false, "okullar": {"$sid": {".read": true}}}}"#;
        let v: Value = serde_json::from_str(&birlestir(ana).unwrap()).unwrap();
        assert_eq!(v["rules"]["okullar"]["$sid"][".read"], true);
        assert!(v["rules"]["pano"]["$kanal"]["canli"].is_object());
        assert!(birlestir("{}").is_err());
    }
}
