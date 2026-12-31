# XTTS-v2 ile zaman koduna senkron dublaj (worker tarafindan kullanilir).
#
# SRT cue'lari tek tek sentezlenir; her cue, kaynaktaki baslangic
# zamanina yerlestirilir (aradaki bosluk sessizlik ile doldurulur).
# Cue suresinden uzun uretilen ses, kelimeler kesilmeden zaman-genisletme
# (ffmpeg atempo) ile tam cue suresine sigdirilir; kisa uretilen ses
# oldugu gibi birakilir ve arkasindan sessizlik gelir. Boylece her cue
# kendi zaman kodunda kalir ve sonrakiler kaymaz (drift ~ 0).
#
# Kullanim:
#   .venv\Scripts\python.exe scripts\xtts_dub.py \
#       --ref recordings/gurkanerol.wav --srt-file script.srt \
#       --out cikti.wav --lang tr

import argparse
import math
import re
import subprocess
import sys

# Konsol kodlaması (cp1252) ♪ gibi karakterlerde çöküyor; çıktıyı UTF-8'e zorla.
try:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
except Exception:
    pass
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))

import numpy as np  # noqa: E402
import soundfile as sf  # noqa: E402
import torch  # noqa: E402

from TTS.tts.configs.xtts_config import XttsConfig  # noqa: E402
from TTS.tts.models.xtts import Xtts  # noqa: E402

SAMPLE_RATE = 24000

UI_LANG = "tr"


def m(tr: str, en: str) -> str:
    return en if UI_LANG == "en" else tr


def trim_silence(wav: np.ndarray, keep_ms: int = 50) -> np.ndarray:
    """Segmentin baş/sonundaki sessizliği kırpar (30ms pay bırakır)."""
    if len(wav) == 0:
        return wav
    peak = float(np.abs(wav).max())
    if peak <= 0:
        return wav
    thr = max(0.008, peak * 0.02)
    idx = np.flatnonzero(np.abs(wav) > thr)
    if len(idx) == 0:
        return wav
    keep = int(keep_ms * SAMPLE_RATE / 1000)
    start = max(0, int(idx[0]) - keep)
    end = min(len(wav), int(idx[-1]) + keep + 1)
    return wav[start:end]


def _find_gaps(
    wav: np.ndarray, strong: bool = False
) -> list[tuple[int, int]]:
    """İç (baş/son olmayan) sessiz aralıkları bulur (çerçeve RMS tabanlı).

    strong=True: yalnızca gerçekten sessiz ve uzun (>=120ms) aralıklar —
    genişletme için güvenli olanlar. strong=False: sıkıştırma için daha
    gevşek eşik (>=40ms).
    """
    hop = 240  # 10ms @24kHz
    n = len(wav)
    if n < hop * 4:
        return []
    nframes = n // hop
    rms = np.array(
        [
            float(np.sqrt(np.mean(wav[i * hop : (i + 1) * hop] ** 2)))
            for i in range(nframes)
        ]
    )
    if len(rms) == 0:
        return []
    top = float(np.percentile(rms, 75))
    if strong:
        thr = max(0.008, top * 0.10)
        min_frames = 12  # >=120ms
    else:
        thr = max(0.012, top * 0.22)
        min_frames = 4  # >=40ms
    silent = rms <= thr
    gaps = []
    i = 0
    while i < nframes:
        if silent[i]:
            j = i
            while j < nframes and silent[j]:
                j += 1
            if j - i >= min_frames and i > 0 and j < nframes:
                gaps.append((i * hop, min(j * hop, n)))
            i = j
        else:
            i += 1
    return gaps


def expand_internal_gaps(
    wav: np.ndarray,
    target_len: int,
    cap_ratio: float | None = None,
    strong: bool = False,
) -> np.ndarray:
    """Eksik süreyi kelime aralarındaki duraklamaları genişleterek doldurur.

    cap_ratio verilirse her duraklama en fazla kendi boyunun o katı kadar
    uzatılır (ince ayar ilk aşaması). Kalan eksik sonuna sessizlik olarak
    eklenir; toplam süre hedefe tam eşitlenir.
    """
    if len(wav) >= target_len:
        return wav[:target_len]
    if len(wav) == 0:
        return np.zeros(target_len, dtype=np.float32)
    gaps = _find_gaps(wav, strong=strong)
    needed = target_len - len(wav)
    if not gaps:
        return np.concatenate([wav, np.zeros(needed, dtype=np.float32)])
    total_gap = sum(e - s for s, e in gaps)
    pieces = []
    last = 0
    for s, e in gaps:
        pieces.append(wav[last:s])
        share = int(round(needed * (e - s) / total_gap)) if total_gap else 0
        if cap_ratio is not None:
            share = min(share, int((e - s) * cap_ratio))
        pieces.append(wav[s:e])
        if share > 0:
            pieces.append(np.zeros(share, dtype=np.float32))
        last = e
    pieces.append(wav[last:])
    out = np.concatenate(pieces)
    if len(out) > target_len:
        out = out[:target_len]
    elif len(out) < target_len and cap_ratio is None:
        # Sinirli genisletmede hedefe tamamlaMA: kalan once tempoyla kapanir.
        out = np.concatenate(
            [out, np.zeros(target_len - len(out), dtype=np.float32)]
        )
    return out


def compress_internal_gaps(
    wav: np.ndarray, target_len: int, min_gap_ms: int = 90
) -> np.ndarray:
    """Fazla süreyi duraklamaları kısaltarak atar (en az 90ms bırakır).

    Konuşma temposuna dokunmaz; sadece kelime aralarındaki boşluklar daralır.
    """
    if len(wav) <= target_len:
        return wav
    gaps = _find_gaps(wav)
    if not gaps:
        return wav
    min_gap = int(min_gap_ms * SAMPLE_RATE / 1000)
    excess = len(wav) - target_len
    shrinkable = sum(max(0, (e - s) - min_gap) for s, e in gaps)
    if shrinkable <= 0:
        return wav
    shrink = min(excess, shrinkable)
    pieces = []
    last = 0
    for s, e in gaps:
        pieces.append(wav[last:s])
        spare = max(0, (e - s) - min_gap)
        cut = int(round(shrink * spare / shrinkable)) if shrinkable else 0
        new_len = max(min_gap, (e - s) - cut)
        pieces.append(np.zeros(new_len, dtype=np.float32))
        last = e
    pieces.append(wav[last:])
    return np.concatenate(pieces)


def _atempo(wav: np.ndarray, factor: float) -> np.ndarray:
    """ffmpeg atempo ile tempo değişimi (pitch korunur). Hata fırlatır."""
    # PATH'te ffmpeg olmayabilir; proje ici tools/ffmpeg.exe varsa onu kullan.
    ffmpeg_bin = str(ROOT / "tools" / "ffmpeg.exe")
    if not Path(ffmpeg_bin).exists():
        ffmpeg_bin = "ffmpeg"
    chain: list[float] = []
    remaining = factor
    while remaining > 2.0:
        chain.append(2.0)
        remaining /= 2.0
    while remaining < 0.5:
        chain.append(0.5)
        remaining /= 0.5
    chain.append(remaining)
    tmp_in = tempfile.NamedTemporaryFile(suffix=".wav", delete=False)
    tmp_out = tempfile.NamedTemporaryFile(suffix=".wav", delete=False)
    tmp_in.close()
    tmp_out.close()
    try:
        sf.write(tmp_in.name, wav, SAMPLE_RATE)
        af = ",".join(f"atempo={c:.4f}" for c in chain)
        subprocess.run(
            [
                ffmpeg_bin, "-y", "-hide_banner", "-loglevel", "error",
                "-i", tmp_in.name, "-af", af, "-ar", str(SAMPLE_RATE),
                "-ac", "1", tmp_out.name,
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        fitted, _ = sf.read(tmp_out.name)
        return np.asarray(fitted, dtype=np.float32).reshape(-1)
    finally:
        for p in (tmp_in.name, tmp_out.name):
            try:
                Path(p).unlink(missing_ok=True)
            except OSError:
                pass


def fit_to_duration(wav: np.ndarray, target_len: int) -> np.ndarray:
    """Segmenti kendi süresine ince ayarla oturtur.

    Sıra: (1) duraklamaları daralt/genişlet (tempo korunur),
    (2) gerekirse hafif tempo değişimi (0.80x-2.0x; altı yok, kalan
    sessizlik olur), (3) kırp/doldur.
    Böylece konuşma hızı olabildiğince doğal kalır, süre tam slotu doldurur.
    """
    if target_len <= 0 or len(wav) == 0:
        return np.zeros(0, dtype=np.float32)
    ratio = len(wav) / target_len
    if abs(ratio - 1.0) < 0.02:
        if len(wav) >= target_len:
            return wav[:target_len]
        return np.concatenate(
            [wav, np.zeros(target_len - len(wav), dtype=np.float32)]
        )
    if len(wav) > target_len:
        wav = compress_internal_gaps(wav, target_len)
        if len(wav) > target_len:
            try:
                wav = _atempo(wav, min(len(wav) / target_len, 2.0))
            except Exception as exc:
                print(f"{m('uyari', 'warning')}: atempo {m('basarisiz', 'failed')} ({exc})", flush=True)
        if len(wav) > target_len:
            # Son care: once kenar sessizliklerini at, yine uzunsa kirp.
            trimmed = trim_silence(wav)
            wav = trimmed[:target_len] if len(trimmed) > target_len else trimmed
            if len(wav) < target_len:
                wav = expand_internal_gaps(wav, target_len, strong=True)
        elif len(wav) < target_len:
            wav = expand_internal_gaps(wav, target_len, strong=True)
        return wav
    # Kısa segment: ses temposuna dokunma. Önce gerçek duraklamaları
    # sınırlı genişlet (her biri en fazla 2 katı), kalanı en fazla
    # 0.80x tempo ile kapat; gerisi sessizlik olur (yerleştirme mutlak
    # slot başında, senkron bozulmaz).
    wav = expand_internal_gaps(wav, target_len, cap_ratio=1.0, strong=True)
    if len(wav) < target_len:
        try:
            wav = _atempo(wav, max(len(wav) / target_len, 0.80))
        except Exception as exc:
            print(f"{m('uyari', 'warning')}: atempo {m('basarisiz', 'failed')} ({exc})", flush=True)
    if len(wav) < target_len:
        wav = np.concatenate([wav, np.zeros(target_len - len(wav), dtype=np.float32)])
    return wav[:target_len] if len(wav) > target_len else wav


def parse_timecode(value: str) -> float:
    value = value.strip().replace(".", ",")
    parts = value.split(":")
    if len(parts) != 3:
        return 0.0
    hours = int(parts[0])
    minutes = int(parts[1])
    sec_parts = parts[2].split(",")
    seconds = int(sec_parts[0])
    millis = int(sec_parts[1]) if len(sec_parts) > 1 else 0
    return hours * 3600.0 + minutes * 60.0 + seconds + millis / 1000.0


def parse_srt(text: str):
    cues = []
    for block in text.replace("\r\n", "\n").split("\n\n"):
        lines = [ln.strip() for ln in block.split("\n") if ln.strip()]
        if not lines:
            continue
        timing_idx = None
        for idx, line in enumerate(lines):
            if "-->" in line:
                timing_idx = idx
                break
        if timing_idx is None:
            continue
        start_raw, _, end_raw = lines[timing_idx].partition("-->")
        cue_text = " ".join(lines[timing_idx + 1 :]).strip()
        if not cue_text:
            continue
        # Konuşma olmayan etiketler ([BLANK_AUDIO], [Music]...) seslendirilmez.
        if cue_text.startswith("[") and cue_text.endswith("]"):
            continue
        cues.append((parse_timecode(start_raw), parse_timecode(end_raw), cue_text))
    return cues


def clean_cue_text(text: str) -> str:
    """Ard arda tekrarlanan 2'li/3'lü kelime gruplarını tek seferlik yapar.

    Whisper'ın yabancı dile zorlandığında ürettiği tekrarlar
    (örn. 'a product, a product, a product') seslendirmede de yankılanır.
    """
    words = text.split()
    if len(words) < 4:
        return text
    def key(w: str) -> str:
        return w.strip(",.!?;:\"'").lower()

    changed = True
    while changed:
        changed = False
        for n in (3, 2):
            i = 0
            while i + 2 * n <= len(words):
                a = [key(w) for w in words[i : i + n]]
                b = [key(w) for w in words[i + n : i + 2 * n]]
                if a == b:
                    del words[i + n : i + 2 * n]
                    changed = True
                else:
                    i += 1
    return " ".join(words)


def _load_mono(path: str) -> np.ndarray:
    """Her türlü sesi 24kHz mono float diziye çözer.

    Önce soundfile dener (24kHz ise); olmazsa ffmpeg ile dönüştürür.
    """
    try:
        info = sf.info(path)
        if info.samplerate == SAMPLE_RATE:
            y, _sr = sf.read(path, dtype="float32")
            arr = np.asarray(y, dtype=np.float32)
            if arr.ndim > 1:
                arr = arr.mean(axis=1)
            return arr.reshape(-1)
    except Exception:
        pass
    tmp = tempfile.NamedTemporaryFile(suffix=".wav", delete=False)
    tmp.close()
    try:
        subprocess.run(
            [
                "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
                "-i", path, "-vn", "-ar", str(SAMPLE_RATE), "-ac", "1",
                tmp.name,
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        y, _sr = sf.read(tmp.name, dtype="float32")
        return np.asarray(y, dtype=np.float32).reshape(-1)
    finally:
        try:
            Path(tmp.name).unlink(missing_ok=True)
        except OSError:
            pass


def build_conditioning_audio(ref_path: str) -> tuple[str, bool]:
    """XTTS koşullaması için en temiz konuşma bölümlerinden ses hazırlar.

    XTTS yalnızca ilk 30 saniyeyi kullanır; uzun referanslarda bunun yerine
    en güçlü/temiz konuşma bölümleri seçilip 25 saniyeye kadar birleştirilir
    ve tepe seviyesi normalize edilir. Dönüş: (yol, geçici_dosya_mi).
    """
    try:
        y = _load_mono(ref_path)
    except Exception as exc:
        print(f"{m('uyari', 'warning')}: {m('referans okunamadi', 'could not load reference')} ({exc})", flush=True)
        return ref_path, False
    if len(y) == 0:
        return ref_path, False
    dur = len(y) / SAMPLE_RATE
    picked: list[tuple[int, int]] = []
    if dur <= 30.0:
        chosen = y
    else:
        block = SAMPLE_RATE
        nblocks = len(y) // block
        rms = np.array(
            [
                float(np.sqrt(np.mean(y[i * block : (i + 1) * block] ** 2)))
                for i in range(nblocks)
            ]
        )
        chosen = y[: 30 * SAMPLE_RATE]
        if len(rms) > 0:
            # En guclu 25 saniyelik pencereyi kayan pencere ile bul
            # (kirpma cezasi uygulanir).
            win = min(25, nblocks)
            clip = np.array(
                [
                    float(np.mean(np.abs(y[i * block : (i + 1) * block]) > 0.98))
                    for i in range(nblocks)
                ]
            )
            best_start = 0
            best_score = -1.0
            for s in range(0, nblocks - win + 1):
                score = float(np.mean(rms[s : s + win])) * (
                    1.0 - float(np.mean(clip[s : s + win])) * 4.0
                )
                if score > best_score:
                    best_score = score
                    best_start = s
            picked = [(best_start, best_start + win)]
            chosen = y[best_start * block : (best_start + win) * block]
    peak = float(np.abs(chosen).max()) if len(chosen) else 0.0
    if peak > 0:
        gain = min(max(0.85 / peak, 0.7), 2.0)
        chosen = chosen * gain
    tmp = tempfile.NamedTemporaryFile(suffix=".wav", delete=False)
    tmp.close()
    sf.write(tmp.name, chosen, SAMPLE_RATE)
    print(
        f"{m('referans kosullama', 'reference conditioning')}: "
        f"{len(picked) if dur > 30.0 else 1} {m('bolum', 'segment')}, "
        f"{len(chosen) / SAMPLE_RATE:.1f}s {m('temiz konusma', 'clean speech')}",
        flush=True,
    )
    return tmp.name, True


def merge_cues(cues, max_gap: float = 0.35, max_dur: float = 12.0, max_chars: int = 350):
    """Arası kısa (<0.35sn) ardışık cue'ları tek üretim biriminde birleştirir.

    Whisper sürekli konuşmayı kısa parçalara böler; parça parça üretimde
    İngilizce parçalar kısa kalıp slot sonunda boşluk bırakır. Cümle
    düzeyinde birleştirme bu boşlukları ortadan kaldırır.
    """
    merged: list[tuple[float, float, str]] = []
    for s, e, t in cues:
        if (
            merged
            and s - merged[-1][1] <= max_gap
            and (e - merged[-1][0]) <= max_dur
            and len(merged[-1][2]) + 1 + len(t) <= max_chars
        ):
            ps, _pe, pt = merged[-1]
            merged[-1] = (ps, e, (pt + " " + t).strip())
        else:
            merged.append((s, e, t))
    return merged


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--ref", required=True)
    parser.add_argument("--srt-file", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--lang", default="en")
    parser.add_argument("--script-file", default=None)
    parser.add_argument("--device", default="auto", choices=["auto", "cuda", "cpu"])
    parser.add_argument("--ui-lang", default="tr", choices=["tr", "en"])
    parser.add_argument("--source-audio", default=None)
    args = parser.parse_args()
    global UI_LANG
    UI_LANG = args.ui_lang

    srt_text = Path(args.srt_file).read_text(encoding="utf-8-sig")
    cues = parse_srt(srt_text)
    if not cues:
        print(m("hata: SRT icinde zaman kodlu metin bulunamadi", "error: no timecoded text found in SRT"), file=sys.stderr)
        return 2
    print(f"SRT: {len(cues)} {m('cue bulundu', 'cues found')}", flush=True)

    # Duzenlenmis script metni verildiyse ve cumle sayisi cue sayisiyla
    # tutuyorsa, cue metinleri scriptten alinir (zaman kodlari SRT'den).
    if args.script_file:
        script_text = Path(args.script_file).read_text(encoding="utf-8-sig")
        parts = [
            p.strip()
            for p in re.split(r"(?<=[.!?])\s+", script_text.strip())
            if p.strip()
        ]
        if len(parts) == len(cues):
            cues = [(s, e, t) for (s, e, _), t in zip(cues, parts)]
            print(m("script cumleleri SRT zaman kodlarina eslestirildi", "script sentences matched to SRT timecodes"), flush=True)
        else:
            print(
                f"{m('uyari', 'warning')}: {m('script cumle sayisi', 'script sentence count')} ({len(parts)}) "
                f"{m('cue sayisiyla', 'does not match cue count')} ({len(cues)}); "
                f"{m('SRT metni kullanilacak', 'using SRT text')}",
                flush=True,
            )

    merged_cues = merge_cues(cues)
    if len(merged_cues) != len(cues):
        print(
            f"{len(cues)} cue -> {len(merged_cues)} {m('cumle birimi', 'utterances')}",
            flush=True,
        )
    cues = merged_cues

    config = XttsConfig()
    config.load_json(str(ROOT / "models" / "xtts_config.json"))

    model = Xtts(config)
    model.load_checkpoint(
        config,
        checkpoint_path=str(ROOT / "models" / "xtts_model.pth"),
        vocab_path=str(ROOT / "models" / "xtts_vocab.json"),
        speaker_file_path=str(ROOT / "models" / "xtts_speakers.pth"),
    )
    print("XTTS model loaded", flush=True)
    if args.device != "cpu" and torch.cuda.is_available():
        model.cuda()
        print(f"{m('cihaz', 'device')}: {torch.cuda.get_device_name(0)}", flush=True)
    else:
        print(f"{m('cihaz', 'device')}: cpu", flush=True)

    cond_path, cond_temp = build_conditioning_audio(args.ref)
    try:
        gpt_cond_latent, speaker_embedding = model.get_conditioning_latents(
            audio_path=cond_path,
            gpt_cond_len=model.config.gpt_cond_len,
            max_ref_length=model.config.max_ref_len,
            sound_norm_refs=model.config.sound_norm_refs,
        )
    finally:
        if cond_temp:
            try:
                Path(cond_path).unlink(missing_ok=True)
            except OSError:
                pass
    print(m("conditioning latents hazir", "conditioning latents ready"), flush=True)

    # Kaynak performansinin ses yuksekligi konturu (varsa) cue bazinda eslenir.
    src_audio = None
    src_global = 0.0
    if args.source_audio:
        try:
            src_audio = _load_mono(args.source_audio)
            if len(src_audio):
                src_global = float(np.sqrt(np.mean(src_audio**2)))
        except Exception as exc:
            print(f"{m('uyari', 'warning')}: {m('kaynak ses okunamadi', 'could not load source audio')} ({exc})", flush=True)
            src_audio = None
            src_global = 0.0

    # 1. gecis: tum cue'lari uret (kazanc konturu icin genel seviye lazim).
    cue_wavs: list[np.ndarray] = []

    def infer_wav(cue_text: str, speed: float) -> np.ndarray:
        kwargs = {} if abs(speed - 1.0) < 1e-6 else {"speed": speed}
        out = model.inference(
            text=cue_text,
            language=args.lang,
            gpt_cond_latent=gpt_cond_latent,
            speaker_embedding=speaker_embedding,
            temperature=float(config.temperature),
            length_penalty=float(config.length_penalty),
            repetition_penalty=float(config.repetition_penalty),
            top_k=int(config.top_k),
            top_p=float(config.top_p),
            enable_text_splitting=False,
            **kwargs,
        )
        return trim_silence(np.asarray(out["wav"], dtype=np.float32).reshape(-1))

    for index, (start, end, cue_text) in enumerate(cues, start=1):
        cue_text = clean_cue_text(cue_text)
        print(
            f"cue {index}/{len(cues)} {m('isleniyor', 'processing')} [{start:.2f}-{end:.2f}s]: "
            f"{cue_text[:70]}",
            flush=True,
        )
        wav = infer_wav(cue_text, 1.0)
        # Agir tempo esnemesi (>=1.35x) yerine dogal hizla yeniden uret:
        # XTTS speed parametresi atempo'dan daha dogal kalir. YALNIZCA
        # uzun uretim hizlandirilir; kisa uretim ASLA yavaslatilmaz
        # (0.70x yeniden uretim + atempo sesi baygin/0.5x gibi yapiyordu).
        # Kisada eksik, fit bolumunde duraklama genisletme + sessizlikle kapanir.
        target_samples = max(int(round((end - start) * SAMPLE_RATE)), 1)
        ratio = (len(wav) / target_samples) if len(wav) else 0.0
        if ratio > 1.35:
            # Olculmus etki: sure ~= temposuz_sure * (1 - 0.87*(speed-1));
            # speed 2.0 uzerinde etki doyuyor. Kalan farki atempo kapatir.
            needed_mult = 1.0 / ratio
            speed = min(max(1.0 - (needed_mult - 1.0) / 0.87, 1.0), 2.0)
            if abs(speed - 1.0) > 0.05:
                try:
                    alt = infer_wav(cue_text, speed)
                except Exception as exc:
                    print(
                        f"{m('uyari', 'warning')}: speed {m('yeniden uretimi basarisiz', 'regeneration failed')} ({exc})",
                        flush=True,
                    )
                    alt = np.zeros(0, dtype=np.float32)
                if len(alt):
                    alt_ratio = len(alt) / target_samples
                    if abs(alt_ratio - 1.0) < abs(ratio - 1.0):
                        print(
                            f"cue {index}: {m('dogal hiz yeniden uretimi', 'natural-speed regeneration')} "
                            f"speed={speed:.2f} {m('oran', 'ratio')} {ratio:.2f}->{alt_ratio:.2f}",
                            flush=True,
                        )
                        wav = alt
        cue_wavs.append(wav)

    gen_global = 0.0
    if cue_wavs:
        joined = (
            np.concatenate(cue_wavs) if len(cue_wavs) > 1 else cue_wavs[0]
        )
        if len(joined):
            gen_global = float(np.sqrt(np.mean(joined**2)))

    # 2. gecis: kaynak konturuna gore kazanc + slot oturtma + yerlestirme.
    timeline = np.zeros(0, dtype=np.float32)
    for index, ((start, end, _), wav) in enumerate(zip(cues, cue_wavs), start=1):
        gain = 1.0
        if src_audio is not None and src_global > 0 and gen_global > 0 and len(wav):
            s0 = int(round(start * SAMPLE_RATE))
            s1 = int(round(end * SAMPLE_RATE))
            seg = src_audio[s0:s1]
            src_rms = float(np.sqrt(np.mean(seg**2))) if len(seg) else 0.0
            gen_rms = float(np.sqrt(np.mean(wav**2)))
            if src_rms > 0 and gen_rms > 0:
                gain = (src_rms / src_global) / (gen_rms / gen_global)
                gain = min(max(gain, 0.7), 1.45)
                wav = wav * gain
        start_sample = int(round(start * SAMPLE_RATE))
        if len(timeline) < start_sample:
            timeline = np.concatenate(
                [timeline, np.zeros(start_sample - len(timeline), dtype=np.float32)]
            )
        placed_at = len(timeline) / SAMPLE_RATE
        drift = placed_at - start
        print(
            f"cue {index}/{len(cues)} start={start:.2f}s end={end:.2f}s "
            f"{m('uretilen', 'generated')}={len(wav) / SAMPLE_RATE:.2f}s {m('yerlestirilen', 'placed')}={placed_at:.2f}s "
            f"{m('kayma', 'drift')}={drift:+.2f}s {m('kazanc', 'gain')}={gain:.2f}",
            flush=True,
        )
        # Cue suresine tam oturt: once duraklamalar, sonra hafif tempo.
        dur_samples = int(round((end - start) * SAMPLE_RATE))
        wav = fit_to_duration(wav, dur_samples)
        timeline = np.concatenate([timeline, wav])

    # Cikit, son cue'un end zamanina kadar olsun (sessizlikla doldurulur)
    total_end = max(end for _, end, _ in cues)
    total_samples = int(round(total_end * SAMPLE_RATE))
    if len(timeline) < total_samples:
        timeline = np.concatenate(
            [timeline, np.zeros(total_samples - len(timeline), dtype=np.float32)]
        )
    sf.write(args.out, timeline, SAMPLE_RATE)
    print(f"{m('XTTS dublaj tamam', 'XTTS dubbing done')}: {args.out} ({len(timeline) / SAMPLE_RATE:.2f}s)", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
