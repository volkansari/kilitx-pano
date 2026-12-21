//! Okulun kendi Firebase Realtime Database'ine REST erişimi (`pano/{kanal}`).
//!
//! Yerleşim (hepsi [`crate::kripto::Zarf`], şifreli):
//!
//! ```text
//! pano/{kanal}/canli/yayin              imzalı yayın (oynatma listeleri)
//! pano/{kanal}/canli/komutlar/{id}      imzalı anlık komutlar (son 10 dakika)
//! pano/{kanal}/parcalar/{özet}/{i}      dosya parçaları (512 KB)
//! pano/{kanal}/cihazlar/{cihaz}         cihazların durumu
//! ```
//!
//! Cihazlar yalnızca `canli` düğümünü canlı dinler (SSE); büyük parçalar akışa girmez.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

pub struct Rtdb {
    agent: ureq::Agent,
    taban: String,
}

fn hata(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(401 | 403, _) => {
            "Firebase erişimi reddetti: veritabanı kurallarına pano bölümü eklenmemiş olabilir (panelde Ayarlar → Firebase → güvenlik kuralları)".into()
        }
        ureq::Error::Status(k, r) => format!("Firebase HTTP {k}: {}", r.into_string().unwrap_or_default()),
        ureq::Error::Transport(t) => format!("Firebase'e bağlanılamadı: {t}"),
    }
}

impl Rtdb {
    pub fn new(host: &str, kanal: &str) -> Rtdb {
        Rtdb {
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(15))
                // Canlı akışta Firebase ~30 sn'de bir "keep-alive" gönderir.
                .timeout_read(Duration::from_secs(90))
                .timeout_write(Duration::from_secs(120))
                .build(),
            taban: format!("https://{host}/pano/{kanal}"),
        }
    }

    fn url(&self, yol: &str) -> String {
        format!("{}/{}.json", self.taban, yol.trim_matches('/'))
    }

    pub fn get<T: DeserializeOwned>(&self, yol: &str) -> Result<Option<T>, String> {
        let v: Value = self.agent.get(&self.url(yol)).call().map_err(hata)?.into_json().map_err(|e| e.to_string())?;
        if v.is_null() {
            return Ok(None);
        }
        serde_json::from_value(v).map(Some).map_err(|e| e.to_string())
    }

    /// Yalnızca alt düğüm adları.
    pub fn anahtarlar(&self, yol: &str) -> Result<Vec<String>, String> {
        let v: Value = self
            .agent
            .get(&self.url(yol))
            .query("shallow", "true")
            .call()
            .map_err(hata)?
            .into_json()
            .map_err(|e| e.to_string())?;
        Ok(v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default())
    }

    pub fn put(&self, yol: &str, deger: &impl Serialize) -> Result<(), String> {
        self.agent
            .put(&self.url(yol))
            .query("print", "silent")
            .send_json(serde_json::to_value(deger).map_err(|e| e.to_string())?)
            .map_err(hata)?;
        Ok(())
    }

    pub fn sil(&self, yol: &str) -> Result<(), String> {
        self.agent.delete(&self.url(yol)).query("print", "silent").call().map_err(hata)?;
        Ok(())
    }

    /// Canlı akış (SSE). Her `put` / `patch` olayında `olay(tür, yol, veri)`; ~30 sn'lik "keep-alive" da iletilir.
    /// Bağlantı kopunca ya da `olay` `false` döndürünce biter.
    pub fn dinle(&self, yol: &str, mut olay: impl FnMut(&str, &str, Value) -> bool) -> Result<(), String> {
        let yanit = self.agent.get(&self.url(yol)).set("Accept", "text/event-stream").call().map_err(hata)?;
        let mut tur = String::new();
        for satir in BufReader::new(yanit.into_reader()).lines() {
            let satir = satir.map_err(|e| format!("Bağlantı koptu: {e}"))?;
            if let Some(e) = satir.strip_prefix("event:") {
                tur = e.trim().to_string();
            } else if let Some(d) = satir.strip_prefix("data:") {
                match tur.as_str() {
                    "put" | "patch" => {
                        let v: Value = serde_json::from_str(d.trim()).map_err(|e| e.to_string())?;
                        let p = v["path"].as_str().unwrap_or("/").to_string();
                        if !olay(&tur, &p, v["data"].clone()) {
                            return Ok(());
                        }
                    }
                    "keep-alive" if !olay("keep-alive", "", Value::Null) => return Ok(()),
                    "cancel" => return Err("Firebase erişimi reddetti (kurallar)".into()),
                    "auth_revoked" => return Err("Firebase oturumu geçersiz".into()),
                    _ => {}
                }
            }
        }
        Err("Bağlantı kapandı".into())
    }
}

/// SSE olayını yerel ağaca uygular (`put`: yolu değiştir, `patch`: alt düğümleri birleştir).
pub fn olayi_uygula(agac: &mut Value, tur: &str, yol: &str, veri: Value) {
    let parcalar: Vec<&str> = yol.split('/').filter(|p| !p.is_empty()).collect();
    let mut dugum = &mut *agac;
    for p in &parcalar {
        if !dugum.is_object() {
            *dugum = Value::Object(Default::default());
        }
        dugum = dugum.as_object_mut().unwrap().entry(p.to_string()).or_insert(Value::Null);
    }
    match tur {
        "put" => *dugum = veri,
        "patch" => {
            if !dugum.is_object() {
                *dugum = Value::Object(Default::default());
            }
            if let Value::Object(yeni) = veri {
                let o = dugum.as_object_mut().unwrap();
                for (k, v) in yeni {
                    if v.is_null() {
                        o.remove(&k);
                    } else {
                        o.insert(k, v);
                    }
                }
            }
        }
        _ => {}
    }
    temizle(agac);
}

/// `null` yaprakları kaldırır (Firebase silinen düğümü `null` ile bildirir).
fn temizle(v: &mut Value) {
    if let Value::Object(o) = v {
        o.retain(|_, c| {
            temizle(c);
            !c.is_null() && !(c.is_object() && c.as_object().unwrap().is_empty())
        });
    }
}

#[cfg(test)]
mod testler {
    use super::*;
    use serde_json::json;

    #[test]
    fn olaylar_agaca_islenir() {
        let mut a = Value::Null;
        olayi_uygula(&mut a, "put", "/", json!({"yayin": {"k": "1"}, "komutlar": {"a": 1}}));
        olayi_uygula(&mut a, "put", "/komutlar/b", json!(2));
        olayi_uygula(&mut a, "patch", "/komutlar", json!({"a": null, "c": 3}));
        assert_eq!(a, json!({"yayin": {"k": "1"}, "komutlar": {"b": 2, "c": 3}}));
        olayi_uygula(&mut a, "put", "/komutlar", Value::Null);
        assert_eq!(a, json!({"yayin": {"k": "1"}}));
    }
}
