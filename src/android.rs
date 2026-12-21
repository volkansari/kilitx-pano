//! Android uygulamasının (android/, `com.kilitx.pano.Ajan`) çağırdığı JNI işlevleri.
//!
//! Ekran ajanı uygulamanın kendi sürecinde iş parçacıkları olarak çalışır; oynatıcı her platformdaki gibi
//! `127.0.0.1:7892`'dedir ve uygulama onu tam ekran WebView'da gösterir. Veri uygulamanın özel klasöründedir.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;

use crate::cihaz;

static CALISIYOR: AtomicBool = AtomicBool::new(false);

fn al(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn ver(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Hata metni ya da boş; panik uygulamayı düşürmesin.
fn guvenli(f: impl FnOnce() -> Result<String, String> + std::panic::UnwindSafe) -> String {
    match std::panic::catch_unwind(f) {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => format!("HATA:{e}"),
        Err(_) => "HATA:beklenmeyen hata".into(),
    }
}

/// Ajanı başlatır (süreçte bir kez). Dönüş: boş ya da `HATA:…`.
#[no_mangle]
pub extern "system" fn Java_com_kilitx_pano_Ajan_baslat<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, dizin: JString<'l>) -> jstring {
    let dizin = PathBuf::from(al(&mut env, &dizin));
    let s = guvenli(move || {
        if CALISIYOR.swap(true, Ordering::SeqCst) {
            return Ok(String::new());
        }
        let c = cihaz::Cihaz::ac(dizin).inspect_err(|_| CALISIYOR.store(false, Ordering::SeqCst))?;
        std::thread::spawn(move || {
            if let Err(e) = c.calistir() {
                eprintln!("KilitX Pano ajanı durdu: {e}");
            }
            CALISIYOR.store(false, Ordering::SeqCst);
        });
        Ok(String::new())
    });
    ver(&mut env, &s)
}

/// Kanal koduyla eşleştirir. Dönüş: boş ya da `HATA:…`.
#[no_mangle]
pub extern "system" fn Java_com_kilitx_pano_Ajan_eslestir<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    dizin: JString<'l>,
    kod: JString<'l>,
    ad: JString<'l>,
) -> jstring {
    let (dizin, kod, ad) = (PathBuf::from(al(&mut env, &dizin)), al(&mut env, &kod), al(&mut env, &ad));
    let s = guvenli(move || {
        let ad = Some(ad.trim().to_string()).filter(|a| !a.is_empty());
        cihaz::eslestir(&dizin, &kod, ad, None, Some(true)).map(|_| String::new())
    });
    ver(&mut env, &s)
}

/// Eşleştirme durumu (JSON): `{"eslesmis":…, "ad":…, "ip":…, "surum":…}`.
#[no_mangle]
pub extern "system" fn Java_com_kilitx_pano_Ajan_durum<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, dizin: JString<'l>) -> jstring {
    let dizin = PathBuf::from(al(&mut env, &dizin));
    let s = guvenli(move || {
        let a = cihaz::ayar_oku(&dizin);
        Ok(serde_json::json!({
            "eslesmis": a.is_some(),
            "ad": a.as_ref().map(|a| a.ad.clone()).unwrap_or_default(),
            "kanal": a.as_ref().map(|a| a.kod.k.clone()).unwrap_or_default(),
            "ip": crate::sunucu::yerel_ip(),
            "surum": crate::model::SURUM,
        })
        .to_string())
    });
    ver(&mut env, &s)
}

static SAYFA_ACIK: AtomicBool = AtomicBool::new(false);

/// Eşleşmemişse yerel ağda eşleştirme sayfasını açar (`:7894`, eşleşince kapanır). Dönüş: boş ya da `HATA:…`.
#[no_mangle]
pub extern "system" fn Java_com_kilitx_pano_Ajan_eslestirmeSayfasi<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    dizin: JString<'l>,
    ad: JString<'l>,
) -> jstring {
    let (dizin, ad) = (PathBuf::from(al(&mut env, &dizin)), al(&mut env, &ad));
    let s = guvenli(move || {
        if cihaz::ayar_oku(&dizin).is_some() || SAYFA_ACIK.swap(true, Ordering::SeqCst) {
            return Ok(String::new());
        }
        std::thread::spawn(move || {
            if let Err(e) = cihaz::eslestirme_sayfasi(&dizin, &format!("0.0.0.0:{}", cihaz::ESLESTIRME_PORTU), &ad) {
                eprintln!("Eşleştirme sayfası açılamadı: {e}");
            }
            SAYFA_ACIK.store(false, Ordering::SeqCst);
        });
        Ok(String::new())
    });
    ver(&mut env, &s)
}
