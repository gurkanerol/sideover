//! Arka plan iş parçacığı: yt-dlp / ffmpeg / whisper-cli / piper alt süreçleri.
//!
//! UI donmaması için tüm komutlar bu iş parçacığında çalışır; ilerleme ve
//! loglar `WorkerEvent` kanalı ile ana iş parçacığına aktarılır. UI tarafı
//! her karede `try_recv` ile olayları toplar, bu yüzden egui Context gerekmez.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub enum WorkerCommand {
    /// Tek akış dublaj: kaynak indir → kaynak dil SRT → çeviri → XTTS senkron dublaj.
    Dub {
        source: String,
        is_youtube: bool,
        is_video: bool,
        source_lang: Option<String>,
        target_lang: String,
        ui_lang: String,
        quality: String,
        reference_path: Option<String>,
        output_name: Option<String>,
        device_pref: String,
        models_dir: String,
        exports_dir: String,
    },
    /// Hazır SRT + referans ses ile URL'siz tekrar seslendirme (senkron).
    DubFromSrt {
        srt_path: String,
        reference_path: Option<String>,
        target_lang: String,
        ui_lang: String,
        output_name: Option<String>,
        device_pref: String,
        models_dir: String,
        exports_dir: String,
    },
}

pub enum WorkerEvent {
    Progress {
        job_name: String,
        stage: String,
        percent: f32,
    },
    LogLine { job_name: String, line: String },
    RenderFinished { output_path: String },
    Error(String),
}

/// Proje kökünü bulur: önce çalışma dizini, olmazsa exe'nin üst
/// dizinlerinde `scripts/xtts_dub.py` arar (kısayoldan/başka
/// dizinden başlatılsa bile yollar çalışsın).
pub fn app_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("scripts").join("xtts_dub.py").exists() {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..6 {
            let Some(current) = dir else { break };
            if current.join("scripts").join("xtts_dub.py").exists() {
                return current;
            }
            dir = current.parent().map(|p| p.to_path_buf());
        }
    }
    cwd
}

/// `~/SideOver/models/` gibi yolları gerçek mutlak yola çevirir.
pub fn expand_tilde(path: &str) -> PathBuf {
    let trimmed = path.trim();
    if trimmed == "~" {
        return home_dir();
    }
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        return home_dir().join(rest);
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        path
    } else {
        app_root().join(path)
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Aracı steril ortam içinde arar: önce `.venv\Scripts`, sonra `tools/`,
/// bulunamazsa PATH'e bırakır (ör. sistemdeki ffmpeg).
pub fn resolve_program(name: &str) -> PathBuf {
    let cwd = app_root();
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let candidates = [
        cwd.join(".venv").join("Scripts").join(&exe_name),
        cwd.join("tools").join("whisper").join(&exe_name),
        cwd.join("tools").join(&exe_name),
    ];
    for candidate in candidates {
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(name)
}

/// yt-dlp için ortam argümanları: ffmpeg yolu + JS runtime (deno; nsig/403).
pub fn yt_dlp_extra_args() -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let ffmpeg = resolve_program("ffmpeg");
    if ffmpeg.exists() {
        args.push("--ffmpeg-location".into());
        args.push(ffmpeg.to_string_lossy().into_owned());
    }
    let deno = app_root().join("tools").join("deno").join("deno.exe");
    if deno.exists() {
        args.push("--js-runtimes".into());
        args.push(format!("deno:{}", deno.display()));
        args.push("--remote-components".into());
        args.push("ejs:github".into());
    }
    args
}

/// Harici araçlardan biri (ffmpeg/deno) eksik mi? (Kurulum anı için.)
pub fn needs_runtime_deps() -> bool {
    let tools = app_root().join("tools");
    !(tools.join("ffmpeg.exe").exists() && tools.join("deno").join("deno.exe").exists())
}

/// Dağıtımda eksik olabilen harici araçları (ffmpeg, deno) eksikse bir kez
/// indirip tools/ altına kurar. Kuruluysa hiçbir şey yapmaz; hata halinde
/// başarısız aracın adı döner. Aynı anda tek kurulum çalışır (kilit).
pub fn ensure_runtime_deps_quiet() -> Result<(), String> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let tools = app_root().join("tools");
    let ffmpeg = tools.join("ffmpeg.exe");
    if !ffmpeg.exists() {
        install_zip_tool(
            "ffmpeg",
            "https://github.com/BtbN/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip",
            &["ffmpeg-master-latest-win64-gpl", "bin", "ffmpeg.exe"],
            &ffmpeg,
        )?;
    }
    let deno = tools.join("deno").join("deno.exe");
    if !deno.exists() {
        install_zip_tool(
            "deno",
            "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
            &["deno.exe"],
            &deno,
        )?;
    }
    Ok(())
}

/// Model dosyaları: (yerel dosya adı, indirme URL'si). Ayarlar
/// ekranındaki model listesiyle aynı kaynaklar (Hugging Face).
const MODEL_FILES: [(&str, &str); 7] = [
    (
        "ggml-large-v3-turbo.bin",
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
    ),
    (
        "xtts_model.pth",
        "https://huggingface.co/coqui/XTTS-v2/resolve/main/model.pth",
    ),
    (
        "xtts_config.json",
        "https://huggingface.co/coqui/XTTS-v2/resolve/main/config.json",
    ),
    (
        "xtts_vocab.json",
        "https://huggingface.co/coqui/XTTS-v2/resolve/main/vocab.json",
    ),
    (
        "xtts_speakers.pth",
        "https://huggingface.co/coqui/XTTS-v2/resolve/main/speakers_xtts.pth",
    ),
    (
        "xtts_dvae.pth",
        "https://huggingface.co/coqui/XTTS-v2/resolve/main/dvae.pth",
    ),
    (
        "xtts_mel_stats.pth",
        "https://huggingface.co/coqui/XTTS-v2/resolve/main/mel_stats.pth",
    ),
];

/// Modellerden biri eksik mi? (İndiren kullanıcıda ilk açılışta evet.)
pub fn needs_models(models: &Path) -> bool {
    MODEL_FILES.iter().any(|(f, _)| !models.join(f).exists())
}

/// Eksik model dosyalarını bir kez indirir. Kuruluyorsa hiçbir şey
/// yapmaz; aynı anda tek indirme çalışır (kilit). Hata halinde dosya
/// adı döner.
pub fn ensure_models_quiet(models: &Path) -> Result<(), String> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::fs::create_dir_all(models)
        .map_err(|e| format!("models klasörü oluşturulamadı: {e}"))?;
    for (name, url) in MODEL_FILES {
        let dest = models.join(name);
        if !dest.exists() {
            download_file_quiet(name, url, &dest)?;
        }
    }
    Ok(())
}

/// Tek dosyayı sessizce indirip yerine taşır. Konsol penceresi açılmaz.
fn download_file_quiet(label: &str, url: &str, dest: &Path) -> Result<(), String> {
    let tag = stamp();
    let tmp = std::env::temp_dir().join(format!("sideover_model_{tag}.bin"));
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("models klasörü oluşturulamadı: {e}"))?;
    }
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{url}' -OutFile '{tmp}'; \
         Move-Item -Force -LiteralPath '{tmp}' -Destination '{dest}'",
        tmp = tmp.display(),
        dest = dest.display(),
    );
    let output = hidden(&mut Command::new("powershell"))
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .output()
        .map_err(|e| format!("powershell başlatılamadı: {e}"))?;
    if !dest.exists() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{label} otomatik indirilemedi: {err}"));
    }
    Ok(())
}

/// Zip paketini sessizce indirir, içindeki tek dosyayı hedefe taşır,
/// indirilen artıkları siler. Konsol penceresi açılmaz.
fn install_zip_tool(label: &str, url: &str, inner: &[&str], dest: &Path) -> Result<(), String> {
    let tag = stamp();
    let tmp_dir = std::env::temp_dir().join(format!("sideover_dep_{tag}"));
    let zip = std::env::temp_dir().join(format!("sideover_dep_{tag}.zip"));
    let src = tmp_dir.join(inner.join("\\"));
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("tools klasörü oluşturulamadı: {e}"))?;
    }
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{url}' -OutFile '{zip}'; \
         Expand-Archive -LiteralPath '{zip}' -DestinationPath '{tmp}' -Force; \
         Move-Item -Force -LiteralPath '{src}' -Destination '{dest}'; \
         Remove-Item -LiteralPath '{zip}' -Force; \
         Remove-Item -LiteralPath '{tmp}' -Recurse -Force",
        zip = zip.display(),
        tmp = tmp_dir.display(),
        src = src.display(),
        dest = dest.display(),
    );
    let output = hidden(&mut Command::new("powershell"))
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .output()
        .map_err(|e| format!("powershell başlatılamadı: {e}"))?;
    if !dest.exists() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(format!("{label} otomatik kurulamadı: {err}"));
    }
    Ok(())
}

/// YouTube URL'sinden video kimliğini çıkarır (watch / youtu.be / shorts / embed).
fn youtube_id_from_url(url: &str) -> Option<String> {
    let u = url.trim();
    let id_from = |s: &str| -> Option<String> {
        let id: &str = s
            .split(|c| c == '&' || c == '?' || c == '/' || c == '#')
            .next()
            .unwrap_or("");
        if id.len() == 11
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            Some(id.to_owned())
        } else {
            None
        }
    };
    if let Some(pos) = u.find("youtu.be/") {
        return id_from(&u[pos + "youtu.be/".len()..]);
    }
    if let Some(pos) = u.find("/shorts/") {
        return id_from(&u[pos + "/shorts/".len()..]);
    }
    if let Some(pos) = u.find("/embed/") {
        return id_from(&u[pos + "/embed/".len()..]);
    }
    if let Some(pos) = u.find("v=") {
        return id_from(&u[pos + 2..]);
    }
    None
}

/// Dil kodunu dosya adı etiketi için Türkçe karşılığına çevirir.
fn lang_word(code: &str) -> &str {
    match code {
        "tr" => "turkce",
        "en" => "ingilizce",
        "de" => "almanca",
        "fr" => "fransizca",
        "es" => "ispanyolca",
        "it" => "italyanca",
        "pt" => "portekizce",
        "ru" => "rusca",
        "nl" => "hollandaca",
        "pl" => "lehce",
        "cs" => "cekce",
        "ar" => "arapca",
        "zh-cn" => "cince",
        "hu" => "macarca",
        "ko" => "korece",
        "ja" => "japonca",
        "hi" => "hintce",
        other => other,
    }
}

/// Video indirme format seçicisi (kaliteye göre; AV1'den kaçınır, 403'ü önler).
fn video_format_selector(quality: &str) -> String {
    let h = match quality {
        "1080" => "1080",
        "720" => "720",
        "480" => "480",
        _ => "",
    };
    if h.is_empty() {
        "bv*[vcodec^=avc1][ext=mp4]+ba[ext=m4a]/bv*+ba/b".to_owned()
    } else {
        format!(
            "bv*[height<={h}][vcodec^=avc1][ext=mp4]+ba[ext=m4a]\
             /bv*[height<={h}][ext=mp4]+ba[ext=m4a]/bv*[height<={h}]+ba/b[height<={h}]/b"
        )
    }
}

/// Arayüz diline göre metin seçer (loglar da buna uyar).
fn loc(ui_lang: &str, tr: &str, en: &str) -> String {
    if ui_lang == "en" {
        en.to_owned()
    } else {
        tr.to_owned()
    }
}

/// Dosya gövdesinden dil ekini (_ingilizce/_en vb.) atar.
fn strip_lang_suffix(stem: &str) -> String {
    if let Some((head, tail)) = stem.rsplit_once('_') {
        let tail_lc = tail.to_lowercase();
        for code in [
            "tr", "en", "de", "fr", "es", "it", "pt", "ru", "nl", "pl", "cs", "ar",
            "zh-cn", "hu", "ko", "ja", "hi",
        ] {
            if tail_lc == code || tail_lc == lang_word(code) {
                return head.to_owned();
            }
        }
    }
    stem.to_owned()
}

/// SRT metninden kaynak dili kabaca algılar (yalnızca otomatik modda).
fn detect_source_lang(srt_text: &str) -> String {
    let lower = srt_text.to_lowercase();
    let tr_chars = ['ç', 'ğ', 'ı', 'ş', 'ö', 'ü'];
    let tr_hits = srt_text.chars().filter(|c| tr_chars.contains(c)).count();
    let tr_words = [
        " bir ",
        " ve ",
        " için ",
        " çok ",
        " bugün ",
        " ile ",
        " de ",
        " da ",
        " ne ",
        " bu ",
    ]
    .iter()
    .filter(|w| lower.contains(**w))
    .count();
    if tr_hits >= 3 || tr_words >= 2 {
        return "tr".to_owned();
    }
    "en".to_owned()
}

fn stamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Konsol penceresi açmadan alt süreç başlatır (Windows: CREATE_NO_WINDOW).
#[cfg(windows)]
fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    cmd
}

#[cfg(not(windows))]
fn hidden(cmd: &mut Command) -> &mut Command {
    cmd
}

fn kill_process_tree(pid: u32) {
    if cfg!(windows) {
        let _ = hidden(&mut Command::new("taskkill"))
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        let _ = Command::new("kill")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// İptal bayrağı set edilirse alt süreci (ağacıyla) öldüren izleyici.
/// Dönen bayrak süreç bitince `true` yapılmalı; izleyici sonra sona erer.
fn spawn_cancel_watcher(
    child_pid: u32,
    cancel: &Arc<AtomicBool>,
) -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    let done_watcher = Arc::clone(&done);
    let cancel_watcher = Arc::clone(cancel);
    thread::spawn(move || {
        while !done_watcher.load(Ordering::Relaxed) {
            if cancel_watcher.load(Ordering::Relaxed) {
                kill_process_tree(child_pid);
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
    });
    done
}

fn run_command_streaming(
    program: &str,
    args: &[String],
    cancel: &Arc<AtomicBool>,
    evt_tx: &mpsc::Sender<WorkerEvent>,
    job_name: &str,
    stage: &str,
    percent: f32,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled by user".to_owned());
    }
    let _ = evt_tx.send(WorkerEvent::Progress {
        job_name: job_name.to_owned(),
        stage: stage.to_owned(),
        percent,
    });
    let _ = evt_tx.send(WorkerEvent::LogLine {
        job_name: job_name.to_owned(),
        line: format!("$ {program} {}", args.join(" ")),
    });

    let mut child = hidden(&mut Command::new(resolve_program(program)))
        .args(args)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!("{program} başlatılamadı: {e} (PATH'te kurulu olduğundan emin olun)")
        })?;
    let watcher_done = spawn_cancel_watcher(child.id(), cancel);

    if let Some(stderr) = child.stderr.take() {
        let tx = evt_tx.clone();
        let job_owned = job_name.to_owned();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                for segment in line.split('\r') {
                    if !segment.trim().is_empty() {
                        let _ = tx.send(WorkerEvent::LogLine {
                            job_name: job_owned.clone(),
                            line: segment.to_owned(),
                        });
                    }
                }
            }
        });
    }

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                return Err("Cancelled by user".to_owned());
            }
            for segment in line.split('\r') {
                if !segment.trim().is_empty() {
                    let _ = evt_tx.send(WorkerEvent::LogLine {
                        job_name: job_name.to_owned(),
                        line: segment.to_owned(),
                    });
                }
            }
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("{program} wait failed: {e}"))?;
    watcher_done.store(true, Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled by user".to_owned());
    }
    if !status.success() {
        return Err(format!("{program} exited with status {status}"));
    }
    Ok(())
}

/// Komutu koşturup stdout'unu toplar (başlık gibi kısa çıktılar için).
fn run_command_capture(
    program: &str,
    args: &[String],
    cancel: &Arc<AtomicBool>,
    evt_tx: &mpsc::Sender<WorkerEvent>,
) -> Result<String, String> {
    let mut child = hidden(&mut Command::new(resolve_program(program)))
        .args(args)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program} başlatılamadı: {e}"))?;
    let watcher_done = spawn_cancel_watcher(child.id(), cancel);
    if let Some(stderr) = child.stderr.take() {
        let tx = evt_tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    let _ = tx.send(WorkerEvent::LogLine {
                        job_name: "whisper_transcript".to_owned(),
                        line,
                    });
                }
            }
        });
    }
    let mut out = String::new();
    if let Some(stdout) = child.stdout.take() {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        return Err("Cancelled by user".to_owned());
                    }
                    out.push_str(&line);
                }
                Err(e) => return Err(format!("{program} çıktısı okunamadı: {e}")),
            }
        }
    }
    let status = child
        .wait()
        .map_err(|e| format!("{program} wait failed: {e}"))?;
    watcher_done.store(true, Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled by user".to_owned());
    }
    if !status.success() {
        return Err(format!("{program} exited with status {status}"));
    }
    Ok(out)
}

/// Dosya adı gövdesini güvenli hâle getirir (Windows yasak karakterleri -> `_`).
/// WAV dosyasının toplam süresini saniye cinsinden döner.
/// WAV parse edilemezse `None` döner.
fn wav_duration_seconds(path: &Path) -> Option<f64> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut sample_rate: Option<u32> = None;
    let mut channels: Option<u16> = None;
    let mut bits: Option<u16> = None;
    let mut data_bytes: Option<u64> = None;
    while pos + 8 <= bytes.len() {
        let chunk_id = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
        let chunk_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = pos + 8;
        match chunk_id {
            [b'f', b'm', b't', b' '] => {
                if body + 16 <= bytes.len() {
                    sample_rate = Some(u32::from_le_bytes([
                        bytes[body + 4],
                        bytes[body + 5],
                        bytes[body + 6],
                        bytes[body + 7],
                    ]));
                    channels = Some(u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]));
                    bits = Some(u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]));
                }
            }
            [b'd', b'a', b't', b'a'] => {
                let avail = (bytes.len() - body) as u64;
                data_bytes = Some(avail.min(chunk_size as u64));
            }
            _ => {}
        }
        pos = body + ((chunk_size + 1) & !1);
    }
    let rate = sample_rate? as u64;
    let ch = channels? as u64;
    let bits = bits? as u64;
    if rate == 0 || ch == 0 || bits == 0 || bits % 8 != 0 {
        return None;
    }
    let frame = ch * (bits / 8);
    let data = data_bytes?;
    Some(data as f64 / (frame as f64 * rate as f64))
}

/// sentez wav dosyasını hedef sureye getirir: kısaysa sessizlikle
/// doldurulur, uzunsa kestirilir. Sonuç dst'a yazılır.
/// src wav dosyasını hedef sureye getirir (fark yoksa değişmez).
fn match_wav_duration(src: &Path, target: f64) -> bool {
    let Some(cur) = wav_duration_seconds(src) else {
        return false;
    };
    if (cur - target).abs() <= 0.05 {
        return false;
    }
    let tmp = src.with_extension("matched.wav");
    if align_wav_duration(src, &tmp, target).is_ok() && std::fs::copy(&tmp, src).is_ok() {
        return true;
    }
    false
}

/// ffprobe ile dosyanın toplam sureini saniye cinsinden döner.
fn media_duration_seconds(path: &Path) -> Option<f64> {
    let output = hidden(&mut Command::new("ffprobe"))
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    text.parse::<f64>().ok()
}

fn align_wav_duration(src: &Path, dst: &Path, target: f64) -> Result<(), String> {
    let cur = wav_duration_seconds(src)
        .ok_or_else(|| format!("WAV okunamadı: {}", src.display()))?;
    if (cur - target).abs() <= 0.05 {
        return Ok(());
    }
    let src_s = src.to_string_lossy().into_owned();
    let dst_s = dst.to_string_lossy().into_owned();
    let args: Vec<String> = if cur < target {
        vec![
            "-y".into(),
            "-i".into(),
            src_s.clone(),
            "-af".into(),
            format!("apad=pad_dur={:.3}", target - cur),
            "-t".into(),
            format!("{:.3}", target),
            "-c:a".into(),
            "pcm_s16le".into(),
            dst_s.clone(),
        ]
    } else {
        vec![
            "-y".into(),
            "-i".into(),
            src_s,
            "-t".into(),
            format!("{:.3}", target),
            "-c:a".into(),
            "pcm_s16le".into(),
            dst_s,
        ]
    };
    let status = hidden(&mut Command::new(resolve_program("ffmpeg")))
        .args(&args)
        .output()
        .map_err(|e| format!("ffmpeg baslatılamadı: {e}"))?;
    if !status.status.success() {
        return Err(format!(
            "ffmpeg hatası: {}",
            String::from_utf8_lossy(&status.stderr).trim()
        ));
    }
    Ok(())
}

pub fn sanitize_file_stem(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_control()
            || matches!(
                ch,
                '<' | '>' | ':' | '"' | '/' | '\u{5c}' | '|' | '?' | '*'
            )
        {
            s.push('_');
        } else {
            s.push(ch);
        }
    }
    let mut out: String = s
        .trim()
        .trim_end_matches('.')
        .trim()
        .chars()
        .take(80)
        .collect();
    while out.ends_with(' ') || out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() {
        "transcript".to_owned()
    } else {
        out
    }
}

/// outputs/ altında aynı isimli dosya varsa `_2`, `_3`... ekler.
fn unique_output_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    let mut i = 2u32;
    loop {
        let candidate = dir.join(format!("{stem}_{i}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
        i += 1;
    }
}

/// Geçici iş klasöründeki eski dosyaları temizler (disk birikimini önler).
fn clean_job_dir(dir: &Path) {
    let names = [
        "dubbed_en.wav",
        "dubbed_en.matched.wav",
        "dubbed_from_srt.wav",
        "dubbed_from_srt.matched.wav",
        "synth_matched.wav",
        "synthesized_48k.wav",
        "dub_ref.wav",
        "dub_whisper_16k.wav",
        "whisper_16k.wav",
        "input_audio.wav",
        "ref_from_youtube.wav",
        "ref_16k.wav",
        "ref_transcript.txt",
        "ref_text.txt",
        "transcript_out.txt",
        "transcript_out.srt",
        "dub_transcript.srt",
        "dub_transcript_en.srt",
        "script.txt",
        "script.srt",
        "source_video.mp4",
        "source_video.mp4.part",
        "dub_source_video.mp4",
        "df_in.wav",
        "df_out.wav",
    ];
    for name in names {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

pub fn spawn_worker() -> (
    mpsc::Sender<WorkerCommand>,
    mpsc::Receiver<WorkerEvent>,
    Arc<AtomicBool>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        while let Ok(cmd) = cmd_rx.recv() {
            worker_cancel.store(false, Ordering::Relaxed);
            match cmd {
                WorkerCommand::Dub {
                    source,
                    is_youtube,
                    is_video,
                    source_lang,
                    target_lang,
                    ui_lang,
                    quality,
                    reference_path,
                    output_name,
                    device_pref,
                    models_dir,
                    exports_dir,
                } => {
                    // Uçtan uca TR→EN dublaj (txt/script yok):
                    // kaynak ses → whisper İngilizce SRT → XTTS senkron dublaj.
                    let ui = ui_lang.as_str();
                    let job_name = if is_video { "cloned_video" } else { "cloned_voice" };
                    let dir = std::env::temp_dir().join("sideover_jobs");
                    let _ = std::fs::create_dir_all(&dir);
                    clean_job_dir(&dir);
                    let _ = std::fs::create_dir_all(&exports_dir);
                    let models = expand_tilde(&models_dir);

                    // Eksik harici araçlar (ffmpeg/deno) ilk seferde kurulur;
                    // kurulu ortamda bu adım atlanır.
                    if needs_runtime_deps() {
                        let _ = evt_tx.send(WorkerEvent::LogLine {
                            job_name: job_name.to_owned(),
                            line: loc(
                                ui,
                                "Harici araçlar eksik: otomatik kuruluyor (yalnızca ilk sefer)…",
                                "External tools missing: installing automatically (first time only)…",
                            ),
                        });
                    }
                    if let Err(e) = ensure_runtime_deps_quiet() {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }
                    // Eksik modeller (ilk kurulumda ~3.5 GB) otomatik indirilir;
                    // kuruluysa bu adım atlanır.
                    if needs_models(&models) {
                        let _ = evt_tx.send(WorkerEvent::LogLine {
                            job_name: job_name.to_owned(),
                            line: loc(
                                ui,
                                "Modeller eksik: otomatik indiriliyor (yalnızca ilk sefer)…",
                                "Models missing: downloading automatically (first time only)…",
                            ),
                        });
                    }
                    if let Err(e) = ensure_models_quiet(&models) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }

                    // Kök ad (İngilizce SRT dosya adı için).
                    let base_stem = if is_youtube {
                        let title_args: Vec<String> = vec![
                            "--skip-download".into(),
                            "--no-warnings".into(),
                            "--print".into(),
                            "%(title)s".into(),
                            source.clone(),
                        ];
                        match run_command_capture(
                            "yt-dlp",
                            &title_args,
                            &worker_cancel,
                            &evt_tx,
                        ) {
                            Ok(out) => {
                                let title = out.lines().next().unwrap_or("").trim();
                                if title.is_empty() {
                                    "youtube_dub".to_owned()
                                } else {
                                    sanitize_file_stem(title)
                                }
                            }
                            Err(_) => "youtube_dub".to_owned(),
                        }
                    } else {
                        let stem = Path::new(&source)
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "dub".to_owned());
                        sanitize_file_stem(&stem)
                    };

                    // 1) Kaynak sesi hazırla (referans sesi).
                    let ref_wav: PathBuf = if is_youtube {
                        let video_id =
                            youtube_id_from_url(&source)
                                .unwrap_or_else(|| stamp().to_string());
                        let p = Path::new(&exports_dir)
                            .join(format!("ref_youtube_{video_id}.wav"));
                        if !p.exists() {
                            let mut args: Vec<String> = vec![
                                "-f".into(),
                                "ba[ext=m4a]/ba/best".into(),
                                "-x".into(),
                                "--audio-format".into(),
                                "wav".into(),
                            ];
                            args.extend(yt_dlp_extra_args());
                            args.push("-o".into());
                            args.push(p.to_string_lossy().into_owned());
                            args.push(source.clone());
                            if let Err(e) = run_command_streaming(
                                "yt-dlp",
                                &args,
                                &worker_cancel,
                                &evt_tx,
                                job_name,
                                &loc(ui, "Stage 1/4: kaynak ses indiriliyor", "Stage 1/4: downloading source audio"),
                                0.12,
                            ) {
                                let _ = evt_tx.send(WorkerEvent::Error(e));
                                continue;
                            }
                        }
                        p
                    } else {
                        // Yerel dosya: XTTS referansı için wav'a çevir.
                        let p = dir.join("dub_ref.wav");
                        let args: Vec<String> = vec![
                            "-y".into(),
                            "-vn".into(),
                            "-i".into(),
                            source.clone(),
                            "-ar".into(),
                            "24000".into(),
                            "-ac".into(),
                            "1".into(),
                            p.to_string_lossy().into_owned(),
                        ];
                        if let Err(e) = run_command_streaming(
                            "ffmpeg",
                            &args,
                            &worker_cancel,
                            &evt_tx,
                            job_name,
                            &loc(ui, "Stage 1/4: kaynak ses hazırlanıyor", "Stage 1/4: preparing source audio"),
                            0.12,
                        ) {
                            let _ = evt_tx.send(WorkerEvent::Error(e));
                            continue;
                        }
                        p
                    };

                    // Referans sesi: kullanici temiz kayit sectiyse o,
                    // secmediyse kaynak sesin kendisi klon referansi olur.
                    // Metin/SRT her zaman kaynak sesten uretilir; toplam
                    // sure esitlemesi de kaynak sese gore yapilir.
                    let source_wav = ref_wav.clone();
                    let clone_ref_wav: PathBuf = match &reference_path {
                        Some(r) if !r.trim().is_empty() && Path::new(r).exists() => {
                            PathBuf::from(r)
                        }
                        _ => source_wav.clone(),
                    };
                    if clone_ref_wav != source_wav {
                        let _ = evt_tx.send(WorkerEvent::LogLine {
                            job_name: job_name.to_owned(),
                            line: format!(
                                "{}: {}",
                                loc(ui, "Referans ses kullanılıyor", "Using reference voice"),
                                clone_ref_wav.display()
                            ),
                        });
                    } else if matches!(reference_path.as_deref(), Some(r) if !r.trim().is_empty()) {
                        let _ = evt_tx.send(WorkerEvent::LogLine {
                            job_name: job_name.to_owned(),
                            line: loc(
                                ui,
                                "Referans dosyası bulunamadı; kaynak ses kullanılıyor",
                                "Reference file not found; using source voice",
                            ),
                        });
                    }

                    // 2) Whisper 16 kHz girdisi.
                    let whisper_wav = dir.join("dub_whisper_16k.wav");
                    let prep_args: Vec<String> = vec![
                        "-y".into(),
                        "-vn".into(),
                        "-i".into(),
                        ref_wav.to_string_lossy().into_owned(),
                        "-ar".into(),
                        "16000".into(),
                        "-ac".into(),
                        "1".into(),
                        whisper_wav.to_string_lossy().into_owned(),
                    ];
                    if let Err(e) = run_command_streaming(
                        "ffmpeg",
                        &prep_args,
                        &worker_cancel,
                        &evt_tx,
                        job_name,
                        &loc(ui, "Stage 2/4: whisper girdisi", "Stage 2/4: whisper input"),
                        0.22,
                    ) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }

                    // 3) Whisper: KAYNAK dilde dogru transkript (bolumleme saglam),
                    // sonra gercek ceviri (MarianMT). Hedefi whisper'a zorlamak
                    // cue'larda Turkce parcalar ve tekrarlar uretiyordu.
                    let whisper_model = models.join("ggml-large-v3-turbo.bin");
                    if !whisper_model.exists() {
                        let _ = evt_tx.send(WorkerEvent::Error(format!(
                            "{}: {}",
                            loc(ui, "Whisper modeli bulunamadı", "Whisper model not found"),
                            whisper_model.display()
                        )));
                        continue;
                    }
                    let prefix = dir.join("dub_transcript");
                    let prefix_str = prefix.to_string_lossy().into_owned();
                    let mut whisper_args: Vec<String> = vec![
                        "-m".into(),
                        whisper_model.to_string_lossy().into_owned(),
                    ];
                    if let Some(code) = &source_lang {
                        whisper_args.push("-l".into());
                        whisper_args.push(code.clone());
                    }
                    whisper_args.extend([
                        "-osrt".into(),
                        "-of".into(),
                        prefix_str.clone(),
                        whisper_wav.to_string_lossy().into_owned(),
                    ]);
                    let _ = evt_tx.send(WorkerEvent::LogLine {
                        job_name: job_name.to_owned(),
                        line: format!(
                            "{}: {}={:?} {}={} ({})",
                            loc(ui, "Diller", "Languages"),
                            loc(ui, "kaynak", "source"),
                            source_lang,
                            loc(ui, "hedef", "target"),
                            target_lang,
                            loc(ui, "whisper kaynak dilde", "whisper in source language")
                        ),
                    });
                    if let Err(e) = run_command_streaming(
                        "whisper-cli",
                        &whisper_args,
                        &worker_cancel,
                        &evt_tx,
                        job_name,
                        &loc(ui, "Stage 2/4: Kaynak dil SRT (whisper)", "Stage 2/4: Source-language SRT (whisper)"),
                        0.34,
                    ) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }
                    let srt_src = PathBuf::from(format!("{prefix_str}.srt"));
                    if !srt_src.exists() {
                        let _ = evt_tx.send(WorkerEvent::Error(loc(
                            ui,
                            "Whisper SRT üretemedi",
                            "Whisper could not produce an SRT",
                        )));
                        continue;
                    }
                    let src_text = std::fs::read_to_string(&srt_src).unwrap_or_default();
                    let src_eff = source_lang
                        .clone()
                        .unwrap_or_else(|| detect_source_lang(&src_text));
                    let src_srt = Path::new(&exports_dir)
                        .join(format!("{base_stem}_{}.srt", lang_word(&src_eff)));
                    let _ = std::fs::copy(&srt_src, &src_srt);
                    let _ = evt_tx.send(WorkerEvent::LogLine {
                        job_name: job_name.to_owned(),
                        line: format!(
                            "{} ({}): {}",
                            loc(ui, "Kaynak dil SRT kaydedildi", "Source-language SRT saved"),
                            src_eff,
                            src_srt.display()
                        ),
                    });

                    // 3b) Ceviri: kaynak SRT -> hedef dil SRT (MarianMT).
                    let en_srt: PathBuf = if src_eff == target_lang {
                        src_srt.clone()
                    } else {
                        let translated = Path::new(&exports_dir)
                            .join(format!("{base_stem}_{}.srt", lang_word(&target_lang)));
                        let tr_script = app_root()
                            .join("scripts")
                            .join("translate_srt.py")
                            .to_string_lossy()
                            .into_owned();
                        let tr_args: Vec<String> = vec![
                            tr_script,
                            "--srt-file".into(),
                            src_srt.to_string_lossy().into_owned(),
                            "--out".into(),
                            translated.to_string_lossy().into_owned(),
                            "--src".into(),
                            src_eff.clone(),
                            "--tgt".into(),
                            target_lang.clone(),
                            "--device".into(),
                            device_pref.clone(),
                            "--ui-lang".into(),
                            ui_lang.clone(),
                        ];
                        let tr_result = run_command_streaming(
                            "python",
                            &tr_args,
                            &worker_cancel,
                            &evt_tx,
                            job_name,
                            &format!(
                                "Stage 2/4: {} {}->{}",
                                loc(ui, "Çeviri", "Translation"),
                                src_eff, target_lang
                            ),
                            0.45,
                        );
                        if tr_result.is_ok() && translated.exists() {
                            // Cue sayisi kaynakla ayni olmali; degilse hatali/
                            // eksik SRT ile dublaja devam etme, isi durdur.
                            let src_cues = src_text
                                .lines()
                                .filter(|l| l.contains("-->"))
                                .count();
                            let tr_cues = std::fs::read_to_string(&translated)
                                .map(|t| t.lines().filter(|l| l.contains("-->")).count())
                                .unwrap_or(0);
                            if src_cues > 0 && tr_cues != src_cues {
                                let _ = evt_tx.send(WorkerEvent::Error(format!(
                                    "{}: kaynak {} cue, hedef {} cue",
                                    loc(
                                        ui,
                                        "Ceviri SRT cue sayisi uyumsuz; is durduruldu",
                                        "Translation SRT cue count mismatch; job stopped"
                                    ),
                                    src_cues,
                                    tr_cues
                                )));
                                continue;
                            }
                            let _ = evt_tx.send(WorkerEvent::LogLine {
                                job_name: job_name.to_owned(),
                                line: format!(
                                    "{}: {} ({} cue)",
                                    loc(ui, "Hedef dil SRT kaydedildi", "Target-language SRT saved"),
                                    translated.display(),
                                    tr_cues
                                ),
                            });
                            translated
                        } else {
                            // Hedef dili whisper'a zorlayan yedek yol karisik/
                            // eksik SRT urettigi icin kaldirildi; is hata ile durur.
                            let _ = evt_tx.send(WorkerEvent::Error(loc(
                                ui,
                                "Ceviri basarisiz; hedef dil SRT uretilemedi, is durduruldu",
                                "Translation failed; target-language SRT could not be produced, job stopped",
                            )));
                            continue
                        }
                    };

                    // 4) Seçilen motorla senkron dublaj (her cue kaynak zamanında).
                    let xtts_ok = models.join("xtts_model.pth").exists()
                        && models.join("xtts_config.json").exists()
                        && models.join("xtts_vocab.json").exists()
                        && models.join("xtts_speakers.pth").exists();
                    let (script_name, py_program, engine_ok, engine_label) =
                        ("xtts_dub.py", "python".to_owned(), xtts_ok, "XTTS-v2");
                    if !engine_ok {
                        let _ = evt_tx.send(WorkerEvent::Error(format!(
                            "{} ({})",
                            loc(ui, "Model dosyalari bulunamadı", "Model files not found"),
                            engine_label
                        )));
                        continue;
                    }
                    let synth_wav = dir.join("dubbed_en.wav");
                    let synth_wav_str = synth_wav.to_string_lossy().into_owned();
                    let dub_script = app_root()
                        .join("scripts")
                        .join(script_name)
                        .to_string_lossy()
                        .into_owned();
                    let dub_args: Vec<String> = vec![
                        dub_script,
                        "--ref".into(),
                        clone_ref_wav.to_string_lossy().into_owned(),
                        "--srt-file".into(),
                        en_srt.to_string_lossy().into_owned(),
                        "--out".into(),
                        synth_wav_str.clone(),
                        "--lang".into(),
                        target_lang.clone(),
                        "--device".into(),
                        device_pref.clone(),
                        "--ui-lang".into(),
                        ui_lang.clone(),
                        "--source-audio".into(),
                        source_wav.to_string_lossy().into_owned(),
                    ];
                    let _ = evt_tx.send(WorkerEvent::LogLine {
                        job_name: job_name.to_owned(),
                        line: format!(
                            "{} {}: {} · SRT: {}",
                            engine_label,
                            loc(ui, "dublaj dili", "dubbing language"),
                            target_lang,
                            en_srt.display()
                        ),
                    });
                    if let Err(e) = run_command_streaming(
                        &py_program,
                        &dub_args,
                        &worker_cancel,
                        &evt_tx,
                        job_name,
                        &format!("Stage 3/4: {} - {} ({}, {} {})", engine_label, loc(ui, "dublaj", "dubbing"), loc(ui, "senkron", "synced"), loc(ui, "hedef", "target"), target_lang),
                        0.62,
                    ) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }

                    // Toplam sureyi kaynak sesle esitle (kisa ise sessizlik).
                    if let Some(target_dur) = media_duration_seconds(&source_wav) {
                        if match_wav_duration(&synth_wav, target_dur) {
                            let _ = evt_tx.send(WorkerEvent::LogLine {
                                job_name: job_name.to_owned(),
                                line: format!(
                                    "{}: {:.2} {}",
                                    loc(ui, "Dublaj süresi kaynakla eşitlendi", "Dub duration matched to source"),
                                    target_dur,
                                    loc(ui, "sn", "s")
                                ),
                            });
                        }
                    }

                    let custom_stem = output_name
                        .as_deref()
                        .map(sanitize_file_stem)
                        .filter(|s| !s.is_empty());

                    if !is_video {
                        let dest = match &custom_stem {
                            Some(stem) => unique_output_path(
                                Path::new(&exports_dir),
                                stem,
                                "wav",
                            ),
                            None => unique_output_path(
                                Path::new(&exports_dir),
                                &format!(
                                    "{base_stem}_{}",
                                    lang_word(&target_lang)
                                ),
                                "wav",
                            ),
                        };
                        match std::fs::copy(&synth_wav, &dest) {
                            Ok(_) => {
                                let _ = evt_tx.send(WorkerEvent::RenderFinished {
                                    output_path: dest.to_string_lossy().into_owned(),
                                });
                            }
                            Err(e) => {
                                let _ = evt_tx.send(WorkerEvent::Error(format!(
                                    "{}: {e}",
                                    loc(ui, "Dublaj çıktısı kopyalanamadı", "Could not copy dub output")
                                )));
                            }
                        }
                        continue;
                    }

                    // Video: kaynagin goruntusu + dublaj sesi.
                    let out_mp4 = match &custom_stem {
                        Some(stem) => {
                            unique_output_path(Path::new(&exports_dir), stem, "mp4")
                        }
                        None => unique_output_path(
                            Path::new(&exports_dir),
                            &format!(
                                "{base_stem}_{}",
                                lang_word(&target_lang)
                            ),
                            "mp4",
                        ),
                    };
                    let out_mp4_str = out_mp4.to_string_lossy().into_owned();
                    let mux_result = if is_youtube {
                        let video_src = dir.join("dub_source_video.mp4");
                        let video_str = video_src.to_string_lossy().into_owned();
                        let mut dl_args: Vec<String> = vec![
                            "-f".into(),
                            video_format_selector(&quality),
                            "--merge-output-format".into(),
                            "mp4".into(),
                        ];
                        dl_args.extend(yt_dlp_extra_args());
                        dl_args.push("-o".into());
                        dl_args.push(video_str.clone());
                        dl_args.push(source.clone());
                        run_command_streaming(
                            "yt-dlp",
                            &dl_args,
                            &worker_cancel,
                            &evt_tx,
                            job_name,
                            &loc(ui, "Stage 4/4: kaynak video indiriliyor", "Stage 4/4: downloading source video"),
                            0.80,
                        )
                        .and_then(|()| {
                            let args: Vec<String> = vec![
                                "-y".into(),
                                "-i".into(),
                                video_str,
                                "-i".into(),
                                synth_wav_str.clone(),
                                "-c:v".into(),
                                "copy".into(),
                                "-c:a".into(),
                                "aac".into(),
                                "-map".into(),
                                "0:v:0".into(),
                                "-map".into(),
                                "1:a:0".into(),
                                out_mp4_str.clone(),
                            ];
                            run_command_streaming(
                                "ffmpeg",
                                &args,
                                &worker_cancel,
                                &evt_tx,
                                job_name,
                                "Stage 4/4: video mux",
                                0.95,
                            )
                        })
                    } else {
                        let args: Vec<String> = vec![
                            "-y".into(),
                            "-i".into(),
                            source.clone(),
                            "-i".into(),
                            synth_wav_str.clone(),
                            "-c:v".into(),
                            "copy".into(),
                            "-c:a".into(),
                            "aac".into(),
                            "-map".into(),
                            "0:v:0".into(),
                            "-map".into(),
                            "1:a:0".into(),
                            out_mp4_str.clone(),
                        ];
                        match run_command_streaming(
                            "ffmpeg",
                            &args,
                            &worker_cancel,
                            &evt_tx,
                            job_name,
                            "Stage 4/4: video mux",
                            0.95,
                        ) {
                            Ok(()) => Ok(()),
                            Err(_mux_err) => {
                                // Kaynakta video akisi yoksa (ses dosyasi secildiyse)
                                // dublaj sesinin dalga formuyla video uretilir.
                                let _ = evt_tx.send(WorkerEvent::LogLine {
                                    job_name: job_name.to_owned(),
                                    line: loc(
                                        ui,
                                        "Kaynakta video yok; dalga formu video uretiliyor",
                                        "Source has no video stream; generating waveform video",
                                    ),
                                });
                                let bg_args: Vec<String> = vec![
                                    "-y".into(),
                                    "-i".into(),
                                    synth_wav_str.clone(),
                                    "-filter_complex".into(),
                                    "[0:a]showwaves=s=1280x720:mode=cline:rate=15[v]".into(),
                                    "-map".into(),
                                    "[v]".into(),
                                    "-map".into(),
                                    "0:a:0".into(),
                                    "-c:v".into(),
                                    "libx264".into(),
                                    "-pix_fmt".into(),
                                    "yuv420p".into(),
                                    "-c:a".into(),
                                    "aac".into(),
                                    "-shortest".into(),
                                    out_mp4_str.clone(),
                                ];
                                run_command_streaming(
                                    "ffmpeg",
                                    &bg_args,
                                    &worker_cancel,
                                    &evt_tx,
                                    job_name,
                                    "Stage 4/4: video mux",
                                    0.95,
                                )
                            }
                        }
                    };
                    match mux_result {
                        Ok(()) => {
                            let _ = evt_tx.send(WorkerEvent::RenderFinished {
                                output_path: out_mp4_str,
                            });
                        }
                        Err(e) => {
                            let _ = evt_tx.send(WorkerEvent::Error(e));
                        }
                    }
                }
                WorkerCommand::DubFromSrt {
                    srt_path,
                    reference_path,
                    target_lang,
                    ui_lang,
                    output_name,
                    device_pref,
                    models_dir,
                    exports_dir,
                } => {
                    // Hazır SRT + referans sesle senkron seslendirme (URL gerekmez).
                    let ui = ui_lang.as_str();
                    let job_name = "cloned_voice";
                    let dir = std::env::temp_dir().join("sideover_jobs");
                    let _ = std::fs::create_dir_all(&dir);
                    clean_job_dir(&dir);
                    let _ = std::fs::create_dir_all(&exports_dir);
                    let models = expand_tilde(&models_dir);
                    // Eksik harici araçlar (ffmpeg/deno) ilk seferde kurulur.
                    if needs_runtime_deps() {
                        let _ = evt_tx.send(WorkerEvent::LogLine {
                            job_name: job_name.to_owned(),
                            line: loc(
                                ui,
                                "Harici araçlar eksik: otomatik kuruluyor (yalnızca ilk sefer)…",
                                "External tools missing: installing automatically (first time only)…",
                            ),
                        });
                    }
                    if let Err(e) = ensure_runtime_deps_quiet() {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }
                    // Eksik modeller (ilk kurulumda ~3.5 GB) otomatik indirilir;
                    // kuruluysa bu adım atlanır.
                    if needs_models(&models) {
                        let _ = evt_tx.send(WorkerEvent::LogLine {
                            job_name: job_name.to_owned(),
                            line: loc(
                                ui,
                                "Modeller eksik: otomatik indiriliyor (yalnızca ilk sefer)…",
                                "Models missing: downloading automatically (first time only)…",
                            ),
                        });
                    }
                    if let Err(e) = ensure_models_quiet(&models) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }
                    if !Path::new(&srt_path).exists() {
                        let _ = evt_tx.send(WorkerEvent::Error(format!(
                            "{}: {srt_path}",
                            loc(ui, "SRT bulunamadı", "SRT not found")
                        )));
                        continue;
                    }
                    let ref_wav = match reference_path.filter(|r| !r.trim().is_empty()) {
                        Some(r) if Path::new(&r).exists() => PathBuf::from(r),
                        _ => {
                            let _ = evt_tx.send(WorkerEvent::Error(loc(
                                ui,
                                "Hazır SRT ile seslendirme için önce referans ses seçin (panelden Ses Seç veya Outputs'tan Referans Yap)",
                                "Select a reference voice first for ready-SRT dubbing (Choose Audio in the panel or Make Reference in Outputs)",
                            )));
                            continue;
                        }
                    };
                    let xtts_ok = models.join("xtts_model.pth").exists()
                        && models.join("xtts_config.json").exists()
                        && models.join("xtts_vocab.json").exists()
                        && models.join("xtts_speakers.pth").exists();
                    let (script_name, py_program, engine_ok, engine_label) =
                        ("xtts_dub.py", "python".to_owned(), xtts_ok, "XTTS-v2");
                    if !engine_ok {
                        let _ = evt_tx.send(WorkerEvent::Error(format!(
                            "{} ({})",
                            loc(ui, "Model dosyalari bulunamadı", "Model files not found"),
                            engine_label
                        )));
                        continue;
                    }
                    let synth_wav = dir.join("dubbed_from_srt.wav");
                    let synth_wav_str = synth_wav.to_string_lossy().into_owned();
                    let dub_script = app_root()
                        .join("scripts")
                        .join(script_name)
                        .to_string_lossy()
                        .into_owned();
                    let dub_args: Vec<String> = vec![
                        dub_script,
                        "--ref".into(),
                        ref_wav.to_string_lossy().into_owned(),
                        "--srt-file".into(),
                        srt_path.clone(),
                        "--out".into(),
                        synth_wav_str.clone(),
                        "--lang".into(),
                        target_lang.clone(),
                        "--device".into(),
                        device_pref.clone(),
                        "--ui-lang".into(),
                        ui_lang.clone(),
                    ];
                    let _ = evt_tx.send(WorkerEvent::LogLine {
                        job_name: job_name.to_owned(),
                        line: format!(
                            "{} {}: {} · SRT: {}",
                            engine_label,
                            loc(ui, "dublaj dili", "dubbing language"),
                            target_lang, srt_path
                        ),
                    });
                    if let Err(e) = run_command_streaming(
                        &py_program,
                        &dub_args,
                        &worker_cancel,
                        &evt_tx,
                        job_name,
                        &format!("Stage: {} - {}", engine_label, loc(ui, "dublaj (hazır SRT, senkron)", "dubbing (ready SRT, synced)")),
                        0.60,
                    ) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }
                    let custom_stem = output_name
                        .as_deref()
                        .map(sanitize_file_stem)
                        .filter(|s| !s.is_empty());
                    // SRT adından kaynak gövdeyi al (dil ekini at) — çıktı aynı isimle.
                    let srt_stem = Path::new(&srt_path)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .map(|s| strip_lang_suffix(&s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "dub".to_owned());
                    let dest = match &custom_stem {
                        Some(stem) => {
                            unique_output_path(Path::new(&exports_dir), stem, "wav")
                        }
                        None => unique_output_path(
                            Path::new(&exports_dir),
                            &format!(
                                "{srt_stem}_{}",
                                lang_word(&target_lang)
                            ),
                            "wav",
                        ),
                    };
                    match std::fs::copy(&synth_wav, &dest) {
                        Ok(_) => {
                            let _ = evt_tx.send(WorkerEvent::RenderFinished {
                                output_path: dest.to_string_lossy().into_owned(),
                            });
                        }
                        Err(e) => {
                            let _ = evt_tx.send(WorkerEvent::Error(format!(
                                "{}: {e}",
                                loc(ui, "Dublaj çıktısı kopyalanamadı", "Could not copy dub output")
                            )));
                        }
                    }
                }
            }
        }
    });

    (cmd_tx, evt_rx, cancel_flag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_tilde_joins_home() {
        let expanded = expand_tilde("~/SideOver/models/");
        assert!(expanded.ends_with("SideOver\\models"));
        assert!(expanded.is_absolute());
    }

    #[test]

    #[test]
    fn resolve_program_fallback() {
        let resolved = resolve_program("definitely-not-a-real-tool-xyz");
        assert_eq!(resolved, PathBuf::from("definitely-not-a-real-tool-xyz"));
        // Kurulum varsa steril ortamdaki yolu döndürmeli.
        let yt = resolve_program("yt-dlp");
        assert!(
            yt == PathBuf::from("yt-dlp") || yt.exists(),
            "yt-dlp çözümü var olmayan yola işaret etmemeli: {}",
            yt.display()
        );
    }

    #[test]
    fn sanitize_stem_replaces_invalid_chars() {
        assert_eq!(sanitize_file_stem("a/b:c?d"), "a_b_c_d");
        assert_eq!(sanitize_file_stem("  hello world.  "), "hello world");
        assert_eq!(sanitize_file_stem(""), "transcript");
        assert_eq!(sanitize_file_stem(&"x".repeat(100)).chars().count(), 80);
    }

    #[test]

    #[test]

    #[test]
    fn cancel_kills_silent_child_promptly() {
        // ffmpeg ilerlemeyi stderr'e yazar, stdout sessizdir; iptal
        // izleyicisi alt süreci öldürmezse bu test 30 sn beklerdi.
        let (tx, _rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_setter = Arc::clone(&cancel);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(800));
            cancel_setter.store(true, Ordering::Relaxed);
        });
        let started = std::time::Instant::now();
        let out_path = std::env::temp_dir().join(format!(
            "sideover_cancel_test_{}.wav",
            std::process::id()
        ));
        let args: Vec<String> = vec![
            "-re".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=440:sample_rate=16000".into(),
            "-t".into(),
            "30".into(),
            out_path.to_string_lossy().into_owned(),
        ];
        let result = run_command_streaming(
            "ffmpeg",
            &args,
            &cancel,
            &tx,
            "test_job",
            "test stage",
            0.5,
        );
        let elapsed = started.elapsed();
        let _ = std::fs::remove_file(&out_path);
        assert!(result.is_err(), "iptal edilen iş Err dönmeli");
        assert!(
            elapsed < Duration::from_secs(20),
            "iptal gec geldi: {elapsed:?}"
        );
    }
}


#[cfg(test)]
mod extra_duration_tests {
    use super::*;

    fn wav_bytes(data_len: usize) -> Vec<u8> {
        let mut v: Vec<u8> = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
        v.extend_from_slice(b"WAVE");
        v.extend_from_slice(b"fmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&16000u32.to_le_bytes());
        v.extend_from_slice(&32000u32.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data_len as u32).to_le_bytes());
        v.extend(std::iter::repeat(0u8).take(data_len));
        v
    }

    #[test]
    fn strip_lang_suffix_cases() {
        assert_eq!(strip_lang_suffix("video_ingilizce"), "video");
        assert_eq!(strip_lang_suffix("video_en"), "video");
        assert_eq!(strip_lang_suffix("my_video"), "my_video");
        assert_eq!(strip_lang_suffix("video"), "video");
        assert_eq!(strip_lang_suffix("a_b_turkce"), "a_b");
    }

    #[test]
    fn wav_duration_seconds_reads_header() {
        let dir = std::env::temp_dir()
            .join(format!("sideover_wavdur_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.wav");
        // 64000 baytk = 2 sn (16 kHz, 16-bit, mono)
        std::fs::write(&p, wav_bytes(64000)).unwrap();
        let d = wav_duration_seconds(&p);
        assert!(d.is_some());
        let d = d.unwrap();
        assert!((d - 2.0).abs() < 0.01, "d={d}");
        // 16000 baytk = 1 sn
        let p2 = dir.join("t2.wav");
        std::fs::write(&p2, wav_bytes(16000)).unwrap();
        let d2 = wav_duration_seconds(&p2).unwrap();
        // 16000 baytk = 0.5 sn (16 kHz, 16-bit, mono)
        assert!((d2 - 0.5).abs() < 0.01, "d2={d2}");
        // WAV degil dosya -> None
        let p3 = dir.join("t3.bin");
        std::fs::write(&p3, b"not a wav").unwrap();
        assert!(wav_duration_seconds(&p3).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unique_output_path_suffixes_existing() {
        let dir = std::env::temp_dir()
            .join(format!("sideover_outpath_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.wav"), b"x").unwrap();
        let p = unique_output_path(&dir, "a", "wav");
        assert_eq!(p.file_name().unwrap().to_string_lossy(), "a_2.wav");
        let p2 = unique_output_path(&dir, "b", "wav");
        assert_eq!(p2.file_name().unwrap().to_string_lossy(), "b.wav");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
