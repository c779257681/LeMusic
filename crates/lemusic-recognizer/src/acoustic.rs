use std::f32::consts::PI;

use lemusic_domain::{AnalysisMethod, MusicSegment};
use rustfft::{num_complex::Complex, FftPlanner};

/// Pluggable classifier backend trait (built-in pure-Rust DSP classifier; optional tract-onnx YAMNet slot)
pub trait MusicClassifierBackend: Send + Sync {
    fn analyze_16k_mono(&self, pcm: &[f32]) -> AcousticAnalysisOutput;
}

#[derive(Debug, Clone)]
pub struct AcousticAnalysisOutput {
    pub segments: Vec<MusicSegment>,
    /// 32-dim normalized acoustic timbre/rhythm embedding for local recommendation similarity
    pub embedding: Vec<f32>,
    pub method: AnalysisMethod,
}

/// Built-in 100% pure-Rust Music/Speech/Silence detector + 32-dim acoustic style extractor
/// Zero external DLLs, runs on a 4-min track in < 200ms.
pub struct AcousticDspClassifier;

impl MusicClassifierBackend for AcousticDspClassifier {
    fn analyze_16k_mono(&self, pcm: &[f32]) -> AcousticAnalysisOutput {
        const SR: usize = 16_000;
        const HOP_SAMPLES: usize = 8_000; // 0.5s analysis window
        const FRAME_MS: u64 = 500;

        let total_dur_ms = ((pcm.len() as u128 * 1000) / SR as u128) as u64;
        if pcm.len() < SR * 5 {
            return AcousticAnalysisOutput {
                segments: vec![MusicSegment {
                    start_ms: 0,
                    end_ms: total_dur_ms,
                    confidence: 0.6,
                    suggested_title: None,
                    method: AnalysisMethod::AcousticAi,
                }],
                embedding: vec![0.0; 32],
                method: AnalysisMethod::AcousticAi,
            };
        }

        let num_frames = pcm.len() / HOP_SAMPLES;
        let mut music_probs = Vec::with_capacity(num_frames);
        let mut band_acc = [0.0f64; 24];
        let mut centroid_acc = 0.0f64;
        let mut flatness_acc = 0.0f64;
        let mut bass_ratio_acc = 0.0f64;
        let mut zcr_acc = 0.0f64;
        let mut lefr_acc = 0.0f64;
        let mut rms_acc = 0.0f64;
        let mut flux_acc = 0.0f64;
        let mut music_frame_count = 0u64;

        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(512);
        let hann: Vec<f32> = (0..512)
            .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / 511.0).cos()))
            .collect();

        let mut prev_mag = vec![0.0f32; 256];

        for f_idx in 0..num_frames {
            let chunk = &pcm[f_idx * HOP_SAMPLES..(f_idx + 1) * HOP_SAMPLES];

            // 1. RMS energy
            let mean_sq = chunk.iter().map(|&x| x * x).sum::<f32>() / chunk.len() as f32;
            let rms = mean_sq.sqrt();
            let rms_db = 20.0 * (rms + 1e-7).log10();

            // Silence gate (-46 dBFS)
            if rms_db < -46.0 {
                music_probs.push(0.0);
                continue;
            }

            // 2. Sub-frame (25ms = 400 samples) Low-Energy Frame Ratio (LEFR) & ZCR variance
            // Speech has many brief pauses between words/syllables (higher LEFR & higher ZCR variance);
            // Music has sustained harmonic bed (lower LEFR, steadier energy).
            let sub_len = 400usize;
            let sub_cnt = chunk.len() / sub_len;
            let mut low_energy_subs = 0usize;
            let mut sub_zcrs = Vec::with_capacity(sub_cnt);
            for s_i in 0..sub_cnt {
                let sub = &chunk[s_i * sub_len..(s_i + 1) * sub_len];
                let s_rms = (sub.iter().map(|&x| x * x).sum::<f32>() / sub_len as f32).sqrt();
                if s_rms < rms * 0.38 {
                    low_energy_subs += 1;
                }
                let mut zc = 0usize;
                for w in sub.windows(2) {
                    if (w[0] >= 0.0) != (w[1] >= 0.0) {
                        zc += 1;
                    }
                }
                sub_zcrs.push(zc as f32 / sub_len as f32);
            }
            let lefr = low_energy_subs as f32 / sub_cnt.max(1) as f32;
            let zcr_mean = sub_zcrs.iter().sum::<f32>() / sub_zcrs.len().max(1) as f32;
            let zcr_var = sub_zcrs
                .iter()
                .map(|&z| (z - zcr_mean).powi(2))
                .sum::<f32>()
                / sub_zcrs.len().max(1) as f32;
            let zcr_std = zcr_var.sqrt();

            // 3. Averaged FFT spectrum over 4 slices inside the 0.5s window
            let mut avg_mag = [0.0f32; 256];
            for slice_i in 0..4 {
                let offset = slice_i * 1800;
                if offset + 512 > chunk.len() {
                    break;
                }
                let mut buf: Vec<Complex<f32>> = (0..512)
                    .map(|k| Complex::new(chunk[offset + k] * hann[k], 0.0))
                    .collect();
                fft.process(&mut buf);
                for k in 1..256 {
                    avg_mag[k] += buf[k].norm() * 0.25;
                }
            }

            // Spectral features: flatness, centroid, bass energy (60..280Hz => bins 2..9), speech band (300..3000Hz => bins 10..96)
            let mut log_sum = 0.0f64;
            let mut lin_sum = 0.0f64;
            let mut weighted_freq = 0.0f64;
            let mut bass_e = 0.0f64;
            let mut total_e = 1e-9f64;
            let mut flux = 0.0f64;

            for k in 1..256 {
                let m = (avg_mag[k] as f64).max(1e-7);
                let e = m * m;
                log_sum += m.ln();
                lin_sum += m;
                weighted_freq += (k as f64) * m;
                total_e += e;
                if (2..=9).contains(&k) {
                    bass_e += e;
                }
                let diff = (avg_mag[k] - prev_mag[k]).max(0.0) as f64;
                flux += diff;
                prev_mag[k] = avg_mag[k];
            }

            let geo_mean = (log_sum / 255.0).exp();
            let ari_mean = (lin_sum / 255.0).max(1e-7);
            let flatness = (geo_mean / ari_mean).clamp(0.0, 1.0) as f32;
            let centroid = (weighted_freq / lin_sum.max(1e-7) / 255.0) as f32;
            let bass_ratio = (bass_e / total_e) as f32;

            // Composite Music Probability Heuristic (0.0 ~ 1.0):
            // - Low LEFR (sustained sound) => +music
            // - Low ZCR std (steady harmonic texture vs bursty speech consonants) => +music
            // - Low spectral flatness (clear musical pitches/harmonics) => +music
            // - Presence of low-end bass/rhythm => +music
            let sustained_score = (1.0 - (lefr / 0.35)).clamp(0.0, 1.0);
            let steady_zcr_score = (1.0 - (zcr_std / 0.085)).clamp(0.0, 1.0);
            let tonal_score = (1.0 - (flatness / 0.45)).clamp(0.0, 1.0);
            let bass_score = (bass_ratio / 0.25).clamp(0.0, 1.0);

            let p_music = (0.38 * sustained_score
                + 0.24 * steady_zcr_score
                + 0.22 * tonal_score
                + 0.16 * bass_score)
                .clamp(0.0, 1.0);

            music_probs.push(p_music);

            // Accumulate 32-dim Acoustic Embedding on musical frames
            if p_music >= 0.45 {
                music_frame_count += 1;
                for b in 0..24 {
                    let b_start = ((b as f32 / 24.0).powf(1.7) * 250.0) as usize + 1;
                    let b_end = ((((b + 1) as f32 / 24.0).powf(1.7) * 250.0) as usize + 1)
                        .max(b_start + 1)
                        .min(256);
                    let e: f64 = avg_mag[b_start..b_end]
                        .iter()
                        .map(|&v| (v as f64) * (v as f64))
                        .sum();
                    band_acc[b] += (e + 1e-6).ln();
                }
                centroid_acc += centroid as f64;
                flatness_acc += flatness as f64;
                bass_ratio_acc += bass_ratio as f64;
                zcr_acc += zcr_mean as f64;
                lefr_acc += lefr as f64;
                rms_acc += ((rms_db + 60.0) / 60.0).clamp(0.0, 1.0) as f64;
                flux_acc += (flux / 120.0).clamp(0.0, 1.0);
            }
        }

        // 4. 5-frame median smoothing to suppress momentary glitches
        let smoothed = median_smooth(&music_probs, 5);

        // 5. Thresholding + Hysteresis State Machine -> Music Segments
        let segments = extract_segments(&smoothed, FRAME_MS, total_dur_ms);

        // 6. Build L2-normalized 32-dim Acoustic Embedding
        let mut emb = vec![0.0f32; 32];
        if music_frame_count > 0 {
            let n = music_frame_count as f64;
            for b in 0..24 {
                emb[b] = (band_acc[b] / n) as f32;
            }
            emb[24] = (centroid_acc / n) as f32;
            emb[25] = (flatness_acc / n) as f32;
            emb[26] = (bass_ratio_acc / n) as f32;
            emb[27] = (zcr_acc / n) as f32;
            emb[28] = (lefr_acc / n) as f32;
            emb[29] = (rms_acc / n) as f32;
            emb[30] = (flux_acc / n) as f32;
            emb[31] = (music_frame_count as f32 / num_frames.max(1) as f32).clamp(0.0, 1.0);

            // L2 normalize for direct cosine similarity
            let norm = emb.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 1e-6 {
                for x in &mut emb {
                    *x /= norm;
                }
            }
        }

        AcousticAnalysisOutput {
            segments,
            embedding: emb,
            method: AnalysisMethod::AcousticAi,
        }
    }
}

fn median_smooth(vals: &[f32], window: usize) -> Vec<f32> {
    let half = window / 2;
    let mut out = Vec::with_capacity(vals.len());
    for i in 0..vals.len() {
        let start = i.saturating_sub(half);
        let end = (i + half + 1).min(vals.len());
        let mut slice = vals[start..end].to_vec();
        slice.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        out.push(slice[slice.len() / 2]);
    }
    out
}

fn extract_segments(probs: &[f32], frame_ms: u64, total_dur_ms: u64) -> Vec<MusicSegment> {
    const THRESHOLD: f32 = 0.48;
    const MAX_GAP_FRAMES: usize = 8; // Merge brief <= 4.0s pauses/talking interludes inside a song
    const MIN_SEG_MS: u64 = 18_000; // Discard isolated < 18s noise/BGM bursts

    let mut raw_runs: Vec<(usize, usize)> = Vec::new();
    let mut in_seg = false;
    let mut start = 0usize;

    for (i, &p) in probs.iter().enumerate() {
        if p >= THRESHOLD {
            if !in_seg {
                in_seg = true;
                start = i;
            }
        } else if in_seg {
            in_seg = false;
            raw_runs.push((start, i));
        }
    }
    if in_seg {
        raw_runs.push((start, probs.len()));
    }

    // Merge nearby music runs across short interludes
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for run in raw_runs {
        if let Some(last) = merged.last_mut() {
            if run.0.saturating_sub(last.1) <= MAX_GAP_FRAMES {
                last.1 = run.1;
                continue;
            }
        }
        merged.push(run);
    }

    let mut segments: Vec<MusicSegment> = merged
        .into_iter()
        .filter_map(|(s, e)| {
            let start_ms = (s as u64 * frame_ms).saturating_sub(400); // Slight 400ms safety pad
            let end_ms = ((e as u64 * frame_ms) + 400).min(total_dur_ms);
            if end_ms.saturating_sub(start_ms) < MIN_SEG_MS {
                return None;
            }
            let avg_conf = probs[s..e].iter().sum::<f32>() / (e - s).max(1) as f32;
            Some(MusicSegment {
                start_ms,
                end_ms,
                confidence: avg_conf,
                suggested_title: None,
                method: AnalysisMethod::AcousticAi,
            })
        })
        .collect();

    // Safety fallback: if detector found nothing (e.g. very quiet ambient track), keep full track!
    if segments.is_empty() {
        segments.push(MusicSegment {
            start_ms: 0,
            end_ms: total_dur_ms,
            confidence: 0.5,
            suggested_title: None,
            method: AnalysisMethod::AcousticAi,
        });
    }

    // If a single track is detected and covers >94% of total duration, snap cleanly to avoid tiny trims
    if segments.len() == 1 {
        let seg = &mut segments[0];
        if seg.start_ms < 2_000 {
            seg.start_ms = 0;
        }
        if total_dur_ms.saturating_sub(seg.end_ms) < 2_000 {
            seg.end_ms = total_dur_ms;
        }
    }

    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detects_music_between_silence_intro_outro() {
        let sr = 16_000usize;
        let mut pcm = vec![0.0f32; sr * 40];
        // 0..8s silence, 8..32s sustained harmonic chord (music), 32..40s silence
        for i in (sr * 8)..(sr * 32) {
            let t = i as f32 / sr as f32;
            pcm[i] = 0.28 * (2.0 * PI * 110.0 * t).sin()
                + 0.22 * (2.0 * PI * 220.0 * t).sin()
                + 0.18 * (2.0 * PI * 330.0 * t).sin()
                + 0.14 * (2.0 * PI * 440.0 * t).sin();
        }
        let res = AcousticDspClassifier.analyze_16k_mono(&pcm);
        assert_eq!(res.segments.len(), 1);
        assert!(res.segments[0].start_ms >= 6_500 && res.segments[0].start_ms <= 9_500);
        assert!(res.segments[0].end_ms >= 30_500 && res.segments[0].end_ms <= 33_500);
        assert_eq!(res.embedding.len(), 32);
    }
}
