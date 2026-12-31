# SRT ceviri betigi: kaynak dil SRT -> hedef dil SRT (zaman kodlari korunur).
# Worker tarafindan dublaj akisinda kullanilir. Yerel MarianMT modelleri
# (Helsinki-NLP/opus-mt-*); GPU yetmezse (OOM) otomatik CPU'ya duser.
#
# Kullanim:
#   .venv\Scripts\python.exe scripts\translate_srt.py \
#       --srt-file kaynak_tr.srt --out cikti_en.srt --src tr --tgt en

import argparse
import gc
import os
import sys
from pathlib import Path

try:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
except Exception:
    pass

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))

# Model onbellegi proje icinde kalsin (kullanicinin ev klasorune yazma).
os.environ.setdefault("HF_HOME", str(ROOT / ".cache" / "huggingface"))

import torch  # noqa: E402
from transformers import MarianMTModel, MarianTokenizer  # noqa: E402

UI_LANG = "tr"


def m(tr: str, en: str) -> str:
    return en if UI_LANG == "en" else tr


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


def fmt_timecode(total_seconds: float) -> str:
    total_ms = int(round(total_seconds * 1000))
    h, rem = divmod(total_ms, 3600000)
    m, rem = divmod(rem, 60000)
    s, ms = divmod(rem, 1000)
    return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"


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
        cues.append((parse_timecode(start_raw), parse_timecode(end_raw), cue_text))
    return cues


def code_map(code: str) -> str:
    return {"zh-cn": "zh"}.get(code, code)


class Translator:
    def __init__(self, device_pref: str):
        # Once GPU dene; OOM/hata olursa CPU'ya dus (self.device degisir).
        self.device = (
            "cuda"
            if device_pref != "cpu" and torch.cuda.is_available()
            else "cpu"
        )
        print(f"{m('ceviri cihazi', 'translation device')}: {self.device}", flush=True)

    def _free_gpu(self):
        try:
            torch.cuda.empty_cache()
        except Exception:
            pass
        gc.collect()

    def _run_on(self, model_id: str, texts, device: str):
        print(f"{m('model yukleniyor', 'loading model')}: {model_id} ({device})", flush=True)
        tok = MarianTokenizer.from_pretrained(model_id)
        model = MarianMTModel.from_pretrained(model_id).to(device)
        model.eval()
        try:
            out = []
            batch = 8 if device == "cuda" else 32
            for i in range(0, len(texts), batch):
                chunk = texts[i : i + batch]
                enc = tok(
                    chunk,
                    return_tensors="pt",
                    padding=True,
                    truncation=True,
                    max_length=512,
                ).to(device)
                with torch.no_grad():
                    gen = model.generate(**enc, max_length=512, num_beams=1)
                out.extend(tok.batch_decode(gen, skip_special_tokens=True))
            return out
        finally:
            del model
            if device == "cuda":
                self._free_gpu()

    def _run_model(self, model_id: str, texts):
        # 1) Secili cihaz (genelde CUDA)
        try:
            out = self._run_on(model_id, texts, self.device)
            if len(out) == len(texts):
                return out
            print(
                f"{m('uyari', 'warning')}: {model_id} uzunluk uyusmazligi "
                f"{len(out)} != {len(texts)}",
                flush=True,
            )
        except Exception as exc:
            print(
                f"{m('uyari', 'warning')}: {model_id} ({self.device}) basarisiz: {exc}",
                flush=True,
            )
            self._free_gpu()
        # 2) CPU yedegi (GPU OOM / bellek yetmezligi)
        if self.device != "cpu":
            print(f"{m('CPU yedegi', 'CPU fallback')}: {model_id}", flush=True)
            self.device = "cpu"
            try:
                out = self._run_on(model_id, texts, "cpu")
                if len(out) == len(texts):
                    return out
            except Exception as exc:
                print(
                    f"{m('uyari', 'warning')}: {model_id} CPU basarisiz: {exc}",
                    flush=True,
                )
        return None

    def translate(self, texts, src: str, tgt: str):
        s, t = code_map(src), code_map(tgt)
        if not texts:
            return []
        direct = f"Helsinki-NLP/opus-mt-{s}-{t}"
        result = self._run_model(direct, texts)
        if result is not None:
            return result
        # 2) Ingilizce uzerinden pivot
        if s != "en" and t != "en":
            m1 = f"Helsinki-NLP/opus-mt-{s}-en"
            m2 = f"Helsinki-NLP/opus-mt-en-{t}"
            print(f"{m('pivot ceviri', 'pivot translation')}: {m1} -> {m2}", flush=True)
            mid = self._run_model(m1, texts)
            if mid is None:
                raise RuntimeError(f"{m('Ceviri modeli basarisiz', 'Translation model failed')}: {m1}")
            result = self._run_model(m2, mid)
            if result is None:
                raise RuntimeError(f"{m('Ceviri modeli basarisiz', 'Translation model failed')}: {m2}")
            return result
        raise RuntimeError(f"{m('Ceviri modeli bulunamadi', 'Translation model not found')}: {s}->{t}")


def align_to_cues(cues, positions, translated):
    """Ceviriyi cue'lara geri yerlestir; sayi tutmazsa orijinali koru."""
    out_texts = [cue_text for _, _, cue_text in cues]
    if len(translated) != len(positions):
        print(
            f"{m('uyari', 'warning')}: {len(translated)} {m('ceviri', 'translations')} "
            f"vs {len(positions)} {m('kaynak cue', 'source cues')}; "
            f"{m('orijinal metin korunuyor', 'keeping original text')}",
            flush=True,
        )
        return out_texts
    for pos, new_text in zip(positions, translated):
        cleaned = (new_text or "").strip()
        if cleaned:
            out_texts[pos] = cleaned
    return out_texts


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--srt-file", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--src", required=True)
    parser.add_argument("--tgt", required=True)
    parser.add_argument("--device", default="auto", choices=["auto", "cuda", "cpu"])
    parser.add_argument("--ui-lang", default="tr", choices=["tr", "en"])
    args = parser.parse_args()
    global UI_LANG
    UI_LANG = args.ui_lang

    text = Path(args.srt_file).read_text(encoding="utf-8-sig")
    cues = parse_srt(text)
    if not cues:
        print(m("hata: SRT icinde cue bulunamadi", "error: no cues found in SRT"), file=sys.stderr)
        return 2
    print(f"SRT: {len(cues)} {m('cue okundu', 'cues read')} ({args.src} -> {args.tgt})", flush=True)

    if args.src == args.tgt:
        Path(args.out).write_text(text, encoding="utf-8")
        print(f"{m('ayni dil, kopyalandi', 'same language, copied')}: {args.out}", flush=True)
        return 0

    # Etiket cue'lari ([BLANK_AUDIO] vb.) cevrimez, aynen koru.
    translatable = []
    positions = []
    for idx, (_, _, cue_text) in enumerate(cues):
        stripped = cue_text.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            continue
        positions.append(idx)
        translatable.append(cue_text)

    translator = Translator(args.device)
    try:
        translated = translator.translate(translatable, args.src, args.tgt)
    except Exception as exc:
        # Toplam basarisizlikta orijinal (cevrilmemis) metni yazma: worker
        # hata kodunu gorup isi durdurmali, yanlis dilde dublaj uretilmemeli.
        print(
            f"{m('hata', 'error')}: {m('ceviri tamamen basarisiz', 'translation completely failed')}: {exc}",
            file=sys.stderr,
            flush=True,
        )
        return 3

    out_texts = align_to_cues(cues, positions, translated)
    blocks = []
    for i, ((start, end, _), cue_text) in enumerate(zip(cues, out_texts), start=1):
        blocks.append(f"{i}\n{fmt_timecode(start)} --> {fmt_timecode(end)}\n{cue_text}")
    Path(args.out).write_text("\n\n".join(blocks) + "\n", encoding="utf-8")
    print(f"{m('ceviri tamam', 'translation done')}: {args.out} ({len(cues)} cue)", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
