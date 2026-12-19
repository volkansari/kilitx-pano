<#
.SYNOPSIS
  KilitX Pano'yu Windows'a kurar (yönetici olarak, kilitx-pano.exe ile aynı klasörde çalıştırın).

.EXAMPLE
  # Ekran bilgisayarı (koridordaki TV'ye bağlı bilgisayar ya da laboratuvar bilgisayarı)
  powershell -ExecutionPolicy Bypass -File kur.ps1 -Kod "PANO1:..." -Ad "Koridor-1" -Grup koridor

.EXAMPLE
  # Pano sunucusu (web yönetim paneli) bu bilgisayarda çalışsın
  powershell -ExecutionPolicy Bypass -File kur.ps1 -Sunucu

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File kur.ps1 -Kaldir
#>
param(
  [string]$Kod = "",
  [string]$Ad = $env:COMPUTERNAME,
  [string]$Grup = "",
  [switch]$TarayiciYok,
  [switch]$Sunucu,
  [switch]$Kaldir
)
$ErrorActionPreference = "Stop"

$yonetici = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $yonetici) { throw "Yönetici olarak çalıştırın." }

$hedef = Join-Path $env:ProgramFiles "KilitX Pano"
$exe = Join-Path $hedef "kilitx-pano.exe"
$veri = Join-Path $env:ProgramData "KilitX-Pano"
$gorevler = @("KilitX Pano Cihaz", "KilitX Pano Ekran", "KilitX Pano Sunucu")

if ($Kaldir) {
  foreach ($g in $gorevler) { Unregister-ScheduledTask -TaskName $g -Confirm:$false -ErrorAction SilentlyContinue }
  Get-Process kilitx-pano -ErrorAction SilentlyContinue | Stop-Process -Force
  Remove-NetFirewallRule -DisplayName "KilitX Pano Sunucu" -ErrorAction SilentlyContinue
  Remove-Item -Recurse -Force $hedef -ErrorAction SilentlyContinue
  Write-Host "Kaldırıldı. Veriler $veri klasöründe duruyor; gerekmiyorsa silebilirsiniz."
  return
}

$kaynak = Join-Path $PSScriptRoot "kilitx-pano.exe"
if (-not (Test-Path $kaynak)) { throw "kilitx-pano.exe bu betikle aynı klasörde olmalı." }
New-Item -ItemType Directory -Force $hedef, $veri | Out-Null
Get-Process kilitx-pano -ErrorAction SilentlyContinue | Stop-Process -Force
Copy-Item $kaynak $exe -Force

# Kanal anahtarı bu klasörde: öğrenci hesapları okuyamasın.
icacls $veri /inheritance:r /grant:r "*S-1-5-18:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F" | Out-Null

$ayar = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) `
  -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -StartWhenAvailable
$sistem = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest

if ($Sunucu) {
  $eylem = New-ScheduledTaskAction -Execute $exe -Argument "sunucu"
  Register-ScheduledTask -TaskName "KilitX Pano Sunucu" -Action $eylem -Trigger (New-ScheduledTaskTrigger -AtStartup) `
    -Principal $sistem -Settings $ayar -Force | Out-Null
  if (-not (Get-NetFirewallRule -DisplayName "KilitX Pano Sunucu" -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule -DisplayName "KilitX Pano Sunucu" -Direction Inbound -Protocol TCP -LocalPort 7890 -Action Allow -Profile Domain, Private | Out-Null
  }
  Start-ScheduledTask -TaskName "KilitX Pano Sunucu"
  Write-Host "Sunucu çalışıyor. Paneli bu bilgisayarda açıp şifre belirleyin: http://127.0.0.1:7890"
}

if ($Kod) {
  $argumanlar = @("eslestir", $Kod, "--ad", $Ad, "--tarayici", $(if ($TarayiciYok) { "hayir" } else { "evet" }))
  if ($Grup) { $argumanlar += @("--grup", $Grup) }
  & $exe @argumanlar
  if ($LASTEXITCODE -ne 0) { throw "Eşleştirilemedi." }

  # İçerik eşitleme ve yerel oynatıcı: açılışta, oturum açılmadan.
  $eylem = New-ScheduledTaskAction -Execute $exe -Argument "cihaz"
  Register-ScheduledTask -TaskName "KilitX Pano Cihaz" -Action $eylem -Trigger (New-ScheduledTaskTrigger -AtStartup) `
    -Principal $sistem -Settings $ayar -Force | Out-Null
  Start-ScheduledTask -TaskName "KilitX Pano Cihaz"

  # Oturum açılınca tam ekran tarayıcı (Edge kiosk). Konsol penceresi görünmesin.
  $komut = "-NoProfile -WindowStyle Hidden -Command `"& '$exe' tarayici`""
  $eylem = New-ScheduledTaskAction -Execute "powershell.exe" -Argument $komut
  $kullanicilar = New-ScheduledTaskPrincipal -GroupId "S-1-5-32-545" -RunLevel Limited
  Register-ScheduledTask -TaskName "KilitX Pano Ekran" -Action $eylem -Trigger (New-ScheduledTaskTrigger -AtLogOn) `
    -Principal $kullanicilar -Settings $ayar -Force | Out-Null
  Write-Host "Ekran kuruldu: $Ad. Bir sonraki oturum açılışında pano tam ekran açılır."
  Write-Host "Bu bilgisayarda tam ekran istemiyorsanız: kur.ps1 -Kod ... -TarayiciYok"
}

if (-not $Sunucu -and -not $Kod) {
  Write-Host "Kopyalandı: $exe. Ekran için -Kod, sunucu için -Sunucu ile çalıştırın."
}
