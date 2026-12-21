# Firebase kuralları (isteğe bağlı)

Pano yalnızca yerel ağda da çalışır. Firebase, ekranların **okul ağının dışında** da (başka bina, internete
bağlı TV kutusu) içerik ve anlık komut alması içindir. Her okul kendi Firebase projesini kullanır; ortak bir
sunucu yoktur.

Firebase yalnızca bir posta kutusudur: yayın, komut ve dosyalar kanal anahtarıyla şifreli (ChaCha20-Poly1305),
yayın ve komutlar ayrıca sunucunun imzasıyla (Ed25519) gider. Veritabanını okuyan biri içeriği göremez,
yazabilen biri ekranlara içerik gönderemez.

## A) Pano için ayrı veritabanı (önerilen)

Herhangi bir Firebase projesi olur (KilitX'inkiyle ilgisi olması gerekmez). Kuralları pano panelinde
**Ayarlar → Firebase → Kurulum adımları ve güvenlik kuralları** bölümünden kopyalayıp Firebase konsolunda
**Realtime Database → Kurallar** bölümüne yapıştırın, ya da:

```sh
kilitx-pano kurallar > database.rules.json
```

ya da doğrudan [`pano.rules.json`](pano.rules.json) dosyasını kullanın.

## B) KilitX'in mobil bulutuyla aynı veritabanı (isteğe bağlı)

Bir veritabanının tek kural dosyası vardır. KilitX'in kurallarına `pano` bölümünü ekleyin
(KilitX'in kurallarına dokunulmaz):

```sh
kilitx-pano kurallar ../KilitX/bulut/database.rules.json > database.rules.json
firebase deploy --only database          # birleşik dosyayı yayınlayın
```

ya da Firebase konsolunda **Realtime Database → Kurallar** bölümüne birleşik dosyanın içeriğini yapıştırın.
KilitX güncellenip kuralları değişirse birleştirmeyi tekrarlayın.

## Panelde

**Ayarlar → Firebase** bölümündeki **Veritabanı adresi** alanına adresi yazın
(ör. `https://okulunuz-default-rtdb.europe-west1.firebasedatabase.app`), **🔌 Bağlantıyı dene** ile kuralları
denetleyin ve kaydedin. Yeni adres imzalı yayınla ekranlara gider; ekranlar yeni veritabanına kendiliğinden geçer,
yeniden eşleştirme gerekmez (ekranın sunucuya ya da eski veritabanına bir kez ulaşması yeterlidir). Henüz
eşleştirilmemiş ekranlar paneldeki güncel cihaz koduyla eşleştirilir.

Firebase'in ücretsiz planında 1 GB depolama ve ayda 10 GB indirme vardır. Büyük videolar için
**Firebase'e yüklenecek en büyük dosya** sınırını düşük tutun; sınırı aşan dosyalar yalnızca yerel ağdan iner.

## Yerleşim

```text
pano/{kanal}/canli/yayin              imzalı yayın (oynatma listeleri)
pano/{kanal}/canli/komutlar/{id}      imzalı anlık komutlar (10 dakika tutulur)
pano/{kanal}/parcalar/{özet}/{i}      dosya parçaları (512 KB, şifreli)
pano/{kanal}/cihazlar/{cihaz}         ekranların durumu (şifreli)
```
