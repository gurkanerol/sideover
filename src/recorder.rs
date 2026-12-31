//! `cpal` mikrofon kaydı: cihaz listeleme, canlı dBFS seviyesi, PCM16 WAV yazma.
//!
//! Kayıt ayrı bir iş parçacığında akar; örnekler bellek üzerinde biriktirilir,
//! durdurulunca isteğe bağlı DSP zinciri (DC-engelleyici high-pass +
//! DeepFilterNet3 gürültü bastırma + tepe normalize) uygulanıp 16-bit PCM
//! WAV olarak diske yazılır. DeepFilterNet, `.venv` içindeki Python ile
//! `scripts/deepfilter_denoise.py` üzerinden alt süreç olarak çalışır;
//! hata olursa kayıt orijinal sesle yazılır ve uyarı `RecordResult.warning`
//! ile bildirilir.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample, StreamConfig};

pub struct RecordResult {
    pub path: PathBuf,
    pub peak: f32,
    pub seconds: f32,
    pub error: Option<String>,
    pub warning: Option<String>,
}

pub struct MicRecorder {
    stop_flag: Arc<AtomicBool>,
    peak_bits: Arc<AtomicU32>,
    finished: Arc<Mutex<Option<RecordResult>>>,
    handle: Option<thread::JoinHandle<()>>,
    pub started: Instant,
}

impl MicRecorder {
    /// Kaydı başlatır. Cihaz bulunamazsa sistem varsayılanına düşer.
    /// Gerçek cihaz/izin hataları iş parçacığından `RecordResult.error` ile gelir.
    pub fn start(
        device_name: Option<&str>,
        out_path: PathBuf,
        highpass: bool,
        normalize: bool,
        deepfilter: bool,
    ) -> Result<Self, String> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let peak_bits = Arc::new(AtomicU32::new(0));
        let finished = Arc::new(Mutex::new(None));
        let buffer = Arc::new(Mutex::new(Vec::<f32>::new()));

        let thread_device = device_name.map(str::to_owned);
        let thread_out = out_path.clone();
        let thread_stop = Arc::clone(&stop_flag);
        let thread_peak = Arc::clone(&peak_bits);
        let thread_finished = Arc::clone(&finished);
        let handle = thread::spawn(move || {
            let result = run_recording(
                thread_device,
                &thread_out,
                buffer,
                &thread_peak,
                &thread_stop,
                highpass,
                normalize,
                deepfilter,
            );
            let record = match result {
                Ok(r) => r,
                Err(e) => RecordResult {
                    path: thread_out,
                    peak: 0.0,
                    seconds: 0.0,
                    error: Some(e),
                    warning: None,
                },
            };
            if let Ok(mut slot) = thread_finished.lock() {
                *slot = Some(record);
            }
        });

        Ok(Self {
            stop_flag,
            peak_bits,
            finished,
            handle: Some(handle),
            started: Instant::now(),
        })
    }

    /// Son blok tepe seviyesini (0.0–1.0) döndürür ve ölçeri sıfırlar.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.peak_bits.swap(0, Ordering::SeqCst)).clamp(0.0, 1.0)
    }

    pub fn request_stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }

    pub fn stop_requested(&self) -> bool {
        self.stop_flag.load(Ordering::Relaxed)
    }

    /// Kayıt iş parçacığı bittiyse sonucu alır (ve WAV yazımının bitmesini bekler).
    pub fn poll_finished(&mut self) -> Option<RecordResult> {
        let result = {
            let mut slot = self.finished.lock().ok()?;
            slot.take()
        }?;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        Some(result)
    }
}

pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    match host.input_devices() {
        Ok(devices) => devices.filter_map(|d| d.name().ok()).collect(),
        Err(_) => Vec::new(),
    }
}

pub fn peak_to_dbfs(peak: f32) -> f32 {
    if peak <= 0.000_001 {
        -60.0
    } else {
        (20.0 * peak.log10()).max(-60.0)
    }
}

/// Tek kutuplu DC engelleyici (~80 Hz civarı high-pass benzeri).
pub fn apply_highpass(samples: &mut [f32]) {
    let coeff = 0.995_f32;
    let mut prev_in = 0.0_f32;
    let mut prev_out = 0.0_f32;
    for sample in samples.iter_mut() {
        let input = *sample;
        let output = coeff * (prev_out + input - prev_in);
        prev_in = input;
        prev_out = output;
        *sample = output;
    }
}

pub fn normalize_peak(samples: &mut [f32], target: f32) {
    let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    if peak > f32::EPSILON {
        let gain = target / peak;
        for sample in samples.iter_mut() {
            *sample = (*sample * gain).clamp(-1.0, 1.0);
        }
    }
}

fn run_recording(
    device_name: Option<String>,
    out_path: &Path,
    buffer: Arc<Mutex<Vec<f32>>>,
    peak: &Arc<AtomicU32>,
    stop: &Arc<AtomicBool>,
    highpass: bool,
    normalize: bool,
    deepfilter: bool,
) -> Result<RecordResult, String> {
    let host = cpal::default_host();
    let device = match device_name.as_deref() {
        Some(name) => host
            .input_devices()
            .ok()
            .and_then(|mut devices| devices.find(|d| d.name().map(|n| n == name).unwrap_or(false)))
            .or_else(|| host.default_input_device())
            .ok_or_else(|| "Mikrofon bulunamadı".to_owned())?,
        None => host
            .default_input_device()
            .ok_or_else(|| "Varsayılan mikrofon bulunamadı".to_owned())?,
    };

    let input_config = device
        .default_input_config()
        .map_err(|e| format!("Mikrofon yapılandırması okunamadı: {e}"))?;
    let sample_rate = input_config.sample_rate().0;
    let channels = input_config.channels() as usize;
    let format = input_config.sample_format();
    let config: StreamConfig = input_config.into();
    let started = Instant::now();

    let stream = match format {
        SampleFormat::F32 => build_stream::<f32>(
            &device,
            &config,
            channels,
            &buffer,
            peak,
            |s| s,
        )?,
        SampleFormat::I16 => build_stream::<i16>(
            &device,
            &config,
            channels,
            &buffer,
            peak,
            |s| s as f32 / 32768.0,
        )?,
        SampleFormat::U16 => build_stream::<u16>(
            &device,
            &config,
            channels,
            &buffer,
            peak,
            |s| (s as f32 - 32768.0) / 32768.0,
        )?,
        other => return Err(format!("Desteklenmeyen örnek formatı: {other}")),
    };
    stream
        .play()
        .map_err(|e| format!("Mikrofon akışı başlatılamadı: {e}"))?;

    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(20));
    }
    drop(stream);
    let seconds = started.elapsed().as_secs_f32();

    let mut samples = {
        let mut guard = buffer
            .lock()
            .map_err(|_| "Kayıt arabelleği kilitlenemedi".to_owned())?;
        std::mem::take(&mut *guard)
    };
    if samples.is_empty() {
        return Err("Kayıt boş: mikrofondan ses gelmedi (cihaz/izin kontrol edin)".to_owned());
    }
    let peak_value = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    if highpass {
        apply_highpass(&mut samples);
    }
    let mut warning: Option<String> = None;
    if deepfilter {
        match deepfilter_enhance(&samples, sample_rate) {
            Ok(enhanced) => {
                if !enhanced.is_empty() {
                    samples = enhanced;
                }
            }
            Err(e) => {
                warning = Some(format!("DeepFilterNet atlandı: {e}"));
            }
        }
    }
    if normalize {
        normalize_peak(&mut samples, 0.89);
    }
    write_wav(out_path, &samples, sample_rate)?;
    Ok(RecordResult {
        path: out_path.to_path_buf(),
        peak: peak_value,
        seconds,
        error: None,
        warning,
    })
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: usize,
    buffer: &Arc<Mutex<Vec<f32>>>,
    peak: &Arc<AtomicU32>,
    convert: fn(T) -> f32,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + Send + 'static,
{
    let buffer = Arc::clone(buffer);
    let peak = Arc::clone(peak);
    device
        .build_input_stream(
            config,
            move |data: &[T], _info: &cpal::InputCallbackInfo| {
                if channels == 0 {
                    return;
                }
                let mut mono = Vec::with_capacity(data.len() / channels);
                let mut block_peak = 0.0_f32;
                for frame in data.chunks_exact(channels) {
                    let sum: f32 = frame.iter().map(|s| convert(*s)).sum();
                    let value = sum / channels as f32;
                    block_peak = block_peak.max(value.abs());
                    mono.push(value);
                }
                if let Ok(mut guard) = buffer.lock() {
                    guard.extend(mono);
                }
                peak.fetch_max(block_peak.to_bits(), Ordering::SeqCst);
            },
            move |_err| {},
            None,
        )
        .map_err(|e| format!("Mikrofon akışı açılamadı: {e}"))
}

/// DeepFilterNet3 ile gürültü bastırma: geçici WAV yaz, steril `.venv`
/// Python'uyla `scripts/deepfilter_denoise.py` çalıştır, çıktıyı geri oku.
fn deepfilter_enhance(samples: &[f32], sample_rate: u32) -> Result<Vec<f32>, String> {
    let cwd = crate::worker::app_root();
    let venv_python = cwd
        .join(".venv")
        .join("Scripts")
        .join(if cfg!(windows) { "python.exe" } else { "python" });
    let python = if venv_python.exists() {
        venv_python
    } else {
        PathBuf::from("python")
    };
    let script = cwd.join("scripts").join("deepfilter_denoise.py");
    if !script.exists() {
        return Err("scripts/deepfilter_denoise.py bulunamadı".to_owned());
    }
    let dir = std::env::temp_dir().join("sideover_jobs");
    std::fs::create_dir_all(&dir).map_err(|e| format!("geçici klasör oluşturulamadı: {e}"))?;
    let in_wav = dir.join("df_in.wav");
    let out_wav = dir.join("df_out.wav");
    write_wav(&in_wav, samples, sample_rate)?;

    let cache_dir = cwd.join(".cache");
    let _ = std::fs::create_dir_all(&cache_dir);
    let mut deep_cmd = std::process::Command::new(&python);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        deep_cmd.creation_flags(0x0800_0000);
    }
    let status = deep_cmd
        .arg(&script)
        .arg(&in_wav)
        .arg(&out_wav)
        .arg(sample_rate.to_string())
        .env("LOCALAPPDATA", &cache_dir)
        .env("PYTHONIOENCODING", "utf-8")
        .status()
        .map_err(|e| format!("python başlatılamadı ({}): {e}", python.display()))?;
    if !status.success() {
        return Err(format!("deepfilter_denoise.py çıkış kodu {status}"));
    }
    let mut reader =
        hound::WavReader::open(&out_wav).map_err(|e| format!("df çıktısı okunamadı: {e}"))?;
    let mut out = Vec::new();
    for sample in reader.samples::<i16>() {
        out.push(sample.map_err(|e| format!("df çıktısı çözümlenemedi: {e}"))? as f32 / 32768.0);
    }
    if out.is_empty() {
        return Err("df çıktısı boş".to_owned());
    }
    Ok(out)
}

fn write_wav(path: &Path, samples: &[f32], sample_rate: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Kayıt klasörü oluşturulamadı: {e}"))?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|e| format!("WAV dosyası oluşturulamadı ({}): {e}", path.display()))?;
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        writer
            .write_sample(value)
            .map_err(|e| format!("WAV yazılamadı: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("WAV kapatılamadı: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highpass_removes_dc() {
        let mut samples = vec![0.5_f32; 2000];
        apply_highpass(&mut samples);
        assert!(samples[samples.len() - 1].abs() < 0.01);
    }

    #[test]
    fn normalize_scales_peak() {
        let mut samples = vec![0.1_f32, -0.25, 0.05];
        normalize_peak(&mut samples, 0.89);
        let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!((peak - 0.89).abs() < 0.001);
    }

    #[test]
    fn dbfs_conversion() {
        assert!((peak_to_dbfs(1.0) - 0.0).abs() < 0.01);
        assert!((peak_to_dbfs(0.5) + 6.02).abs() < 0.1);
        assert_eq!(peak_to_dbfs(0.0), -60.0);
    }
}
