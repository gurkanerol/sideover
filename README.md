# SideOver

[![English](https://img.shields.io/badge/English-2563eb)](README.md) [![Türkçe](https://img.shields.io/badge/T%C3%BCrk%C3%A7e-dc2626)](README.tr.md)
[![Platform](https://img.shields.io/badge/platform-Windows-0f766e)](https://github.com/gurkanerol/sideover)
[![Rust](https://img.shields.io/badge/Rust-egui-f97316)](https://github.com/gurkanerol/sideover)
[![AI](https://img.shields.io/badge/AI-Whisper%20%7C%20MarianMT%20%7C%20XTTS--v2-7c3aed)](https://github.com/gurkanerol/sideover)
[![Author](https://img.shields.io/badge/Author-gurkanerol-111827)](https://github.com/gurkanerol)

**Drop a YouTube link or a local video → get a synced dub.**  
SideOver transcribes speech, translates it, and generates target-language audio that fits the original timecodes.

## ⚡ What it does
- 🎬 **Input:** YouTube link or local file
- 📝 **Subtitles:** source-language SRT via Whisper
- 🌍 **Translation:** target-language SRT via MarianMT
- 🗣️ **Dubbing:** time-aligned WAV via XTTS-v2 (reference voice)
- ⏱️ **Sync:** total duration matches the source; cues are fitted to their slots

## 🚀 Quick start
```bash
cargo build --release
```
Open the app, pick a source, choose the target language, hit **Start Dubbing**.

> On first run, missing models (~3.5 GB), `ffmpeg`, and `deno` are downloaded/installed automatically (internet required).  
> The Python TTS environment (`.venv`) must be prepared separately.

## 🧩 Requirements
- Windows
- Rust (to build)
- Python 3.10+ + `.venv` (TTS/dubbing scripts)

## 📦 Outputs
Written to `outputs/`:
- `*_source.srt` — source subtitles
- `*_target.srt` — translated subtitles
- `*_target.wav` — synced dub audio

## 📄 License
No license file is declared in this repository yet.

## 👤 Author
gurkanerol
