"""Converts Piper's WAV into the smoke test's spoken answer (scripts/fixtures/smoke-answer.f32): mono f32 little-endian
PCM at 16 kHz, what /api/answer takes. Made once with the voice test uses (piper/Dockerfile):

    pip install piper-tts numpy scipy
    python -m piper.download_voices --data-dir voices pl_PL-mc_speech-medium
    echo "Myślę, że to Warszawa." | python -m piper --data-dir voices -m pl_PL-mc_speech-medium -f answer.wav
    python scripts/smoke-fixture.py answer.wav scripts/fixtures/smoke-answer.f32
"""
import sys
import wave
from math import gcd

import numpy as np
from scipy.signal import resample_poly

SAMPLE_RATE = 16000
# Piper writes 16-bit samples
FULL_SCALE = 32768

source, target = sys.argv[1], sys.argv[2]
with wave.open(source) as wav:
    if wav.getnchannels() != 1 or wav.getsampwidth() != 2:
        sys.exit(f"{source}: expected mono 16-bit PCM")
    rate = wav.getframerate()
    pcm = np.frombuffer(wav.readframes(wav.getnframes()), dtype="<i2").astype(np.float32) / FULL_SCALE
common = gcd(rate, SAMPLE_RATE)
resample_poly(pcm, SAMPLE_RATE // common, rate // common).astype("<f4").tofile(target)
