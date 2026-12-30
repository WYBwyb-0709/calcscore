//! 音频解码与重采样：统一转换为单声道 22050Hz f32 PCM。
//! 仅依赖 symphonia（纯 Rust），不使用任何外部命令行工具。

use std::io::Cursor;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const TARGET_SR: u32 = 22050;
pub const MAX_DURATION_SEC: f32 = 180.0;
pub const MAX_INPUT_BYTES: usize = 40 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Audio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl Audio {
    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / self.sample_rate as f32
    }
}

pub fn decode_audio(bytes: &[u8], filename: &str) -> Result<Audio, String> {
    if bytes.is_empty() {
        return Err("音频文件为空".into());
    }
    if bytes.len() > MAX_INPUT_BYTES {
        return Err("音频文件超过 40MB 上限".into());
    }

    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = filename.rsplit('.').next() {
        if !ext.is_empty() && ext.len() <= 8 {
            hint.with_extension(ext);
        }
    }

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("无法识别音频格式（支持 mp3/wav/m4a/flac/ogg/aac）：{e}"))?;
    let mut format = probed.format;

    let track = format
        .default_track()
        .ok_or_else(|| "音频中没有可解码的音轨".to_string())?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let src_sr = codec_params.sample_rate.unwrap_or(TARGET_SR) as f32;
    let channels = codec_params.channels.map(|c| c.count()).unwrap_or(1).max(1);

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|e| format!("无法创建音频解码器：{e}"))?;

    let max_samples = (src_sr * MAX_DURATION_SEC) as usize * channels;
    let mut mono = Vec::with_capacity((max_samples / channels).min(1_000_000));
    let mut decoded_total = 0usize;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(e) => return Err(format!("音频解码失败：{e}")),
        };
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
        buf.copy_interleaved_ref(decoded);
        let s = buf.samples();
        for frame in s.chunks(channels) {
            let mut sum = 0.0f32;
            for &v in frame {
                if v.is_finite() {
                    sum += v;
                }
            }
            mono.push((sum / channels as f32).clamp(-1.0, 1.0));
            decoded_total += 1;
            if decoded_total >= max_samples {
                break;
            }
        }
        if decoded_total >= max_samples {
            break;
        }
    }

    if mono.len() < 2048 {
        return Err("音频太短（至少需要 0.1 秒）".into());
    }

    let samples = if (src_sr - TARGET_SR as f32).abs() < 1.0 {
        mono
    } else {
        resample_linear(&mono, src_sr, TARGET_SR as f32)
    };

    Ok(Audio {
        samples,
        sample_rate: TARGET_SR,
    })
}

fn resample_linear(input: &[f32], src_sr: f32, dst_sr: f32) -> Vec<f32> {
    let ratio = src_sr / dst_sr;
    let out_len = (input.len() as f32 / ratio) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f32 * ratio;
        let idx = pos as usize;
        let frac = pos - idx as f32;
        let a = input[idx.min(input.len() - 1)];
        let b = input[(idx + 1).min(input.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

/// 将 f32 单声道样本编码为 16-bit PCM WAV，供前端 <audio> 直接播放与下载。
pub fn encode_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_roundtrip() {
        let src: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let wav = encode_wav(&src, TARGET_SR);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 4096 * 2);
        let audio = decode_audio(&wav, "test.wav").unwrap();
        assert_eq!(audio.sample_rate, TARGET_SR);
        assert_eq!(audio.samples.len(), 4096);
        assert!((audio.samples[100] - src[100]).abs() < 0.001);
    }
}
