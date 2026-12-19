//! tiny_http için küçük yardımcılar.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;
use tiny_http::{Header, Request, Response, StatusCode};

pub type Yanit = Response<Box<dyn Read + Send>>;

pub fn baslik(ad: &str, deger: &str) -> Header {
    Header::from_bytes(ad.as_bytes(), deger.as_bytes()).expect("başlık")
}

fn kutu(veri: Vec<u8>) -> Box<dyn Read + Send> {
    Box::new(std::io::Cursor::new(veri))
}

pub fn ham(kod: u16, tur: &str, veri: Vec<u8>) -> Yanit {
    let n = veri.len();
    Response::new(
        StatusCode(kod),
        vec![baslik("Content-Type", tur), baslik("Cache-Control", "no-store")],
        kutu(veri),
        Some(n),
        None,
    )
}

pub fn json<T: Serialize>(deger: &T) -> Yanit {
    ham(200, "application/json; charset=utf-8", serde_json::to_vec(deger).expect("json"))
}

pub fn metin(kod: u16, m: &str) -> Yanit {
    ham(kod, "text/plain; charset=utf-8", m.as_bytes().to_vec())
}

pub fn html(sayfa: &str) -> Yanit {
    ham(200, "text/html; charset=utf-8", sayfa.as_bytes().to_vec())
}

pub fn hata(kod: u16, m: impl AsRef<str>) -> Yanit {
    metin(kod, m.as_ref())
}

/// Dosyayı verir; video için `Range` isteklerini destekler (Chromium videoda ileri sarar).
pub fn dosya(istek: &Request, yol: &Path, tur: &str, onbellek: bool) -> Yanit {
    let Ok(mut f) = File::open(yol) else { return hata(404, "dosya yok") };
    let boyut = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut basliklar = vec![
        baslik("Content-Type", tur),
        baslik("Accept-Ranges", "bytes"),
        baslik("Cache-Control", if onbellek { "max-age=31536000, immutable" } else { "no-cache" }),
    ];
    let aralik = istek
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .and_then(|h| aralik_coz(h.value.as_str(), boyut));
    match aralik {
        Some((bas, son)) => {
            if f.seek(SeekFrom::Start(bas)).is_err() {
                return hata(416, "aralık");
            }
            let n = son - bas + 1;
            basliklar.push(baslik("Content-Range", &format!("bytes {bas}-{son}/{boyut}")));
            Response::new(StatusCode(206), basliklar, Box::new(f.take(n)) as Box<dyn Read + Send>, Some(n as usize), None)
        }
        None => Response::new(StatusCode(200), basliklar, Box::new(f) as Box<dyn Read + Send>, Some(boyut as usize), None),
    }
}

/// `bytes=a-b`, `bytes=a-`, `bytes=-n` → (başlangıç, son) dahil.
fn aralik_coz(deger: &str, boyut: u64) -> Option<(u64, u64)> {
    if boyut == 0 {
        return None;
    }
    let r = deger.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = r.split_once('-')?;
    let (bas, son) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (boyut.saturating_sub(n), boyut - 1)
    } else {
        let bas: u64 = a.parse().ok()?;
        let son = if b.is_empty() { boyut - 1 } else { b.parse::<u64>().ok()?.min(boyut - 1) };
        (bas, son)
    };
    (bas <= son && bas < boyut).then_some((bas, son))
}

/// İstek gövdesi, en fazla `sinir` bayt.
pub fn govde(istek: &mut Request, sinir: u64) -> Result<Vec<u8>, String> {
    if istek.body_length().is_some_and(|n| n as u64 > sinir) {
        return Err(format!("çok büyük (en fazla {} MB)", sinir / 1024 / 1024));
    }
    let mut v = Vec::new();
    istek.as_reader().take(sinir + 1).read_to_end(&mut v).map_err(|e| e.to_string())?;
    if v.len() as u64 > sinir {
        return Err(format!("çok büyük (en fazla {} MB)", sinir / 1024 / 1024));
    }
    Ok(v)
}

pub fn govde_json<T: serde::de::DeserializeOwned>(istek: &mut Request, sinir: u64) -> Result<T, String> {
    serde_json::from_slice(&govde(istek, sinir)?).map_err(|e| format!("geçersiz istek: {e}"))
}

/// Yol ve sorgu parametreleri.
pub fn ayir(url: &str) -> (String, Vec<(String, String)>) {
    let (yol, sorgu) = url.split_once('?').unwrap_or((url, ""));
    let params = sorgu
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (yuzde_coz(k), yuzde_coz(v))
        })
        .collect();
    (yuzde_coz(yol), params)
}

pub fn param<'a>(p: &'a [(String, String)], ad: &str) -> Option<&'a str> {
    p.iter().find(|(k, _)| k == ad).map(|(_, v)| v.as_str())
}

pub fn yuzde_coz(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn cerez<'a>(istek: &'a Request, ad: &str) -> Option<&'a str> {
    istek.headers().iter().filter(|h| h.field.equiv("Cookie")).find_map(|h| {
        h.value.as_str().split(';').find_map(|p| {
            let (k, v) = p.trim().split_once('=')?;
            (k == ad).then_some(v)
        })
    })
}

pub fn ust_bilgi<'a>(istek: &'a Request, ad: &str) -> Option<&'a str> {
    istek.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(ad)).map(|h| h.value.as_str())
}

/// Dosya adını güvenli hale getirir (dizin ve denetim karakterleri olmadan).
pub fn temiz_ad(ad: &str) -> String {
    let son = ad.rsplit(['/', '\\']).next().unwrap_or("");
    let t: String = son.chars().filter(|c| !c.is_control()).take(120).collect();
    let t = t.trim().trim_start_matches('.').to_string();
    if t.is_empty() { "dosya".into() } else { t }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn araliklar() {
        assert_eq!(aralik_coz("bytes=0-", 100), Some((0, 99)));
        assert_eq!(aralik_coz("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(aralik_coz("bytes=-10", 100), Some((90, 99)));
        assert_eq!(aralik_coz("bytes=50-500", 100), Some((50, 99)));
        assert_eq!(aralik_coz("bytes=200-", 100), None);
        assert_eq!(aralik_coz("bytes=5-1", 100), None);
    }

    #[test]
    fn url_cozme() {
        let (y, p) = ayir("/api/dosya?ad=okul%20tan%C4%B1t%C4%B1m.mp4&x=1+2");
        assert_eq!(y, "/api/dosya");
        assert_eq!(param(&p, "ad"), Some("okul tanıtım.mp4"));
        assert_eq!(param(&p, "x"), Some("1 2"));
        assert_eq!(yuzde_coz("%zz%4"), "%zz%4");
    }

    #[test]
    fn ad_temizleme() {
        assert_eq!(temiz_ad("../../etc/passwd"), "passwd");
        assert_eq!(temiz_ad("C:\\x\\afiş.png"), "afiş.png");
        assert_eq!(temiz_ad(".."), "dosya");
    }
}
