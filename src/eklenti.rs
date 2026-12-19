//! KilitX eklentisi olarak kurulum.
//!
//! KilitX yönetim panelinin **🧩 Eklentiler** penceresi Pano'yu öğrenci bilgisayarlarına uzaktan kurar:
//! panel sürümü GitHub'dan indirip bu deponun imzasıyla doğrular, bilgisayardaki KilitX servisi imzayı
//! yeniden denetleyip kurar. Bu modül o sözleşmenin Pano tarafıdır:
//!
//! - `imzala`: sürümdeki `SHA256SUMS.txt` için `SHA256SUMS.txt.sig` (Ed25519, ham 64 bayt). Anahtar
//!   GitHub deposunda `PANO_IMZA_ANAHTARI` gizli değeridir; açık yarısı KilitX'in eklenti kataloğundadır.
//! - `durum`: kurulu sürüm, eşleştirme ve tam ekran (kiosk) durumu, JSON. KilitX servisi bunu okuyup
//!   panele bildirir; panel kiosk bilgisayarlarını ayrı gösterir.
//! - `kur` / `kaldir` (Windows): servis görevleri ve güvenlik duvarı kuralı. Linux'ta .deb paketi yapar.

use std::path::Path;

use serde::Serialize;

use crate::kripto;

/// KilitX'in eklenti kataloğundaki kimlik; imza bağlamına girer.
pub const EKLENTI_KIMLIGI: &str = "kilitx-pano";

/// İmzalanan metin. KilitX tarafındaki `kilitx_common::eklenti::imza_mesaji` ile aynı olmalı.
pub fn imza_mesaji(liste: &[u8]) -> Vec<u8> {
    let mut m = format!("kilitx eklenti imzasi v1|{EKLENTI_KIMLIGI}|").into_bytes();
    m.extend_from_slice(liste);
    m
}

/// Yeni imza anahtarı üretir: gizli yarı (PKCS#8, base64) dosyaya, açık yarı Rust dizisi olarak ekrana.
pub fn anahtar_uret(dosya: &Path) -> Result<(), String> {
    if dosya.exists() {
        return Err(format!("{} zaten var; üzerine yazılmaz", dosya.display()));
    }
    let (imzaci, pkcs8) = kripto::Imzaci::yeni();
    std::fs::write(dosya, kripto::b64(&pkcs8)).map_err(|e| e.to_string())?;
    crate::sunucu::gizli_yap(dosya);
    let acik: Vec<String> = imzaci.acik_anahtar().iter().map(|b| format!("0x{b:02x}")).collect();
    println!("Gizli anahtar: {} (GitHub'da PANO_IMZA_ANAHTARI olarak saklayın)", dosya.display());
    println!("Açık anahtar (KilitX eklenti kataloğu): [{}]", acik.join(", "));
    Ok(())
}

/// `liste` dosyasını `PANO_IMZA_ANAHTARI` ortam değişkenindeki anahtarla imzalar; `<liste>.sig` yazar.
pub fn imzala(liste: &Path) -> Result<(), String> {
    let anahtar = std::env::var("PANO_IMZA_ANAHTARI").map_err(|_| "PANO_IMZA_ANAHTARI ortam değişkeni yok")?;
    let imzaci = kripto::Imzaci::yukle(&kripto::b64_coz(&anahtar)?)?;
    let veri = std::fs::read(liste).map_err(|e| format!("{}: {e}", liste.display()))?;
    let imza = imzaci.imzala_ham(&imza_mesaji(&veri));
    let mut cikti = liste.as_os_str().to_owned();
    cikti.push(".sig");
    std::fs::write(&cikti, imza).map_err(|e| e.to_string())?;
    println!("İmzalandı: {}", Path::new(&cikti).display());
    Ok(())
}

#[derive(Serialize)]
struct Durum {
    surum: &'static str,
    eslesmis: bool,
    /// Bu bilgisayar pano ekranı olarak tam ekran gösteriyor (kiosk).
    tam_ekran: bool,
    ad: String,
    grup: String,
}

/// KilitX servisinin okuduğu durum (tek satır JSON).
pub fn durum(cihaz_dizini: &Path) {
    let ayar = crate::cihaz::ayar_oku(cihaz_dizini);
    let d = Durum {
        surum: crate::model::SURUM,
        eslesmis: ayar.is_some(),
        tam_ekran: ayar.as_ref().is_some_and(|a| a.tarayici),
        ad: ayar.as_ref().map(|a| a.ad.clone()).unwrap_or_default(),
        grup: ayar.as_ref().map(|a| a.grup.clone()).unwrap_or_default(),
    };
    println!("{}", serde_json::to_string(&d).expect("json"));
}

// ---------------------------------------------------------------- Windows kurulumu

#[cfg(windows)]
mod win {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    const PENCERESIZ: u32 = 0x0800_0000;
    pub const GOREV_CIHAZ: &str = "KilitX Pano Cihaz";
    pub const GOREV_EKRAN: &str = "KilitX Pano Ekran";
    pub const GOREV_SUNUCU: &str = "KilitX Pano Sunucu";
    const KURAL: &str = "KilitX Pano Sunucu";

    fn calistir(program: &str, args: &[&str]) -> Result<(), String> {
        let out = Command::new(program).args(args).creation_flags(PENCERESIZ).output().map_err(|e| format!("{program}: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let mut m = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if m.is_empty() {
                m = String::from_utf8_lossy(&out.stdout).trim().to_string();
            }
            Err(format!("{program}: {m}"))
        }
    }

    fn xml(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    /// Görev XML'i. `sistem`: açılışta SYSTEM olarak; değilse her kullanıcının oturumunda.
    fn gorev_xml(aciklama: &str, komut: &str, argumanlar: &str, sistem: bool) -> String {
        let (tetik, kisi) = if sistem {
            ("<BootTrigger><Enabled>true</Enabled></BootTrigger>", "<UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel>")
        } else {
            ("<LogonTrigger><Enabled>true</Enabled></LogonTrigger>", "<GroupId>S-1-5-32-545</GroupId><RunLevel>LeastPrivilege</RunLevel>")
        };
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{}</Description></RegistrationInfo>
  <Triggers>{tetik}</Triggers>
  <Principals><Principal id="Author">{kisi}</Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command><Arguments>{}</Arguments></Exec></Actions>
</Task>
"#,
            xml(aciklama),
            xml(komut),
            xml(argumanlar)
        )
    }

    fn gorev_kaydet(ad: &str, xml_metni: &str) -> Result<(), String> {
        // schtasks /XML, UTF-16 (BOM'lu) dosya ister.
        let mut b = vec![0xff, 0xfe];
        for u in xml_metni.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        let yol = std::env::temp_dir().join(format!("kilitx-pano-{}.xml", ad.replace(' ', "-")));
        std::fs::write(&yol, b).map_err(|e| e.to_string())?;
        let s = calistir("schtasks", &["/Create", "/TN", ad, "/XML", &yol.to_string_lossy(), "/F"]);
        let _ = std::fs::remove_file(&yol);
        s
    }

    pub fn kur(exe: &Path, veri: &Path, sunucu: bool) -> Result<(), String> {
        std::fs::create_dir_all(veri).map_err(|e| format!("{}: {e}", veri.display()))?;
        // Kanal anahtarı bu klasörde: öğrenci hesapları okuyamasın (yalnızca SYSTEM ve Yöneticiler).
        calistir("icacls", &[&veri.to_string_lossy(), "/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F"])?;
        let exe_s = exe.to_string_lossy().to_string();
        gorev_kaydet(GOREV_CIHAZ, &gorev_xml("KilitX Pano: içerik eşitleme ve yerel oynatıcı", &exe_s, "cihaz", true))?;
        // Oturumda tam ekran tarayıcı; konsol penceresi görünmesin.
        let ps = format!("-NoProfile -WindowStyle Hidden -Command \"& '{}' tarayici\"", exe_s.replace('\'', "''"));
        gorev_kaydet(GOREV_EKRAN, &gorev_xml("KilitX Pano: tam ekran pano", "powershell.exe", &ps, false))?;
        let _ = calistir("schtasks", &["/End", "/TN", GOREV_CIHAZ]);
        calistir("schtasks", &["/Run", "/TN", GOREV_CIHAZ])?;
        if sunucu {
            gorev_kaydet(GOREV_SUNUCU, &gorev_xml("KilitX Pano sunucusu (web paneli)", &exe_s, "sunucu", true))?;
            let _ = calistir("netsh", &["advfirewall", "firewall", "delete", "rule", &format!("name={KURAL}")]);
            calistir(
                "netsh",
                &["advfirewall", "firewall", "add", "rule", &format!("name={KURAL}"), "dir=in", "action=allow", "protocol=TCP", "localport=7890", "profile=private,domain"],
            )?;
            let _ = calistir("schtasks", &["/End", "/TN", GOREV_SUNUCU]);
            calistir("schtasks", &["/Run", "/TN", GOREV_SUNUCU])?;
        }
        Ok(())
    }

    pub fn kaldir() {
        for g in [GOREV_EKRAN, GOREV_CIHAZ, GOREV_SUNUCU] {
            let _ = calistir("schtasks", &["/End", "/TN", g]);
            let _ = calistir("schtasks", &["/Delete", "/TN", g, "/F"]);
        }
        let _ = calistir("netsh", &["advfirewall", "firewall", "delete", "rule", &format!("name={KURAL}")]);
        // Kendisi dışındaki kilitx-pano süreçleri (cihaz, sunucu, tarayıcı bekçisi).
        let pid = format!("PID ne {}", std::process::id());
        let _ = calistir("taskkill", &["/F", "/IM", "kilitx-pano.exe", "/FI", &pid]);
    }
}

/// Windows: görevleri kaydeder ve cihaz ajanını başlatır (yönetici ya da SYSTEM olarak).
pub fn kur(veri_koku: &Path, sunucu: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        win::kur(&exe, veri_koku, sunucu)?;
        println!("Kuruldu: {}", exe.display());
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (veri_koku, sunucu);
        Err("Linux'ta paketi kurun: sudo apt install ./kilitx-pano_amd64.deb".into())
    }
}

/// Windows: görevleri ve güvenlik duvarı kuralını kaldırır (veriler kalır).
pub fn kaldir() -> Result<(), String> {
    #[cfg(windows)]
    {
        win::kaldir();
        println!("Görevler kaldırıldı.");
        Ok(())
    }
    #[cfg(not(windows))]
    Err("Linux'ta paketi kaldırın: sudo apt purge kilitx-pano".into())
}

#[cfg(test)]
mod testler {
    use super::*;

    /// KilitX tarafındaki testle aynı vektör: iki taraf aynı metni imzalayıp doğrulamalı.
    #[test]
    fn imza_mesaji_sabit() {
        assert_eq!(imza_mesaji(b"abc"), b"kilitx eklenti imzasi v1|kilitx-pano|abc".to_vec());
    }
}
