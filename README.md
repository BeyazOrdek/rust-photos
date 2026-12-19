# Rusty Photos

Windows Fotoğraflar'a benzer koyu temalı, ultra hızlı Rust fotoğraf ve video görüntüleyici.

## Hız Karşılaştırması

| Ölçüm | **Rusty Photos** | Windows Fotoğraflar (`2608.1401.21.0`) |
|---|---:|---:|
| Ortalama açılış | **53 ms** (34–86 ms) | 760 ms |
| RAM kullanımı | **~50–71 MB** | 143.9 MB |
| Uygulama boyutu | **5.92 MB** (tek `.exe`) | UWP paketi |

## Özellikler

- **Fotoğraf formatları (Rust native):** `PNG`, `JPG`, `JPEG`, `JFIF`, `WebP`, `BMP`, `GIF`, `ICO`, `TIF`, `TIFF`, `TGA`, `QOI`, `PPM`, `PGM`, `PBM`, `PNM`, `DDS`, `HDR`, `FF`
- **Ek fotoğraf formatları (`ffmpeg` fallback):** `HEIC`, `HEIF`, `AVIF`, `JXL`, `PSD`, `EXR`, `SVG`
- **Sesli video oynatıcı (`ffmpeg` + `rodio`):** `MP4`, `M4V`, `MKV`, `WebM`, `MOV`, `AVI`, `WMV`, `FLV`, `MPG`, `MPEG`, `3GP`, `3G2`, `OGV`, `TS`, `M2TS`, `MTS`, `ASF`, `VOB`
- **Ön yükleme (preload cache):** Klasördeki komşu fotoğraflar arka planda belleğe alınır; ok tuşlarıyla geçiş neredeyse anlıktır.
- **Kısayollar:**
  - `←` / `→` (veya `A` / `D`): Önceki / sonraki medya
  - `Fare tekerleği`: İmlece doğru yumuşak zoom
  - `0` / `1` / çift tık: Ekrana sığdır / `%100`
  - `R`: Sola/sağa döndür
  - `Boşluk`: Video oynat / duraklat
  - `Shift+←` / `Shift+→` (`J` / `L`): Video ±5 sn sar
  - `M`: Sessiz / ses
  - `Ctrl+O`: Dosya aç
  - `Ctrl+C`: Görseli panoya kopyala
  - `I`: Dosya bilgisi paneli
  - `F11`: Tam ekran
  - `Del`: Geri Dönüşüm Kutusu'na taşı

## Derleme

```bash
cargo build --release
```

Çıktı: `target/release/rusty-photos.exe`

## Windows'ta Varsayılan Uygulama Kaydı

```powershell
powershell -ExecutionPolicy Bypass -File .\register-windows.ps1
```

Ardından **Ayarlar → Uygulamalar → Varsayılan uygulamalar** üzerinden `Rusty Photos` uygulamasını seçebilirsiniz. Kaldırmak için `unregister-windows.ps1` çalıştırılabilir.
