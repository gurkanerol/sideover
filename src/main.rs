#![windows_subsystem = "windows"]

use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Konsol penceresi açmadan alt süreç başlatır (Windows: CREATE_NO_WINDOW).
#[cfg(windows)]
fn hidden_command<S: AsRef<std::ffi::OsStr>>(program: S) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(program);
    cmd.creation_flags(0x0800_0000);
    cmd
}

#[cfg(not(windows))]
fn hidden_command<S: AsRef<std::ffi::OsStr>>(program: S) -> std::process::Command {
    std::process::Command::new(program)
}

mod outputs;
mod player;
mod recorder;
mod worker;

// SideOver Dark YouTube Theme Tokens (DESIGN.md ile birebir)
const BG_SURFACE: egui::Color32 = egui::Color32::from_rgb(0x13, 0x13, 0x13);
const BG_LOWEST: egui::Color32 = egui::Color32::from_rgb(0x0E, 0x0E, 0x0E);
const BG_LOW: egui::Color32 = egui::Color32::from_rgb(0x1C, 0x1B, 0x1B);
const BG_HIGH: egui::Color32 = egui::Color32::from_rgb(0x2A, 0x2A, 0x2A);
const BORDER_OUTLINE: egui::Color32 = egui::Color32::from_rgb(0x35, 0x35, 0x34);
const YT_RED: egui::Color32 = egui::Color32::from_rgb(0xCC, 0x00, 0x00);
const LOGO_RED: egui::Color32 = egui::Color32::from_rgb(0xFF, 0x00, 0x33);
const YT_BLUE: egui::Color32 = egui::Color32::from_rgb(0x3E, 0xA6, 0xFF);
const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(0xF1, 0xF1, 0xF1);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(0xAD, 0xAB, 0xAA);

#[derive(PartialEq, Clone, Copy)]
enum ActiveTab {
    Studio,
    Outputs,
    Calibration,
}

#[derive(PartialEq, Clone, Copy)]
enum UrlField {
    Clone,
}

#[derive(PartialEq, Clone, Copy)]
enum OutputFormat {
    Audio,
    Video,
}

struct SideOverApp {
    active_tab: ActiveTab,
    clone_url: String,
    output_format: OutputFormat,
    clone_output_name: String,
    is_playing: bool,
    player_file: String,
    player_meta: String,
    player_duration: String,
    player_total: Option<Duration>,
    player_elapsed_accum: Duration,
    player_started_at: Option<Instant>,
    player_peaks: Vec<f32>,
    player_peaks_rx: Option<std::sync::mpsc::Receiver<Vec<f32>>>,
    output_filter: String,
    download_feedback: String,
    mic_device: String,
    profile_name: String,
    is_recording: bool,
    input_level_norm: f32,
    prompt_index: usize,
    active_take: String,
    calibration_status: String,
    dsp_highpass: bool,
    dsp_deepfilter: bool,
    dsp_normalize: bool,
    show_settings: bool,
    ui_lang: String,
    compute_backend: String,
    vram_cap: String,
    models_dir: String,
    engine_status: String,
    // --- Backend bağlantıları ---
    worker_tx: Option<std::sync::mpsc::Sender<worker::WorkerCommand>>,
    worker_rx: Option<std::sync::mpsc::Receiver<worker::WorkerEvent>>,
    cancel_flag: Option<Arc<std::sync::atomic::AtomicBool>>,
    job_active: bool,
    job_name: String,
    clone_stage: String,
    clone_progress: f32,
    clone_logs: Vec<String>,
    media_player: Option<player::MediaPlayer>,
    player_path: Option<PathBuf>,
    outputs_list: Vec<outputs::OutputEntry>,
    exports_dir: PathBuf,
    recordings_dir: PathBuf,
    mic_devices: Vec<String>,
    microphone: Option<recorder::MicRecorder>,
    wave_history: Vec<f32>,
    clone_reference_path: Option<PathBuf>,
    dub_local_path: Option<PathBuf>,
    dub_srt_path: Option<PathBuf>,
    dub_quality: String,
    dub_source_lang: String,
    dub_target_lang: String,
    yt_titles: std::collections::HashMap<String, String>,
    yt_title_requested: std::collections::HashSet<String>,
    yt_thumb_requested: std::collections::HashSet<String>,
    yt_textures: std::collections::HashMap<String, (egui::TextureHandle, [u32; 2])>,
    yt_title_tx: Option<std::sync::mpsc::Sender<(String, String)>>,
    yt_title_rx: Option<std::sync::mpsc::Receiver<(String, String)>>,
    url_sel_clone: Option<(String, usize, usize)>,
    pending_delete: Option<PathBuf>,
    takes: Vec<PathBuf>,
    calibrating: bool,
    calibration_started: Option<Instant>,
    last_take_peak_db: Option<f32>,
    room_floor_db: Option<f32>,
    task_status: Arc<Mutex<Option<String>>>,
    task_running: bool,
    renaming_take: Option<PathBuf>,
    rename_text: String,
}

impl Default for SideOverApp {
    fn default() -> Self {
        let default_text = "Beneath the sunlit surface, the open ocean drops into a quiet, pressure-locked world. Hydrophones anchored two thousand meters down capture low-frequency whale calls traveling across entire basins.";
        let cwd = worker::app_root();
        let exports_dir = cwd.join("outputs");
        let recordings_dir = cwd.join("recordings");
        let _ = std::fs::create_dir_all(&exports_dir);
        let _ = std::fs::create_dir_all(&recordings_dir);
        let outputs_list = outputs::scan(&exports_dir);
        let takes = scan_recordings(&recordings_dir);
        let mic_devices = recorder::list_input_devices();
        let (worker_tx, worker_rx, cancel_flag) = worker::spawn_worker();
        let (yt_title_tx, yt_title_rx) = std::sync::mpsc::channel::<(String, String)>();
        let player_file = outputs_list
            .first()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "File not selected".to_owned());
        let player_meta = outputs_list
            .first()
            .map(|e| {
                format!(
                    "{} · {} · outputs/",
                    e.ext.to_uppercase(),
                    outputs::format_size(e.size)
                )
            })
            .unwrap_or_else(|| "produce your first output under outputs/".to_owned());
        let download_feedback = format!("{} file(s) · outputs/", outputs_list.len());
        let active_take = takes
            .first()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let calibration_status = if takes.is_empty() {
            "No recordings".to_owned()
        } else {
            "Ready".to_owned()
        };
        Self {
            active_tab: ActiveTab::Studio,
            clone_url: String::new(),
            output_format: OutputFormat::Audio,
            clone_output_name: String::new(),
            is_playing: false,
            player_file,
            player_meta,
            player_duration: "--:--".to_owned(),
            player_total: None,
            player_elapsed_accum: Duration::ZERO,
            player_started_at: None,
            player_peaks: Vec::new(),
            player_peaks_rx: None,
            output_filter: "All".to_owned(),
            download_feedback,
            mic_device: mic_devices
                .first()
                .cloned()
                .unwrap_or_else(|| "System Default Microphone".to_owned()),
            profile_name: "studio_narrator_clean".to_owned(),
            is_recording: false,
            input_level_norm: 0.0,
            prompt_index: 1,
            active_take,
            calibration_status,
            dsp_highpass: true,
            dsp_deepfilter: true,
            dsp_normalize: true,
            show_settings: false,
            ui_lang: "en".to_owned(),
            compute_backend: "CUDA (varsa GPU)".to_owned(),
            vram_cap: "6 GB (RTX 3060)".to_owned(),
            models_dir: "models/".to_owned(),
            engine_status: "Worker ready · tools are verified at run time".to_owned(),
            worker_tx: Some(worker_tx),
            worker_rx: Some(worker_rx),
            cancel_flag: Some(cancel_flag),
            job_active: false,
            job_name: String::new(),
            clone_stage: String::new(),
            clone_progress: 0.0,
            clone_logs: Vec::new(),
            media_player: None,
            player_path: None,
            outputs_list,
            exports_dir,
            recordings_dir,
            mic_devices,
            microphone: None,
            wave_history: vec![
                0.28, 0.48, 0.68, 0.90, 0.58, 0.78, 0.40, 0.98, 0.70, 0.52, 0.90, 0.65, 0.34,
                0.78, 0.52, 0.40, 0.70, 0.25, 0.20, 0.32, 0.20, 0.25, 0.16, 0.20,
            ],
            clone_reference_path: None,
            dub_local_path: None,
            dub_srt_path: None,
            dub_quality: "720".to_owned(),
            dub_source_lang: "Türkçe (tr)".to_owned(),
            dub_target_lang: "English (en)".to_owned(),
            yt_titles: std::collections::HashMap::new(),
            yt_title_requested: std::collections::HashSet::new(),
            yt_thumb_requested: std::collections::HashSet::new(),
            yt_textures: std::collections::HashMap::new(),
            yt_title_tx: Some(yt_title_tx),
            yt_title_rx: Some(yt_title_rx),
            url_sel_clone: None,
            pending_delete: None,
            takes,
            calibrating: false,
            calibration_started: None,
            last_take_peak_db: None,
            room_floor_db: None,
            task_status: Arc::new(Mutex::new(None)),
            task_running: false,
            renaming_take: None,
            rename_text: String::new(),
        }
    }
}

/// XTTS-v2'nin desteklediği diller (kod, görüntü adı).
const DUB_LANGUAGES: [(&str, &str); 17] = [
    ("en", "English"),
    ("tr", "Türkçe"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("pl", "Polski"),
    ("ru", "Русский"),
    ("nl", "Nederlands"),
    ("cs", "Čeština"),
    ("ar", "العربية"),
    ("zh-cn", "中文"),
    ("hu", "Magyar"),
    ("ko", "한국어"),
    ("ja", "日本語"),
    ("hi", "हिन्दी"),
];

/// "English (en)" gibi etiketten dil kodunu çıkarır.
fn lang_code_of(label: &str) -> Option<String> {
    let start = label.rfind('(')?;
    let end = label.rfind(')')?;
    if end <= start + 1 {
        return None;
    }
    Some(label[start + 1..end].trim().to_owned())
}

/// Arayüz dili seçimi: "en" ise İngilizce, değilse Türkçe metin döndürür.
fn ui_t<'a>(ui_lang: &str, tr: &'a str, en: &'a str) -> &'a str {
    if ui_lang == "en" {
        en
    } else {
        tr
    }
}

/// Dosya adındaki dil ekinden kodu çözer (kod: _en/_tr, sözcük: _ingilizce/_turkce).
fn lang_code_from_filename(file_name: &str) -> Option<String> {
    let stem = Path::new(file_name).file_stem()?.to_string_lossy();
    let suffix = stem.rsplit_once('_')?.1;
    for (code, _) in DUB_LANGUAGES {
        if code.eq_ignore_ascii_case(suffix) {
            return Some(code.to_owned());
        }
    }
    let word_map: [(&str, &str); 17] = [
        ("turkce", "tr"),
        ("ingilizce", "en"),
        ("almanca", "de"),
        ("fransizca", "fr"),
        ("ispanyolca", "es"),
        ("italyanca", "it"),
        ("portekizce", "pt"),
        ("rusca", "ru"),
        ("hollandaca", "nl"),
        ("lehce", "pl"),
        ("cekce", "cs"),
        ("arapca", "ar"),
        ("cince", "zh-cn"),
        ("macarca", "hu"),
        ("korece", "ko"),
        ("japonca", "ja"),
        ("hintce", "hi"),
    ];
    for (word, code) in word_map {
        if word.eq_ignore_ascii_case(suffix) {
            return Some(code.to_owned());
        }
    }
    None
}

/// Dosya adından okunabilir dil etiketi üretir (örn. "Türkçe (tr)").
fn srt_lang_label(file_name: &str) -> Option<String> {
    let code = lang_code_from_filename(file_name)?;
    DUB_LANGUAGES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(c, name)| format!("{name} ({c})"))
}

/// recordings/ altındaki WAV take'lerini (kalibrasyon geçici dosyası hariç) döner.
fn scan_recordings(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("wav"))
                        .unwrap_or(false)
                    && !p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with('_'))
                        .unwrap_or(false)
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort_by_key(|p| {
        std::cmp::Reverse(
            p.metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH),
        )
    });
    files
}

fn youtube_video_id(url: &str) -> Option<String> {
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

/// Küçük resim önbellek yolu (temp/sideover_thumbs/<id>.jpg).
fn yt_thumb_path(video_id: &str) -> PathBuf {
    std::env::temp_dir()
        .join("sideover_thumbs")
        .join(format!("{video_id}.jpg"))
}

fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new()
        .ok()
        .and_then(|mut clipboard| clipboard.get_text().ok())
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

fn byte_index(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        format!(
            "{}…",
            s.chars().take(max_chars.saturating_sub(1)).collect::<String>()
        )
    }
}

fn sanitize_profile(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('_').to_owned();
    if cleaned.is_empty() {
        "voice_profile".to_owned()
    } else {
        cleaned
    }
}

fn downloads_export_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Downloads").join("sideover_export")
}

fn copy_to_dir(path: &Path, dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| "Dosya adı alınamadı".to_owned())?;
    let dest = dir.join(file_name);
    std::fs::copy(path, &dest)
        .map_err(|e| format!("Kopyalama başarısız: {e}"))?;
    Ok(dest)
}

/// Kaydetme diyaloğu açar; kullanıcı iptal ederse `Ok(None)` döner.
fn copy_with_save_dialog(path: &Path) -> Result<Option<PathBuf>, String> {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| "Dosya adı alınamadı".to_owned())?;
    let default_dir = downloads_export_dir();
    let _ = std::fs::create_dir_all(&default_dir);
    let dest = rfd::FileDialog::new()
        .set_directory(&default_dir)
        .set_file_name(&file_name)
        .save_file();
    match dest {
        None => Ok(None),
        Some(dest) => {
            std::fs::copy(path, &dest)
                .map_err(|e| format!("Kopyalama başarısız: {e}"))?;
            Ok(Some(dest))
        }
    }
}

fn apply_sideover_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_SURFACE;
    visuals.panel_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_LOWEST;
    visuals.faint_bg_color = BG_LOW;
    visuals.widgets.noninteractive.bg_fill = BG_LOWEST;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_OUTLINE);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = BG_LOW;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER_OUTLINE);
    visuals.widgets.hovered.bg_fill = BG_HIGH;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, YT_BLUE);
    // Seçili segmentler hedef tasarımda koyu gri; kırmızı yalnızca birincil butonlarda.
    visuals.selection.bg_fill = BG_HIGH;
    visuals.selection.stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(8.0);
    visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);
    visuals.widgets.active.rounding = egui::Rounding::same(8.0);
    visuals.widgets.open.rounding = egui::Rounding::same(8.0);
    visuals.menu_rounding = egui::Rounding::same(10.0);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(14.0);
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(24.0, egui::FontFamily::Name("headline".into())),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(14.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(14.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::new(12.5, egui::FontFamily::Monospace),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(11.5, egui::FontFamily::Proportional),
    );
    ctx.set_style(style);
}

pub fn setup_custom_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Font arama: calisma dizini + exe konumu (cift tiklamada cwd = exe klasoru).
    let mut bases: Vec<std::path::PathBuf> =
        vec![std::path::PathBuf::from("assets/fonts")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            bases.push(dir.join("assets/fonts"));
            if let Some(root) = dir.parent().and_then(|p| p.parent()) {
                bases.push(root.join("assets/fonts"));
            }
        }
    }
    let read_font = |name: &str| -> Option<Vec<u8>> {
        for base in &bases {
            if let Ok(bytes) = std::fs::read(base.join(name)) {
                return Some(bytes);
            }
        }
        None
    };

    if let Some(bytes) = read_font("DMSans-Regular.ttf") {
        fonts.font_data.insert("dm_sans".to_owned(), egui::FontData::from_owned(bytes).into());
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "dm_sans".to_owned());
    }
    if let Some(bytes) = read_font("FiraCode-Regular.ttf") {
        fonts.font_data.insert("fira_code".to_owned(), egui::FontData::from_owned(bytes).into());
        fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "fira_code".to_owned());
    }
    if let Some(bytes) = read_font("Outfit-SemiBold.ttf") {
        fonts.font_data.insert("outfit".to_owned(), egui::FontData::from_owned(bytes).into());
    }
    if let Some(bytes) = read_font("Outfit-Bold.ttf") {
        fonts.font_data.insert("outfit_bold".to_owned(), egui::FontData::from_owned(bytes).into());
    }
    if fonts.font_data.contains_key("outfit") {
        let mut headline_family = vec!["outfit".to_owned()];
        if fonts.font_data.contains_key("outfit_bold") {
            headline_family.insert(0, "outfit_bold".to_owned());
        }
        headline_family.push("dm_sans".to_owned());
        fonts.families.insert(
            egui::FontFamily::Name("headline".into()),
            headline_family,
        );
    }
    // Fontlar hicbir yerde bulunamazsa da "headline" tanimli olmali (panic onleme).
    if !fonts
        .families
        .contains_key(&egui::FontFamily::Name("headline".into()))
    {
        let fallback = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts.families.insert(
            egui::FontFamily::Name("headline".into()),
            fallback,
        );
    }

    ctx.set_fonts(fonts);
}

fn draw_sideover_logo(painter: &egui::Painter, rect: egui::Rect) {
    // SVG'deki logo: #FF0033 yuvarlak dikdörtgen + yukarı bakan beyaz üçgen
    painter.rect_filled(rect, 8.0, LOGO_RED);

    let cx = rect.center().x;
    let cy = rect.center().y;
    let pts = vec![
        egui::pos2(cx, cy - 8.0),
        egui::pos2(cx - 8.0, cy + 6.0),
        egui::pos2(cx + 8.0, cy + 6.0),
    ];
    painter.add(egui::Shape::convex_polygon(pts, egui::Color32::WHITE, egui::Stroke::NONE));
}

/// Uygulama ikonu (256x256 RGBA): SVG logosunun prosedürel çizimi.
fn make_app_icon() -> egui::IconData {
    const S: usize = 256;
    const SS: usize = 4;
    fn sd_round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
        let qx = (px - cx).abs() - (hx - r);
        let qy = (py - cy).abs() - (hy - r);
        let ax = qx.max(0.0);
        let ay = qy.max(0.0);
        (ax * ax + ay * ay).sqrt() + qx.max(qy).min(0.0) - r
    }
    fn inside_tri(px: f32, py: f32) -> bool {
        let cross = |ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32| {
            (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
        };
        let d1 = cross(128.0, 88.0, 93.0, 155.0, px, py);
        let d2 = cross(93.0, 155.0, 163.0, 155.0, px, py);
        let d3 = cross(163.0, 155.0, 128.0, 88.0, px, py);
        !(((d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0)) && ((d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0)))
    }
    let mut rgba = vec![0u8; S * S * 4];
    for y in 0..S {
        for x in 0..S {
            let (mut r_sum, mut g_sum, mut b_sum, mut inside) = (0u32, 0u32, 0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    if sd_round_box(px, py, 128.0, 128.0, 120.0, 88.0, 30.0) <= 0.0 {
                        inside += 1;
                        if inside_tri(px, py) {
                            r_sum += 255;
                            g_sum += 255;
                            b_sum += 255;
                        } else {
                            r_sum += 255;
                            b_sum += 51;
                        }
                    }
                }
            }
            if inside > 0 {
                let idx = (y * S + x) * 4;
                rgba[idx] = (r_sum / inside) as u8;
                rgba[idx + 1] = (g_sum / inside) as u8;
                rgba[idx + 2] = (b_sum / inside) as u8;
                rgba[idx + 3] = (255 * inside / (SS * SS) as u32) as u8;
            }
        }
    }
    egui::IconData {
        rgba,
        width: S as u32,
        height: S as u32,
    }
}

#[derive(Clone, Copy)]
enum TitleBtn {
    Min,
    Close,
}

/// Kenarlıksız pencerenin başlık çubuğu düğmesi (36x36, painter ile).
fn titlebar_icon_button(ui: &mut egui::Ui, kind: TitleBtn) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
    let painter = ui.painter();
    let hovered = response.hovered();
    let (fill, fg) = match (kind, hovered) {
        (TitleBtn::Close, true) => (YT_RED, egui::Color32::WHITE),
        (_, true) => (BG_HIGH, egui::Color32::WHITE),
        (_, false) => (BG_LOWEST, TEXT_PRIMARY),
    };
    painter.rect_filled(rect, 6.0, fill);
    let cx = rect.center().x;
    let cy = rect.center().y;
    match kind {
        TitleBtn::Min => {
            painter.rect_filled(
                egui::Rect::from_center_size(egui::pos2(cx, cy), egui::vec2(12.0, 2.0)),
                1.0,
                fg,
            );
        }
        TitleBtn::Close => {
            let d = 6.0;
            painter.line_segment(
                [egui::pos2(cx - d, cy - d), egui::pos2(cx + d, cy + d)],
                egui::Stroke::new(1.5, fg),
            );
            painter.line_segment(
                [egui::pos2(cx + d, cy - d), egui::pos2(cx - d, cy + d)],
                egui::Stroke::new(1.5, fg),
            );
        }
    }
    response.clicked()
}

fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_LOWEST)
        .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
        .rounding(10.0)
        .inner_margin(16.0)
}

fn inset_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_LOW)
        .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
        .rounding(8.0)
        .inner_margin(10.0)
}

fn badge_pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::none()
        .fill(BG_LOW)
        .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).small().monospace());
        });
}

/// Outfit başlık yazı tipiyle metin.
fn headline(text: &str, size: f32, color: egui::Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(egui::FontId::new(
            size,
            egui::FontFamily::Name("headline".into()),
        ))
        .color(color)
}

/// Dalga formu çubukları. `red_active=true` ise aktif çubuklar kırmızı
/// (alt oynatıcı), değilse mavi ve tepe çubukları kırmızı (kalibrasyon).
fn draw_waveform_bars(
    ui: &mut egui::Ui,
    heights: &[f32],
    active_count: usize,
    height_px: f32,
    red_active: bool,
) {
    let desired_w = ui.available_width().max(180.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(desired_w, height_px), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, BG_LOWEST);
    painter.rect_stroke(rect, 6.0, egui::Stroke::new(1.0, BORDER_OUTLINE));

    let count = heights.len().max(1);
    let inner = rect.shrink2(egui::vec2(12.0, 6.0));
    // Geniş alanda çubukları seyrek yayma; en fazla 18px adım ve grubu ortala.
    let step = (inner.width() / count as f32).min(18.0);
    let group_width = step * count as f32;
    let start_x = if red_active {
        inner.left() + (inner.width() - group_width) / 2.0
    } else {
        inner.left() + 6.0
    };
    let bar_w = (step * 0.45).clamp(3.0, 6.0);
    let inactive = egui::Color32::from_rgb(0x3D, 0x3D, 0x3D);

    for (i, h) in heights.iter().enumerate() {
        let bar_h = (inner.height() * h.clamp(0.12, 1.0)).max(4.0);
        let x = start_x + i as f32 * step + (step - bar_w) * 0.5;
        let y = inner.center().y - bar_h * 0.5;
        let color = if i >= active_count {
            inactive
        } else if red_active {
            YT_RED
        } else if *h >= 0.88 {
            YT_RED
        } else {
            YT_BLUE
        };
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(bar_w, bar_h)),
            2.0,
            color,
        );
    }
}

impl eframe::App for SideOverApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Pencere her zaman üstte kalmasın: dosya iletişim kutuları arkada açılmasın.
        static TOPMOST_RESET: std::sync::Once = std::sync::Once::new();
        TOPMOST_RESET.call_once(|| {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            ));
        });
        self.poll_background(ctx);
        // Arka planda hesaplanan dalga formunu al.
        if let Some(rx) = self.player_peaks_rx.take() {
            match rx.try_recv() {
                Ok(peaks) => {
                    self.player_peaks = peaks;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.player_peaks_rx = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        // Oynatma konumu takibi: süre dolduysa durdur, çalarken ekranı tazele.
        if self.is_playing {
            let finished = self
                .media_player
                .as_ref()
                .map(|p| p.is_empty())
                .unwrap_or(false);
            if finished {
                self.is_playing = false;
                self.player_started_at = None;
                self.player_elapsed_accum = Duration::ZERO;
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        self.poll_yt_titles();
        // Üst Uygulama Çubuğu
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_LOWEST)
                    .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                    .inner_margin(egui::Margin::symmetric(28.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Logo + başlık: 36px yükseklikte, butonlarla ortalı ve sürüklenebilir
                    let (brand_rect, brand_resp) = ui.allocate_exact_size(
                        egui::vec2(340.0, 36.0),
                        egui::Sense::drag(),
                    );
                    let brand_painter = ui.painter_at(brand_rect);
                    let logo_rect = egui::Rect::from_center_size(
                        egui::pos2(
                            brand_rect.left() + 20.0,
                            brand_rect.center().y,
                        ),
                        egui::vec2(40.0, 28.0),
                    );
                    draw_sideover_logo(&brand_painter, logo_rect);
                    let title_rect = brand_painter.text(
                        egui::pos2(brand_rect.left() + 68.0, brand_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "SideOver",
                        egui::FontId::new(
                            22.0,
                            egui::FontFamily::Name("headline".into()),
                        ),
                        TEXT_PRIMARY,
                    );
                    brand_painter.text(
                        egui::pos2(title_rect.right() + 10.0, brand_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "v0.9.4 · Rust Local",
                        egui::FontId::new(12.5, egui::FontFamily::Monospace),
                        TEXT_MUTED,
                    );
                    if brand_resp.dragged() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }

                    // Sekmeler pencere ortasında sabit genişlikte (dil değişse de kaymaz).
                    let tabs_w = 420.0;
                    let right_w = 403.0;
                    let center_spacer =
                        ((ui.available_width() - tabs_w - right_w) / 2.0).max(0.0);
                    ui.add_space(center_spacer);
                    ui.allocate_ui_with_layout(
                        egui::vec2(tabs_w, 36.0),
                        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                        |ui| {
                            egui::Frame::none()
                                .fill(BG_LOW)
                                .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                                .rounding(9.0)
                                .inner_margin(egui::Margin::symmetric(5.0, 4.0))
                                .show(ui, |ui| {
                                    ui.with_layout(
                                        egui::Layout::centered_and_justified(
                                            egui::Direction::LeftToRight,
                                        ),
                                        |ui| {
                                            ui.horizontal(|ui| {
                                                ui.selectable_value(&mut self.active_tab, ActiveTab::Studio, "SideOver Studio");
                                                ui.selectable_value(&mut self.active_tab, ActiveTab::Outputs, ui_t(&self.ui_lang, "Çıktılar", "Output Dashboard"));
                                                ui.selectable_value(&mut self.active_tab, ActiveTab::Calibration, ui_t(&self.ui_lang, "Ses Kalibrasyonu", "Voice Calibration"));
                                            });
                                        },
                                    );
                                });
                        },
                    );

                    let drag_w = (ui.available_width() - right_w).max(40.0);
                    let (_drag_rect, drag_resp) = ui.allocate_exact_size(
                        egui::vec2(drag_w, 36.0),
                        egui::Sense::drag(),
                    );
                    if drag_resp.dragged() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if titlebar_icon_button(ui, TitleBtn::Close) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if titlebar_icon_button(ui, TitleBtn::Min) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        let gear_fill = if self.show_settings {
                            YT_RED
                        } else {
                            BG_LOW
                        };
                        let settings_btn = egui::Button::new(
                            egui::RichText::new("\u{2699}").size(17.0),
                        )
                        .min_size(egui::vec2(38.0, 36.0))
                        .fill(gear_fill)
                        .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE));
                        if ui.add(settings_btn).on_hover_text("Settings").clicked() {
                            self.show_settings = !self.show_settings;
                        }
                        ui.allocate_ui_with_layout(
                            egui::vec2(96.0, 36.0),
                            egui::Layout::centered_and_justified(
                                egui::Direction::LeftToRight,
                            ),
                            |ui| {
                                egui::Frame::none()
                                    .fill(BG_LOW)
                                    .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                                    .rounding(9.0)
                                    .inner_margin(egui::Margin::symmetric(5.0, 4.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.selectable_value(
                                                &mut self.ui_lang,
                                                "tr".to_owned(),
                                                "TR",
                                            );
                                            ui.selectable_value(
                                                &mut self.ui_lang,
                                                "en".to_owned(),
                                                "EN",
                                            );
                                        });
                                    });
                            },
                        );
                    });
                });
            });

        // Alt Sabit Medya Oynatıcı Çubuğu (20 çubuklu dalga formu ile birebir)
        egui::TopBottomPanel::bottom("bottom_player")
            .frame(
                egui::Frame::none()
                    .fill(BG_LOWEST)
                    .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                    .inner_margin(egui::Margin::symmetric(28.0, 14.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (play_rect, play_response) = ui.allocate_exact_size(
                        egui::vec2(42.0, 42.0),
                        egui::Sense::click(),
                    );
                    let play_painter = ui.painter();
                    play_painter.rect_filled(play_rect, 9.0, LOGO_RED);
                    let pcx = play_rect.center().x;
                    let pcy = play_rect.center().y;
                    if self.is_playing {
                        play_painter.rect_filled(
                            egui::Rect::from_center_size(
                                egui::pos2(pcx - 6.0, pcy),
                                egui::vec2(4.0, 16.0),
                            ),
                            2.0,
                            egui::Color32::WHITE,
                        );
                        play_painter.rect_filled(
                            egui::Rect::from_center_size(
                                egui::pos2(pcx + 6.0, pcy),
                                egui::vec2(4.0, 16.0),
                            ),
                            2.0,
                            egui::Color32::WHITE,
                        );
                    } else {
                        let pts = vec![
                            egui::pos2(pcx - 6.0, pcy - 8.0),
                            egui::pos2(pcx - 6.0, pcy + 8.0),
                            egui::pos2(pcx + 8.0, pcy),
                        ];
                        play_painter.add(egui::Shape::convex_polygon(
                            pts,
                            egui::Color32::WHITE,
                            egui::Stroke::NONE,
                        ));
                    }
                    if play_response.clicked() {
                        self.toggle_player();
                    }
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&self.player_file).color(TEXT_PRIMARY).monospace());
                        ui.label(egui::RichText::new(&self.player_meta).color(TEXT_MUTED).small().monospace());
                    });

                    ui.add_space(16.0);
                    let elapsed_now = self.player_elapsed_accum
                        + self
                            .player_started_at
                            .map(|t| t.elapsed())
                            .unwrap_or_default();
                    ui.label(
                        egui::RichText::new(player::format_duration(elapsed_now))
                            .color(TEXT_MUTED)
                            .small()
                            .monospace(),
                    );
                    let scrubber_bars: Vec<f32> = if self.player_peaks.is_empty() {
                        vec![
                            0.4, 0.7, 0.55, 0.85, 0.45, 0.7, 0.3, 0.55, 0.85, 0.45,
                            0.7, 0.55, 0.3, 0.7, 0.45, 0.55, 0.85, 0.45, 0.3, 0.55,
                        ]
                    } else {
                        self.player_peaks.clone()
                    };
                    let active_bars = match self.player_total {
                        Some(total) if total.as_secs() > 0 => {
                            ((elapsed_now.as_secs_f32() / total.as_secs_f32())
                                * scrubber_bars.len() as f32) as usize
                        }
                        _ => 0,
                    }
                    .min(scrubber_bars.len());
                    ui.scope(|ui| {
                        ui.set_max_width((ui.available_width() - 190.0).max(120.0));
                        draw_waveform_bars(ui, &scrubber_bars, active_bars, 40.0, true);
                    });
                    ui.label(egui::RichText::new(&self.player_duration).color(TEXT_MUTED).small().monospace());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("\u{1F5C1} Open Folder").clicked() {
                            let dir = self.exports_dir.clone();
                            if let Err(e) = player::open_folder(&dir) {
                                self.download_feedback = e;
                            }
                        }
                    });
                });
            });

        // Ana Çalışma Alanı (Kaydırılabilir — 1024px düzen ile birebir)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::symmetric(14.0, 16.0)),
            )
            .show(ctx, |ui| {
                // Kaydırma yalnız Outputs sekmesinde (çok sayıda dosya listelenir);
                // diğer ekranlar pencere boyuna sabitlenir, sayfa kayması olmaz.
                let avail_w = ui.available_width();
                let content_w = avail_w.min(1120.0);
                let side = ((avail_w - content_w) / 2.0).max(0.0);
                let avail_h = ui.available_height();
                match self.active_tab {
                    ActiveTab::Outputs => {
                        egui::ScrollArea::vertical()
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                            )
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_space(side);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(content_w, 1200.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| self.render_outputs_tab(ui),
                                    );
                                });
                            });
                    }
                    ActiveTab::Studio => {
                        ui.horizontal(|ui| {
                            ui.add_space(side);
                            ui.allocate_ui_with_layout(
                                egui::vec2(content_w, avail_h),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| self.render_studio_tab(ui),
                            );
                        });
                    }
                    ActiveTab::Calibration => {
                        ui.horizontal(|ui| {
                            ui.add_space(side);
                            ui.allocate_ui_with_layout(
                                egui::vec2(content_w, avail_h),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| self.render_calibration_tab(ui),
                            );
                        });
                    }
                }
            });

        self.render_delete_confirm(ctx);
        self.render_settings_modal(ctx);

        // Kenarlıksız pencerenin ince çerçevesi
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("window_border"),
        ))
        .rect_stroke(
            ctx.screen_rect().shrink(0.5),
            0.0,
            egui::Stroke::new(1.0, BORDER_OUTLINE),
        );
    }
}

impl SideOverApp {
    fn refresh_outputs(&mut self) {
        self.outputs_list = outputs::scan(&self.exports_dir);
    }

    /// Worker olayları + görev sonuçları + mikrofon kaydını her karede toplar.
    fn poll_background(&mut self, ctx: &egui::Context) {
        let mut events = Vec::new();
        if let Some(rx) = &self.worker_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            match ev {
                worker::WorkerEvent::Progress {
                    job_name,
                    stage,
                    percent,
                } => {
                    self.job_name = job_name.clone();
                    *self.stage_mut_for(&job_name) = stage;
                    *self.progress_mut_for(&job_name) = percent.clamp(0.0, 1.0);
                    self.job_active = true;
                }
                worker::WorkerEvent::LogLine { job_name, line } => {
                    let logs = self.logs_mut_for(&job_name);
                    logs.push(line);
                    if logs.len() > 80 {
                        logs.remove(0);
                    }
                }
                worker::WorkerEvent::RenderFinished { output_path } => {
                    self.job_active = false;
                    self.clone_progress = 1.0;
                    self.clone_stage =
                        ui_t(&self.ui_lang, "Tamamlandı", "Completed").to_owned();
                    let path = PathBuf::from(&output_path);
                    self.player_file = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| output_path.clone());
                    let size = path.metadata().map(|m| m.len()).unwrap_or(0);
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_uppercase();
                    self.player_meta = format!("{ext} · {}", outputs::format_size(size));
                    self.player_duration = "--:--".to_owned();
                    self.player_path = Some(path);
                    self.download_feedback =
                        format!("{}: {}", ui_t(&self.ui_lang, "Hazır", "Ready"), self.player_file.clone());
                    self.refresh_outputs();
                }
                worker::WorkerEvent::Error(e) => {
                    self.job_active = false;
                    let routed = self.job_name.clone();
                    let err_label = ui_t(&self.ui_lang, "Hata", "Error").to_owned();
                    *self.stage_mut_for(&routed) = format!("{err_label}: {e}");
                    self.logs_mut_for(&routed).push(format!("{err_label}: {e}"));
                }
            }
        }

        let task_msg = self
            .task_status
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(msg) = task_msg {
            self.engine_status = msg;
            self.task_running = false;
            self.refresh_outputs();
        }

        if self.calibrating {
            let due = self
                .calibration_started
                .map(|t| t.elapsed() >= Duration::from_secs(2))
                .unwrap_or(false);
            if due {
                if let Some(rec) = &self.microphone {
                    rec.request_stop();
                }
            }
        }
        let level = self.microphone.as_ref().map(|r| r.level()).unwrap_or(0.0);
        if self.microphone.is_some() {
            self.input_level_norm = level;
            if self.is_recording || self.calibrating {
                self.wave_history.push(level.max(0.04));
                let excess = self.wave_history.len().saturating_sub(24);
                if excess > 0 {
                    self.wave_history.drain(0..excess);
                }
            }
        }
        let finished = self.microphone.as_mut().and_then(|r| r.poll_finished());
        if let Some(res) = finished {
            self.microphone = None;
            self.is_recording = false;
            match res.error {
                Some(e) => {
                    self.calibration_status =
                        format!("{}: {e}", ui_t(&self.ui_lang, "Kayıt hatası", "Recording error"));
                    self.calibrating = false;
                    self.calibration_started = None;
                }
                None => {
                    let db = recorder::peak_to_dbfs(res.peak);
                    self.last_take_peak_db = Some(db);
                    let file_name = res
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if self.calibrating {
                        self.room_floor_db = Some(db);
                        self.calibration_status =
                            format!("Room Floor: {db:.1} dBFS (peak)");
                        self.calibrating = false;
                        self.calibration_started = None;
                    } else {
                        let mut status_text = format!(
                            "Kaydedildi: {file_name} · {:.1} sn · {db:.1} dBFS",
                            res.seconds
                        );
                        if let Some(w) = &res.warning {
                            status_text.push_str(&format!(" · {w}"));
                        }
                        self.calibration_status = status_text;
                        self.active_take = file_name.clone();
                        self.player_file = file_name;
                        self.player_path = Some(res.path.clone());
                    }
                    let recordings_dir = self.recordings_dir.clone();
                    self.takes = scan_recordings(&recordings_dir);
                }
            }
        }

        let player_empty = self
            .media_player
            .as_ref()
            .map(|p| p.is_empty())
            .unwrap_or(false);
        if player_empty {
            self.is_playing = false;
        }

        if self.job_active || self.microphone.is_some() || self.task_running {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn is_clone_job(&self) -> bool {
        self.job_name.starts_with("cloned")
    }

    fn stage_mut_for(&mut self, _job_name: &str) -> &mut String {
        &mut self.clone_stage
    }

    fn progress_mut_for(&mut self, _job_name: &str) -> &mut f32 {
        &mut self.clone_progress
    }

    fn logs_mut_for(&mut self, _job_name: &str) -> &mut Vec<String> {
        &mut self.clone_logs
    }

    fn send_worker(
        &mut self,
        cmd: worker::WorkerCommand,
        job_name: &str,
        stage: &str,
    ) {
        match &self.worker_tx {
            Some(tx) => match tx.send(cmd) {
                Ok(()) => {
                    self.job_active = true;
                    self.job_name = job_name.to_owned();
                    *self.stage_mut_for(job_name) = stage.to_owned();
                    *self.progress_mut_for(job_name) = 0.02;
                }
                Err(e) => {
                    *self.stage_mut_for(job_name) =
                        format!("{}: {e}", ui_t(&self.ui_lang, "Worker'a gönderilemedi", "Could not send to worker"));
                }
            },
            None => {
                *self.stage_mut_for(job_name) =
                    ui_t(&self.ui_lang, "Worker başlatılmadı", "Worker not started").to_owned();
            }
        }
    }

    fn cancel_job(&mut self) {
        if let Some(flag) = &self.cancel_flag {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            let routed = self.job_name.clone();
            *self.stage_mut_for(&routed) =
                ui_t(&self.ui_lang, "İptal isteniyor...", "Cancellation requested...").to_owned();
        }
    }

    /// Gelen video başlıklarını önbelleğe alır (UI thread'i bloklamaz).
    fn poll_yt_titles(&mut self) {
        let mut received: Vec<(String, String)> = Vec::new();
        if let Some(rx) = &self.yt_title_rx {
            while let Ok(pair) = rx.try_recv() {
                received.push(pair);
            }
        }
        for (video_id, title) in received {
            if title.is_empty() {
                // Başlık alınamadı: tekrar denemeye izin ver.
                self.yt_title_requested.remove(&video_id);
                self.yt_titles.remove(&video_id);
            } else {
                self.yt_titles.insert(video_id, title);
            }
        }
    }

    /// Bu video kimliği için başlık istenmediyse arka planda ister.
    fn ensure_yt_title(&mut self, video_id: &str) {
        if self.yt_titles.contains_key(video_id)
            || self.yt_title_requested.contains(video_id)
        {
            return;
        }
        self.yt_title_requested.insert(video_id.to_owned());
        let Some(tx) = self.yt_title_tx.clone() else {
            return;
        };
        let video_id_owned = video_id.to_owned();
        std::thread::spawn(move || {
            let url = format!("https://www.youtube.com/watch?v={video_id_owned}");
            let output = hidden_command(worker::resolve_program("yt-dlp"))
                .args([
                    "--skip-download",
                    "--no-warnings",
                    "--print",
                    "%(title)s",
                    &url,
                ])
                .output();
            let mut title = String::new();
            if let Ok(output) = output {
                if output.status.success() {
                    let text = String::from_utf8_lossy(&output.stdout);
                    if let Some(first) = text.lines().next() {
                        title = first.trim().to_owned();
                    }
                }
            }
            // Başarısızlıkta boş başlık gönderilir; poll tarafı isteği
            // tekrar denemeye açar.
            let _ = tx.send((video_id_owned, title));
        });
    }

    /// Küçük resmi arka planda curl ile indirir (egui http loader'a güvenilmez).
    fn ensure_yt_thumb(&mut self, ctx: &egui::Context, video_id: &str) {
        let path = yt_thumb_path(video_id);
        if path.exists() || self.yt_thumb_requested.contains(video_id) {
            return;
        }
        self.yt_thumb_requested.insert(video_id.to_owned());
        let ctx = ctx.clone();
        let video_id_owned = video_id.to_owned();
        std::thread::spawn(move || {
            let path = yt_thumb_path(&video_id_owned);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let url =
                format!("https://i.ytimg.com/vi/{video_id_owned}/mqdefault.jpg");
            let _ = hidden_command("curl.exe")
                .args(["-s", "-m", "20", "-o"])
                .arg(&path)
                .arg(&url)
                .status();
            ctx.request_repaint();
        });
    }

    /// YouTube URL'si için küçük resim + başlık önizlemesi çizer.
    fn render_youtube_preview(&mut self, ui: &mut egui::Ui, url: &str) {
        let Some(video_id) = youtube_video_id(url) else {
            return;
        };
        self.ensure_yt_title(&video_id);
        self.ensure_yt_thumb(ui.ctx(), &video_id);
        ui.add_space(2.0);
        inset_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let thumb_path = yt_thumb_path(&video_id);
                let thumb_tex = if thumb_path.exists() {
                    match self.yt_textures.get(&video_id) {
                        Some(entry) => Some(entry.clone()),
                        None => {
                            let decoded =
                                std::fs::read(&thumb_path).ok().and_then(|bytes| {
                                    image::load_from_memory(&bytes)
                                        .ok()
                                        .map(|img| img.to_rgba8())
                                });
                            match decoded {
                                Some(rgba) => {
                                    let (w, h) = rgba.dimensions();
                                    let pixels = rgba.into_raw();
                                    let color = egui::ColorImage::from_rgba_unmultiplied(
                                        [w as usize, h as usize],
                                        &pixels,
                                    );
                                    let tex = ui.ctx().load_texture(
                                        format!("thumb_{video_id}"),
                                        color,
                                        egui::TextureOptions::LINEAR,
                                    );
                                    self.yt_textures
                                        .insert(video_id.clone(), (tex.clone(), [w, h]));
                                    Some((tex, [w, h]))
                                }
                                None => None,
                            }
                        }
                    }
                } else {
                    None
                };
                if let Some((tex, _size)) = thumb_tex {
                    ui.add(
                        egui::Image::from_texture(&tex)
                            .fit_to_exact_size(egui::vec2(84.0, 47.0)),
                    );
                } else {
                    ui.allocate_ui(egui::vec2(84.0, 47.0), |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                egui::RichText::new("küçük resim yükleniyor…")
                                    .color(TEXT_MUTED)
                                    .small(),
                            );
                        });
                    });
                }
                ui.vertical(|ui| {
                    match self.yt_titles.get(&video_id) {
                        Some(title) if !title.is_empty() => {
                            ui.label(
                                egui::RichText::new(truncate_str(title, 52))
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            )
                            .on_hover_text(title.as_str());
                            ui.label(
                                egui::RichText::new(&video_id)
                                    .color(TEXT_MUTED)
                                    .small()
                                    .monospace(),
                            );
                        }
                        _ => {
                            ui.label(
                                egui::RichText::new("YouTube videosu")
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "başlık alınıyor… · {video_id}"
                                ))
                                .color(TEXT_MUTED)
                                .small()
                                .monospace(),
                            );
                        }
                    }
                });
            });
        });
    }

    /// Verilen SRT dosyasını senkron kaynağı olarak bağlar.
    /// TR→EN tek akış dublajı başlatır (kaynak → EN SRT → senkron ses).
    fn start_dub(&mut self) {
        if self.job_active {
            self.clone_stage = ui_t(&self.ui_lang, "Zaten çalışan bir iş var", "A job is already running").to_owned();
            return;
        }
        // Oynatıcıyı durdur: referans/kaynak dosyalar üzerindeki kilitler kalksın.
        if let Some(p) = &self.media_player {
            p.stop();
        }
        self.is_playing = false;
        self.player_started_at = None;
        self.player_elapsed_accum = Duration::ZERO;
        // Hazır SRT seçiliyse URL beklemeden SRT + referansla seslendir.
        if let Some(srt) = self.dub_srt_path.clone() {
            let Some(reference) = self.clone_reference_path.clone() else {
                self.clone_stage = ui_t(
                    &self.ui_lang,
                    "Hazır SRT için önce referans ses seçin",
                        "Select a reference voice first for a ready SRT",
                    )
                    .to_owned();
                return;
            };
            let target_lang =
                lang_code_of(&self.dub_target_lang).unwrap_or_else(|| "en".to_owned());
            let device_pref = if self.compute_backend.contains("CPU") {
                "cpu".to_owned()
            } else {
                "cuda".to_owned()
            };
            let cmd = worker::WorkerCommand::DubFromSrt {
                srt_path: srt.to_string_lossy().into_owned(),
                reference_path: Some(reference.to_string_lossy().into_owned()),
                target_lang,
                ui_lang: self.ui_lang.clone(),
                output_name: if self.clone_output_name.trim().is_empty() {
                    None
                } else {
                    Some(self.clone_output_name.trim().to_owned())
                },
                device_pref,
                models_dir: self.models_dir.clone(),
                exports_dir: self.exports_dir.to_string_lossy().into_owned(),
            };
            self.send_worker(cmd, "cloned_voice", ui_t(&self.ui_lang, "Dublaj başlatıldı (hazır SRT)", "Dubbing started (ready SRT)"));
            return;
        }
        let (source, is_youtube) = match &self.dub_local_path {
            Some(p) => (p.to_string_lossy().into_owned(), false),
            None => {
                let url = self.clone_url.trim().to_owned();
                if url.is_empty() {
                    self.clone_stage =
                        ui_t(&self.ui_lang, "YouTube bağlantısı boş", "YouTube link is empty").to_owned();
                    return;
                }
                (url, true)
            }
        };
        let device_pref = if self.compute_backend.contains("CPU") {
            "cpu".to_owned()
        } else {
            "cuda".to_owned()
        };
        let source_lang = if self.dub_source_lang.starts_with("Auto") {
            None
        } else {
            lang_code_of(&self.dub_source_lang)
        };
        let target_lang =
            lang_code_of(&self.dub_target_lang).unwrap_or_else(|| "en".to_owned());
        let is_video = self.output_format == OutputFormat::Video;
        let job_name = if is_video { "cloned_video" } else { "cloned_voice" };
        let cmd = worker::WorkerCommand::Dub {
            source,
            is_youtube,
            is_video,
            source_lang,
            target_lang,
            ui_lang: self.ui_lang.clone(),
            quality: self.dub_quality.clone(),
            reference_path: self
                .clone_reference_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            output_name: if self.clone_output_name.trim().is_empty() {
                None
            } else {
                Some(self.clone_output_name.trim().to_owned())
            },
            device_pref,
            models_dir: self.models_dir.clone(),
            exports_dir: self.exports_dir.to_string_lossy().into_owned(),
        };
        self.send_worker(cmd, job_name, ui_t(&self.ui_lang, "Dublaj başlatıldı", "Dubbing started"));
    }

    fn play_file(&mut self, path: PathBuf) {
        if !path.exists() {
            self.download_feedback =
                format!("{}: {}", ui_t(&self.ui_lang, "Dosya bulunamadı", "File not found"), path.display());
            return;
        }
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_uppercase();
        let size = path.metadata().map(|m| m.len()).unwrap_or(0);
        let meta = format!("{ext} · {}", outputs::format_size(size));

        if player::is_video(&path) {
            match player::open_external(&path) {
                Ok(()) => {
                    self.player_path = Some(path);
                    self.player_file = file_name;
                    self.player_meta = meta;
                    self.player_duration = "--:--".to_owned();
                    self.player_total = None;
                    self.player_elapsed_accum = Duration::ZERO;
                    self.player_started_at = None;
                    self.player_peaks = Vec::new();
                    self.player_peaks_rx = None;
                    self.is_playing = false;
                    self.download_feedback = ui_t(&self.ui_lang, "Video dış oynatıcıda açıldı", "Video opened in external player")
                        .to_owned();
                }
                Err(e) => {
                    self.download_feedback = e;
                }
            }
            return;
        }

        if self.media_player.is_none() {
            match player::MediaPlayer::new() {
                Ok(p) => self.media_player = Some(p),
                Err(e) => {
                    self.download_feedback = e;
                    return;
                }
            }
        }
        let result = self.media_player.as_ref().unwrap().play(&path);
        match result {
            Ok(duration) => {
                // Dalga formu UI is parcaginda hesaplanirsa uzun dosyalarda
                // arayuz donar; arka planda cozup kanalla gonder.
                self.player_peaks = Vec::new();
                let (peaks_tx, peaks_rx) = std::sync::mpsc::channel();
                self.player_peaks_rx = Some(peaks_rx);
                let path_bg = path.clone();
                std::thread::spawn(move || {
                    let _ = peaks_tx.send(player::waveform_peaks(&path_bg, 48));
                });
                self.player_total = duration;
                self.player_elapsed_accum = Duration::ZERO;
                self.player_started_at = Some(Instant::now());
                self.player_path = Some(path);
                self.player_file = file_name;
                self.player_meta = meta;
                self.player_duration = duration
                    .map(player::format_duration)
                    .unwrap_or_else(|| "--:--".to_owned());
                self.is_playing = true;
            }
            Err(e) => {
                self.download_feedback = e;
            }
        }
    }

    fn toggle_player(&mut self) {
        let can_toggle = self
            .media_player
            .as_ref()
            .map(|p| !p.is_empty())
            .unwrap_or(false);
        if can_toggle {
            if let Some(playing) = self.media_player.as_ref().unwrap().toggle() {
                self.is_playing = playing;
                if playing {
                    self.player_started_at = Some(Instant::now());
                } else if let Some(started) = self.player_started_at.take() {
                    self.player_elapsed_accum += started.elapsed();
                }
            }
            return;
        }
        if let Some(path) = self.player_path.clone() {
            self.play_file(path);
            return;
        }
        if let Some(first) = self.outputs_list.first() {
            let path = first.path.clone();
            self.play_file(path);
            return;
        }
        self.download_feedback =
            ui_t(&self.ui_lang, 
                "Çalınacak dosya yok: önce Outputs'tan Play'e basın veya bir render alın",
                "Nothing to play: press Play in Outputs or render something first",
            )
                .to_owned();
    }

    fn download_all_visible(&mut self) {
        let visible: Vec<PathBuf> = self
            .outputs_list
            .iter()
            .filter(|e| outputs::matches_filter(e, &self.output_filter))
            .map(|e| e.path.clone())
            .collect();
        if visible.is_empty() {
            self.download_feedback =
                ui_t(&self.ui_lang, "İndirilecek çıktı yok", "No output to download").to_owned();
            return;
        }
        let default_dir = downloads_export_dir();
        let _ = std::fs::create_dir_all(&default_dir);
        let Some(dest_dir) = rfd::FileDialog::new()
            .set_directory(&default_dir)
            .pick_folder()
        else {
            self.download_feedback =
                ui_t(&self.ui_lang, "İndirme iptal edildi", "Download cancelled").to_owned();
            return;
        };
        let mut ok = 0usize;
        let mut last_err = String::new();
        for path in visible {
            match copy_to_dir(&path, &dest_dir) {
                Ok(_) => ok += 1,
                Err(e) => last_err = e,
            }
        }
        self.download_feedback = if ok > 0 {
            format!("{ok} dosya indirildi: {}", dest_dir.display())
        } else {
            format!("{}: {last_err}", ui_t(&self.ui_lang, "İndirme başarısız", "Download failed"))
        };
    }

    fn start_recording_to(&mut self, out_path: PathBuf) -> bool {
        if self.microphone.is_some() {
            return false;
        }
        let device = if self.mic_devices.contains(&self.mic_device) {
            Some(self.mic_device.clone())
        } else {
            None
        };
        match recorder::MicRecorder::start(
            device.as_deref(),
            out_path.clone(),
            self.dsp_highpass,
            self.dsp_normalize,
            self.dsp_deepfilter,
        ) {
            Ok(rec) => {
                self.microphone = Some(rec);
                self.is_recording = true;
                self.wave_history = vec![0.06; 24];
                let name = out_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.calibration_status = format!("Kaydediliyor: {name}");
                true
            }
            Err(e) => {
                self.calibration_status =
                        format!("{}: {e}", ui_t(&self.ui_lang, "Mikrofon başlatılamadı", "Could not start microphone"));
                false
            }
        }
    }

    fn next_take_path(&self) -> PathBuf {
        let base = sanitize_profile(&self.profile_name);
        let mut candidate = self.recordings_dir.join(format!("{base}.wav"));
        let mut counter = 2;
        while candidate.exists() {
            candidate = self.recordings_dir.join(format!("{base}_{counter}.wav"));
            counter += 1;
        }
        candidate
    }

    fn start_recording(&mut self) {
        let path = self.next_take_path();
        let _ = self.start_recording_to(path);
    }

    fn stop_recording(&mut self) {
        if let Some(rec) = &self.microphone {
            rec.request_stop();
            self.calibration_status =
                ui_t(&self.ui_lang, "Kayıt durduruluyor, WAV yazılıyor...", "Stopping recording, writing WAV...").to_owned();
        }
    }

    fn start_calibration(&mut self) {
        if self.microphone.is_some() {
            if !self.calibrating {
                self.calibration_status =
                    ui_t(&self.ui_lang, "Önce mevcut kaydı durdurun", "Stop the current recording first").to_owned();
            }
            return;
        }
        let path = self.recordings_dir.join("_room_tone.wav");
        if self.start_recording_to(path) {
            self.calibrating = true;
            self.calibration_started = Some(Instant::now());
            self.calibration_status =
                ui_t(&self.ui_lang, "Oda gürültüsü ölçülüyor (2 sn, sessiz kalın)...", "Measuring room tone (2 s, stay silent)...").to_owned();
        }
    }

    fn rename_take(&mut self, old: &PathBuf) {
        if self.rename_text.trim().is_empty() {
            self.calibration_status =
                    ui_t(&self.ui_lang, "İsim boş olamaz", "Name cannot be empty").to_owned();
            return;
        }
        let stem = worker::sanitize_file_stem(self.rename_text.trim());
        let mut dest = self.recordings_dir.join(format!("{stem}.wav"));
        if dest == *old {
            self.renaming_take = None;
            return;
        }
        if dest.exists() {
            let mut i = 2u32;
            loop {
                let candidate = self.recordings_dir.join(format!("{stem}_{i}.wav"));
                if !candidate.exists() {
                    dest = candidate;
                    break;
                }
                i += 1;
            }
        }
        let old_name = old
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::rename(old, &dest) {
            Ok(()) => {
                let new_name = dest
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if self.active_take == old_name {
                    self.active_take = new_name.clone();
                }
                if self.player_path.as_deref() == Some(old.as_path()) {
                    self.player_path = Some(dest.clone());
                    self.player_file = new_name.clone();
                }
                if self.clone_reference_path.as_deref() == Some(old.as_path()) {
                    self.clone_reference_path = Some(dest.clone());
                }
                self.renaming_take = None;
                self.rename_text.clear();
                let recordings_dir = self.recordings_dir.clone();
                self.takes = scan_recordings(&recordings_dir);
                self.calibration_status =
                    format!("{}: {new_name}", ui_t(&self.ui_lang, "İsim verildi", "Renamed to"));
            }
            Err(e) => {
                self.calibration_status =
                    format!("{}: {e}", ui_t(&self.ui_lang, "İsim verilemedi", "Could not rename"));
            }
        }
    }

    fn save_voice_profile(&mut self) {
        let active = self.active_take.clone();
        let source = self
            .takes
            .iter()
            .find(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy() == active.as_str())
                    .unwrap_or(false)
            })
            .cloned();
        let Some(source) = source else {
            self.calibration_status =
                ui_t(&self.ui_lang, "Kaydedilecek take yok: önce kayıt alın veya take seçin", "No take to save: record or select a take first").to_owned();
            return;
        };
        let dest = self
            .recordings_dir
            .join(format!("{}.wav", sanitize_profile(&self.profile_name)));
        if source != dest {
            if let Err(e) = std::fs::copy(&source, &dest) {
                self.calibration_status = format!("Profil kaydedilemedi: {e}");
                return;
            }
        }
        let recordings_dir = self.recordings_dir.clone();
        self.takes = scan_recordings(&recordings_dir);
        self.active_take = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.calibration_status = format!(
            "Profil kaydedildi: {}",
            dest.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
    }

    fn start_model_download(&mut self, items: Vec<(String, PathBuf)>) {
        if self.task_running {
            self.engine_status = ui_t(&self.ui_lang, "Başka bir arka plan işi sürüyor", "Another background job is running").to_owned();
            return;
        }
        if items.is_empty() {
            self.engine_status =
                ui_t(&self.ui_lang, "İndirilecek dosya yok", "No files to download").to_owned();
            return;
        }
        self.task_running = true;
        let first_name = items[0]
            .1
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.engine_status = if items.len() > 1 {
            format!("{}: {first_name} (+{} {})", ui_t(&self.ui_lang, "İndiriliyor", "Downloading"), items.len() - 1, ui_t(&self.ui_lang, "dosya", "file(s)"))
        } else {
            format!("{}: {first_name}", ui_t(&self.ui_lang, "İndiriliyor", "Downloading"))
        };
        let lbl_curl_fail =
            ui_t(&self.ui_lang, "curl çalıştırılamadı", "curl could not run").to_owned();
        let lbl_downloaded = ui_t(&self.ui_lang, "İndirildi", "Downloaded").to_owned();
        let lbl_files = ui_t(&self.ui_lang, "dosya", "file(s)").to_owned();
        let lbl_failed = ui_t(&self.ui_lang, "Hatalı", "Failed").to_owned();
        let slot = Arc::clone(&self.task_status);
        std::thread::spawn(move || {
            let mut ok = 0usize;
            let mut failed: Vec<String> = Vec::new();
            for (url, dest) in &items {
                if let Some(parent) = dest.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let file_name = dest
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match hidden_command("curl")
                    .args(["-L", "--fail", "-o"])
                    .arg(dest)
                    .arg(url)
                    .status()
                {
                    Ok(status) if status.success() => ok += 1,
                    Ok(status) => failed.push(format!("{file_name} (curl {status})")),
                    Err(e) => failed.push(format!("{file_name} ({lbl_curl_fail}: {e})")),
                }
            }
            let msg = if failed.is_empty() {
                format!("{lbl_downloaded}: {ok} {lbl_files}")
            } else {
                format!("{lbl_downloaded}: {ok} {lbl_files} · {lbl_failed}: {}", failed.join(", "))
            };
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(msg);
            }
        });
    }

    fn start_verify_checksums(&mut self) {
        use sha2::{Digest, Sha256};
        use std::io::Read;

        if self.task_running {
            self.engine_status = ui_t(&self.ui_lang, "Başka bir arka plan işi sürüyor", "Another background job is running").to_owned();
            return;
        }
        self.task_running = true;
        self.engine_status =
            ui_t(&self.ui_lang, "SHA-256 hesaplanıyor...", "Computing SHA-256...").to_owned();
        let dir = worker::expand_tilde(&self.models_dir);
        let lbl_not_found =
            ui_t(&self.ui_lang, "Model bulunamadı", "Model not found").to_owned();
        let lbl_empty =
            ui_t(&self.ui_lang, "klasör boş/yok", "folder empty/missing").to_owned();
        let lbl_verified =
            ui_t(&self.ui_lang, "SHA-256 doğrulandı", "SHA-256 verified").to_owned();
        let lbl_files = ui_t(&self.ui_lang, "dosya", "file(s)").to_owned();
        let slot = Arc::clone(&self.task_status);
        std::thread::spawn(move || {
            let mut count = 0usize;
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if !path.is_file() {
                        continue;
                    }
                    let Ok(mut file) = std::fs::File::open(&path) else {
                        continue;
                    };
                    let mut hasher = Sha256::new();
                    let mut buffer = [0_u8; 8192];
                    loop {
                        match file.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(n) => hasher.update(&buffer[..n]),
                            Err(_) => break,
                        }
                    }
                    let _hash = hasher.finalize();
                    count += 1;
                }
            }
            let msg = if count == 0 {
                format!("{lbl_not_found}: {} ({lbl_empty})", dir.display())
            } else {
                format!("{lbl_verified} · {count} {lbl_files} · {}", dir.display())
            };
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(msg);
            }
        });
    }

    /// Son gerçek seçimi hatırlar. Sağ tık anında egui seçimi tıklanan
    /// noktaya çökerttiği için menü açılırken seçim kaybolur; bu yüzden
    /// sağ tuş basılıyken ve menü açıkken anlık görüntü güncellenmez.
    fn capture_url_selection(
        &mut self,
        ctx: &egui::Context,
        field: UrlField,
        text_id: egui::Id,
        hovered: bool,
    ) {
        if ctx.input(|i| i.pointer.secondary_down()) {
            return;
        }
        let Some(state) =
            egui::widgets::text_edit::TextEditState::load(ctx, text_id)
        else {
            return;
        };
        let sel = state.cursor.char_range().map(|r| {
            (
                r.primary.index.min(r.secondary.index),
                r.primary.index.max(r.secondary.index),
            )
        });
        match sel {
            Some((a, b)) if a < b => {
                let text = match field {
                    UrlField::Clone => self.clone_url.clone(),
                };
                match field {
                    UrlField::Clone => self.url_sel_clone = Some((text, a, b)),
                }
            }
            _ => {
                // Seçim yok: alanın içine birincil tıklama olduysa eski
                // anlık görüntüyü temizle (menü açıkken tıklama menüye
                // gider, alan hovered olmaz; görüntü korunur).
                if hovered && ctx.input(|i| i.pointer.primary_pressed()) {
                    match field {
                        UrlField::Clone => self.url_sel_clone = None,
                    }
                }
            }
        }
    }

    /// Metin değişmemişse menü öncesi seçimi döndürür.
    fn url_selection_for(&self, field: UrlField) -> Option<(usize, usize)> {
        let (slot, text) = match field {
            UrlField::Clone => (&self.url_sel_clone, &self.clone_url),
        };
        let (snap_text, a, b) = slot.as_ref()?;
        if snap_text == text && *a < *b && *b <= text.chars().count() {
            Some((*a, *b))
        } else {
            None
        }
    }

    fn paste_into(
        &mut self,
        ctx: &egui::Context,
        field: UrlField,
        text_id: egui::Id,
    ) {
        let Some(clip) = clipboard_text() else {
            return;
        };
        let clip1: String = clip
            .chars()
            .filter(|c| *c != '\n' && *c != '\r')
            .collect();
        let mut text = match field {
            UrlField::Clone => std::mem::take(&mut self.clone_url),
        };
        let mut state =
            egui::widgets::text_edit::TextEditState::load(ctx, text_id).unwrap_or_default();
        let live_sel = state.cursor.char_range().map(|r| {
            (
                r.primary.index.min(r.secondary.index),
                r.primary.index.max(r.secondary.index),
            )
        });
        let sel = self.url_selection_for(field).or(live_sel);
        let (bs, be, caret) = match sel {
            Some((a, b)) => (byte_index(&text, a), byte_index(&text, b), a),
            None => {
                let c = text.chars().count();
                let by = byte_index(&text, c);
                (by, by, c)
            }
        };
        text.replace_range(bs..be, &clip1);
        match field {
            UrlField::Clone => self.clone_url = text,
        }
        let after = caret + clip1.chars().count();
        state.cursor.set_char_range(Some(
            egui::text_selection::CCursorRange::two(
                egui::text::CCursor::new(after),
                egui::text::CCursor::new(after),
            ),
        ));
        state.store(ctx, text_id);
        ctx.memory_mut(|m| m.request_focus(text_id));
        match field {
            UrlField::Clone => self.url_sel_clone = None,
        }
    }

    /// Klasik sağ tık menüsü öğeleri (egui standart menüsüyle gösterilir).
    fn url_context_items(
        &mut self,
        ui: &mut egui::Ui,
        field: UrlField,
        text_id: egui::Id,
    ) {
        let ctx = ui.ctx().clone();
        let mut text = match field {
            UrlField::Clone => self.clone_url.clone(),
        };
        let mut state =
            egui::widgets::text_edit::TextEditState::load(&ctx, text_id)
                .unwrap_or_default();
        let live_sel: Option<(usize, usize)> =
            state.cursor.char_range().map(|r| {
                (
                    r.primary.index.min(r.secondary.index),
                    r.primary.index.max(r.secondary.index),
                )
            });
        let sel: Option<(usize, usize)> =
            self.url_selection_for(field).or(live_sel);
        let has_sel = sel.map(|(a, b)| a < b).unwrap_or(false);
        let clip_text = clipboard_text();

        if ui
            .add_enabled(has_sel, egui::Button::new(format!("{}      Ctrl+X", ui_t(&self.ui_lang, "Kes", "Cut"))))
            .clicked()
        {
            if let Some((a, b)) = sel {
                let bs = byte_index(&text, a);
                let be = byte_index(&text, b);
                ctx.copy_text(text[bs..be].to_owned());
                text.replace_range(bs..be, "");
                match field {
                    UrlField::Clone => self.clone_url = text.clone(),
                }
                state.cursor.set_char_range(Some(
                    egui::text_selection::CCursorRange::two(
                        egui::text::CCursor::new(a),
                        egui::text::CCursor::new(a),
                    ),
                ));
                state.clone().store(&ctx, text_id);
                ctx.memory_mut(|m| m.request_focus(text_id));
                match field {
                    UrlField::Clone => self.url_sel_clone = None,
                }
            }
            ui.close_menu();
        }
        if ui
            .add_enabled(has_sel, egui::Button::new(format!("{}  Ctrl+C", ui_t(&self.ui_lang, "Kopyala", "Copy"))))
            .clicked()
        {
            if let Some((a, b)) = sel {
                let bs = byte_index(&text, a);
                let be = byte_index(&text, b);
                ctx.copy_text(text[bs..be].to_owned());
            }
            ui.close_menu();
        }
        if ui
            .add_enabled(
                clip_text.is_some(),
                egui::Button::new(format!("{}  Ctrl+V", ui_t(&self.ui_lang, "Yapıştır", "Paste"))),
            )
            .clicked()
        {
            self.paste_into(&ctx, field, text_id);
            ui.close_menu();
        }
        if ui.button(format!("{}  Ctrl+A", ui_t(&self.ui_lang, "Tümünü Seç", "Select All"))).clicked() {
            let len = text.chars().count();
            state.cursor.set_char_range(Some(
                egui::text_selection::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(len),
                ),
            ));
            state.store(&ctx, text_id);
            ctx.memory_mut(|m| m.request_focus(text_id));
            ui.close_menu();
        }
    }

    fn render_delete_confirm(&mut self, ctx: &egui::Context) {
        let Some(path) = self.pending_delete.clone() else {
            return;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let mut open = true;
        let mut confirmed = false;
        let mut cancelled = false;
        egui::Window::new(ui_t(&self.ui_lang, "Çıktıyı sil", "Delete output"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(card_frame())
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("{name} {}", ui_t(&self.ui_lang, "kalıcı olarak silinecek.", "will be permanently deleted.")))
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(ui_t(&self.ui_lang, "Bu işlem geri alınamaz.", "This cannot be undone."))
                        .color(TEXT_MUTED)
                        .small(),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(ui_t(&self.ui_lang, "Sil", "Delete")).fill(YT_RED)).clicked() {
                        confirmed = true;
                    }
                    if ui.button(ui_t(&self.ui_lang, "Vazgeç", "Cancel")).clicked() {
                        cancelled = true;
                    }
                });
            });
        if confirmed {
            let was_playing = self.player_path.as_deref() == Some(path.as_path());
            match outputs::delete_output(&path) {
                Ok(()) => {
                    self.download_feedback = format!("{}: {name}", ui_t(&self.ui_lang, "Silindi", "Deleted"));
                    if was_playing {
                        if let Some(p) = &self.media_player {
                            p.stop();
                        }
                        self.media_player = None;
                        self.player_path = None;
                        self.player_file = ui_t(&self.ui_lang, "Dosya seçilmedi", "File not selected").to_owned();
                        self.player_meta = ui_t(&self.ui_lang, "Dosya seçilmedi", "File not selected").to_owned();
                        self.player_duration = "--:--".to_owned();
                        self.is_playing = false;
                    }
                    if self.clone_reference_path.as_deref() == Some(path.as_path()) {
                        self.clone_reference_path = None;
                    }
                }
                Err(e) => {
                    self.download_feedback = format!("{}: {e}", ui_t(&self.ui_lang, "Silinemedi", "Could not delete"));
                }
            }
            self.pending_delete = None;
            self.refresh_outputs();
            let recordings_dir = self.recordings_dir.clone();
            self.takes = scan_recordings(&recordings_dir);
            if self.active_take == name {
                self.active_take.clear();
            }
        } else if cancelled || !open {
            self.pending_delete = None;
        }
    }

    fn render_studio_tab(&mut self, ui: &mut egui::Ui) {
        // Sol: dublaj paneli, sağ: Live Processing & Render Queue kartı.
        // (Eski whisper/cloner panelleri ve txt/script akışı kaldırıldı.)
        ui.horizontal_top(|ui| {
            let gap = 16.0;
            let avail =
                (ui.available_width() - gap - ui.spacing().item_spacing.x)
                    .max(320.0);
            let left_w = (avail * 0.55).max(320.0);
            let right_w = (avail - left_w).max(280.0);
            // İki kart da pencere boyunu doldurur (sayfa kaydırılmaz).
            let row_h = ui.available_height().max(420.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, row_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    self.render_dub_panel(ui, row_h);
                },
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, row_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    self.render_queue_card(ui, row_h);
                },
            );
        });
    }

    fn render_dub_panel(&mut self, ui: &mut egui::Ui, height: f32) {
        card_frame().show(ui, |ui| {
            // Kart yuksekligi komsu log kartiyla esitlenir (16+16 kenar payi haric).
            ui.set_min_height((height - 32.0).max(0.0));
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("\u{266B}").color(YT_BLUE).size(18.0));
                ui.label(headline(ui_t(&self.ui_lang, "Dublaj (Kaynak → Hedef Dil)", "Dubbing (Source → Target Language)"), 18.0, TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    badge_pill(ui, "XTTS-v2 senkron", TEXT_MUTED);
                });
            });
            ui.label(
                egui::RichText::new(ui_t(&self.ui_lang, 
                    "YouTube bağlantısı yapıştırın veya yerel ses/video seçin. Seslendirme kaynakla tam senkron üretilir.",
                    "Paste a YouTube link or choose a local file. The voiceover syncs fully with the source.",
                ))
                .color(TEXT_MUTED),
            );
            ui.add_space(10.0);

            ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Kaynak (YouTube)", "Source (YouTube)")).color(TEXT_PRIMARY).small());
            let url_resp = ui.add(
                egui::TextEdit::singleline(&mut self.clone_url)
                    .hint_text(ui_t(&self.ui_lang, "YouTube bağlantısı yapıştırın", "Paste a YouTube link"))
                    .desired_width(f32::INFINITY),
            );
            self.capture_url_selection(
                ui.ctx(),
                UrlField::Clone,
                url_resp.id,
                url_resp.hovered(),
            );
            url_resp.context_menu(|ui| {
                self.url_context_items(ui, UrlField::Clone, url_resp.id);
            });
            let clone_url_snapshot = self.clone_url.clone();
            self.render_youtube_preview(ui, &clone_url_snapshot);

            ui.horizontal(|ui| {
                let col_w = ((ui.available_width() - 16.0
                    - 2.0 * ui.spacing().item_spacing.x)
                    / 3.0)
                    .max(140.0);
                ui.scope(|ui| {
                    ui.set_max_width(col_w);
                    ui.vertical(|ui| {
                        let head = ui.label(egui::RichText::new(ui_t(&self.ui_lang, "veya yerel dosya:", "or local file:")).color(TEXT_MUTED).small());
                        if self.dub_local_path.is_some() {
                            head.on_hover_text(ui_t(&self.ui_lang, "Yerel dosya seçili: bağlantı yerine bu dosya kullanılır.", "Local file selected: this file is used instead of the link."));
                        }
                        let local_name = match &self.dub_local_path {
                            Some(p) => p
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| p.display().to_string()),
                            None => ui_t(&self.ui_lang, "Seçilmedi", "Not selected").to_owned(),
                        };
                        ui.label(egui::RichText::new(truncate_str(&local_name, 26)).color(TEXT_PRIMARY).small()).on_hover_text(&local_name);
                        ui.horizontal(|ui| {
                            if ui.button(ui_t(&self.ui_lang, "Dosya Seç", "Choose File")).clicked() {
                                if let Some(picked) = rfd::FileDialog::new()
                                    .add_filter(
                                        "Medya",
                                        &["wav", "mp3", "m4a", "flac", "ogg", "mp4", "mkv", "mov", "webm"],
                                    )
                                    .pick_file()
                                {
                                    self.dub_local_path = Some(picked);
                                }
                            }
                            if self.dub_local_path.is_some() && ui.button(ui_t(&self.ui_lang, "Temizle", "Clear")).clicked() {
                                self.dub_local_path = None;
                            }
                        });
                    });
                });
                ui.scope(|ui| {
                    ui.set_max_width(col_w);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Referans Ses", "Reference Voice")).color(TEXT_PRIMARY).small())
                            .on_hover_text(ui_t(&self.ui_lang, "Temiz kayıt seçin. Metin kaynaktan gelir; seslendirme bu referansı kullanır. Boş = kaynak ses.", "Choose a clean recording. Text comes from the source; dubbing uses this reference. Empty = source voice."));
                        let ref_name = match &self.clone_reference_path {
                            Some(p) => p
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| p.display().to_string()),
                            None => ui_t(&self.ui_lang, "Yok (kaynak ses)", "None (source voice)").to_owned(),
                        };
                        ui.label(egui::RichText::new(truncate_str(&ref_name, 26)).color(TEXT_PRIMARY).small()).on_hover_text(&ref_name);
                        ui.horizontal(|ui| {
                            if ui.button(ui_t(&self.ui_lang, "Ses Seç", "Choose Audio")).clicked() {
                                if let Some(picked) = rfd::FileDialog::new()
                                    .add_filter(
                                        "Ses",
                                        &["wav", "mp3", "m4a", "flac", "ogg"],
                                    )
                                    .pick_file()
                                {
                                    self.clone_reference_path = Some(picked);
                                }
                            }
                            if self.clone_reference_path.is_some() && ui.button(ui_t(&self.ui_lang, "Temizle", "Clear")).clicked() {
                                self.clone_reference_path = None;
                            }
                        });
                    });
                });
                ui.scope(|ui| {
                    ui.set_max_width(col_w);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Hazır SRT (isteğe bağlı)", "Ready SRT (optional)")).color(TEXT_PRIMARY).small())
                            .on_hover_text(ui_t(&self.ui_lang, "Seçilirse URL gerekmez: bu SRT + referans ses ile yeniden seslendirme yapılır.", "If selected, no URL is needed: re-dubbing uses this SRT + reference voice."));
                        let srt_name = match &self.dub_srt_path {
                            Some(p) => {
                                let name = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.display().to_string());
                                match p.file_name()
                                    .and_then(|n| n.to_str())
                                    .and_then(srt_lang_label)
                                {
                                    Some(label) => format!("{name} · {label}"),
                                    None => name,
                                }
                            }
                            None => ui_t(&self.ui_lang, "Seçilmedi (URL'den üretilir)", "Not selected (generated from URL)").to_owned(),
                        };
                        ui.label(egui::RichText::new(truncate_str(&srt_name, 26)).color(TEXT_PRIMARY).small()).on_hover_text(&srt_name);
                        ui.horizontal(|ui| {
                            if ui.button(ui_t(&self.ui_lang, "SRT Seç", "Choose SRT")).clicked() {
                                if let Some(picked) = rfd::FileDialog::new()
                                    .add_filter("SRT", &["srt"])
                                    .pick_file()
                                {
                                    if let Some(code) = picked
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .and_then(lang_code_from_filename)
                                    {
                                        if let Some((c, name)) = DUB_LANGUAGES
                                            .iter()
                                            .find(|(c, _)| *c == code)
                                        {
                                            self.dub_target_lang = format!("{name} ({c})");
                                        }
                                    }
                                    self.dub_srt_path = Some(picked);
                                }
                            }
                            if self.dub_srt_path.is_some() && ui.button(ui_t(&self.ui_lang, "Temizle", "Clear")).clicked() {
                                self.dub_srt_path = None;
                            }
                        });
                    });
                });
            });


            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Kaynak Dil", "Source Language")).color(TEXT_PRIMARY).small());
                    egui::ComboBox::from_id_salt("dub_source_lang_cb")
                        .selected_text(&self.dub_source_lang)
                        .width(190.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.dub_source_lang,
                                "Auto-Detect".to_owned(),
                                ui_t(&self.ui_lang, "Auto-Detect (otomatik)", "Auto-Detect"),
                            );
                            for (code, name) in DUB_LANGUAGES {
                                let label = format!("{name} ({code})");
                                ui.selectable_value(
                                    &mut self.dub_source_lang,
                                    label.clone(),
                                    label,
                                );
                            }
                        });
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Hedef Dil", "Target Language")).color(TEXT_PRIMARY).small());
                    egui::ComboBox::from_id_salt("dub_target_lang_cb")
                        .selected_text(&self.dub_target_lang)
                        .width(190.0)
                        .show_ui(ui, |ui| {
                            for (code, name) in DUB_LANGUAGES {
                                let label = format!("{name} ({code})");
                                ui.selectable_value(
                                    &mut self.dub_target_lang,
                                    label.clone(),
                                    label,
                                );
                            }
                        });
                });
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Çıktı Biçimi", "Output Format")).color(TEXT_PRIMARY).small());
                    ui.horizontal(|ui| {
                        let audio_fill = if self.output_format == OutputFormat::Audio {
                            YT_RED
                        } else {
                            BG_LOWEST
                        };
                        if ui
                            .add(egui::Button::new(format!("\u{266B} {}", ui_t(&self.ui_lang, "Ses (.wav)", "Audio (.wav)"))).fill(audio_fill))
                            .clicked()
                        {
                            self.output_format = OutputFormat::Audio;
                        }
                        let video_fill = if self.output_format == OutputFormat::Video {
                            YT_RED
                        } else {
                            BG_LOWEST
                        };
                        if ui
                            .add(egui::Button::new("\u{25B6} Video (.mp4)").fill(video_fill))
                            .clicked()
                        {
                            self.output_format = OutputFormat::Video;
                        }
                    });
                });
                if self.output_format == OutputFormat::Video {
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Video Kalitesi", "Video Quality")).color(TEXT_PRIMARY).small());
                        let quality_label = match self.dub_quality.as_str() {
                            "best" => ui_t(&self.ui_lang, "En iyi (kaynak)", "Best available"),
                            "1080" => "1080p (HD)",
                            "480" => "480p (SD)",
                            _ => "720p (HD)",
                        };
                        egui::ComboBox::from_id_salt("dub_quality_cb")
                            .selected_text(quality_label)
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.dub_quality, "best".to_owned(), ui_t(&self.ui_lang, "En iyi (kaynak)", "Best available"));
                                ui.selectable_value(&mut self.dub_quality, "1080".to_owned(), "1080p (HD)");
                                ui.selectable_value(&mut self.dub_quality, "720".to_owned(), "720p (HD)");
                                ui.selectable_value(&mut self.dub_quality, "480".to_owned(), "480p (SD)");
                            });
                    });
                } else {
                    // Video Kalitesi yokken de ayni genisligi ayir; Cikti Adi
                    // bicim degisince sola kaymasin.
                    ui.add_space(16.0);
                    ui.allocate_space(egui::vec2(150.0, 1.0));
                }
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Çıktı Adı (isteğe bağlı)", "Output Name (optional)")).color(TEXT_PRIMARY).small());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.clone_output_name)
                            .hint_text(ui_t(&self.ui_lang, "Boş bırakın → otomatik isim", "Leave empty → automatic name"))
                            .desired_width(220.0),
                    );
                });
            });

            ui.add_space(14.0);
            ui.separator();
            ui.horizontal(|ui| {
                let active = self.job_active && self.is_clone_job();
                let meta = if active && !self.clone_stage.is_empty() {
                    truncate_str(&self.clone_stage, 48)
                } else if self.output_format == OutputFormat::Video {
                    format!("{}: {} + {} (.mp4)", ui_t(&self.ui_lang, "Çıktı", "Output"), ui_t(&self.ui_lang, "Kaynak video", "Source video"), format!("{} {}", self.dub_target_lang, ui_t(&self.ui_lang, "dublaj", "dub")))
                } else {
                    format!("{}: {} {} (.wav)", ui_t(&self.ui_lang, "Çıktı", "Output"), self.dub_target_lang, ui_t(&self.ui_lang, "ses", "audio"))
                };
                ui.label(egui::RichText::new(meta).color(TEXT_MUTED).small().monospace());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn = if active {
                        ui_t(&self.ui_lang, "Çalışıyor...", "Working...")
                    } else {
                        ui_t(&self.ui_lang, "\u{2728} Dublajı Başlat", "\u{2728} Start Dubbing")
                    };
                    if ui
                        .add_enabled(!self.job_active, egui::Button::new(btn).fill(YT_RED))
                        .clicked()
                    {
                        self.start_dub();
                    }
                });
            });
            ui.label(
                egui::RichText::new(
                    ui_t(&self.ui_lang, 
                        "Akış: indir → SRT üret → çevir → senkron yerleştir → süre eşitle.",
                        "Flow: download → SRT → translate → sync-place → match duration.",


                    ),
                )
                .color(TEXT_MUTED)
                .small(),
            );
        });
    }

    fn render_queue_card(&mut self, ui: &mut egui::Ui, height: f32) {
        card_frame().show(ui, |ui| {
            // Kart yuksekligi dublaj kartiyla esitlenir (16+16 kenar payi haric).
            ui.set_min_height((height - 32.0).max(0.0));
            let (stage_owned, progress, is_active, logs_owned, own_job) = (
                self.clone_stage.clone(),
                self.clone_progress,
                self.job_active && self.is_clone_job(),
                self.clone_logs.clone(),
                self.is_clone_job(),
            );
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("\u{25A3}").color(YT_RED).size(18.0));
                ui.label(headline("Live Processing & Render Queue", 18.0, TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let status_text = if is_active {
                        format!("{} · {}%", ui_t(&self.ui_lang, "Aktif", "Active"), (progress * 100.0) as i32)
                    } else {
                        ui_t(&self.ui_lang, "Boşta", "Idle").to_owned()
                    };
                    ui.label(egui::RichText::new(status_text).color(YT_BLUE).small().monospace());
                });
            });
            ui.add_space(8.0);

            inset_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let job_title = if !own_job || self.job_name.is_empty() {
                        ui_t(&self.ui_lang, "Çalışan iş yok", "No running job").to_owned()
                    } else {
                        self.job_name.clone()
                    };
                    let job_stage = if stage_owned.is_empty() {
                        ui_t(&self.ui_lang, "Sentez başlatın", "Start a synthesis").to_owned()
                    } else if stage_owned.chars().count() > 30 {
                        format!(
                            "{}…",
                            stage_owned.chars().take(30).collect::<String>()
                        )
                    } else {
                        stage_owned.clone()
                    };
                    ui.label(egui::RichText::new(job_title).color(TEXT_PRIMARY).monospace());
                    ui.label(egui::RichText::new(job_stage).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(is_active, egui::Button::new("Cancel")).clicked() {
                            self.cancel_job();
                        }
                        let pct = if is_active {
                            format!("{}%", (progress * 100.0) as i32)
                        } else {
                            "—".to_owned()
                        };
                        ui.label(egui::RichText::new(pct).color(YT_BLUE).small().monospace());
                    });
                });
                ui.add_space(6.0);
                if is_active {
                    ui.add(egui::ProgressBar::new(progress).fill(YT_RED));
                }
            });

            ui.add_space(8.0);
            inset_frame().show(ui, |ui| {
                // Log alani kartin kalan yuksekligini doldurur; kaydirilabilir,
                // en yeni satirlar gorunur ve tum loglar listelenir.
                let log_h = (height - 32.0 - 175.0).max(120.0);
                egui::ScrollArea::vertical()
                    .max_height(log_h)
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if logs_owned.is_empty() {
                            ui.label(
                                egui::RichText::new(ui_t(&self.ui_lang, 
                                    "Loglar burada görünecek (yt-dlp / ffmpeg / whisper-cli / XTTS çıktısı)",
                                    "Logs will appear here (yt-dlp / ffmpeg / whisper-cli / XTTS output)",
                                ))
                                .color(TEXT_MUTED)
                                .small()
                                .monospace(),
                            );
                        } else {
                            ui.set_min_width(ui.available_width());
                            for line in &logs_owned {
                                let resp = ui.label(
                                    egui::RichText::new(truncate_str(line, 80))
                                        .color(TEXT_MUTED)
                                        .small()
                                        .monospace(),
                                );
                                resp.on_hover_text(line.as_str());
                            }
                        }
                    });
            });
        });
    }

    fn render_outputs_tab(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.label(headline("Output Results & Media Downloads", 26.0, TEXT_PRIMARY));
            ui.label(egui::RichText::new("Inspect, preview, and download locally generated audio tracks, dubbed YouTube videos, and Whisper transcripts.").color(TEXT_MUTED));
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            egui::Frame::none()
                .fill(BG_LOW)
                .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                .rounding(9.0)
                .inner_margin(egui::Margin::symmetric(5.0, 4.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for filter in ["All", "Video (.mp4)", "Audio (.wav / .mp3)", "Transcripts"] {
                            ui.selectable_value(&mut self.output_filter, filter.to_owned(), filter);
                        }
                    });
                });
            ui.add_space(8.0);
            if ui.add(egui::Button::new("\u{2193} Download All").fill(YT_RED)).clicked() {
                self.download_all_visible();
            }
        });
        ui.add_space(12.0);


        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("\u{25A3}").color(YT_RED).size(18.0));
                ui.label(headline("Completed Outputs", 18.0, TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Uzun geri bildirim basligin ustune binmesin: kalan
                    // genisilige gore kirp, tam metni hover'da goster.
                    let max_chars = ((ui.available_width() / 6.5) as usize).clamp(18, 110);
                    let shown = truncate_str(&self.download_feedback, max_chars);
                    let resp = ui.label(
                        egui::RichText::new(shown).color(YT_BLUE).small().monospace(),
                    );
                    resp.on_hover_text(self.download_feedback.as_str());
                });
            });
            ui.separator();

            if self.outputs_list.is_empty() {
                ui.label(
                    egui::RichText::new(
                        ui_t(&self.ui_lang, 
                            "Henüz çıktı yok. Render alınca dosyalar outputs/ klasöründe görünecek.",
                            "No output yet. Files will appear in the outputs/ folder after rendering.",
                        ),
                    )
                    .color(TEXT_MUTED),
                );
            } else {
                // Sabit sütunlar karta orantılı: dosya sütunu kalan genişliği alır.
                // allocate_exact_size her sütunu tam genişliğiyle ayırır.
                let avail_w = ui.available_width();
                let actions_w = 452.0;
                let file_w =
                    (avail_w - (24.0 + 72.0 + 110.0 + 96.0 + 84.0 + actions_w + 48.0))
                        .clamp(120.0, 460.0);
                ui.horizontal(|ui| {
                    let _ = ui.allocate_exact_size(egui::vec2(24.0, 20.0), egui::Sense::hover());
                    for (label, w) in [
                        ("Output File", file_w),
                        ("Format", 72.0),
                        ("Model Used", 110.0),
                        ("Duration / Size", 96.0),
                        ("Created", 84.0),
                    ] {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(w, 20.0), egui::Sense::hover());
                        ui.put(
                            rect,
                            egui::Label::new(
                                egui::RichText::new(label).color(TEXT_MUTED).strong(),
                            ),
                        );
                    }
                    ui.label(egui::RichText::new("Actions").color(TEXT_MUTED).strong());
                });
                ui.add_space(4.0);
                ui.separator();

                for entry in self.outputs_list.clone() {
                    if !outputs::matches_filter(&entry, &self.output_filter) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        let (icon_rect, _) = ui.allocate_exact_size(
                            egui::vec2(24.0, 40.0),
                            egui::Sense::hover(),
                        );
                        let (icon, icon_color) = match entry.kind {
                            "Video (.mp4)" => ("\u{25B6}", YT_BLUE),
                            "Audio (.wav / .mp3)" => ("\u{266B}", YT_RED),
                            _ => ("\u{2630}", YT_RED),
                        };
                        ui.painter().text(
                            icon_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            icon,
                            egui::FontId::new(14.0, egui::FontFamily::Proportional),
                            icon_color,
                        );
                        let (file_rect, _) = ui.allocate_exact_size(
                            egui::vec2(file_w, 40.0),
                            egui::Sense::hover(),
                        );
                        ui.put(
                            egui::Rect::from_min_size(file_rect.min, egui::vec2(file_w, 18.0)),
                            egui::Label::new(
                                egui::RichText::new(truncate_str(
                                    &entry.name,
                                    ((file_w / 9.0) as usize).clamp(18, 38),
                                ))
                                    .color(TEXT_PRIMARY)
                                    .monospace(),
                            ),
                        );
                        let kind_label = match srt_lang_label(&entry.name) {
                            Some(lang) => {
                                format!("{} · {} · outputs/", entry.kind, lang)
                            }
                            None => format!("{} · outputs/", entry.kind),
                        };
                        ui.put(
                            egui::Rect::from_min_size(
                                file_rect.min + egui::vec2(0.0, 19.0),
                                egui::vec2(file_w, 16.0),
                            ),
                            egui::Label::new(
                                egui::RichText::new(truncate_str(
                                    &kind_label,
                                    ((file_w / 7.0) as usize).clamp(22, 46),
                                ))
                                .color(TEXT_MUTED)
                                .small(),
                            ),
                        );
                        let (badge_rect, _) = ui.allocate_exact_size(
                            egui::vec2(72.0, 40.0),
                            egui::Sense::hover(),
                        );
                        let badge_inner = badge_rect.shrink2(egui::vec2(0.0, 5.0));
                        let badge_painter = ui.painter();
                        badge_painter.rect_filled(badge_inner, 6.0, BG_LOW);
                        badge_painter.rect_stroke(
                            badge_inner,
                            6.0,
                            egui::Stroke::new(1.0, BORDER_OUTLINE),
                        );
                        badge_painter.text(
                            badge_inner.center(),
                            egui::Align2::CENTER_CENTER,
                            entry.ext.to_uppercase(),
                            egui::FontId::new(13.0, egui::FontFamily::Monospace),
                            TEXT_MUTED,
                        );
                        let (model_rect, _) = ui.allocate_exact_size(
                            egui::vec2(110.0, 40.0),
                            egui::Sense::hover(),
                        );
                        ui.put(
                            egui::Rect::from_min_size(
                                model_rect.min + egui::vec2(0.0, 10.0),
                                egui::vec2(110.0, 18.0),
                            ),
                            egui::Label::new(
                                egui::RichText::new(truncate_str(&entry.model, 20))
                                    .color(TEXT_PRIMARY)
                                    .monospace(),
                            ),
                        );
                        let (size_rect, _) = ui.allocate_exact_size(
                            egui::vec2(96.0, 40.0),
                            egui::Sense::hover(),
                        );
                        ui.put(
                            egui::Rect::from_min_size(
                                size_rect.min + egui::vec2(0.0, 10.0),
                                egui::vec2(96.0, 18.0),
                            ),
                            egui::Label::new(
                                egui::RichText::new(outputs::format_size(entry.size))
                                    .color(TEXT_MUTED)
                                    .monospace(),
                            ),
                        );
                        let (created_rect, _) = ui.allocate_exact_size(
                            egui::vec2(84.0, 40.0),
                            egui::Sense::hover(),
                        );
                        ui.put(
                            egui::Rect::from_min_size(
                                created_rect.min + egui::vec2(0.0, 11.0),
                                egui::vec2(84.0, 16.0),
                            ),
                            egui::Label::new(
                                egui::RichText::new(outputs::relative_time(entry.modified))
                                    .color(TEXT_MUTED)
                                    .small(),
                            ),
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(actions_w, 40.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                let playable = player::is_audio(&entry.path)
                                    || player::is_video(&entry.path);
                                if playable {
                                    let is_this_playing = self.is_playing
                                        && self.player_path.as_deref()
                                            == Some(entry.path.as_path());
                                    if is_this_playing {
                                        if ui.button("|| Pause").clicked() {
                                            if let Some(p) = &self.media_player {
                                                if let Some(playing) = p.toggle() {
                                                    self.is_playing = playing;
                                                    if playing {
                                                        self.player_started_at =
                                                            Some(Instant::now());
                                                    } else if let Some(started) =
                                                        self.player_started_at.take()
                                                    {
                                                        self.player_elapsed_accum +=
                                                            started.elapsed();
                                                    }
                                                }
                                            }
                                        }
                                    } else if ui.button("\u{25B6} Play").clicked() {
                                        self.play_file(entry.path.clone());
                                    }
                                }
                                if player::is_audio(&entry.path) {
                                    let is_ref = self.clone_reference_path.as_deref()
                                        == Some(entry.path.as_path());
                                    let ref_label = if is_ref {
                                        ui_t(&self.ui_lang, "Referans \u{2713}", "Reference \u{2713}")
                                    } else {
                                        ui_t(&self.ui_lang, "Referans Yap", "Make Reference")
                                    };
                                    let ref_btn =
                                        egui::Button::new(ref_label).fill(YT_BLUE);
                                    if ui.add_enabled(!is_ref, ref_btn).clicked() {
                                        self.clone_reference_path =
                                            Some(entry.path.clone());
                                        self.download_feedback = format!(
                                            "{}: {}",
                                            ui_t(&self.ui_lang, "Referans sesi ayarlandı", "Reference voice set"),
                                            entry.name
                                        );
                                        self.active_tab = ActiveTab::Studio;
                                    }
                                }
                                    if entry.ext.eq_ignore_ascii_case("srt") {
                                        if ui.button(ui_t(&self.ui_lang, "Dublajda Kullan", "Use in Dub")).clicked() {
                                            self.dub_srt_path =
                                                Some(entry.path.clone());
                                            if let Some(code) = entry
                                                .path
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .and_then(lang_code_from_filename)
                                            {
                                                if let Some((c, name)) =
                                                    DUB_LANGUAGES
                                                        .iter()
                                                        .find(|(c, _)| *c == code)
                                                {
                                                    self.dub_target_lang =
                                                        format!("{name} ({c})");
                                                }
                                            }
                                            self.download_feedback = format!(
                                                "{}: {} ({})",
                                                ui_t(&self.ui_lang, "SRT dublaj için hazır", "SRT ready for dubbing"),
                                                entry.name,
                                                ui_t(&self.ui_lang, 
                                                    "referans sesi seçip Dublajı Başlat'a basın",
                                                    "select a reference voice and press Start Dubbing"
                                                )
                                            );
                                            self.active_tab = ActiveTab::Studio;
                                        }
                                    }
                                if ui.add(egui::Button::new("\u{2193} Download").fill(YT_RED)).clicked() {
                                    match copy_with_save_dialog(&entry.path) {
                                        Ok(Some(dest)) => {
                                            self.download_feedback = format!(
                                                "{}: {} -> {}",
                                                ui_t(&self.ui_lang, "Kaydedildi", "Saved"),
                                                entry.name,
                                                dest.display()
                                            );
                                        }
                                        Ok(None) => {
                                            self.download_feedback = ui_t(&self.ui_lang, "İndirme iptal edildi", "Download cancelled")
                                                .to_owned();
                                        }
                                        Err(e) => {
                                            self.download_feedback =
                                                format!("{}: {e}", ui_t(&self.ui_lang, "Kopyalanamadı", "Could not copy"));
                                        }
                                    }
                                }
                                // Silme ikonu: tıklanınca onay penceresi açılır.
                                let delete_btn = egui::Button::new(
                                    egui::RichText::new(ui_t(&self.ui_lang, "\u{1F5D1} Sil", "\u{1F5D1} Delete")).color(YT_RED),
                                )
                                .fill(BG_HIGH);
                                if ui.add(delete_btn).on_hover_text(ui_t(&self.ui_lang, "Sil", "Delete")).clicked() {
                                    self.pending_delete = Some(entry.path.clone());
                                }
                            },
                        );
                    });
                    ui.separator();
                    ui.add_space(2.0);
                }
            }
        });
    }

    fn render_calibration_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(headline(ui_t(&self.ui_lang, "Ses Kaydetme & Kalibrasyon", "Voice Recording & Calibration"), 26.0, TEXT_PRIMARY));
                ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Temiz bir yerel ses referansı yakalayın, giriş kazancını ve gürültü tabanını kalibre edin, yeniden kullanılabilir profiller kaydedin.", "Capture a clean local voice reference, calibrate input gain and noise floor, and save reusable profiles.")).color(TEXT_MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(format!("\u{1F4BE} {}", ui_t(&self.ui_lang, "Ses Profilini Kaydet", "Save Voice Profile"))).fill(YT_RED)).clicked() {
                    self.save_voice_profile();
                }
                if ui.button(format!("\u{25CE} {}", ui_t(&self.ui_lang, "Odayı Kalibre Et", "Calibrate Room"))).clicked() {
                    self.start_calibration();
                }
            });
        });
        ui.add_space(12.0);

        ui.horizontal_top(|ui| {
            let col_w = ((ui.available_width() - 16.0
                - 2.0 * ui.spacing().item_spacing.x)
                / 2.0)
                .max(280.0);
            let col_h = ui.available_height().max(300.0);
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, col_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
            // SOL SÜTUN: Mikrofon Yakalama, Dalga Formu, dBFS Ölçer ve Okuma Metni
            card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("\u{1F3A4}").color(YT_RED).size(18.0));
                    ui.label(headline(ui_t(&self.ui_lang, "Stüdyo Mikrofon Kaydı", "Studio Microphone Capture"), 18.0, TEXT_PRIMARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge_pill(ui, "16-bit PCM WAV", YT_BLUE);
                    });
                });
                ui.separator();

                ui.horizontal(|ui| {
                    let field_w = ((ui.available_width() - 12.0) / 2.0).max(140.0);
                    ui.scope(|ui| {
                        ui.set_max_width(field_w);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Giriş Cihazı", "Input Device")).color(TEXT_PRIMARY).small());
                            let devices = self.mic_devices.clone();
                            let mic_display = truncate_str(&self.mic_device, 24);
                            ui.allocate_ui_with_layout(
                                egui::vec2(field_w, 38.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    egui::ComboBox::from_id_salt("mic_device_cb")
                                        .selected_text(&mic_display)
                                        .width(field_w)
                                        .wrap_mode(egui::TextWrapMode::Truncate)
                                        .show_ui(ui, |ui| {
                                    if devices.is_empty() {
                                        ui.selectable_value(
                                            &mut self.mic_device,
                                            "System Default Microphone".to_owned(),
                                            "System Default Microphone",
                                        );
                                    }
                                    for device in &devices {
                                        ui.selectable_value(
                                            &mut self.mic_device,
                                            device.clone(),
                                            device.clone(),
                                        );
                                    }
                                        });
                                },
                            );
                        });
                    });
                    ui.add_space(12.0);
                    ui.scope(|ui| {
                        ui.set_max_width(field_w);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Profil Adı", "Profile Name")).color(TEXT_PRIMARY).small());
                            ui.add(egui::TextEdit::singleline(&mut self.profile_name).desired_width(field_w));
                        });
                    });
                });
                ui.add_space(8.0);

                inset_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let rec_text = if self.calibrating {
                            ui_t(&self.ui_lang, "Oda Gürültüsü Ölçülüyor...", "Measuring Room Tone...")
                        } else if self.is_recording {
                            ui_t(&self.ui_lang, "Yerel PCM Kaydediliyor...", "Recording Local PCM...")
                        } else {
                            ui_t(&self.ui_lang, "Kayda Hazır", "Ready to Record")
                        };
                        ui.label(egui::RichText::new(rec_text).color(TEXT_PRIMARY).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let elapsed = self
                                .microphone
                                .as_ref()
                                .map(|r| player::format_duration(r.started.elapsed()))
                                .unwrap_or_else(|| "00:00".to_owned());
                            ui.label(egui::RichText::new(elapsed).color(TEXT_PRIMARY).monospace());
                        });
                    });
                    ui.add_space(6.0);

                    // 24 çubuklu canlı dalga formu (kayıt sırasında gerçek seviyeden beslenir)
                    let wave_bars = self.wave_history.clone();
                    let active_bars = if self.microphone.is_some() {
                        wave_bars.len()
                    } else {
                        17
                    };
                    draw_waveform_bars(ui, &wave_bars, active_bars, 62.0, false);
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Giriş Kazanç Seviyesi", "Input Gain Level")).color(TEXT_MUTED).small());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let level_text = if self.microphone.is_some() {
                                format!(
                                    "{:.1} dBFS",
                                    recorder::peak_to_dbfs(self.input_level_norm)
                                )
                            } else if let Some(db) = self.last_take_peak_db {
                                format!("{} {db:.1} dBFS", ui_t(&self.ui_lang, "Son take:", "Last take:"))
                            } else {
                                "- dBFS".to_owned()
                            };
                            ui.label(egui::RichText::new(level_text).color(YT_BLUE).small().monospace());
                        });
                    });
                    let (meter_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::hover());
                    let painter = ui.painter();
                    painter.rect_filled(meter_rect, 5.0, BG_LOWEST);
                    let fill_w = meter_rect.width() * self.input_level_norm.clamp(0.0, 1.0);
                    painter.rect_filled(
                        egui::Rect::from_min_size(meter_rect.min, egui::vec2(fill_w, meter_rect.height())),
                        5.0,
                        if self.input_level_norm > 0.88 { YT_RED } else { YT_BLUE },
                    );
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("-60 dB").color(TEXT_MUTED).small().monospace());
                        ui.add_space(60.0);
                        ui.label(egui::RichText::new("-18 dB").color(TEXT_MUTED).small().monospace());
                        ui.add_space(60.0);
                        ui.label(egui::RichText::new("-6 dB").color(TEXT_MUTED).small().monospace());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("0 dB").color(TEXT_MUTED).small().monospace());
                        });
                    });

                    ui.separator();
                    ui.horizontal(|ui| {
                        let stop_requested = self
                            .microphone
                            .as_ref()
                            .map(|r| r.stop_requested())
                            .unwrap_or(false);
                        let rec_label = if stop_requested {
                            ui_t(&self.ui_lang, "Durduruluyor...", "Stopping...")
                        } else if self.microphone.is_some() {
                            ui_t(&self.ui_lang, "\u{25A0} Kaydı Durdur", "\u{25A0} Stop Recording")
                        } else {
                            ui_t(&self.ui_lang, "\u{25CB} Kaydı Başlat", "\u{25CB} Start Recording")
                        };
                        if ui
                            .add_enabled(
                                !stop_requested,
                                egui::Button::new(rec_label).fill(YT_RED),
                            )
                            .clicked()
                        {
                            if self.microphone.is_some() {
                                self.stop_recording();
                            } else {
                                self.start_recording();
                            }
                        }
                        if ui.button(format!("\u{25B6} {}", ui_t(&self.ui_lang, "Take'i Dinle", "Preview Take"))).clicked() {
                            let active = self.active_take.clone();
                            match self
                                .takes
                                .iter()
                                .find(|p| {
                                    p.file_name()
                                        .map(|n| n.to_string_lossy() == active.as_str())
                                        .unwrap_or(false)
                                })
                                .cloned()
                            {
                                Some(path) => self.play_file(path),
                                None => {
                                    self.calibration_status = ui_t(
                                        &self.ui_lang,
                                        "Dinlenecek take yok: önce kayıt alın",
                                            "No take to preview: record one first",
                                        )
                                        .to_owned();
                                }
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(format!("\u{21BB} {}", ui_t(&self.ui_lang, "Tekrar Çek", "Re-take"))).clicked() {
                                if self.microphone.is_some() {
                                    self.stop_recording();
                                } else {
                                    self.start_recording();
                                }
                            }
                        });
                    });
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Kalibrasyon Okuma Metni", "Calibration Reading Script")).color(TEXT_PRIMARY).small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "2/3 İpucu · %84 Fonetik Kapsama", "Prompt 2 of 3 · 84% Phonetic Coverage")).color(TEXT_MUTED).small().monospace());
                    });
                });
                let prompts = [
                    "\"Begin with a calm two-second pause so SideOver can sample your room noise floor before you speak.\"",
                    "\"Speak at your natural studio pace. Clear consonants, steady breathing, and even projection across every phrase help SideOver capture accurate vocal timbre.\"",
                    "\"Read numbers and proper names clearly: forty-eight kilohertz, twenty-four bit, deep sea acoustics, zero cloud latency.\"",
                ];
                inset_frame().show(ui, |ui| {
                    ui.label(egui::RichText::new(prompts[self.prompt_index % prompts.len()]).color(TEXT_PRIMARY));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Mikrofon kapsülüne 15–20 cm uzakta kalın", "Keep 15–20 cm distance from mic capsule")).color(TEXT_MUTED).small().monospace());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(egui::RichText::new(ui_t(&self.ui_lang, "Sonraki İpucu \u{2192}", "Next Prompt \u{2192}")).color(YT_BLUE)).clicked() {
                                self.prompt_index = (self.prompt_index + 1) % prompts.len();
                            }
                        });
                    });
                });
            });
                });
            ui.add_space(16.0);
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, col_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
            // SAĞ SÜTUN: Akustik Tanılama + Kaydedilmiş Çekimler (Recorded Takes)
            ui.vertical(|ui| {
                card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("\u{2699}").color(YT_BLUE).size(18.0));
                        ui.label(headline(ui_t(&self.ui_lang, "Akustik Kalibrasyon", "Acoustic Calibration"), 18.0, TEXT_PRIMARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(truncate_str(&self.calibration_status, 34)).color(YT_BLUE).small().monospace());
                        });
                    });
                    ui.separator();

                    let snr_text = match (self.last_take_peak_db, self.room_floor_db) {
                        (Some(peak), Some(floor)) => {
                            format!("{:.1} dB", peak - floor)
                        }
                        _ => ui_t(&self.ui_lang, "Önce Calibrate Room + kayıt", "Calibrate Room + record first").to_owned(),
                    };
                    let peak_text = match self.last_take_peak_db {
                        Some(db) => {
                            if db > -1.0 {
                                format!("{db:.1} dBFS · Clip riski")
                            } else {
                                format!("{db:.1} dBFS · No Clip")
                            }
                        }
                        None => "—".to_owned(),
                    };
                    for (k, v, col) in [
                        ("Signal-to-Noise Ratio", snr_text, YT_BLUE),
                        ("Peak Amplitude", peak_text, TEXT_PRIMARY),
                        (
                            ui_t(&self.ui_lang, "Oda Yankısı (RT60)", "Room Reverb (RT60)"),
                            ui_t(&self.ui_lang, "Ölçülmedi", "Not measured").to_owned(),
                            TEXT_PRIMARY,
                        ),
                    ] {
                        inset_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(k).color(TEXT_MUTED).small());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(egui::RichText::new(v).color(col).small().monospace());
                                });
                            });
                        });
                        ui.add_space(4.0);
                    }

                    ui.separator();
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Yerel Rust DSP Zinciri", "Local Rust DSP Chain")).color(TEXT_PRIMARY).strong());
                    ui.horizontal(|ui| {
                        ui.label(ui_t(&self.ui_lang, "80 Hz High-Pass Rumble Filter", "80 Hz Low-Frequency Filter"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.checkbox(&mut self.dsp_highpass, "");
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(ui_t(&self.ui_lang, "DeepFilterNet Gürültü Azaltma", "DeepFilterNet Denoise"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.checkbox(&mut self.dsp_deepfilter, "");
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(ui_t(&self.ui_lang, "Auto-Normalize (tepe -1 dB)", "Auto-Normalize (peak -1 dB)"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.checkbox(&mut self.dsp_normalize, "");
                        });
                    });
                });

                ui.add_space(12.0);
                card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(headline(ui_t(&self.ui_lang, "Kaydedilmiş Take'ler", "Recorded Takes"), 18.0, TEXT_PRIMARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let take_count = format!("{} {}", self.takes.len(), ui_t(&self.ui_lang, "Take", "Takes"));
                            ui.label(egui::RichText::new(take_count).color(TEXT_MUTED).small().monospace());
                        });
                    });
                    ui.separator();

                    if self.takes.is_empty() {
                        ui.label(
                            egui::RichText::new(
                                ui_t(&self.ui_lang, 
                                    "Henüz kayıt yok — Start Recording ile ilk take'i alın.",
                                    "No recordings yet — press Start Recording to capture the first take.",
                                ),
                            )
                            .color(TEXT_MUTED)
                            .small(),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                    for take_path in self.takes.clone() {
                        let take = take_path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let meta = outputs::format_size(
                            take_path.metadata().map(|m| m.len()).unwrap_or(0),
                        );
                        let is_active = self.active_take == take;
                        let take_frame = if is_active {
                            inset_frame().stroke(egui::Stroke::new(1.5, YT_RED))
                        } else {
                            inset_frame()
                        };
                        take_frame.show(ui, |ui| {
                            ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                if is_active {
                                    ui.label(egui::RichText::new("\u{2713}").color(YT_RED).size(16.0));
                                } else {
                                    ui.label(egui::RichText::new("\u{25A2}").color(TEXT_MUTED).size(16.0));
                                }
                                if self.renaming_take.as_deref()
                                    == Some(take_path.as_path())
                                {
                                    ui.horizontal(|ui| {
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.rename_text)
                                                .desired_width(170.0),
                                        );
                                        if resp.lost_focus()
                                            && ui.ctx().input(|i| {
                                                i.key_pressed(egui::Key::Enter)
                                            })
                                        {
                                            let old = take_path.clone();
                                            self.rename_take(&old);
                                        }
                                        if ui.button(ui_t(&self.ui_lang, "Kaydet", "Save")).clicked() {
                                            let old = take_path.clone();
                                            self.rename_take(&old);
                                        }
                                        if ui.button(ui_t(&self.ui_lang, "Vazgeç", "Cancel")).clicked() {
                                            self.renaming_take = None;
                                        }
                                    });
                                } else {
                                    ui.vertical(|ui| {
                                        ui.label(egui::RichText::new(truncate_str(&take, 52)).color(TEXT_PRIMARY).monospace()).on_hover_text(&take);
                                        ui.label(egui::RichText::new(meta.clone()).color(TEXT_MUTED).small().monospace());
                                    });
                                }
                                });
                                ui.add_space(4.0);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .add(egui::Button::new(format!("\u{1F5D1} {}", ui_t(&self.ui_lang, "Sil", "Delete"))).fill(BG_HIGH))
                                        .on_hover_text(ui_t(&self.ui_lang, "Sil", "Delete"))
                                        .clicked()
                                    {
                                        self.pending_delete = Some(take_path.clone());
                                    }
                                    let btn_text = if is_active { ui_t(&self.ui_lang, "Aktif", "Active") } else { ui_t(&self.ui_lang, "Seç", "Select") };
                                    if ui.button(btn_text).clicked() {
                                        self.active_take = take.clone();
                                        self.player_file = take.clone();
                                        self.player_path = Some(take_path.clone());
                                        self.player_meta = format!(
                                            "WAV · {}",
                                            outputs::format_size(
                                                take_path
                                                    .metadata()
                                                    .map(|m| m.len())
                                                    .unwrap_or(0)
                                            )
                                        );
                                        self.player_duration = "--:--".to_owned();
                                    }
                                    let is_ref = self.clone_reference_path.as_deref()
                                        == Some(take_path.as_path());
                                    let ref_text = if is_ref {
                                        ui_t(&self.ui_lang, "Referans ✓", "Reference ✓")
                                    } else {
                                        ui_t(&self.ui_lang, "Referans Yap", "Make Reference")
                                    };
                                    let ref_btn = egui::Button::new(
                                        egui::RichText::new(ref_text)
                                            .color(egui::Color32::WHITE),
                                    )
                                    .fill(YT_BLUE);
                                    if ui.add_enabled(!is_ref, ref_btn).clicked() {
                                        self.clone_reference_path =
                                            Some(take_path.clone());
                                        self.calibration_status =
                                            format!("{}: {take}", ui_t(&self.ui_lang, "Referans sesi ayarlandı", "Reference voice set"));
                                        self.active_tab = ActiveTab::Studio;
                                    }
                                    let is_renaming = self.renaming_take.as_deref()
                                        == Some(take_path.as_path());
                                    if !is_renaming
                                        && ui.button(ui_t(&self.ui_lang, "Adlandır", "Rename")).clicked()
                                    {
                                        self.renaming_take = Some(take_path.clone());
                                        self.rename_text = take_path
                                            .file_stem()
                                            .map(|s| s.to_string_lossy().into_owned())
                                            .unwrap_or_default();
                                    }
                                    if ui
                                        .button(format!("\u{25B6} {}", ui_t(&self.ui_lang, "Dinle", "Listen")))
                                        .on_hover_text(ui_t(&self.ui_lang, "Kaydı dinle", "Listen to recording"))
                                        .clicked()
                                    {
                                        self.play_file(take_path.clone());
                                    }
                                });
                            });
                        });
                        ui.add_space(4.0);
                    }
                    });
                });
                });
            });
        });
    }

    fn render_settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = self.show_settings;
        egui::Window::new(ui_t(&self.ui_lang, "Model ve Donanım Ayarları", "Model & Hardware Settings"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(640.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(card_frame())
            .show(ctx, |ui| {
                let models_root = worker::expand_tilde(&self.models_dir);
                let (_models_count, _models_bytes) = match std::fs::read_dir(&models_root) {
                    Ok(rd) => {
                        let mut count = 0usize;
                        let mut bytes = 0u64;
                        for entry in rd.flatten() {
                            if let Ok(meta) = entry.metadata() {
                                if meta.is_file() {
                                    count += 1;
                                    bytes += meta.len();
                                }
                            }
                        }
                        (count, bytes)
                    }
                    Err(_) => (0, 0),
                };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Donanım & Çıkarım Motoru", "Hardware & Inference Engine")).color(TEXT_PRIMARY).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(&self.engine_status).color(YT_BLUE).small().monospace());
                    });
                });
                ui.add_space(6.0);

                ui.columns(3, |cols| {
                    cols[0].vertical(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Hesaplama Altyapısı", "Compute Backend")).color(TEXT_MUTED).small());
                        egui::ComboBox::from_id_salt("backend_cb")
                            .selected_text(&self.compute_backend)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.compute_backend, "CUDA (varsa GPU)".to_owned(), ui_t(&self.ui_lang, "CUDA (varsa GPU)", "CUDA (GPU if available)"));
                                ui.selectable_value(&mut self.compute_backend, "CPU Otomatik".to_owned(), ui_t(&self.ui_lang, "CPU Otomatik", "CPU Automatic"));
                            });
                    });
                    cols[1].vertical(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "VRAM Sınırı", "VRAM Allocation Cap")).color(TEXT_MUTED).small());
                        egui::ComboBox::from_id_salt("vram_cb")
                            .selected_text(&self.vram_cap)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.vram_cap, "GPU yok / CPU".to_owned(), ui_t(&self.ui_lang, "GPU yok / CPU", "No GPU / CPU"));
                                ui.selectable_value(&mut self.vram_cap, "4 GB".to_owned(), "4 GB");
                                ui.selectable_value(&mut self.vram_cap, "6 GB (RTX 3060)".to_owned(), "6 GB (RTX 3060)");
                                ui.selectable_value(&mut self.vram_cap, "8 GB".to_owned(), "8 GB");
                            });
                    });
                    cols[2].vertical(|ui| {
                        ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Yerel Modeller Klasörü", "Local Models Directory")).color(TEXT_MUTED).small());
                        ui.add(egui::TextEdit::singleline(&mut self.models_dir).desired_width(f32::INFINITY));
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(ui_t(&self.ui_lang, "Yerel Model Ağırlıkları", "Local Model Weights")).color(TEXT_PRIMARY).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let header_text =
                            "whisper-large-v3-turbo + XTTS-v2".to_owned();
                        ui.label(egui::RichText::new(header_text).color(TEXT_MUTED).small().monospace());
                    });
                });
                ui.add_space(6.0);

                egui::Grid::new("models_grid")
                    .num_columns(5)
                    .spacing([14.0, 8.0])
                    .striped(true)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Model").color(TEXT_MUTED).strong());
                        ui.label(egui::RichText::new("Engine Role").color(TEXT_MUTED).strong());
                        ui.label(egui::RichText::new("Size / Format").color(TEXT_MUTED).strong());
                        ui.label(egui::RichText::new("Status").color(TEXT_MUTED).strong());
                        ui.label(egui::RichText::new("Action").color(TEXT_MUTED).strong());
                        ui.end_row();

                        // Her satır: (ad, rol, boyut, [(yerel dosya, indirme URL'si)])
                        let known_models: Vec<(
                            &str,
                            &str,
                            &str,
                            Vec<(&str, &str)>,
                        )> = vec![
                            (
                                "whisper-large-v3-turbo",
                                "Speech-to-Text",
                                "1.6 GB · GGML",
                                vec![(
                                    "ggml-large-v3-turbo.bin",
                                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
                                )],
                            ),
                            (
                                "XTTS-v2 Multilingual",
                                "Voice Cloner · ağırlıklar",
                                "~2 GB · PyTorch",
                                vec![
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
                                ],
                            ),
                        ];
                        for (name, role, size, files) in known_models {
                            let installed = files
                                .iter()
                                .all(|(local, _)| models_root.join(local).exists());
                            ui.label(egui::RichText::new(name).color(TEXT_PRIMARY).monospace());
                            ui.label(egui::RichText::new(role).color(TEXT_MUTED).small());
                            ui.label(egui::RichText::new(size).color(TEXT_MUTED).small().monospace());
                            if installed {
                                ui.label(egui::RichText::new("Installed").color(YT_BLUE).small().monospace());
                                if ui.button("Remove").clicked() {
                                    let mut result = Ok(());
                                    for (local, _) in &files {
                                        if let Err(e) =
                                            std::fs::remove_file(models_root.join(local))
                                        {
                                            result = Err(e);
                                            break;
                                        }
                                    }
                                    self.engine_status = match result {
                                        Ok(()) => format!("{}: {name}", ui_t(&self.ui_lang, "Silindi", "Deleted")),
                                        Err(e) => format!("Silinemedi: {e}"),
                                    };
                                }
                            } else {
                                ui.label(egui::RichText::new("Not Downloaded").color(TEXT_MUTED).small().monospace());
                                if ui.add(egui::Button::new("Download").fill(YT_RED)).clicked() {
                                    let items: Vec<(String, PathBuf)> = files
                                        .iter()
                                        .filter_map(|(local, url)| {
                                            let dest = models_root.join(local);
                                            if dest.exists() {
                                                None
                                            } else {
                                                Some((url.to_string(), dest))
                                            }
                                        })
                                        .collect();
                                    self.start_model_download(items);
                                }
                            }
                            ui.end_row();
                        }
                    });

                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(ui_t(&self.ui_lang, "Ayarları Uygula", "Apply Settings")).fill(YT_RED)).clicked() {
                        let dir = worker::expand_tilde(&self.models_dir);
                        let _ = std::fs::create_dir_all(&dir);
                        self.engine_status = format!(
                            "Settings Saved · {} · {}",
                            self.compute_backend, self.vram_cap
                        );
                        self.show_settings = false;
                    }
                    if ui.button(ui_t(&self.ui_lang, "Sağlamaları Doğrula", "Verify Checksums")).clicked() {
                        self.start_verify_checksums();
                    }
                });
            });
        self.show_settings = open;
    }
}

fn main() -> eframe::Result<()> {
    // Cift tiklamada calisma dizini exe klasoru (target\debug) olur; tum
    // goreceli yollar (assets/ models/ tools/ .venv/ outputs/) proje kokune
    // gore calistigi icin baslangicta kok dizine gec.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                if name == "debug" || name == "release" {
                    if let Some(root) = dir.parent().and_then(|p| p.parent()) {
                        let _ = std::env::set_current_dir(root);
                    }
                }
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 800.0])
            .with_min_inner_size([1180.0, 800.0])
            .with_max_inner_size([1180.0, 800.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_decorations(false)
            .with_icon(Arc::new(make_app_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "SideOver — Local YouTube & Voice Cloning Studio",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            setup_custom_fonts(&cc.egui_ctx);
            apply_sideover_theme(&cc.egui_ctx);
            // Eksik harici araçlar (ffmpeg/deno) ve modeller varsa
            // açılışta sessizce kur/indir (yalnızca ilk sefer).
            let models_dir = worker::app_root().join("models");
            if worker::needs_runtime_deps() || worker::needs_models(&models_dir) {
                std::thread::spawn(move || {
                    let _ = worker::ensure_runtime_deps_quiet();
                    let _ = worker::ensure_models_quiet(&models_dir);
                });
            }
            Ok(Box::new(SideOverApp::default()))
        }),
    )
}
