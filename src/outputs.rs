//! `outputs/` klasörünün dinamik taranması: listeleme, sınıflandırma, silme.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug)]
pub struct OutputEntry {
    pub path: PathBuf,
    pub name: String,
    pub ext: String,
    /// "Video (.mp4)" | "Audio (.wav / .mp3)" | "Transcripts"
    pub kind: &'static str,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub model: String,
}

pub fn classify(ext: &str) -> Option<&'static str> {
    match ext.to_lowercase().as_str() {
        "mp4" | "mkv" | "webm" | "mov" => Some("Video (.mp4)"),
        "wav" | "mp3" | "flac" | "ogg" | "m4a" | "aac" | "opus" => {
            Some("Audio (.wav / .mp3)")
        }
        "srt" | "txt" | "vtt" => Some("Transcripts"),
        _ => None,
    }
}

pub fn model_from_name(name: &str) -> String {
    let lower = name.to_lowercase();
    if lower.contains("whisper") {
        "Whisper".to_owned()
    } else if lower.contains("xtts") {
        "XTTS-v2".to_owned()
    } else if lower.contains("f5") {
        "F5-TTS".to_owned()
    } else if lower.contains("piper") {
        "Piper".to_owned()
    } else if lower.contains("rvc") {
        "RVC-v2 + Piper".to_owned()
    } else {
        "—".to_owned()
    }
}

/// Klasördeki desteklenen medya/transkript dosyalarını yenilik sırasına göre döner.
pub fn scan(dir: &Path) -> Vec<OutputEntry> {
    let _ = std::fs::create_dir_all(dir);
    let read_dir = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return Vec::new(),
    };
    let mut entries: Vec<OutputEntry> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_owned();
        let Some(kind) = classify(&ext) else {
            continue;
        };
        let metadata = entry.metadata().ok();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        entries.push(OutputEntry {
            model: model_from_name(&name),
            path,
            name,
            ext,
            kind,
            size: metadata.as_ref().map(|m| m.len()).unwrap_or(0),
            modified: metadata.and_then(|m| m.modified().ok()),
        });
    }
    entries.sort_by(|a, b| b.modified.cmp(&a.modified));
    entries
}

pub fn matches_filter(entry: &OutputEntry, filter: &str) -> bool {
    filter == "All" || entry.kind == filter
}

pub fn delete_output(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path)
        .map_err(|e| format!("{} silinemedi: {e}", path.display()))
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn relative_time(modified: Option<SystemTime>) -> String {
    let Some(modified) = modified else {
        return "—".to_owned();
    };
    let Ok(elapsed) = SystemTime::now().duration_since(modified) else {
        return "şimdi".to_owned();
    };
    let secs = elapsed.as_secs();
    if secs < 60 {
        "şimdi".to_owned()
    } else if secs < 3600 {
        format!("{} dk önce", secs / 60)
    } else if secs < 86_400 {
        format!("{} sa önce", secs / 3600)
    } else if secs < 86_400 * 30 {
        format!("{} gün önce", secs / 86_400)
    } else {
        format!("{} ay önce", secs / (86_400 * 30))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_delete_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sideover_outputs_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.wav"), b"1234").unwrap();
        std::fs::write(dir.join("b.mp4"), b"123456").unwrap();
        std::fs::write(dir.join("ignore.xyz"), b"x").unwrap();

        let entries = scan(&dir);
        assert_eq!(entries.len(), 2);
        let wav = entries.iter().find(|e| e.name == "a.wav").unwrap();
        assert_eq!(wav.kind, "Audio (.wav / .mp3)");
        assert!(matches_filter(wav, "All"));
        assert!(!matches_filter(wav, "Video (.mp4)"));

        delete_output(&wav.path).unwrap();
        let entries = scan(&dir);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "b.mp4");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_size_units() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
    }

    #[test]
    fn model_detection() {
        assert_eq!(model_from_name("deep_sea_whisper.txt"), "Whisper");
        assert_eq!(model_from_name("cloned_voice_1.wav"), "—");
        assert_eq!(model_from_name("cloned_voice_xtts_1.wav"), "XTTS-v2");
        assert_eq!(model_from_name("cloned_voice_f5_1.wav"), "F5-TTS");
        assert_eq!(model_from_name("cloned_voice_piper_1.wav"), "Piper");
    }

    #[test]
    fn epoch_guard() {
        assert!(std::time::UNIX_EPOCH.elapsed().is_ok());
    }
}
