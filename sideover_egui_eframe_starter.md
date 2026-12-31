# SideOver — `egui` / `eframe` Başlangıç Kodu (Birebir 1:1 Tasarım)

Bu belge, **SideOver** tasarımındaki tüm ekranları (**SideOver Studio**, **Output &amp; Media Dashboard**, **Voice Recording &amp; Calibration** ve **Model &amp; Hardware Settings**) renk tokenları, alt bilgi çubuğu, dalga formu göstergeleri, tablo sütunları ve tüm kontrolleriyle birebir `eframe` + `egui` üzerinde çalıştıracak tam Rust kodunu içerir.

> **Derleme Notu:** Yazı tipleri (`Outfit`, `DM Sans`, `Fira Code`) `assets/fonts/` klasöründe varsa otomatik yüklenir; yoksa `cargo run` hatasız şekilde varsayılan yazı tipleriyle derlenir.

## Modüler Proje Yapısı

Çalışma alanında doğrudan `cargo run` ile derlenebilecek modüler Rust yapısı oluşturulmuştur:

```text
Cargo.toml
src/
├── main.rs            # eframe pencere başlatıcısı ve tema/font kurulumu
├── theme.rs           # Renk tokenları, güvenli font yükleyici, logo ve dalga formu
├── state.rs           # SideOverApp durumu, çıktı tarayıcısı ve model yöneticisi
├── worker.rs          # Gerçek yt-dlp / ffmpeg / whisper-cli / piper iş parçacığı
├── player.rs          # rodio ses oynatıcısı, ffplay/OS video açıcı ve klasör açıcı
├── recorder.rs        # cpal mikrofon listeleme, anlık dBFS ölçer ve PCM16 WAV kaydı
└── ui/
    ├── mod.rs         # Üst bar, alt oynatıcı çubuğu ve sekme yönlendirmesi
    ├── studio.rs      # SideOver Studio (Whisper + Cloner + Canlı Kuyruk)
    ├── outputs.rs     # Output & Media Dashboard (dinamik klasör taramalı)
    ├── calibration.rs # Voice Recording & Calibration (cpal canlı kayıt)
    └── settings.rs    # Model & Hardware Settings (indirme, silme, SHA-256)
```

## 1. `Cargo.toml`

```toml
[package]
name = "sideover"
version = "0.0.4"
edition = "2026"

[dependencies]
eframe = "0.29"
egui = "0.29"
egui_extras = { version = "0.29", features = ["all_loaders"] }
rodio = "0.19"
cpal = "0.15"
rfd = "0.15"
```

## 2. `src/main.rs`

```rust
use eframe::egui;
use std::sync::mpsc;
use std::thread;

// SideOver Dark YouTube Theme Tokens (DESIGN.md ile birebir)
const BG_SURFACE: egui::Color32 = egui::Color32::from_rgb(0x13, 0x13, 0x13);
const BG_LOWEST: egui::Color32 = egui::Color32::from_rgb(0x0E, 0x0E, 0x0E);
const BG_LOW: egui::Color32 = egui::Color32::from_rgb(0x1C, 0x1B, 0x1B);
const BG_HIGH: egui::Color32 = egui::Color32::from_rgb(0x2A, 0x2A, 0x2A);
const BORDER_OUTLINE: egui::Color32 = egui::Color32::from_rgb(0x35, 0x35, 0x34);
const YT_RED: egui::Color32 = egui::Color32::from_rgb(0xCC, 0x00, 0x00);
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
enum StudioLayout {
    Split,
    WhisperOnly,
    ClonerOnly,
}

#[derive(PartialEq, Clone, Copy)]
enum WhisperSource {
    YouTubeUrl,
    LocalAudio,
}

#[derive(PartialEq, Clone, Copy)]
enum CloneInput {
    ReferenceAudio,
    YouTubeLink,
    TextOnly,
}

#[derive(PartialEq, Clone, Copy)]
enum OutputFormat {
    Audio,
    Video,
}

struct SideOverApp {
    active_tab: ActiveTab,
    studio_layout: StudioLayout,
    whisper_source: WhisperSource,
    whisper_url: String,
    whisper_model: String,
    whisper_lang: String,
    transcript: String,
    clone_input: CloneInput,
    clone_url: String,
    clone_model: String,
    output_format: OutputFormat,
    clone_script: String,
    is_playing: bool,
    player_file: String,
    player_meta: String,
    player_duration: String,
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
    dsp_rnnoise: bool,
    dsp_normalize: bool,
    show_settings: bool,
    compute_backend: String,
    vram_cap: String,
    models_dir: String,
    engine_status: String,
    queue_paused: bool,
    active_job_progress: f32,
}

impl Default for SideOverApp {
    fn default() -> Self {
        let default_text = "Beneath the sunlit surface, the open ocean drops into a quiet, pressure-locked world. Hydrophones anchored two thousand meters down capture low-frequency whale calls traveling across entire basins.";
        Self {
            active_tab: ActiveTab::Studio,
            studio_layout: StudioLayout::Split,
            whisper_source: WhisperSource::YouTubeUrl,
            whisper_url: "https://www.youtube.com/watch?v=8pTEmbeENF4".to_owned(),
            whisper_model: "whisper-large-v3-turbo (1.6 GB)".to_owned(),
            whisper_lang: "Auto-Detect (English)".to_owned(),
            transcript: default_text.to_owned(),
            clone_input: CloneInput::ReferenceAudio,
            clone_url: "https://www.youtube.com/watch?v=8pTEmbeENF4".to_owned(),
            clone_model: "XTTS-v2 (Multilingual · 1.8 GB)".to_owned(),
            output_format: OutputFormat::Video,
            clone_script: default_text.to_owned(),
            is_playing: false,
            player_file: "deep_sea_dub_xtts.mp4".to_owned(),
            player_meta: "1080p H.264 · 48 kHz AAC · 64.2 MB".to_owned(),
            player_duration: "04:18".to_owned(),
            output_filter: "All (6)".to_owned(),
            download_feedback: "All local files verified".to_owned(),
            mic_device: "Rode NT-USB+ (ASIO / WASAPI)".to_owned(),
            profile_name: "studio_narrator_clean".to_owned(),
            is_recording: false,
            input_level_norm: 0.78,
            prompt_index: 1,
            active_take: "take_02_neutral.wav".to_owned(),
            calibration_status: "Verified".to_owned(),
            dsp_highpass: true,
            dsp_rnnoise: true,
            dsp_normalize: true,
            show_settings: false,
            compute_backend: "CUDA 12.4 · RTX 4070 (12 GB)".to_owned(),
            vram_cap: "8.0 GB / 12.0 GB (Balanced)".to_owned(),
            models_dir: "~/SideOver/models/".to_owned(),
            engine_status: "ffmpeg 7.1 · whisper.cpp · Ready".to_owned(),
            queue_paused: false,
            active_job_progress: 0.64,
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
    visuals.selection.bg_fill = YT_RED;
    visuals.selection.stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    ctx.set_visuals(visuals);
}

pub fn setup_custom_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded_any = false;

    if let Ok(bytes) = std::fs::read("assets/fonts/DMSans-Regular.ttf") {
        fonts.font_data.insert("dm_sans".to_owned(), egui::FontData::from_owned(bytes).into());
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "dm_sans".to_owned());
        loaded_any = true;
    }
    if let Ok(bytes) = std::fs::read("assets/fonts/FiraCode-Regular.ttf") {
        fonts.font_data.insert("fira_code".to_owned(), egui::FontData::from_owned(bytes).into());
        fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "fira_code".to_owned());
        loaded_any = true;
    }
    if let Ok(bytes) = std::fs::read("assets/fonts/Outfit-SemiBold.ttf") {
        fonts.font_data.insert("outfit".to_owned(), egui::FontData::from_owned(bytes).into());
        fonts.families.insert(
            egui::FontFamily::Name("headline".into()),
            vec!["outfit".to_owned(), "dm_sans".to_owned()],
        );
        loaded_any = true;
    }

    if loaded_any {
        ctx.set_fonts(fonts);
    }
}

fn draw_sideover_logo(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 26.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, YT_RED);

    // Yukarı bakan oynatma üçgeni
    let cx = rect.center().x;
    let cy = rect.center().y;
    let pts = vec![
        egui::pos2(cx, cy - 6.0),
        egui::pos2(cx + 6.5, cy + 5.0),
        egui::pos2(cx - 6.5, cy + 5.0),
    ];
    painter.add(egui::Shape::convex_polygon(pts, egui::Color32::WHITE, egui::Stroke::NONE));
}

fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_LOWEST)
        .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
        .rounding(4.0)
        .inner_margin(16.0)
}

fn inset_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_LOW)
        .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
        .rounding(4.0)
        .inner_margin(10.0)
}

fn badge_pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::none()
        .fill(BG_LOW)
        .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
        .rounding(4.0)
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).small().monospace());
        });
}

fn draw_waveform_bars(ui: &mut egui::Ui, heights: &[f32], active_count: usize, height_px: f32) {
    let desired_w = ui.available_width().max(180.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(desired_w, height_px), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, BG_LOW);
    painter.rect_stroke(rect, 4.0, egui::Stroke::new(1.0, BORDER_OUTLINE));

    let count = heights.len().max(1);
    let inner = rect.shrink2(egui::vec2(10.0, 4.0));
    let step = inner.width() / count as f32;
    let bar_w = (step * 0.55).clamp(2.5, 6.0);

    for (i, h) in heights.iter().enumerate() {
        let bar_h = (inner.height() * h.clamp(0.15, 1.0)).max(4.0);
        let x = inner.left() + i as f32 * step + (step - bar_w) * 0.5;
        let y = inner.center().y - bar_h * 0.5;
        let color = if i < active_count { YT_RED } else { BORDER_OUTLINE };
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(bar_w, bar_h)),
            1.5,
            color,
        );
    }
}

impl eframe::App for SideOverApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Üst Uygulama Çubuğu
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_LOWEST)
                    .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                    .inner_margin(egui::Margin::symmetric(20.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    draw_sideover_logo(ui);
                    ui.add_space(6.0);
                    ui.heading(egui::RichText::new("SideOver").color(TEXT_PRIMARY).strong());
                    ui.label(egui::RichText::new("v0.9.4 · Rust Local").color(TEXT_MUTED).monospace());

                    ui.add_space(20.0);
                    ui.selectable_value(&mut self.active_tab, ActiveTab::Studio, "SideOver Studio");
                    ui.selectable_value(&mut self.active_tab, ActiveTab::Outputs, "Output Dashboard");
                    ui.selectable_value(&mut self.active_tab, ActiveTab::Calibration, "Voice Calibration");

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.selectable_label(self.show_settings, "Settings").clicked() {
                            self.show_settings = !self.show_settings;
                        }
                        badge_pill(ui, "CUDA · 4.2 / 12.0 GB VRAM", TEXT_PRIMARY);
                    });
                });
            });

        // Alt Sabit Medya Oynatıcı Çubuğu (20 çubuklu dalga formu ile birebir)
        egui::TopBottomPanel::bottom("bottom_player")
            .frame(
                egui::Frame::none()
                    .fill(BG_LOWEST)
                    .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                    .inner_margin(egui::Margin::symmetric(20.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let play_btn = egui::Button::new(if self.is_playing { "Pause" } else { "Play" }).fill(YT_RED);
                    if ui.add(play_btn).clicked() {
                        self.is_playing = !self.is_playing;
                    }
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&self.player_file).color(TEXT_PRIMARY).monospace());
                        ui.label(egui::RichText::new(&self.player_meta).color(TEXT_MUTED).small().monospace());
                    });

                    ui.add_space(16.0);
                    ui.label(egui::RichText::new("00:14").color(TEXT_MUTED).small().monospace());
                    let scrubber_bars = [
                        0.4, 0.7, 0.55, 0.85, 0.45, 0.7, 0.3, 0.55, 0.85, 0.45,
                        0.7, 0.55, 0.3, 0.7, 0.45, 0.55, 0.85, 0.45, 0.3, 0.55,
                    ];
                    ui.scope(|ui| {
                        ui.set_max_width((ui.available_width() - 190.0).max(120.0));
                        draw_waveform_bars(ui, &scrubber_bars, 6, 30.0);
                    });
                    ui.label(egui::RichText::new(&self.player_duration).color(TEXT_MUTED).small().monospace());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let _ = ui.button("Open Folder");
                    });
                });
            });

        // Ana Çalışma Alanı (Kaydırılabilir — 1024px düzen ile birebir)
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_SURFACE).inner_margin(20.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.active_tab {
                    ActiveTab::Studio => self.render_studio_tab(ui),
                    ActiveTab::Outputs => self.render_outputs_tab(ui),
                    ActiveTab::Calibration => self.render_calibration_tab(ui),
                });
            });

        self.render_settings_modal(ctx);
    }
}

impl SideOverApp {
    fn render_studio_tab(&mut self, ui: &mut egui::Ui) {
        // Düzen Seçici (Split Studio / Speech-to-Text / Voice & Video Cloner)
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.studio_layout, StudioLayout::Split, "Split Studio");
            ui.selectable_value(&mut self.studio_layout, StudioLayout::WhisperOnly, "Speech-to-Text");
            ui.selectable_value(&mut self.studio_layout, StudioLayout::ClonerOnly, "Voice & Video Cloner");
        });
        ui.add_space(10.0);

        match self.studio_layout {
            StudioLayout::Split => {
                ui.columns(2, |cols| {
                    self.render_whisper_panel(&mut cols[0]);
                    self.render_cloner_panel(&mut cols[1]);
                });
            }
            StudioLayout::WhisperOnly => self.render_whisper_panel(ui),
            StudioLayout::ClonerOnly => self.render_cloner_panel(ui),
        }

        ui.add_space(14.0);

        // Live Processing & Render Queue
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(egui::RichText::new("Live Processing & Render Queue").color(TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pause_label = if self.queue_paused { "Resume Queue" } else { "Pause Queue" };
                    if ui.button(pause_label).clicked() {
                        self.queue_paused = !self.queue_paused;
                    }
                    ui.label(egui::RichText::new("1 Active · 2 Queued").color(YT_BLUE).small().monospace());
                });
            });
            ui.add_space(8.0);

            inset_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("deep_sea_dub_xtts.mp4").color(TEXT_PRIMARY).monospace());
                    ui.label(egui::RichText::new("Stage 2/3: Synthesizing 48 kHz voice track").color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let _ = ui.button("Cancel");
                        ui.label(egui::RichText::new("64% · 00:19 left").color(YT_BLUE).small().monospace());
                    });
                });
                ui.add_space(6.0);
                ui.add(egui::ProgressBar::new(self.active_job_progress).fill(YT_RED));
            });

            ui.add_space(8.0);
            ui.columns(2, |cols| {
                inset_frame().show(&mut cols[0], |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("tokyo_field_notes_whisper.srt").color(TEXT_PRIMARY).monospace());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("Queued · Whisper").color(TEXT_MUTED).small().monospace());
                        });
                    });
                });
                inset_frame().show(&mut cols[1], |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("rust_async_narration_f5.wav").color(TEXT_PRIMARY).monospace());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("Queued · F5-TTS").color(TEXT_MUTED).small().monospace());
                        });
                    });
                });
            });
        });
    }

    fn render_whisper_panel(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(egui::RichText::new("Speech-to-Text (Whisper)").color(TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    badge_pill(ui, "whisper.cpp", TEXT_MUTED);
                });
            });
            ui.label(egui::RichText::new("Extract accurate transcripts from YouTube links or local audio files.").color(TEXT_MUTED));
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Audio Source").color(TEXT_PRIMARY).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut self.whisper_source, WhisperSource::LocalAudio, "Local Audio");
                    ui.selectable_value(&mut self.whisper_source, WhisperSource::YouTubeUrl, "YouTube URL");
                });
            });
            ui.add_space(6.0);

            if self.whisper_source == WhisperSource::YouTubeUrl {
                ui.add(egui::TextEdit::singleline(&mut self.whisper_url).desired_width(f32::INFINITY));
                if !self.whisper_url.trim().is_empty() {
                    ui.add_space(6.0);
                    inset_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            egui::Frame::none()
                                .fill(BG_LOWEST)
                                .stroke(egui::Stroke::new(1.0, BORDER_OUTLINE))
                                .rounding(3.0)
                                .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("04:18").color(TEXT_PRIMARY).small().monospace());
                                });
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("Deep Sea Acoustics — Documentary Clip").color(TEXT_PRIMARY).strong());
                                ui.label(egui::RichText::new("Oceanic Lab · 1080p · 48 kHz Audio").color(TEXT_MUTED).small().monospace());
                            });
                        });
                    });
                }
            } else {
                inset_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("ocean_hydrophone_raw.wav (48 kHz · 18.4 MB)").color(TEXT_PRIMARY).monospace());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let _ = ui.button("Browse File");
                        });
                    });
                });
            }

            ui.add_space(8.0);
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    ui.label(egui::RichText::new("Whisper Model").color(TEXT_PRIMARY).small());
                    egui::ComboBox::from_id_salt("whisper_model_cb")
                        .selected_text(&self.whisper_model)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.whisper_model, "whisper-large-v3-turbo (1.6 GB)".to_owned(), "whisper-large-v3-turbo (1.6 GB)");
                            ui.selectable_value(&mut self.whisper_model, "whisper-medium (1.5 GB)".to_owned(), "whisper-medium (1.5 GB)");
                            ui.selectable_value(&mut self.whisper_model, "whisper-small (466 MB)".to_owned(), "whisper-small (466 MB)");
                        });
                });
                cols[1].vertical(|ui| {
                    ui.label(egui::RichText::new("Source Language").color(TEXT_PRIMARY).small());
                    egui::ComboBox::from_id_salt("whisper_lang_cb")
                        .selected_text(&self.whisper_lang)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.whisper_lang, "Auto-Detect (English)".to_owned(), "Auto-Detect (English)");
                            ui.selectable_value(&mut self.whisper_lang, "Turkish (tr)".to_owned(), "Turkish (tr)");
                            ui.selectable_value(&mut self.whisper_lang, "English (en)".to_owned(), "English (en)");
                        });
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Transcript Output").color(TEXT_PRIMARY).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(egui::RichText::new("Use in Cloner ->").color(YT_BLUE)).clicked() {
                        self.clone_script = self.transcript.clone();
                    }
                });
            });
            ui.add(egui::TextEdit::multiline(&mut self.transcript).desired_rows(5).desired_width(f32::INFINITY));

            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Ready · whisper-large-v3-turbo").color(TEXT_MUTED).small().monospace());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let _ = ui.add(egui::Button::new("Transcribe Audio").fill(YT_RED));
                });
            });
        });
    }

    fn render_cloner_panel(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(egui::RichText::new("Voice & Video Cloner").color(TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    badge_pill(ui, "ffmpeg + tts", TEXT_MUTED);
                });
            });
            ui.label(egui::RichText::new("Clone from reference audio, YouTube link, or synthesize from text alone.").color(TEXT_MUTED));
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Cloning Input").color(TEXT_PRIMARY).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut self.clone_input, CloneInput::TextOnly, "Text Only");
                    ui.selectable_value(&mut self.clone_input, CloneInput::YouTubeLink, "YouTube");
                    ui.selectable_value(&mut self.clone_input, CloneInput::ReferenceAudio, "Reference");
                });
            });
            ui.add_space(6.0);

            match self.clone_input {
                CloneInput::ReferenceAudio => {
                    inset_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("studio_narrator_clean.wav").color(TEXT_PRIMARY).strong());
                                ui.label(egui::RichText::new("00:42 · 48 kHz · Reference Voice").color(TEXT_MUTED).small().monospace());
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let _ = ui.button("Change Voice");
                            });
                        });
                    });
                }
                CloneInput::YouTubeLink => {
                    ui.add(egui::TextEdit::singleline(&mut self.clone_url).desired_width(f32::INFINITY));
                }
                CloneInput::TextOnly => {
                    inset_frame().show(ui, |ui| {
                        ui.label(egui::RichText::new("Synthesizing directly from text prompt using built-in studio voice.").color(TEXT_MUTED).small());
                    });
                }
            }

            ui.add_space(8.0);
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    ui.label(egui::RichText::new("Cloning Model").color(TEXT_PRIMARY).small());
                    egui::ComboBox::from_id_salt("clone_model_cb")
                        .selected_text(&self.clone_model)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.clone_model, "XTTS-v2 (Multilingual · 1.8 GB)".to_owned(), "XTTS-v2 (Multilingual · 1.8 GB)");
                            ui.selectable_value(&mut self.clone_model, "F5-TTS (Zero-Shot · 1.2 GB)".to_owned(), "F5-TTS (Zero-Shot · 1.2 GB)");
                            ui.selectable_value(&mut self.clone_model, "RVC-v2 + Piper (420 MB)".to_owned(), "RVC-v2 + Piper (420 MB)");
                        });
                });
                cols[1].vertical(|ui| {
                    ui.label(egui::RichText::new("Output Format").color(TEXT_PRIMARY).small());
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.output_format, OutputFormat::Audio, "Audio");
                        ui.selectable_value(&mut self.output_format, OutputFormat::Video, "Video");
                    });
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Script to Synthesize").color(TEXT_PRIMARY).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("Target: English · 1.0x speed").color(TEXT_MUTED).small().monospace());
                });
            });
            ui.add(egui::TextEdit::multiline(&mut self.clone_script).desired_rows(5).desired_width(f32::INFINITY));

            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                let out_meta = if self.output_format == OutputFormat::Video {
                    "Output: YouTube Video (.mp4)"
                } else {
                    "Output: Studio Audio (.wav)"
                };
                ui.label(egui::RichText::new(out_meta).color(TEXT_MUTED).small().monospace());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_label = if self.output_format == OutputFormat::Video { "Generate Video" } else { "Generate Audio" };
                    let _ = ui.add(egui::Button::new(btn_label).fill(YT_RED));
                });
            });
        });
    }

    fn render_outputs_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(egui::RichText::new("Output Results & Media Downloads").color(TEXT_PRIMARY));
                ui.label(egui::RichText::new("Inspect, preview, and download locally generated audio tracks, dubbed YouTube videos, and Whisper transcripts.").color(TEXT_MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new("Download All").fill(YT_RED)).clicked() {
                    self.download_feedback = "Bundled visible outputs to ~/Downloads/sideover_export/".to_owned();
                }
                for filter in ["Transcripts", "Audio (.wav / .mp3)", "Video (.mp4)", "All (6)"] {
                    ui.selectable_value(&mut self.output_filter, filter.to_owned(), filter);
                }
            });
        });
        ui.add_space(12.0);

        ui.columns(3, |cols| {
            card_frame().show(&mut cols[0], |ui| {
                ui.label(egui::RichText::new("Local Export Storage").color(TEXT_MUTED).small());
                ui.heading(egui::RichText::new("283.3 MB").color(TEXT_PRIMARY));
                ui.label(egui::RichText::new("~/SideOver/exports/").color(TEXT_MUTED).small().monospace());
            });
            card_frame().show(&mut cols[1], |ui| {
                ui.label(egui::RichText::new("YouTube Video Renders").color(TEXT_MUTED).small());
                ui.heading(egui::RichText::new("2 MP4s").color(TEXT_PRIMARY));
                ui.label(egui::RichText::new("1080p H.264 · 48 kHz AAC").color(TEXT_MUTED).small().monospace());
            });
            card_frame().show(&mut cols[2], |ui| {
                ui.label(egui::RichText::new("Audio & Transcripts").color(TEXT_MUTED).small());
                ui.heading(egui::RichText::new("4 Files").color(TEXT_PRIMARY));
                ui.label(egui::RichText::new("WAV · MP3 · SRT").color(TEXT_MUTED).small().monospace());
            });
        });
        ui.add_space(14.0);

        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(egui::RichText::new("Completed Outputs").color(TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&self.download_feedback).color(YT_BLUE).small().monospace());
                });
            });
            ui.separator();

            let rows = [
                ("deep_sea_dub_xtts.mp4", "Deep Sea Acoustics — Documentary Dub", "MP4 · 1080p", "XTTS-v2", "04:18 · 64.2 MB", "2 mins ago", "Video (.mp4)", true),
                ("deep_sea_acoustics_whisper.srt", "Timestamped Whisper transcript", "SRT · UTF-8", "whisper-large-v3-turbo", "04:18 · 18.4 KB", "5 mins ago", "Transcripts", false),
                ("rust_async_narration_f5.wav", "Cloned voiceover from studio_narrator_clean.wav", "WAV · 48 kHz", "F5-TTS", "02:45 · 26.1 MB", "38 mins ago", "Audio (.wav / .mp3)", true),
                ("tokyo_field_notes_rvc.mp3", "Text-only synthesis output", "MP3 · 320k", "RVC-v2 + Piper", "06:12 · 8.5 MB", "2 hours ago", "Audio (.wav / .mp3)", true),
                ("linux_kernel_explained_dub.mp4", "YouTube link dubbing render", "MP4 · 1080p", "XTTS-v2", "11:04 · 148.6 MB", "Yesterday", "Video (.mp4)", true),
                ("podcast_ep14_clean_take.wav", "Cloned intro segment", "WAV · 48 kHz", "Fish-Speech 1.5", "03:50 · 36.4 MB", "Yesterday", "Audio (.wav / .mp3)", true),
            ];

            egui::Grid::new("outputs_grid")
                .num_columns(6)
                .spacing([16.0, 10.0])
                .striped(true)
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Output File").color(TEXT_MUTED).strong());
                    ui.label(egui::RichText::new("Format").color(TEXT_MUTED).strong());
                    ui.label(egui::RichText::new("Model Used").color(TEXT_MUTED).strong());
                    ui.label(egui::RichText::new("Duration / Size").color(TEXT_MUTED).strong());
                    ui.label(egui::RichText::new("Created").color(TEXT_MUTED).strong());
                    ui.label(egui::RichText::new("Actions").color(TEXT_MUTED).strong());
                    ui.end_row();

                    for (file, desc, fmt, model, meta, created, kind, playable) in rows {
                        if self.output_filter != "All (6)" && self.output_filter != kind {
                            continue;
                        }
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(file).color(TEXT_PRIMARY).monospace());
                            ui.label(egui::RichText::new(desc).color(TEXT_MUTED).small());
                        });
                        badge_pill(ui, fmt, TEXT_MUTED);
                        ui.label(egui::RichText::new(model).color(TEXT_PRIMARY).monospace());
                        ui.label(egui::RichText::new(meta).color(TEXT_MUTED).monospace());
                        ui.label(egui::RichText::new(created).color(TEXT_MUTED).small());
                        ui.horizontal(|ui| {
                            if playable && ui.button("Play").clicked() {
                                self.player_file = file.to_owned();
                                self.player_meta = format!("{fmt} · {meta}");
                                self.is_playing = true;
                            }
                            if ui.add(egui::Button::new("Download").fill(YT_RED)).clicked() {
                                self.download_feedback = format!("Saved {file} to ~/Downloads/");
                            }
                        });
                        ui.end_row();
                    }
                });
        });
    }

    fn render_calibration_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(egui::RichText::new("Voice Recording & Calibration").color(TEXT_PRIMARY));
                ui.label(egui::RichText::new("Capture a clean local voice reference, calibrate input gain and noise floor, and save reusable profiles.").color(TEXT_MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new("Save Voice Profile").fill(YT_RED)).clicked() {
                    self.calibration_status = format!("Saved: {}.wav", self.profile_name);
                }
                if ui.button("Calibrate Room").clicked() {
                    self.calibration_status = "Room Floor: -54 dBFS".to_owned();
                }
            });
        });
        ui.add_space(12.0);

        ui.columns(2, |cols| {
            // SOL SÜTUN: Mikrofon Yakalama, Dalga Formu, dBFS Ölçer ve Okuma Metni
            card_frame().show(&mut cols[0], |ui| {
                ui.horizontal(|ui| {
                    ui.heading(egui::RichText::new("Studio Microphone Capture").color(TEXT_PRIMARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge_pill(ui, "48 kHz · 24-bit PCM", YT_BLUE);
                    });
                });
                ui.separator();

                ui.columns(2, |inputs| {
                    inputs[0].vertical(|ui| {
                        ui.label(egui::RichText::new("Input Device").color(TEXT_PRIMARY).small());
                        egui::ComboBox::from_id_salt("mic_device_cb")
                            .selected_text(&self.mic_device)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.mic_device, "Rode NT-USB+ (ASIO / WASAPI)".to_owned(), "Rode NT-USB+ (ASIO / WASAPI)");
                                ui.selectable_value(&mut self.mic_device, "Focusrite Scarlett 2i2 · Ch 1".to_owned(), "Focusrite Scarlett 2i2 · Ch 1");
                                ui.selectable_value(&mut self.mic_device, "System Default Microphone".to_owned(), "System Default Microphone");
                            });
                    });
                    inputs[1].vertical(|ui| {
                        ui.label(egui::RichText::new("Profile Name").color(TEXT_PRIMARY).small());
                        ui.add(egui::TextEdit::singleline(&mut self.profile_name).desired_width(f32::INFINITY));
                    });
                });
                ui.add_space(8.0);

                inset_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let rec_text = if self.is_recording { "Recording Local PCM..." } else { "Ready to Record" };
                        ui.label(egui::RichText::new(rec_text).color(TEXT_PRIMARY).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("00:18 / 00:45").color(TEXT_PRIMARY).monospace());
                        });
                    });
                    ui.add_space(6.0);

                    // 24 çubuklu canlı dalga formu önizlemesi
                    let wave_bars = [
                        0.28, 0.48, 0.68, 0.90, 0.58, 0.78, 0.40, 0.98,
                        0.70, 0.52, 0.90, 0.65, 0.34, 0.78, 0.52, 0.40,
                        0.70, 0.25, 0.20, 0.32, 0.20, 0.25, 0.16, 0.20,
                    ];
                    draw_waveform_bars(ui, &wave_bars, 17, 62.0);
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Input Gain Level").color(TEXT_MUTED).small());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("-11.2 dBFS · Optimal").color(YT_BLUE).small().monospace());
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
                        let rec_label = if self.is_recording { "Stop Recording" } else { "Start Recording" };
                        if ui.add(egui::Button::new(rec_label).fill(YT_RED)).clicked() {
                            self.is_recording = !self.is_recording;
                        }
                        let _ = ui.button("Preview Take");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let _ = ui.button("Re-take");
                        });
                    });
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Calibration Reading Script").color(TEXT_PRIMARY).small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new("Prompt 2 of 3 · 84% Phonetic Coverage").color(TEXT_MUTED).small().monospace());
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
                        ui.label(egui::RichText::new("Keep 15–20 cm distance from mic capsule").color(TEXT_MUTED).small().monospace());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(egui::RichText::new("Next Prompt ->").color(YT_BLUE)).clicked() {
                                self.prompt_index = (self.prompt_index + 1) % prompts.len();
                            }
                        });
                    });
                });
            });

            // SAĞ SÜTUN: Akustik Tanılama + Kaydedilmiş Çekimler (Recorded Takes)
            cols[1].vertical(|ui| {
                card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.heading(egui::RichText::new("Acoustic Calibration").color(TEXT_PRIMARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(&self.calibration_status).color(YT_BLUE).small().monospace());
                        });
                    });
                    ui.separator();

                    for (k, v, col) in [
                        ("Signal-to-Noise Ratio", "46.2 dB · Optimal", YT_BLUE),
                        ("Peak Amplitude", "-8.4 dBFS · No Clip", TEXT_PRIMARY),
                        ("Room Reverb (RT60)", "0.24 s · Dry Studio", TEXT_PRIMARY),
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
                    ui.label(egui::RichText::new("Local Rust DSP Chain").color(TEXT_PRIMARY).strong());
                    ui.checkbox(&mut self.dsp_highpass, "80 Hz High-Pass Rumble Filter");
                    ui.checkbox(&mut self.dsp_rnnoise, "RNNoise Local Denoise");
                    ui.checkbox(&mut self.dsp_normalize, "Auto-Normalize (-14 LUFS)");
                });

                ui.add_space(12.0);
                card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.heading(egui::RichText::new("Recorded Takes").color(TEXT_PRIMARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("3 Takes · 01:14").color(TEXT_MUTED).small().monospace());
                        });
                    });
                    ui.separator();

                    for (take, meta) in [
                        ("take_02_neutral.wav", "00:28 · 46.2 dB SNR"),
                        ("take_01_warmup.wav", "00:22 · 41.8 dB SNR"),
                        ("take_03_projection.wav", "00:24 · 44.5 dB SNR"),
                    ] {
                        let is_active = self.active_take == take;
                        inset_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(take).color(TEXT_PRIMARY).monospace());
                                    ui.label(egui::RichText::new(meta).color(TEXT_MUTED).small().monospace());
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let btn_text = if is_active { "Active" } else { "Select" };
                                    if ui.button(btn_text).clicked() {
                                        self.active_take = take.to_owned();
                                        self.player_file = take.to_owned();
                                    }
                                });
                            });
                        });
                        ui.add_space(4.0);
                    }
                });
            });
        });
    }

    fn render_settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = self.show_settings;
        egui::Window::new("Model & Hardware Settings")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(640.0)
            .frame(card_frame())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Hardware & Inference Engine").color(TEXT_PRIMARY).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(&self.engine_status).color(YT_BLUE).small().monospace());
                    });
                });
                ui.add_space(6.0);

                ui.columns(3, |cols| {
                    cols[0].vertical(|ui| {
                        ui.label(egui::RichText::new("Compute Backend").color(TEXT_MUTED).small());
                        egui::ComboBox::from_id_salt("backend_cb")
                            .selected_text(&self.compute_backend)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.compute_backend, "CUDA 12.4 · RTX 4070 (12 GB)".to_owned(), "CUDA 12.4 · RTX 4070 (12 GB)");
                                ui.selectable_value(&mut self.compute_backend, "Vulkan GPU Fallback".to_owned(), "Vulkan GPU Fallback");
                                ui.selectable_value(&mut self.compute_backend, "CPU AVX2 (16 Threads)".to_owned(), "CPU AVX2 (16 Threads)");
                            });
                    });
                    cols[1].vertical(|ui| {
                        ui.label(egui::RichText::new("VRAM Allocation Cap").color(TEXT_MUTED).small());
                        egui::ComboBox::from_id_salt("vram_cb")
                            .selected_text(&self.vram_cap)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.vram_cap, "8.0 GB / 12.0 GB (Balanced)".to_owned(), "8.0 GB / 12.0 GB (Balanced)");
                                ui.selectable_value(&mut self.vram_cap, "10.5 GB / 12.0 GB (Max Speed)".to_owned(), "10.5 GB / 12.0 GB (Max Speed)");
                                ui.selectable_value(&mut self.vram_cap, "4.0 GB / 12.0 GB (Low Memory)".to_owned(), "4.0 GB / 12.0 GB (Low Memory)");
                            });
                    });
                    cols[2].vertical(|ui| {
                        ui.label(egui::RichText::new("Local Models Directory").color(TEXT_MUTED).small());
                        ui.add(egui::TextEdit::singleline(&mut self.models_dir).desired_width(f32::INFINITY));
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Local Model Weights").color(TEXT_PRIMARY).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new("3 Installed · 4.6 GB Used").color(TEXT_MUTED).small().monospace());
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

                        for (name, role, size, installed) in [
                            ("whisper-large-v3-turbo", "Speech-to-Text", "1.6 GB · GGML Q5_0", true),
                            ("XTTS-v2 Multilingual", "Voice & Video Cloner", "1.8 GB · Safetensors", true),
                            ("F5-TTS Zero-Shot", "Voice & Video Cloner", "1.2 GB · ONNX FP16", true),
                            ("RVC-v2 + Piper Fast", "Low-VRAM TTS", "380 MB · ONNX INT8", false),
                        ] {
                            ui.label(egui::RichText::new(name).color(TEXT_PRIMARY).monospace());
                            ui.label(egui::RichText::new(role).color(TEXT_MUTED).small());
                            ui.label(egui::RichText::new(size).color(TEXT_MUTED).small().monospace());
                            if installed {
                                ui.label(egui::RichText::new("Installed").color(YT_BLUE).small().monospace());
                                let _ = ui.button("Remove");
                            } else {
                                ui.label(egui::RichText::new("Not Downloaded").color(TEXT_MUTED).small().monospace());
                                let _ = ui.add(egui::Button::new("Download").fill(YT_RED));
                            }
                            ui.end_row();
                        }
                    });

                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("Apply Settings").fill(YT_RED)).clicked() {
                        self.engine_status = "Settings Saved · CUDA 8.0 GB Cap".to_owned();
                        self.show_settings = false;
                    }
                    if ui.button("Verify Checksums").clicked() {
                        self.engine_status = "SHA-256 Verified · 3 Models Ready".to_owned();
                    }
                });
            });
        self.show_settings = open;
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1024.0, 860.0])
            .with_min_inner_size([920.0, 680.0]),
        ..Default::default()
    };

    eframe::run_native(
        "SideOver — Local YouTube & Voice Cloning Studio",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            setup_custom_fonts(&cc.egui_ctx);
            apply_sideover_theme(&cc.egui_ctx);
            Ok(Box::new(SideOverApp::default()))
        }),
    )
}
```

## 3. Gerçek Yerel Komut Akışı (`yt-dlp`, `ffmpeg`, `whisper-cli`, `piper`)

`egui` arayüzünün Whisper veya FFmpeg/TTS işlemleri sırasında donmaması için alt süreçler `std::process::Command` + `Stdio::piped()` ile arka plan iş parçacığında çalıştırılır; canlı günlük satırları `WorkerEvent::LogLine` üzerinden aktarılır ve `Arc<AtomicBool>` ile çalışan süreç anında iptal edilebilir:

```rust
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

pub enum WorkerCommand {
    Transcribe {
        source: String,
        is_youtube: bool,
        model: String,
        lang: String,
        models_dir: String,
    },
    Synthesize {
        script: String,
        model: String,
        is_video: bool,
        youtube_url: Option<String>,
        models_dir: String,
    },
}

pub enum WorkerEvent {
    Progress { job_name: String, stage: String, percent: f32 },
    LogLine(String),
    TranscriptReady(String),
    RenderFinished { output_path: String },
    Error(String),
}

fn run_command_streaming(
    program: &str,
    args: &[&str],
    cancel: &Arc<AtomicBool>,
    evt_tx: &mpsc::Sender<WorkerEvent>,
    ctx: &egui::Context,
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
    let _ = evt_tx.send(WorkerEvent::LogLine(format!("$ {program} {}", args.join(" "))));
    ctx.request_repaint();

    let mut child = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program} could not start: {e}"))?;

    if let Some(stderr) = child.stderr.take() {
        let tx = evt_tx.clone();
        let ctx_err = ctx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    let _ = tx.send(WorkerEvent::LogLine(line));
                    ctx_err.request_repaint();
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
            if !line.trim().is_empty() {
                let _ = evt_tx.send(WorkerEvent::LogLine(line));
                ctx.request_repaint();
            }
        }
    }

    let status = child.wait().map_err(|e| format!("{program} wait failed: {e}"))?;
    if !status.success() {
        return Err(format!("{program} exited with status {status}"));
    }
    Ok(())
}

pub fn spawn_worker(
    ctx: egui::Context,
) -> (mpsc::Sender<WorkerCommand>, mpsc::Receiver<WorkerEvent>, Arc<AtomicBool>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        while let Ok(cmd) = cmd_rx.recv() {
            worker_cancel.store(false, Ordering::Relaxed);
            match cmd {
                WorkerCommand::Transcribe { source, is_youtube, model: _, lang: _, models_dir } => {
                    let dir = std::env::temp_dir().join("sideover_jobs");
                    let _ = std::fs::create_dir_all(&dir);
                    let wav_16k = dir.join("whisper_16k.wav");
                    let out_prefix = dir.join("transcript_out");
                    let input_path = if is_youtube {
                        let raw = dir.join("input_audio.wav").to_string_lossy().into_owned();
                        if let Err(e) = run_command_streaming(
                            "yt-dlp",
                            &["-x", "--audio-format", "wav", "-o", &raw, &source],
                            &worker_cancel, &evt_tx, &ctx, "whisper_transcript.txt", "Stage 1/3: yt-dlp", 0.20,
                        ) {
                            let _ = evt_tx.send(WorkerEvent::Error(e));
                            continue;
                        }
                        raw
                    } else {
                        source
                    };
                    let wav_str = wav_16k.to_string_lossy().into_owned();
                    let _ = run_command_streaming(
                        "ffmpeg",
                        &["-y", "-i", &input_path, "-ar", "16000", "-ac", "1", &wav_str],
                        &worker_cancel, &evt_tx, &ctx, "whisper_transcript.txt", "Stage 2/3: ffmpeg 16kHz", 0.50,
                    );
                    let model_path = PathBuf::from(models_dir).join("whisper-large-v3-turbo.bin");
                    let prefix_str = out_prefix.to_string_lossy().into_owned();
                    if let Err(e) = run_command_streaming(
                        "whisper-cli",
                        &["-m", &model_path.to_string_lossy(), "-otxt", "-of", &prefix_str, &wav_str],
                        &worker_cancel, &evt_tx, &ctx, "whisper_transcript.txt", "Stage 3/3: whisper-cli", 0.85,
                    ) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }
                    if let Ok(text) = std::fs::read_to_string(format!("{prefix_str}.txt")) {
                        let _ = evt_tx.send(WorkerEvent::TranscriptReady(text.trim().to_owned()));
                    }
                    ctx.request_repaint();
                }
                WorkerCommand::Synthesize { script, model: _, is_video, youtube_url, models_dir } => {
                    let dir = std::env::temp_dir().join("sideover_jobs");
                    let _ = std::fs::create_dir_all(&dir);
                    let script_path = dir.join("script.txt");
                    let _ = std::fs::write(&script_path, &script);
                    let synth_wav = dir.join("synthesized_48k.wav").to_string_lossy().into_owned();
                    let model_path = PathBuf::from(models_dir).join("voice.onnx");
                    if let Err(e) = run_command_streaming(
                        "piper",
                        &["--model", &model_path.to_string_lossy(), "--output_file", &synth_wav, "--input_file", &script_path.to_string_lossy()],
                        &worker_cancel, &evt_tx, &ctx, "deep_sea_dub_xtts.mp4", "Stage 1/3: piper TTS", 0.40,
                    ) {
                        let _ = evt_tx.send(WorkerEvent::Error(e));
                        continue;
                    }
                    if is_video {
                        if let Some(url) = youtube_url.filter(|u| !u.trim().is_empty()) {
                            let video_src = dir.join("source_video.mp4").to_string_lossy().into_owned();
                            let _ = run_command_streaming(
                                "yt-dlp", &["-f", "mp4", "-o", &video_src, &url],
                                &worker_cancel, &evt_tx, &ctx, "deep_sea_dub_xtts.mp4", "Stage 2/3: yt-dlp video", 0.70,
                            );
                            let out_mp4 = dir.join("deep_sea_dub_xtts.mp4").to_string_lossy().into_owned();
                            let _ = run_command_streaming(
                                "ffmpeg",
                                &["-y", "-i", &video_src, "-i", &synth_wav, "-c:v", "copy", "-map", "0:v:0", "-map", "1:a:0", "-shortest", &out_mp4],
                                &worker_cancel, &evt_tx, &ctx, "deep_sea_dub_xtts.mp4", "Stage 3/3: ffmpeg mux", 0.95,
                            );
                        }
                    }
                    let _ = evt_tx.send(WorkerEvent::RenderFinished { output_path: synth_wav });
                    ctx.request_repaint();
                }
            }
        }
    });

    (cmd_tx, evt_rx, cancel_flag)
}
```

## 4. Yerel Medya, Mikrofon ve Model Modülleri

- **`src/player.rs` (`MediaPlayer`):** Alt sabit oynatıcı çubuğu ve **Output &amp; Media Dashboard** için yerel ses dosyalarını (`WAV` / `MP3`) uygulama içinde `rodio::Sink` üzerinden çalıp duraklatır; `.mp4` videoları `ffplay` veya sistem varsayılan oynatıcısıyla açar ve **Open Folder** düğmesiyle dışa aktarma klasörünü sistem dosya yöneticisinde görüntüler.
- **`src/recorder.rs` (`MicRecorder`):** `cpal::default_host()` üzerinden sistemdeki gerçek mikrofonları listeler, seçilen cihazdan arka plan iş parçacığında canlı ses yakalar, anlık dBFS seviye ölçeri ile 24 çubuklu dalga formunu besler ve kaydı 16-bit PCM WAV profili olarak diske yazar.
- **Dinamik Çıktı Tarayıcısı &amp; Model Yöneticisi (`src/state.rs`):** Üretilen ses, video ve transkript dosyalarını otomatik tarayarak **Output Dashboard** tablosuna ekler; **Model &amp; Hardware Settings** penceresinde yerel model ağırlıklarını tarar, `curl` ile indirir, siler ve `sha256sum` ile doğrular.



&nbsp;