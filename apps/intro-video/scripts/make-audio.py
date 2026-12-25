#!/usr/bin/env python3
"""Synthesises the intro soundtrack (original music + SFX, no licensed samples) with numpy.
Tempo 100 BPM / 4/4 => one bar = 2.4 s = 72 frames @ 30 fps, so scene cuts land on bar lines.
Outputs WAV into public/audio (then encoded to m4a by render step / make-audio.sh)."""
import wave
from pathlib import Path
import numpy as np

SR = 44100
BPM = 100
BEAT = 60 / BPM
BAR = BEAT * 4
BARS = 15
TOTAL = BAR * BARS + 2.0
OUT = Path(__file__).resolve().parent.parent / "public" / "audio"
OUT.mkdir(parents=True, exist_ok=True)
rng = np.random.default_rng(7)


def t_arr(dur):
    return np.arange(int(dur * SR)) / SR


def hz(midi):
    return 440.0 * 2 ** ((midi - 69) / 12)


def env(n, a=0.005, d=0.2, s=0.0, r=0.05):
    e = np.ones(n)
    a_n, d_n, r_n = int(a * SR), int(d * SR), int(r * SR)
    e[:a_n] = np.linspace(0, 1, max(a_n, 1))
    dec = np.exp(-np.arange(max(n - a_n, 1)) / max(d_n, 1)) * (1 - s) + s
    e[a_n:] = dec[: n - a_n]
    if r_n:
        e[-r_n:] *= np.linspace(1, 0, r_n)
    return e


def lowpass(x, cutoff):
    # one-pole low-pass
    a = np.exp(-2 * np.pi * cutoff / SR)
    y = np.empty_like(x)
    acc = 0.0
    for i, v in enumerate(x):
        acc = (1 - a) * v + a * acc
        y[i] = acc
    return y


def lp_fast(x, cutoff, passes=2):
    # FFT brick-ish low-pass: quick for long signals
    spec = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1 / SR)
    spec *= 1 / (1 + (f / cutoff) ** (2 * passes))
    return np.fft.irfft(spec, len(x))


def bp_fast(x, lo, hi):
    spec = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1 / SR)
    spec *= (1 / (1 + (lo / np.maximum(f, 1)) ** 4)) * (1 / (1 + (f / hi) ** 4))
    return np.fft.irfft(spec, len(x))


def place(buf, sig, at, gain=1.0, pan=0.0):
    i = int(at * SR)
    if i >= buf.shape[0]:
        return
    sig = sig[: buf.shape[0] - i]
    l = gain * (1 - max(pan, 0))
    r = gain * (1 + min(pan, 0))
    buf[i : i + len(sig), 0] += sig * l
    buf[i : i + len(sig), 1] += sig * r


def pluck(m, dur=0.35, bright=1.0):
    t = t_arr(dur)
    f = hz(m)
    sig = np.sin(2 * np.pi * f * t) + 0.35 * bright * np.sin(2 * np.pi * 2 * f * t) + 0.15 * bright * np.sin(2 * np.pi * 3 * f * t)
    return sig * env(len(t), 0.003, 0.09, 0.0, 0.03) * 0.5


def pad(midis, dur):
    t = t_arr(dur)
    sig = np.zeros_like(t)
    for m in midis:
        for det in (-0.12, 0.0, 0.12):
            f = hz(m) * 2 ** (det / 12)
            sig += np.sin(2 * np.pi * f * t) + 0.3 * np.sin(2 * np.pi * 2 * f * t)
    sig = lp_fast(sig / (len(midis) * 3), 1800)
    a = int(0.5 * SR)
    e = np.ones(len(t))
    e[:a] = np.linspace(0, 1, a)
    e[-a:] = np.linspace(1, 0, a)
    return sig * e


def kick():
    t = t_arr(0.35)
    f = 120 * np.exp(-t * 22) + 42
    ph = 2 * np.pi * np.cumsum(f) / SR
    return np.sin(ph) * np.exp(-t * 9) * 1.1


def hat(open_=False):
    n = int((0.25 if open_ else 0.06) * SR)
    x = rng.standard_normal(n)
    x = bp_fast(x, 6000, 14000)
    return x * np.exp(-np.arange(n) / SR * (14 if open_ else 70)) * 0.35


def reverb(buf, mix=0.28):
    out = buf.copy()
    for delay, g in ((0.043, 0.45), (0.087, 0.33), (0.141, 0.24), (0.233, 0.16), (0.37, 0.1)):
        d = int(delay * SR)
        out[d:, 0] += buf[:-d, 1] * g * mix * 2
        out[d:, 1] += buf[:-d, 0] * g * mix * 2
    return out


def music():
    n = int(TOTAL * SR)
    m = np.zeros((n, 2))
    # Am - F - C - G, 4 bars each cycle
    prog = [([57, 60, 64], 33, [69, 72, 76, 72]), ([53, 57, 60], 29, [65, 69, 72, 69]),
            ([48, 52, 55], 36, [67, 72, 76, 72]), ([55, 59, 62], 31, [62, 67, 71, 67])]
    for bar in range(BARS):
        chord, bass, arp = prog[bar % 4]
        t0 = bar * BAR
        place(m, pad(chord, BAR + 0.6), t0, 0.16 if bar < 13 else 0.22)
        # sub bass
        t = t_arr(BAR)
        b = np.sin(2 * np.pi * hz(bass) * t) * env(len(t), 0.01, 3.0, 0.5, 0.1)
        place(m, b, t0, 0.32 if bar >= 1 else 0.18)
        # arp 8ths from bar 1
        if 1 <= bar < 13:
            for i in range(8):
                note = arp[i % 4] + (12 if i % 8 == 7 else 0)
                place(m, pluck(note), t0 + i * BEAT / 2, 0.16 + 0.04 * (bar >= 3), pan=(-0.3 if i % 2 else 0.3))
        # drums
        if 3 <= bar < 13:
            for b_i in range(4):
                place(m, kick(), t0 + b_i * BEAT, 0.5)
        if 5 <= bar < 13:
            for b_i in range(8):
                place(m, hat(b_i % 2 == 1), t0 + b_i * BEAT / 2 + (BEAT / 2 if False else 0), 0.5 if b_i % 2 else 0.3)
        # riser into the outro (bar 12)
        if bar == 12:
            nn = int(BAR * SR)
            x = bp_fast(rng.standard_normal(nn), 400, 9000)
            sweep = np.linspace(0.02, 1, nn) ** 2
            place(m, x * sweep * 0.5, t0, 0.5)
        # outro: bar 13 — big chord hit and ring
        if bar == 13:
            place(m, kick() * 1.2, t0, 0.8)
            for mm in (57, 64, 69, 72, 76):
                place(m, pluck(mm, 2.2, 0.6), t0, 0.2)
    m = reverb(m)
    # master fades
    fi = int(0.6 * SR)
    m[:fi] *= np.linspace(0, 1, fi)[:, None]
    fo = int(2.2 * SR)
    m[-fo:] *= np.linspace(1, 0, fo)[:, None]
    return m


def whoosh(dur=0.7, up=True):
    n = int(dur * SR)
    x = rng.standard_normal(n)
    out = np.zeros(n)
    steps = 24
    seg = n // steps
    for i in range(steps):
        frac = i / steps
        c = 300 + (4500 * frac if up else 4500 * (1 - frac))
        s = x[i * seg : (i + 1) * seg]
        out[i * seg : (i + 1) * seg] = bp_fast(s, c * 0.6, c * 1.6) if len(s) > 32 else s
    e = np.sin(np.linspace(0, np.pi, n)) ** 2
    return out * e * 1.6


def tick():
    n = int(0.03 * SR)
    x = bp_fast(rng.standard_normal(n), 1500, 7000)
    return x * np.exp(-np.arange(n) / SR * 160) * 0.9


def pop(f0=700, f1=1300):
    t = t_arr(0.16)
    f = f0 + (f1 - f0) * (1 - np.exp(-t * 30))
    return np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 22) * 0.8


def ding(m):
    t = t_arr(0.9)
    f = hz(m)
    return (np.sin(2 * np.pi * f * t) + 0.3 * np.sin(2 * np.pi * 2.01 * f * t)) * np.exp(-t * 4.5) * 0.6


def impact():
    t = t_arr(1.6)
    sub = np.sin(2 * np.pi * (55 * np.exp(-t * 2) + 35) * t) * np.exp(-t * 2.6)
    n = rng.standard_normal(len(t))
    boom = lp_fast(n, 900) * np.exp(-t * 6) * 0.7
    return sub * 0.9 + boom


def success():
    out = np.zeros(int(1.2 * SR))
    for k, mm in enumerate((72, 76, 79)):
        s = ding(mm)
        out[int(k * 0.09 * SR) : int(k * 0.09 * SR) + len(s)] += s[: len(out) - int(k * 0.09 * SR)] * 0.7
    return out


def write(name, sig, peak=0.9):
    sig = np.atleast_2d(sig.T).T if sig.ndim == 1 else sig
    if sig.shape[1] == 1:
        sig = np.repeat(sig, 2, axis=1)
    mx = np.max(np.abs(sig)) or 1
    sig = sig / mx * peak
    with wave.open(str(OUT / f"{name}.wav"), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((sig * 32767).astype("<i2").tobytes())
    print(name, f"{len(sig)/SR:.1f}s")


if __name__ == "__main__":
    write("music", music(), 0.85)
    write("whoosh", whoosh(), 0.8)
    write("whoosh-down", whoosh(0.7, up=False), 0.8)
    write("tick", tick(), 0.7)
    write("pop", pop(), 0.8)
    write("ding", ding(81), 0.8)
    write("ding2", ding(84), 0.8)
    write("ding3", ding(88), 0.8)
    write("impact", impact(), 0.95)
    write("success", success(), 0.8)
