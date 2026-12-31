"""DeepFilterNet3 ile gurultu bastirma.

Kullanim: python deepfilter_denoise.py <girdi.wav> <cikti.wav> [hedef_sr]
Model cache'i proje icindeki .cache altina alinir (steril ortam).
"""

import os
import sys
from pathlib import Path

os.environ.setdefault("LOCALAPPDATA", str(Path.cwd() / ".cache"))

from df.enhance import enhance, init_df
from df.io import load_audio, resample, save_audio


def main() -> int:
    if len(sys.argv) < 3:
        print("kullanim: deepfilter_denoise.py <girdi.wav> <cikti.wav> [hedef_sr]", file=sys.stderr)
        return 2
    inp, outp = sys.argv[1], sys.argv[2]
    target_sr = int(sys.argv[3]) if len(sys.argv) > 3 else 48000

    model, df_state, _suffix = init_df(log_level="ERROR", log_file=None)
    audio, _info = load_audio(inp, sr=df_state.sr())
    if audio.shape[0] > 1:
        audio = audio.mean(dim=0, keepdim=True)
    enhanced = enhance(model, df_state, audio)
    if df_state.sr() != target_sr:
        enhanced = resample(enhanced, df_state.sr(), target_sr)
    save_audio(outp, enhanced, sr=target_sr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
