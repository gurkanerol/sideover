//! `rodio` ses oynatıcısı + video/klasör açıcı.
//!
//! Ses dosyaları (WAV/MP3/FLAC/OGG...) uygulama içindeki `Sink` üzerinden
//! çalınır/duraklatılır; video dosyaları `ffplay` varsa onunla, yoksa
//! sistem varsayılan oynatıcısıyla açılır.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use rodio::{Decoder, OutputStream, Sink, Source};

pub struct MediaPlayer {
    // OutputStream yaşadığı sürece aygıt açık kalır; bilerek saklanıyor.
    _stream: OutputStream,
    sink: Sink,
}

impl MediaPlayer {
    pub fn new() -> Result<Self, String> {
        let (stream, handle) = OutputStream::try_default()
            .map_err(|e| format!("Ses aygıtı açılamadı: {e}"))?;
        let sink = Sink::try_new(&handle)
            .map_err(|e| format!("Ses kanalı açılamadı: {e}"))?;
        Ok(Self {
            _stream: stream,
            sink,
        })
    }

    /// Dosyayı çalar, varsa süresini döndürür.
    pub fn play(&self, path: &Path) -> Result<Option<Duration>, String> {
        let file = File::open(path)
            .map_err(|e| format!("Dosya açılamadı ({}): {e}", path.display()))?;
        let decoder = Decoder::new(BufReader::new(file))
            .map_err(|e| format!("Ses dosyası çözümlenemedi: {e}"))?;
        let duration = decoder.total_duration();
        self.sink.stop();
        self.sink.clear();
        self.sink.append(decoder);
        self.sink.play();
        Ok(duration)
    }

    /// Duraklat/devam et. Kuyruk boşsa `None` döndürür (çalacak bir şey yok).
    pub fn toggle(&self) -> Option<bool> {
        if self.sink.empty() {
            return None;
        }
        if self.sink.is_paused() {
            self.sink.play();
            Some(true)
        } else {
            self.sink.pause();
            Some(false)
        }
    }

    pub fn stop(&self) {
        self.sink.stop();
        self.sink.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.sink.empty()
    }
}

pub fn is_audio(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase()
            .as_str(),
        "wav" | "mp3" | "flac" | "ogg" | "m4a" | "aac" | "opus"
    )
}

pub fn is_video(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase()
            .as_str(),
        "mp4" | "mkv" | "webm" | "mov" | "avi"
    )
}

/// Videoyu ffplay ile (yoksa sistem varsayılanıyla) açar. Bloklamaz.
pub fn open_external(path: &Path) -> Result<(), String> {
    if is_video(path) {
        if let Ok(child) = Command::new("ffplay")
            .arg("-autoexit")
            .arg(path)
            .spawn()
        {
            // Child handle düşürülürse süreç Windows'da devam eder; yine de
            // handle'ı unutarak (leak) güvenli tarafa geçiyoruz, UI bloklanmaz.
            std::mem::forget(child);
            return Ok(());
        }
    }
    let mut cmd = Command::new("cmd");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args(["/C", "start", ""])
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Dosya varsayılan uygulamayla açılamadı: {e}"))
}

/// Klasörü sistem dosya yöneticisinde açar.
pub fn open_folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|e| format!("Klasör oluşturulamadı ({}): {e}", path.display()))?;
    Command::new("explorer")
        .arg(path)
        .spawn()
        .map(|child| {
            std::mem::forget(child);
        })
        .map_err(|e| format!("Klasör açılamadı: {e}"))
}

/// Ses dosyasını çözüp `bars` adet tepe (peak) değeri üretir (0..1).
/// Çözümlenemezse boş döner.
pub fn waveform_peaks(path: &Path, bars: usize) -> Vec<f32> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let Ok(decoder) = Decoder::new(BufReader::new(file)) else {
        return Vec::new();
    };
    let channels = decoder.channels().max(1) as usize;
    let samples: Vec<i16> = decoder.collect();
    if samples.is_empty() || channels == 0 {
        return Vec::new();
    }
    let frames = samples.len() / channels;
    if frames == 0 {
        return Vec::new();
    }
    let chunk = (frames / bars.max(1)).max(1);
    let mut peaks = Vec::with_capacity(bars);
    for b in 0..bars {
        let start = b * chunk;
        let end = ((b + 1) * chunk).min(frames);
        let mut peak = 0.0f32;
        for i in start..end {
            for c in 0..channels {
                let idx = i * channels + c;
                if idx < samples.len() {
                    let s = samples[idx].unsigned_abs() as f32 / 32768.0;
                    if s > peak {
                        peak = s;
                    }
                }
            }
        }
        peaks.push(peak.clamp(0.05, 1.0));
    }
    peaks
}

pub fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}
