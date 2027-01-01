# SideOver

[![English](https://img.shields.io/badge/English-2563eb)](README.md) [![Türkçe](https://img.shields.io/badge/T%C3%BCrk%C3%A7e-dc2626)](README.tr.md)
[![Platform](https://img.shields.io/badge/platform-Windows-0f766e)](https://github.com/gurkanerol/sideover)
[![Rust](https://img.shields.io/badge/Rust-egui-f97316)](https://github.com/gurkanerol/sideover)
[![AI](https://img.shields.io/badge/AI-Whisper%20%7C%20MarianMT%20%7C%20XTTS--v2-7c3aed)](https://github.com/gurkanerol/sideover)
[![Author](https://img.shields.io/badge/Author-gurkanerol-111827)](https://github.com/gurkanerol)

**YouTube linkini ya da yerel videoyu ver → senkron dublajı al.**  
SideOver konuşmayı metne döker, çevirir ve hedef dile tam zaman koduna oturan ses üretir.

## ⚡ Ne yapar?
- 🎬 **Kaynak:** YouTube linki ya da yerel dosya
- 📝 **Altyazı:** Whisper ile kaynak dilde SRT
- 🌍 **Çeviri:** MarianMT ile hedef dile SRT
- 🗣️ **Dublaj:** XTTS-v2 ile referans sese yakın, zaman koduna oturan WAV
- ⏱️ **Senkron:** Toplam süre kaynakla birebir; cue’lar slotuna sığdırılır

## 🚀 Hızlı başlangıç
```bash
cargo build --release
```
Uygulamayı aç, kaynağı seç, hedef dili seç, **Dublajı Başlat**.

> İlk çalıştırmada eksik modeller (~3.5 GB), `ffmpeg` ve `deno` otomatik indirilir/kurulur (internet gerekir).  
> Python TTS ortamı (`.venv`) ayrıca hazırlanmalıdır.

## 🧩 Gereksinimler
- Windows
- Rust (derleme için)
- Python 3.10+ + `.venv` (TTS/dublaj betikleri için)

## 📦 Çıktılar
`outputs/` içine yazılır:
- `*_kaynak.srt` — kaynak altyazı
- `*_hedef.srt` — çevrilmiş altyazı
- `*_hedef.wav` — senkron dublaj sesi

## 📄 Lisans
Bu repoda lisans dosyası henüz belirtilmedi.
