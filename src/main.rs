//! KilitX Pano: uzaktan yönetilen dijital tabela (KilitX eklentisi, ayrı kurulur).

mod cihaz;
mod firebase;
mod kripto;
mod kurallar;
mod model;
mod sunucu;
mod web;

use std::path::PathBuf;

const YARDIM: &str = "\
KilitX Pano — uzaktan yönetilen dijital tabela

Kullanım:
  kilitx-pano sunucu [--adres 0.0.0.0:7890]
        Yönetim paneli ve içerik sunucusu. Panel: http://<bu bilgisayar>:7890
  kilitx-pano kod
        Cihazları bağlamak için kanal kodunu yazdırır (sunucu bilgisayarında).
  kilitx-pano eslestir <PANO1:…> [--ad Koridor-1] [--grup koridor] [--tarayici evet|hayir]
        Bu bilgisayarı ekran olarak kanala bağlar (Linux'ta sudo ile).
  kilitx-pano cihaz
        Ekran ajanı: içeriği indirir, oynatıcıyı 127.0.0.1:7892'de verir (servis olarak çalışır).
  kilitx-pano tarayici [--zorla]
        Oynatıcıyı tam ekran tarayıcıda açar, kapanırsa yeniden açar.
  kilitx-pano kurallar [database.rules.json]
        Firebase kuralları: dosya verilirse (ör. KilitX'in bulut/database.rules.json) ona pano bölümünü
        ekleyip yazdırır; verilmezse yalnızca pano kurallarını yazdırır.
  kilitx-pano surum

Veri klasörü KILITX_PANO_DATA ortam değişkeniyle değiştirilebilir.
";

/// Veri klasörü: Windows'ta `%ProgramData%\KilitX-Pano`, Linux'ta `/var/lib/kilitx-pano`
/// (yazılamıyorsa kullanıcının veri klasörü).
fn veri_dizini(alt: &str) -> PathBuf {
    if let Some(d) = std::env::var_os("KILITX_PANO_DATA") {
        return PathBuf::from(d).join(alt);
    }
    #[cfg(windows)]
    {
        let kok = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\ProgramData"));
        kok.join("KilitX-Pano").join(alt)
    }
    #[cfg(not(windows))]
    {
        let sistem = PathBuf::from("/var/lib/kilitx-pano");
        let yazilabilir = std::fs::create_dir_all(sistem.join(alt)).is_ok()
            && std::fs::metadata(sistem.join(alt)).is_ok_and(|m| !m.permissions().readonly())
            && {
                let deneme = sistem.join(alt).join(".yazma-denemesi");
                let ok = std::fs::write(&deneme, b"").is_ok();
                let _ = std::fs::remove_file(&deneme);
                ok
            };
        if yazilabilir {
            sistem.join(alt)
        } else {
            dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("kilitx-pano").join(alt)
        }
    }
}

fn secenek(args: &[String], ad: &str) -> Option<String> {
    args.iter().position(|a| a == ad).and_then(|i| args.get(i + 1)).cloned()
}

fn calistir() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("sunucu") => {
            let adres = secenek(&args, "--adres").unwrap_or_else(|| format!("0.0.0.0:{}", model::SUNUCU_PORTU));
            sunucu::Sunucu::ac(veri_dizini("sunucu"))?.calistir(&adres)
        }
        Some("kod") => {
            let s = sunucu::Sunucu::ac(veri_dizini("sunucu"))?;
            println!("{}", s.kanal_kodu().metin());
            Ok(())
        }
        Some("cihaz") => cihaz::Cihaz::ac(veri_dizini("cihaz"))?.calistir(),
        Some("eslestir") => {
            let kod = args.get(1).filter(|k| !k.starts_with("--")).ok_or("Kanal kodu eksik: kilitx-pano eslestir PANO1:…")?;
            let tarayici = match secenek(&args, "--tarayici").as_deref() {
                None => None,
                Some("evet" | "e" | "1" | "true") => Some(true),
                Some("hayir" | "hayır" | "h" | "0" | "false") => Some(false),
                Some(d) => return Err(format!("--tarayici evet ya da hayir olmalı: {d}")),
            };
            let dizin = veri_dizini("cihaz");
            let a = cihaz::eslestir(&dizin, kod, secenek(&args, "--ad"), secenek(&args, "--grup"), tarayici)?;
            println!("Eşleştirildi: {} (kimlik {}), kanal {}", a.ad, a.id, a.kod.k);
            println!("Ayar: {}", cihaz::ayar_yolu(&dizin).display());
            if !a.kod.s.is_empty() {
                println!("Yerel ağ sunucusu: {}", a.kod.s);
            }
            if !a.kod.f.is_empty() {
                println!("Firebase: {}", a.kod.f);
            }
            Ok(())
        }
        Some("kurallar") => {
            match args.get(1) {
                None => print!("{}", kurallar::yalniz()),
                Some(yol) => {
                    let ana = std::fs::read_to_string(yol).map_err(|e| format!("{yol}: {e}"))?;
                    println!("{}", kurallar::birlestir(&ana)?);
                }
            }
            Ok(())
        }
        Some("tarayici" | "tarayıcı") => cihaz::tarayici(args.iter().any(|a| a == "--zorla")),
        Some("surum" | "sürüm" | "--version" | "-V") => {
            println!("kilitx-pano {}", model::SURUM);
            Ok(())
        }
        _ => {
            print!("{YARDIM}");
            Ok(())
        }
    }
}

fn main() {
    if let Err(e) = calistir() {
        eprintln!("Hata: {e}");
        std::process::exit(1);
    }
}
