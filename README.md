# SideOver

Rust/egui masaüstü uygulaması: YouTube bağlantısından veya yerel dosyadan
kaynak → hedef dil **senkron dublaj** üretir.

Akış: indir → kaynak dilde Whisper SRT → MarianMT ile çeviri → XTTS-v2 ile
zaman koduna tam oturan dublaj (toplam süre kaynakla eşitlenir).

## Özellikler

- YouTube / yerel dosya girişi, hazır SRT ile tekrar seslendirme
- Referans ses ile ses klonlama (XTTS-v2)
- Cümle birimi birleştirme + duraklama öncelikli süreye oturtma
- FFmpeg / deno eksikse ilk açılışta `tools/` altına otomatik kurulum

## Derleme

```bash
cargo build --release
```

## Çalışma zamanı gereksinimleri (repo/release zip'ine dahil değildir)

- `models/` altında XTTS-v2 dosyaları (`xtts_model.pth`, `xtts_config.json`,
  `xtts_vocab.json`, `xtts_speakers.pth`) ve Whisper modeli
  (`ggml-large-v3-turbo.bin`)
- Proje içi `.venv` Python ortamı (TTS, torch, transformers, soundfile, ...)
- ffmpeg ve deno: yoksa uygulama ilk çalıştırıldığında otomatik indirir

## Betikler

- `scripts/xtts_dub.py` — XTTS senkron dublaj
- `scripts/translate_srt.py` — MarianMT SRT çevirisi
- `scripts/deepfilter_denoise.py` — kayıt temizleme yardımcısı
