# SideOver

**EN:** A Rust/egui desktop app that produces fully **synchronized dubbing**
from a YouTube link or a local file, from source language to target language.

Flow: download → Whisper SRT in the source language → MarianMT translation →
XTTS-v2 dubbing fitted exactly to the timecodes (total duration matches the
source).

## Features (EN)

- YouTube / local file input, re-dubbing from a ready SRT
- Voice cloning from a reference recording (XTTS-v2)
- Sentence-unit merging + pause-first fitting to each time slot
- ffmpeg / deno are auto-installed into `tools/` on first run if missing

## Build (EN)

```bash
cargo build --release
```

## Runtime requirements (EN, not included in the repo/release zip)

- XTTS-v2 files in `models/` (`xtts_model.pth`, `xtts_config.json`,
  `xtts_vocab.json`, `xtts_speakers.pth`) and the Whisper model
  (`ggml-large-v3-turbo.bin`)
- A project-local `.venv` Python environment (TTS, torch, transformers,
  soundfile, ...)
- ffmpeg and deno: downloaded automatically on first run if missing

---

**TR:** YouTube bağlantısından veya yerel dosyadan kaynak → hedef dil
**senkron dublaj** üreten Rust/egui masaüstü uygulaması.

Akış: indir → kaynak dilde Whisper SRT → MarianMT ile çeviri → XTTS-v2 ile
zaman koduna tam oturan dublaj (toplam süre kaynakla eşitlenir).

## Özellikler (TR)

- YouTube / yerel dosya girişi, hazır SRT ile tekrar seslendirme
- Referans ses ile ses klonlama (XTTS-v2)
- Cümle birimi birleştirme + duraklama öncelikli süreye oturtma
- FFmpeg / deno eksikse ilk açılışta `tools/` altına otomatik kurulum

## Derleme (TR)

```bash
cargo build --release
```

## Çalışma zamanı gereksinimleri (TR, repo/release zip'ine dahil değildir)

- `models/` altında XTTS-v2 dosyaları (`xtts_model.pth`, `xtts_config.json`,
  `xtts_vocab.json`, `xtts_speakers.pth`) ve Whisper modeli
  (`ggml-large-v3-turbo.bin`)
- Proje içi `.venv` Python ortamı (TTS, torch, transformers, soundfile, ...)
- ffmpeg ve deno: yoksa uygulama ilk çalıştırıldığında otomatik indirir

## Scripts / Betikler

- `scripts/xtts_dub.py` — XTTS synced dubbing / senkron dublaj
- `scripts/translate_srt.py` — MarianMT SRT translation / SRT çevirisi
- `scripts/deepfilter_denoise.py` — recording cleanup helper / kayıt temizleme yardımcısı
