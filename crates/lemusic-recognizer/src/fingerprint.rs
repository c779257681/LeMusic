use std::f32::consts::PI;

use rustfft::{num_complex::Complex, FftPlanner};

/// Compute a compact perceptual sub-band acoustic fingerprint over the core music segment
/// (enables zero-dependency local duplicate detection across different Bilibili uploaders)
pub fn compute_perceptual_fingerprint(pcm_16k: &[f32], start_ms: u64, end_ms: u64) -> String {
    const SR: usize = 16_000;
    let start_idx = ((start_ms as usize * SR) / 1000).min(pcm_16k.len());
    let end_idx = ((end_ms as usize * SR) / 1000).min(pcm_16k.len());
    if end_idx <= start_idx + SR * 4 {
        return String::new();
    }

    // Take a 15-second core slice near 30% into the music segment (typically chorus / main theme)
    let seg_len = end_idx - start_idx;
    let core_start = start_idx + (seg_len / 4);
    let core_end = (core_start + SR * 15).min(end_idx);
    let slice = &pcm_16k[core_start..core_end];

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(1024);
    let hann: Vec<f32> = (0..1024)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / 1023.0).cos()))
        .collect();

    let mut prev_bands = [0.0f32; 16];
    let mut bits = Vec::new();
    let hop = 4096usize;
    let mut pos = 0usize;
    let mut first = true;

    while pos + 1024 <= slice.len() {
        let mut buf: Vec<Complex<f32>> = (0..1024)
            .map(|k| Complex::new(slice[pos + k] * hann[k], 0.0))
            .collect();
        fft.process(&mut buf);

        let mut bands = [0.0f32; 16];
        for b in 0..16 {
            let s = ((b as f32 / 16.0).powf(1.6) * 480.0) as usize + 2;
            let e = ((((b + 1) as f32 / 16.0).powf(1.6) * 480.0) as usize + 2)
                .max(s + 1)
                .min(512);
            bands[b] = buf[s..e].iter().map(|c| c.norm_sqr()).sum();
        }

        if !first {
            let mut word = 0u16;
            for b in 0..15 {
                let d_cur = bands[b + 1] - bands[b];
                let d_prev = prev_bands[b + 1] - prev_bands[b];
                if d_cur - d_prev > 0.0 {
                    word |= 1 << b;
                }
            }
            bits.extend_from_slice(&word.to_le_bytes());
        }
        prev_bands = bands;
        first = false;
        pos += hop;
    }

    format!("{:x}", md5::compute(&bits))
}

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

/// Parse standard LRC synced lyrics
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let re = regex::Regex::new(r"\[(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]").unwrap();
    let mut lines = Vec::new();

    for raw_line in raw.lines() {
        let text = re.replace_all(raw_line, "").trim().to_string();
        if text.is_empty() {
            continue;
        }
        for cap in re.captures_iter(raw_line) {
            let min: u64 = cap[1].parse().unwrap_or(0);
            let sec: u64 = cap[2].parse().unwrap_or(0);
            let frac_ms: u64 = cap
                .get(3)
                .map(|m| {
                    let s = m.as_str();
                    let v: u64 = s.parse().unwrap_or(0);
                    match s.len() {
                        1 => v * 100,
                        2 => v * 10,
                        _ => v,
                    }
                })
                .unwrap_or(0);
            lines.push(LyricLine {
                time_ms: (min * 60 + sec) * 1000 + frac_ms,
                text: text.clone(),
            });
        }
    }

    lines.sort_by_key(|l| l.time_ms);
    lines
}

/// Resolve active lyric line at playback `position_ms`, automatically compensating `trim_start_ms` + user offset!
pub fn active_lyric_line(
    raw_lrc: &str,
    position_ms: u64,
    trim_start_ms: u64,
    user_offset_ms: i64,
) -> Option<String> {
    let lines = parse_lrc(raw_lrc);
    if lines.is_empty() {
        return None;
    }
    let adjusted = (position_ms as i64 - trim_start_ms as i64 + user_offset_ms).max(0) as u64;
    let mut current: Option<&LyricLine> = None;
    for l in &lines {
        if l.time_ms <= adjusted {
            current = Some(l);
        } else {
            break;
        }
    }
    current.map(|l| l.text.clone())
}
