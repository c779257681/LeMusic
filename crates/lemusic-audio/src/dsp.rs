use std::f32::consts::PI;

use lemusic_domain::EqSettings;
use rustfft::{num_complex::Complex, FftPlanner};

const EQ_FREQS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn peaking(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.05 || freq >= sample_rate * 0.48 {
            return Self::identity();
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let alpha = w0.sin() / (2.0 * q);
        let cos_w0 = w0.cos();

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// 10-band stereo peaking equalizer (pure Rust, zero OS coupling)
pub struct TenBandEq {
    enabled: bool,
    filters: Vec<[Biquad; 10]>,
}

impl TenBandEq {
    pub fn new(sample_rate: u32, channels: usize, settings: &EqSettings) -> Self {
        let mut eq = Self {
            enabled: settings.enabled,
            filters: vec![[Biquad::identity(); 10]; channels.max(1)],
        };
        eq.update(sample_rate, settings);
        eq
    }

    pub fn update(&mut self, sample_rate: u32, settings: &EqSettings) {
        self.enabled = settings.enabled;
        for ch_filters in &mut self.filters {
            for (i, &freq) in EQ_FREQS.iter().enumerate() {
                let gain = settings.gains_db[i].clamp(-12.0, 12.0);
                let mut f = Biquad::peaking(sample_rate as f32, freq, 1.4, gain);
                // Keep state smooth
                f.z1 = ch_filters[i].z1;
                f.z2 = ch_filters[i].z2;
                ch_filters[i] = f;
            }
        }
    }

    #[inline]
    pub fn process_sample(&mut self, channel: usize, mut s: f32) -> f32 {
        if !self.enabled {
            return s;
        }
        if let Some(chain) = self.filters.get_mut(channel) {
            for f in chain.iter_mut() {
                s = f.process(s);
            }
        }
        s
    }
}

/// Compute target linear loudness gain toward -14.0 LUFS with safe limiter headroom
pub fn compute_loudness_gain(loudness_lufs: f64, enabled: bool) -> f32 {
    if !enabled {
        return 1.0;
    }
    let delta_db = (-14.0 - loudness_lufs).clamp(-10.0, 10.0);
    10.0f64.powf(delta_db / 20.0) as f32
}

/// Soft clipper limiter to prevent harsh distortion after EQ / ReplayGain
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    if x.abs() <= 0.92 {
        x
    } else {
        x.signum() * (0.92 + 0.08 * ((x.abs() - 0.92) / 0.08).tanh())
    }
}

/// Real-time 32-bin logarithmic spectrum analyzer for immersive player canvas
pub fn compute_spectrum_bins(samples: &[f32], num_bins: usize) -> Vec<f32> {
    let n = 512usize;
    if samples.len() < n || num_bins == 0 {
        return vec![0.0; num_bins];
    }

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut buffer: Vec<Complex<f32>> = samples[..n]
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            // Hann window
            let w = 0.5 * (1.0 - (2.0 * PI * i as f32 / (n - 1) as f32).cos());
            Complex::new(s * w, 0.0)
        })
        .collect();
    fft.process(&mut buffer);

    let half = n / 2;
    let mut bins = Vec::with_capacity(num_bins);
    for b in 0..num_bins {
        let start = ((b as f32 / num_bins as f32).powf(1.8) * (half - 1) as f32) as usize;
        let end = ((((b + 1) as f32 / num_bins as f32).powf(1.8) * (half - 1) as f32) as usize)
            .max(start + 1)
            .min(half);
        let mut mag_sum = 0.0f32;
        for c in &buffer[start..end] {
            mag_sum += c.norm();
        }
        let avg = mag_sum / (end - start) as f32;
        let db = (20.0 * (avg / (n as f32 * 0.25) + 1e-6).log10() + 60.0) / 60.0;
        bins.push(db.clamp(0.0, 1.0));
    }
    bins
}
