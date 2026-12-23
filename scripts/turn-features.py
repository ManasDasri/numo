# The end-of-turn model's input, as Hugging Face's WhisperFeatureExtractor(chunk_length=8) makes
# it with do_normalize=True, written out in numpy. Checks crates/core/src/features.rs:
# python3 scripts/turn-features.py prints the values its test expects.
import numpy as np

RATE, N_FFT, HOP, MELS, SAMPLES = 16000, 400, 160, 80, 8 * 16000

def hz_to_mel(f):
    f = np.asarray(f, dtype=np.float64)
    return np.where(f >= 1000, 15 + np.log(np.maximum(f, 1e-9) / 1000) * 27 / np.log(6.4), 3 * f / 200)

def mel_to_hz(m):
    return np.where(m >= 15, 1000 * np.exp(np.log(6.4) / 27 * (m - 15)), 200 * m / 3)

def filters():
    freqs = mel_to_hz(np.linspace(hz_to_mel(0), hz_to_mel(8000), MELS + 2))
    fft = np.linspace(0, RATE // 2, 1 + N_FFT // 2)
    diff = np.diff(freqs)
    slopes = freqs[None, :] - fft[:, None]
    bank = np.maximum(0, np.minimum(-slopes[:, :-2] / diff[:-1], slopes[:, 2:] / diff[1:]))
    return bank * (2 / (freqs[2:] - freqs[:MELS]))[None, :]

def features(audio):
    audio = np.asarray(audio, dtype=np.float64)[-SAMPLES:]
    audio = np.pad(audio, (SAMPLES - len(audio), 0))
    audio = (audio - audio.mean()) / np.sqrt(audio.var() + 1e-7)
    audio = np.pad(audio, N_FFT // 2, mode="reflect")
    window = np.hanning(N_FFT + 1)[:-1]
    frames = 1 + (len(audio) - N_FFT) // HOP
    power = np.stack([np.abs(np.fft.rfft(audio[i * HOP:i * HOP + N_FFT] * window)) ** 2 for i in range(frames)], 1)
    spec = np.log10(np.maximum(1e-10, filters().T @ power))[:, :-1]
    spec = np.maximum(spec, spec.max() - 8)
    return ((spec + 4) / 4).astype(np.float32)

if __name__ == "__main__":
    n = np.arange(2 * RATE)
    audio = 0.3 * np.sin(2 * np.pi * 220 * n / RATE) + 0.1 * np.sin(2 * np.pi * 1830 * n / RATE)
    spec = features(audio)
    print(spec.shape)
    for mel, frame in [(5, 100), (10, 700), (40, 790), (79, 799), (60, 650)]:
        print(f"({mel}, {frame}, {spec[mel, frame]:.5}),")
