//! 轻量数字信号处理：radix-2 FFT、频谱白化、谐波匹配多音高估计、
//! 谱通量起音检测与 BPM 自相关估计。全部零外部依赖。

use crate::audio::Audio;

pub const FFT_SIZE: usize = 2048;
pub const HOP: usize = 256;
pub const MAX_POLYPHONY: usize = 4;
const MIN_MIDI: f32 = 42.0; // F#2 ~ 92.5 Hz
const MAX_MIDI: f32 = 89.0; // F6 ~ 1396.9 Hz

#[derive(Clone, Debug)]
pub struct FramePitch {
    pub midi: f32,
    pub strength: f32,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub frame_times: Vec<f32>,
    pub frame_pitches: Vec<Vec<FramePitch>>,
    pub onset: Vec<f32>,
    pub bpm: f32,
    pub beat_phase: f32,
    pub sample_rate: u32,
}

pub fn analyze(audio: &Audio) -> Analysis {
    let sr = audio.sample_rate as f64;
    let n = audio.samples.len();
    let n_frames = if n >= FFT_SIZE {
        1 + (n - FFT_SIZE) / HOP
    } else {
        0
    };

    let twiddles = Twiddle::new(FFT_SIZE);
    let mut window = vec![0.0f64; FFT_SIZE];
    for i in 0..FFT_SIZE {
        window[i] = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (FFT_SIZE - 1) as f64).cos();
    }

    let mut frame_times = Vec::with_capacity(n_frames);
    let mut frame_pitches = Vec::with_capacity(n_frames);
    let mut onset = Vec::with_capacity(n_frames);
    let mut prev_spectrum: Option<Vec<f64>> = None;
    let bins = FFT_SIZE / 2;

    // 候选基频 bin（MIDI 42..89，步长 1/3 半音，兼顾精度与速度）
    let mut candidates: Vec<(usize, f64)> = Vec::new();
    let mut m = MIN_MIDI;
    while m <= MAX_MIDI {
        let freq = 440.0 * 2.0f64.powf((m as f64 - 69.0) / 12.0);
        let bin = (freq * FFT_SIZE as f64 / sr).round() as usize;
        if bin >= 4 && bin < bins / 4 && candidates.last().map(|c| c.0) != Some(bin) {
            candidates.push((bin, m as f64));
        }
        m += 1.0 / 3.0;
    }

    let mut re = vec![0.0f64; FFT_SIZE];
    let mut im = vec![0.0f64; FFT_SIZE];
    let mut mag = vec![0.0f64; bins];
    let mut whitened = vec![0.0f64; bins];

    for f in 0..n_frames {
        let start = f * HOP;
        for i in 0..FFT_SIZE {
            re[i] = audio.samples[start + i] as f64 * window[i];
            im[i] = 0.0;
        }
        fft_inplace(&mut re, &mut im, &twiddles);
        for k in 0..bins {
            mag[k] = (re[k] * re[k] + im[k] * im[k]).sqrt();
        }

        // 频谱白化：除以局部均值，削弱低频能量倾斜，让高音泛音可检
        let mut prefix = 0.0f64;
        let mut local = vec![0.0f64; bins];
        for k in 0..bins {
            prefix += mag[k];
            local[k] = prefix;
        }
        let radius = 4usize;
        for k in 0..bins {
            let a = k.saturating_sub(radius);
            let b = (k + radius + 1).min(bins);
            let mean = (local[b - 1] - if a > 0 { local[a - 1] } else { 0.0 }) / (b - a) as f64;
            whitened[k] = mag[k] / (mean + 1e-6);
            // 压制过高的白化尖峰
            if whitened[k] > 8.0 {
                whitened[k] = 8.0;
            }
        }

        // 谱通量（压缩幅值正向差分）
        let flux = match &prev_spectrum {
            Some(prev) => {
                let mut s = 0.0f64;
                for k in 2..(bins.min(420)) {
                    let cur = mag[k].sqrt();
                    let old = prev[k];
                    if cur > old {
                        s += cur - old;
                    }
                }
                s
            }
            None => 0.0,
        };
        onset.push(flux as f32);
        prev_spectrum = Some(mag.iter().map(|v| v.sqrt()).collect());

        // 贪婪谐波匹配，最多提取 4 个基频
        let mut work = whitened.clone();
        let mut pitches: Vec<FramePitch> = Vec::new();
        let weights = [1.0f64, 0.62, 0.44, 0.28, 0.18, 0.10];
        let harmonic_gain = [0.98f64, 0.96, 0.94, 0.92, 0.90, 0.88];

        for _ in 0..MAX_POLYPHONY {
            let mut best_score = 0.0f64;
            let mut best_bin = 0usize;
            let mut best_midi = 0.0f64;
            for &(bin, midi) in &candidates {
                let fundamental = work[bin - 1]
                    .max(work[bin])
                    .max(work[bin + 1]);
                if fundamental < 1.2 {
                    continue;
                }
                let mut harmonic = 0.0f64;
                let mut ok = 0usize;
                for (h, &w) in weights.iter().enumerate().skip(1) {
                    let hb = bin * (h + 1);
                    if hb >= bins - 2 {
                        break;
                    }
                    let peak = work[hb - 1].max(work[hb]).max(work[hb + 1]);
                    harmonic += w * peak;
                    ok += 1;
                }
                if ok < 2 {
                    continue;
                }
                // 若候选恰为某个低音的二次谐波，适度降权（八度消歧）
                let half_bin = bin / 2;
                let half_energy = work[half_bin.saturating_sub(1)]
                    .max(work[half_bin])
                    .max(work[(half_bin + 1).min(bins - 1)]);
                let octave_penalty = if half_bin >= 4 && half_energy > fundamental * 0.55 {
                    0.55
                } else {
                    1.0
                };
                // 基频必须自身有强峰，再以谐波支撑加权，抑制把高次谐波误当基频
                let score = fundamental * (1.0 + 0.55 * harmonic) * octave_penalty;
                if score > best_score {
                    best_score = score;
                    best_bin = bin;
                    best_midi = midi;
                }
            }
            if best_bin == 0 || best_score < 4.0 {
                break;
            }
            if pitches
                .iter()
                .any(|p| (p.midi as f64 - best_midi).abs() < 1.2)
            {
                // 扣除该峰后重试其它候选
                suppress_harmonics(&mut work, best_bin, &harmonic_gain, bins);
                continue;
            }
            // 抛物线插值精确化基频
            let refined = parabolic_bin(&work, best_bin);
            let freq = refined * sr / FFT_SIZE as f64;
            let midi = if freq > 0.0 {
                69.0 + 12.0 * (freq / 440.0).log2()
            } else {
                best_midi
            };
            pitches.push(FramePitch {
                midi: midi as f32,
                strength: best_score as f32,
            });
            suppress_harmonics(&mut work, best_bin, &harmonic_gain, bins);
        }

        pitches.sort_by(|a, b| b.strength.partial_cmp(&a.strength).unwrap());
        frame_pitches.push(pitches);
        frame_times.push((start + FFT_SIZE / 2) as f32 / sr as f32);
    }

    let (bpm, beat_phase) = estimate_bpm(&onset, HOP as f32 / sr as f32);

    Analysis {
        frame_times,
        frame_pitches,
        onset,
        bpm,
        beat_phase,
        sample_rate: audio.sample_rate,
    }
}

fn suppress_harmonics(work: &mut [f64], bin: usize, gains: &[f64], bins: usize) {
    for (h, &gain) in gains.iter().enumerate() {
        let hb = bin * (h + 1);
        if hb >= bins - 2 {
            break;
        }
        for k in (hb - 1)..=(hb + 1) {
            if k < bins {
                work[k] *= 1.0 - gain;
            }
        }
    }
}

fn parabolic_bin(spec: &[f64], bin: usize) -> f64 {
    if bin == 0 || bin + 1 >= spec.len() {
        return bin as f64;
    }
    let a = spec[bin - 1];
    let b = spec[bin];
    let c = spec[bin + 1];
    let denom = a - 2.0 * b + c;
    if denom.abs() < 1e-9 {
        return bin as f64;
    }
    let delta = 0.5 * (a - c) / denom;
    (bin as f64 + delta.clamp(-0.5, 0.5)).max(1.0)
}

struct Twiddle {
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl Twiddle {
    fn new(n: usize) -> Self {
        let half = n / 2;
        let mut cos = vec![0.0; half];
        let mut sin = vec![0.0; half];
        for i in 0..half {
            let ang = -2.0 * std::f64::consts::PI * i as f64 / n as f64;
            cos[i] = ang.cos();
            sin[i] = ang.sin();
        }
        Self { cos, sin }
    }
}

fn fft_inplace(re: &mut [f64], im: &mut [f64], tw: &Twiddle) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let step = n / len;
        for i in (0..n).step_by(len) {
            let mut t = 0usize;
            for k in 0..half {
                let wr = tw.cos[t];
                let wi = tw.sin[t];
                t += step;
                let vr = re[i + k + half] * wr - im[i + k + half] * wi;
                let vi = re[i + k + half] * wi + im[i + k + half] * wr;
                let ur = re[i + k];
                let ui = im[i + k];
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + half] = ur - vr;
                im[i + k + half] = ui - vi;
            }
        }
        len <<= 1;
    }
}

fn estimate_bpm(onset: &[f32], frame_dt: f32) -> (f32, f32) {
    if onset.len() < 64 {
        return (120.0, 0.0);
    }
    let mean = onset.iter().sum::<f32>() / onset.len() as f32;
    let norm: Vec<f32> = onset.iter().map(|&v| (v - mean).max(0.0)).collect();

    let min_lag = ((60.0 / 190.0) / frame_dt).round() as usize;
    let max_lag = ((60.0 / 55.0) / frame_dt).round() as usize;
    let max_lag = max_lag.min(norm.len() / 2);
    let mut best = (0.0f32, min_lag);

    for lag in min_lag..=max_lag {
        let mut sum = 0.0f32;
        for t in 0..(norm.len() - lag) {
            sum += norm[t] * norm[t + lag];
        }
        let avg = sum / (norm.len() - lag) as f32;
        let bpm = 60.0 / (lag as f32 * frame_dt);
        // 轻微偏好常见流行速度区间，抑制 2 倍/半倍误判
        let bias = if (85.0..=145.0).contains(&bpm) {
            1.12
        } else if (60.0..=170.0).contains(&bpm) {
            1.0
        } else {
            0.85
        };
        let score = avg * bias;
        if score > best.0 {
            best = (score, lag);
        }
    }

    let mut bpm = 60.0 / (best.1 as f32 * frame_dt);
    while bpm < 70.0 {
        bpm *= 2.0;
    }
    while bpm > 175.0 {
        bpm /= 2.0;
    }

    // 估计第一拍相位：在第一个周期内寻找 onset 能量最强的帧
    let period_frames = (60.0 / bpm / frame_dt) as usize;
    let search = period_frames.min(norm.len()).max(1);
    let mut phase = 0usize;
    let mut best_e = -1.0f32;
    for t in 0..search {
        let mut e = 0.0f32;
        for k in (t..norm.len()).step_by(period_frames.max(1)) {
            e += norm[k];
        }
        if e > best_e {
            best_e = e;
            phase = t;
        }
    }
    (bpm.round(), phase as f32 * frame_dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a4_and_c5() {
        let sr = TARGET_SR_TEST;
        let mut samples = Vec::new();
        for i in 0..(sr * 2) {
            let t = i as f64 / sr as f64;
            let s = (2.0 * std::f64::consts::PI * 440.0 * t).sin()
                + 0.5 * (2.0 * std::f64::consts::PI * 523.25 * t).sin();
            samples.push((s * 0.35) as f32);
        }
        let audio = Audio { samples, sample_rate: sr };
        let res = analyze(&audio);
        let mid = res.frame_pitches[res.frame_pitches.len() / 2].clone();
        assert!(mid.iter().any(|p| (p.midi - 69.0).abs() < 1.0), "应检测到 A4: {mid:?}");
        assert!(mid.iter().any(|p| (p.midi - 72.0).abs() < 1.0), "应检测到 C5: {mid:?}");
    }

    const TARGET_SR_TEST: u32 = 22050;
}
