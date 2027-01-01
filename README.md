# SideOver

[![English](https://img.shields.io/badge/English-2563eb)](#english) [![Türkçe](https://img.shields.io/badge/T%C3%BCrk%C3%A7e-dc2626)](#turkce)

<a id="english"></a>
<details open>
<summary><strong>English</strong></summary>

A Rust/egui desktop app that produces fully **synchronized dubbing**
from a YouTube link or a local file, from source language to target language.

Flow: download → Whisper SRT in the source language → MarianMT translation →
XTTS-v2 dubbing fitted exactly to the timecodes (total duration matches the
source).

## Features

- YouTube / local file input, re-dubbing from a ready SRT
- Voice cloning from a reference recording (XTTS-v2)
- Sentence-unit merging + pause-first fitting to each time slot
- Missing models (~3.5 GB), ffmpeg and deno are downloaded automatically
  on first run

## Build

```bash
cargo build --release
```

## Runtime requirements (not included in the repo/release zip)

- XTTS-v2 files in `models/` (`xtts_model.pth`, `xtts_config.json`,
  `xtts_vocab.json`, `xtts_speakers.pth`) and the Whisper model
  (`ggml-large-v3-turbo.bin`) — downloaded automatically on first run
- A project-local `.venv` Python environment (TTS, torch, transformers,
  soundfile, ...)
- ffmpeg and deno: downloaded automatically on first run if missing

## Scripts

- `scripts/xtts_dub.py` — XTTS synced dubbing
- `scripts/translate_srt.py` — MarianMT SRT translation
- `scripts/deepfilter_denoise.py` — recording cleanup helper

</details>

<a id="turkce"></a>
<details>
<summary><strong>Türkçe</strong></summary>

YouTube bağlantısından veya yerel dosyadan kaynak → hedef dil
**senkron dublaj** üreten Rust/egui masaüstü uygulaması.

Akış: indir → kaynak dilde Whisper SRT → MarianMT ile çeviri → XTTS-v2 ile
zaman koduna tam oturan dublaj (toplam süre kaynakla eşitlenir).

## Özellikler

- YouTube / yerel dosya girişi, hazır SRT ile tekrar seslendirme
- Referans ses ile ses klonlama (XTTS-v2)
- Cümle birimi birleştirme + duraklama öncelikli süreye oturtma
- Eksik modeller (~3,5 GB), ffmpeg ve deno ilk açılışta otomatik indirilir

## Derleme

```bash
cargo build --release
```

## Çalışma zamanı gereksinimleri (repo/release zip'ine dahil değildir)

- `models/` altında XTTS-v2 dosyaları (`xtts_model.pth`, `xtts_config.json`,
  `xtts_vocab.json`, `xtts_speakers.pth`) ve Whisper modeli
  (`ggml-large-v3-turbo.bin`) — ilk açılışta otomatik indirilir
- Proje içi `.venv` Python ortamı (TTS, torch, transformers, soundfile, ...)
- ffmpeg ve deno: yoksa uygulama ilk çalıştırıldığında otomatik indirir

## Betikler

- `scripts/xtts_dub.py` — XTTS senkron dublaj
- `scripts/translate_srt.py` — MarianMT SRT çevirisi
- `scripts/deepfilter_denoise.py` — kayıt temizleme yardımcısı

</details>
