# sideover

[![English](https://img.shields.io/badge/English-2563eb)](README.md) [![Türkçe](https://img.shields.io/badge/T%C3%BCrk%C3%A7e-dc2626)](README.tr.md)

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
