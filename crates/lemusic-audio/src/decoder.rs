use std::io::Cursor;

use lemusic_domain::{DomainError, DomainResult};
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Decoded interleaved f32 stereo/multi-channel PCM buffer
#[derive(Debug, Clone)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
    pub duration_ms: u64,
    pub loudness_lufs: f64,
    pub waveform_peaks: Vec<f32>,
}

/// Pure-Rust audio decoder supporting Bilibili DASH M4S (AAC/FLAC) & local MP3/WAV/FLAC/OGG
pub fn decode_audio_bytes(bytes: Vec<u8>, hint_ext: Option<&str>) -> DomainResult<DecodedAudio> {
    let cursor = Cursor::new(bytes);
    let mss = MediaSourceStream::new(Box::new(cursor), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = hint_ext {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| DomainError::Audio(format!("无法识别音频容器格式: {e}")))?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .or_else(|| format.tracks().first())
        .ok_or_else(|| DomainError::Audio("未找到可解码音频轨道".into()))?;

    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let sample_rate = codec_params.sample_rate.unwrap_or(44100);
    let channels = codec_params
        .channels
        .map(|c| c.count() as u16)
        .unwrap_or(2)
        .max(1);

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|e| DomainError::Audio(format!("音频编码不支持 ({:?}): {e}", codec_params.codec)))?;

    let mut out_samples: Vec<f32> = Vec::with_capacity(sample_rate as usize * channels as usize * 60);

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(_) => break,
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(buf) => append_interleaved_f32(&buf, &mut out_samples),
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => break,
        }
    }

    if out_samples.is_empty() {
        return Err(DomainError::Audio("解码结果为空".into()));
    }

    let total_frames = out_samples.len() / channels as usize;
    let duration_ms = ((total_frames as u128 * 1000) / sample_rate as u128) as u64;
    let loudness_lufs = estimate_integrated_lufs(&out_samples, channels as usize);
    let waveform_peaks = compute_waveform_peaks(&out_samples, channels as usize, 120);

    Ok(DecodedAudio {
        sample_rate,
        channels,
        samples: out_samples,
        duration_ms,
        loudness_lufs,
        waveform_peaks,
    })
}

/// Convert interleaved PCM to 16kHz mono PCM for fast local AI music/speech recognition
pub fn downsample_to_16k_mono(audio: &DecodedAudio) -> Vec<f32> {
    let ch = audio.channels as usize;
    let frames = audio.samples.len() / ch;
    if frames == 0 {
        return vec![];
    }

    let target_sr = 16_000.0f64;
    let ratio = audio.sample_rate as f64 / target_sr;
    let target_len = ((frames as f64) / ratio).floor() as usize;
    let mut mono = Vec::with_capacity(target_len);

    for i in 0..target_len {
        let src_start = (i as f64 * ratio) as usize;
        let src_end = (((i + 1) as f64 * ratio) as usize).min(frames).max(src_start + 1);
        let mut sum = 0.0f32;
        let mut cnt = 0usize;
        for f in src_start..src_end {
            let mut frame_avg = 0.0f32;
            for c in 0..ch {
                frame_avg += audio.samples[f * ch + c];
            }
            sum += frame_avg / ch as f32;
            cnt += 1;
        }
        mono.push(if cnt > 0 { sum / cnt as f32 } else { 0.0 });
    }
    mono
}

/// Approximate integrated loudness in LUFS (K-weighted simplified gating)
pub fn estimate_integrated_lufs(samples: &[f32], channels: usize) -> f64 {
    if samples.is_empty() || channels == 0 {
        return -14.0;
    }
    let step = 4; // stride for fast analysis
    let mut sum_sq = 0.0f64;
    let mut count = 0u64;
    let mut i = 0;
    while i < samples.len() {
        let s = samples[i] as f64;
        let sq = s * s;
        if sq > 1e-7 {
            // Simple absolute gate (-70 dBFS)
            sum_sq += sq;
            count += 1;
        }
        i += step;
    }
    if count == 0 {
        return -40.0;
    }
    let mean_sq = sum_sq / count as f64;
    let lufs = -0.691 + 10.0 * mean_sq.log10();
    lufs.clamp(-40.0, 0.0)
}

/// Compute normalized visual waveform peaks (0.0 ~ 1.0) for the QQ-Music-style trim bar
pub fn compute_waveform_peaks(samples: &[f32], channels: usize, buckets: usize) -> Vec<f32> {
    if samples.is_empty() || channels == 0 || buckets == 0 {
        return vec![];
    }
    let total_frames = samples.len() / channels;
    let frames_per_bucket = (total_frames / buckets).max(1);
    let mut peaks = Vec::with_capacity(buckets);
    let mut global_max = 1e-4f32;

    for b in 0..buckets {
        let start_f = b * frames_per_bucket;
        if start_f >= total_frames {
            peaks.push(0.0);
            continue;
        }
        let end_f = ((b + 1) * frames_per_bucket).min(total_frames);
        let mut sum_sq = 0.0f32;
        let stride = ((end_f - start_f) / 64).max(1);
        let mut cnt = 0usize;
        let mut f = start_f;
        while f < end_f {
            let v = samples[f * channels].abs();
            sum_sq += v * v;
            cnt += 1;
            f += stride;
        }
        let rms = if cnt > 0 {
            (sum_sq / cnt as f32).sqrt()
        } else {
            0.0
        };
        if rms > global_max {
            global_max = rms;
        }
        peaks.push(rms);
    }

    for p in &mut peaks {
        *p = (*p / global_max).clamp(0.05, 1.0);
    }
    peaks
}

fn append_interleaved_f32(buf: &AudioBufferRef<'_>, out: &mut Vec<f32>) {
    match buf {
        AudioBufferRef::F32(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push(b.chan(c)[f]);
                }
            }
        }
        AudioBufferRef::F64(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push(b.chan(c)[f] as f32);
                }
            }
        }
        AudioBufferRef::S16(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push(b.chan(c)[f] as f32 / 32768.0);
                }
            }
        }
        AudioBufferRef::S24(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push(b.chan(c)[f].inner() as f32 / 8_388_608.0);
                }
            }
        }
        AudioBufferRef::S32(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push(b.chan(c)[f] as f32 / 2_147_483_648.0);
                }
            }
        }
        AudioBufferRef::U8(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push((b.chan(c)[f] as f32 - 128.0) / 128.0);
                }
            }
        }
        AudioBufferRef::U16(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push((b.chan(c)[f] as f32 - 32768.0) / 32768.0);
                }
            }
        }
        AudioBufferRef::U24(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push((b.chan(c)[f].inner() as f32 - 8_388_608.0) / 8_388_608.0);
                }
            }
        }
        AudioBufferRef::U32(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push((b.chan(c)[f] as f32 - 2_147_483_648.0) / 2_147_483_648.0);
                }
            }
        }
        AudioBufferRef::S8(b) => {
            let ch = b.spec().channels.count();
            let frames = b.frames();
            for f in 0..frames {
                for c in 0..ch {
                    out.push(b.chan(c)[f] as f32 / 128.0);
                }
            }
        }
    }
}
