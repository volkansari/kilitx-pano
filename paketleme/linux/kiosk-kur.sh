#!/bin/bash
# KilitX Pano kiosk kurulumu.
#
# Masaüstü olmadan kurulmuş bir Debian 12 / Pardus 23 / Raspberry Pi OS Lite (bookworm) bilgisayarı,
# açılışta yalnızca pano gösteren bir ekrana çevirir (FullPageOS benzeri; işletim sistemi güncellemeleri
# dağıtımdan gelmeye devam eder):
#
#   cage (tek uygulamalık Wayland kiosk sunucusu) + Chromium tam ekran + kilitx-pano cihaz ajanı
#
# Kullanım (root):
#   sudo bash kiosk-kur.sh 'PANO1:…' [EKRAN-ADI] [GRUP]
#
# kilitx-pano paketi kurulu değilse GitHub'daki son sürümden indirilir (PANO_DEB ile yerel .deb verilebilir).
set -euo pipefail

KOD="${1:-}"
AD="${2:-$(hostname)}"
GRUP="${3:-}"
DEPO="${PANO_DEPO:-volkansari/kilitx-pano}"

if [ "$(id -u)" != "0" ]; then
    echo "Bu betik root olarak çalışmalı: sudo bash $0 'PANO1:…'" >&2
    exit 1
fi

if command -v snap >/dev/null 2>&1 && grep -qi ubuntu /etc/os-release; then
    echo "Uyarı: Ubuntu'da Chromium yalnızca snap olarak gelir ve cage ile güvenilir çalışmaz." >&2
    echo "Kiosk ekranı için Debian 12, Pardus 23 ya da Raspberry Pi OS Lite önerilir." >&2
fi

export DEBIAN_FRONTEND=noninteractive
apt-get update

echo "==> Paketler: cage, Chromium, yazı tipleri"
apt-get install -y --no-install-recommends cage fonts-dejavu-core fonts-noto-core fonts-noto-color-emoji ca-certificates curl
apt-get install -y --no-install-recommends chromium || apt-get install -y --no-install-recommends chromium-browser

if ! command -v kilitx-pano >/dev/null 2>&1; then
    echo "==> kilitx-pano kuruluyor"
    DEB="${PANO_DEB:-}"
    if [ -z "$DEB" ]; then
        MIMARI="$(dpkg --print-architecture)"
        # Debian 12 tabanlı sistemler için ayrı yapı (Pardus 23, Raspberry Pi OS bookworm): eski glibc ile çalışır.
        DEB="/tmp/kilitx-pano_${MIMARI}.deb"
        curl -fsSL -o "$DEB" "https://github.com/${DEPO}/releases/latest/download/kilitx-pano_${MIMARI}.deb"
    fi
    apt-get install -y "$DEB"
fi

echo "==> Ekran kullanıcısı: pano"
if ! id pano >/dev/null 2>&1; then
    useradd --create-home --shell /usr/sbin/nologin pano
fi
for g in video render input audio; do
    if getent group "$g" >/dev/null; then usermod -aG "$g" pano; fi
done

if [ -n "$KOD" ]; then
    echo "==> Eşleştiriliyor: $AD"
    ARGS=(eslestir "$KOD" --ad "$AD" --tarayici evet)
    if [ -n "$GRUP" ]; then ARGS+=(--grup "$GRUP"); fi
    kilitx-pano "${ARGS[@]}"
    systemctl restart kilitx-pano-cihaz.service
fi

echo "==> Açılışta tty1'de pano ekranı"
systemctl disable getty@tty1.service >/dev/null 2>&1 || true
systemctl enable kilitx-pano-cihaz.service kilitx-pano-ekran.service
systemctl set-default multi-user.target >/dev/null

# Raspberry Pi: imleç ve ekran koruyucu yok; konsol kararmasın.
if [ -f /boot/firmware/cmdline.txt ] && ! grep -q consoleblank=0 /boot/firmware/cmdline.txt; then
    sed -i 's/$/ consoleblank=0/' /boot/firmware/cmdline.txt
fi

echo
echo "Kurulum tamam. Ekran bir sonraki açılışta pano olarak başlar:  sudo reboot"
if [ -z "$KOD" ]; then
    echo "Eşleştirmek için: sudo kilitx-pano eslestir 'PANO1:…' --ad $AD"
fi
echo "Ekranı geri almak için: sudo systemctl disable kilitx-pano-ekran && sudo systemctl enable getty@tty1"
