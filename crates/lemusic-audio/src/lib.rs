pub mod decoder;
pub mod dsp;
pub mod engine;

pub use decoder::{
    compute_waveform_peaks, decode_audio_bytes, downsample_to_16k_mono, estimate_integrated_lufs,
    DecodedAudio,
};
pub use dsp::{compute_loudness_gain, compute_spectrum_bins, TenBandEq};
pub use engine::AudioEngine;
