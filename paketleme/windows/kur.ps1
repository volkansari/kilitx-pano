<#
.SYNOPSIS
  KilitX Pano'yu Windows'a elle kurar (yönetici olarak, kilitx-pano.exe ile aynı klasörde çalıştırın).
  KilitX kullanan okullarda öğrenci bilgisayarlarına kurmak için bu betik gerekmez: KilitX yönetim
  panelindeki 🧩 Eklentiler penceresi Pano'yu uzaktan kurar.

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

if ($Kaldir) {
  if (Test-Path $exe) { & $exe kaldir }
  Get-Process kilitx-pano -ErrorAction SilentlyContinue | Stop-Process -Force
  Remove-Item -Recurse -Force $hedef -ErrorAction SilentlyContinue
  Write-Host "Kaldırıldı. Veriler $env:ProgramData\KilitX-Pano klasöründe duruyor; gerekmiyorsa silebilirsiniz."
  return
}

$kaynak = Join-Path $PSScriptRoot "kilitx-pano.exe"
if (-not (Test-Path $kaynak)) { throw "kilitx-pano.exe bu betikle aynı klasörde olmalı." }
New-Item -ItemType Directory -Force $hedef | Out-Null
Get-Process kilitx-pano -ErrorAction SilentlyContinue | Stop-Process -Force
Copy-Item $kaynak $exe -Force

if ($Kod) {
  $argumanlar = @("eslestir", $Kod, "--ad", $Ad, "--tarayici", $(if ($TarayiciYok) { "hayir" } else { "evet" }))
  if ($Grup) { $argumanlar += @("--grup", $Grup) }
  & $exe @argumanlar
  if ($LASTEXITCODE -ne 0) { throw "Eşleştirilemedi." }
}

# Görevler: açılışta ekran ajanı (SYSTEM), oturumda tam ekran tarayıcı; -Sunucu ile web paneli ve güvenlik duvarı kuralı.
$kurArg = @("kur")
if ($Sunucu) { $kurArg += "--sunucu" }
& $exe @kurArg
if ($LASTEXITCODE -ne 0) { throw "Görevler kaydedilemedi." }

if ($Sunucu) { Write-Host "Sunucu çalışıyor. Paneli bu bilgisayarda açıp şifre belirleyin: http://127.0.0.1:7890" }
if ($Kod) {
  Write-Host "Ekran kuruldu: $Ad. Bir sonraki oturum açılışında pano tam ekran açılır."
  Write-Host "Bu bilgisayarda tam ekran istemiyorsanız: kur.ps1 -Kod ... -TarayiciYok"
}
