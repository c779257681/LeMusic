use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lemusic_domain::{
    AudioOutputBackend, AudioOutputMode, AudioStreamHandle, DomainResult, EqSettings,
};
use parking_lot::Mutex;

use crate::decoder::DecodedAudio;
use crate::dsp::{compute_loudness_gain, compute_spectrum_bins, soft_limit, TenBandEq};

struct PlaybackState {
    audio: Arc<DecodedAudio>,
    cursor_frame: f64,
    trim_start_frame: usize,
    trim_end_frame: usize,
    volume: f32,
    speed: f32,
    loudness_gain: f32,
    loudness_enabled: bool,
    fade_frames: usize,
    paused: bool,
    finished: bool,
    eq: TenBandEq,
    spectrum_ring: Vec<f32>,
}

/// Pure-Rust OS-agnostic audio player engine (injects AudioOutputBackend Trait)
pub struct AudioEngine {
    backend: Arc<dyn AudioOutputBackend>,
    stream: Mutex<Option<Box<dyn AudioStreamHandle>>>,
    state: Arc<Mutex<Option<PlaybackState>>>,
    ended_flag: Arc<AtomicBool>,
    volume: Mutex<f32>,
    speed: Mutex<f32>,
    eq_settings: Mutex<EqSettings>,
    loudness_enabled: Mutex<bool>,
    crossfade_ms: Mutex<u32>,
    output_mode: Mutex<AudioOutputMode>,
    output_device: Mutex<Option<String>>,
}

impl AudioEngine {
    pub fn new(backend: Arc<dyn AudioOutputBackend>) -> Self {
        Self {
            backend,
            stream: Mutex::new(None),
            state: Arc::new(Mutex::new(None)),
            ended_flag: Arc::new(AtomicBool::new(false)),
            volume: Mutex::new(0.85),
            speed: Mutex::new(1.0),
            eq_settings: Mutex::new(EqSettings::default()),
            loudness_enabled: Mutex::new(true),
            crossfade_ms: Mutex::new(600),
            output_mode: Mutex::new(AudioOutputMode::Shared),
            output_device: Mutex::new(None),
        }
    }

    pub fn load_and_play(
        &self,
        audio: Arc<DecodedAudio>,
        trim_start_ms: u64,
        trim_end_ms: u64,
        auto_trim: bool,
    ) -> DomainResult<()> {
        self.stop();

        let sr = audio.sample_rate;
        let ch = audio.channels as usize;
        let total_frames = audio.samples.len() / ch;

        let start_frame = if auto_trim {
            ((trim_start_ms as u128 * sr as u128) / 1000) as usize
        } else {
            0
        }
        .min(total_frames.saturating_sub(1));

        let end_frame = if auto_trim && trim_end_ms > trim_start_ms {
            (((trim_end_ms as u128 * sr as u128) / 1000) as usize).min(total_frames)
        } else {
            total_frames
        };

        let vol = *self.volume.lock();
        let spd = *self.speed.lock();
        let eq_cfg = self.eq_settings.lock().clone();
        let loud_on = *self.loudness_enabled.lock();
        let cf_ms = *self.crossfade_ms.lock();
        let fade_frames = ((cf_ms as u64 * sr as u64) / 1000) as usize;
        let loudness_gain = compute_loudness_gain(audio.loudness_lufs, loud_on);

        let pb = PlaybackState {
            audio: Arc::clone(&audio),
            cursor_frame: start_frame as f64,
            trim_start_frame: start_frame,
            trim_end_frame: end_frame,
            volume: vol,
            speed: spd,
            loudness_gain,
            loudness_enabled: loud_on,
            fade_frames,
            paused: false,
            finished: false,
            eq: TenBandEq::new(sr, ch, &eq_cfg),
            spectrum_ring: vec![0.0; 512],
        };

        *self.state.lock() = Some(pb);
        self.ended_flag.store(false, Ordering::SeqCst);

        let shared_state = Arc::clone(&self.state);
        let ended = Arc::clone(&self.ended_flag);
        let out_mode = *self.output_mode.lock();
        let out_dev = self.output_device.lock().clone();

        let handle = self.backend.start_stream(
            sr,
            audio.channels,
            out_mode,
            out_dev.as_deref(),
            Box::new(move |out_buf: &mut [f32]| {
                let mut guard = shared_state.lock();
                let Some(st) = guard.as_mut() else {
                    out_buf.fill(0.0);
                    return;
                };
                if st.paused || st.finished {
                    out_buf.fill(0.0);
                    return;
                }

                let ch_cnt = st.audio.channels as usize;
                let samples = &st.audio.samples;
                let total_f = samples.len() / ch_cnt;
                let end_f = st.trim_end_frame.min(total_f);
                let start_f = st.trim_start_frame.min(end_f);
                let out_frames = out_buf.len() / ch_cnt;

                let mut spec_idx = 0usize;
                for frame_i in 0..out_frames {
                    let f_pos = st.cursor_frame;
                    let idx0 = f_pos as usize;
                    if idx0 >= end_f {
                        st.finished = true;
                        ended.store(true, Ordering::SeqCst);
                        for rem in (frame_i * ch_cnt)..out_buf.len() {
                            out_buf[rem] = 0.0;
                        }
                        break;
                    }
                    let idx1 = (idx0 + 1).min(total_f.saturating_sub(1));
                    let frac = (f_pos - idx0 as f64) as f32;

                    // Gentle crossfade envelope at trim boundaries
                    let mut env = 1.0f32;
                    if st.fade_frames > 0 {
                        let since_start = idx0.saturating_sub(start_f);
                        if since_start < st.fade_frames {
                            env = (since_start as f32 / st.fade_frames as f32).clamp(0.0, 1.0);
                        }
                        let until_end = end_f.saturating_sub(idx0);
                        if until_end < st.fade_frames {
                            env = env.min((until_end as f32 / st.fade_frames as f32).clamp(0.0, 1.0));
                        }
                    }

                    let gain = st.volume * st.loudness_gain * env;
                    let mut mono_sum = 0.0f32;
                    for c in 0..ch_cnt {
                        let s0 = samples[idx0 * ch_cnt + c];
                        let s1 = samples[idx1 * ch_cnt + c];
                        let interp = s0 + (s1 - s0) * frac;
                        let eqed = st.eq.process_sample(c, interp);
                        let final_s = soft_limit(eqed * gain);
                        out_buf[frame_i * ch_cnt + c] = final_s;
                        mono_sum += final_s;
                    }

                    if spec_idx < st.spectrum_ring.len() {
                        st.spectrum_ring[spec_idx] = mono_sum / ch_cnt as f32;
                        spec_idx += 1;
                    }

                    st.cursor_frame += st.speed as f64;
                }
            }),
        )?;

        handle.play()?;
        *self.stream.lock() = Some(handle);
        Ok(())
    }

    pub fn pause(&self) {
        if let Some(st) = self.state.lock().as_mut() {
            st.paused = true;
        }
    }

    pub fn resume(&self) {
        if let Some(st) = self.state.lock().as_mut() {
            st.paused = false;
        }
    }

    pub fn stop(&self) {
        *self.stream.lock() = None;
        *self.state.lock() = None;
        self.ended_flag.store(false, Ordering::SeqCst);
    }

    pub fn seek_ms(&self, position_ms: u64) {
        if let Some(st) = self.state.lock().as_mut() {
            let sr = st.audio.sample_rate as u128;
            let total_frames = st.audio.samples.len() / st.audio.channels as usize;
            let target = ((position_ms as u128 * sr) / 1000) as usize;
            st.cursor_frame = target.min(total_frames.saturating_sub(1)) as f64;
            st.finished = false;
            self.ended_flag.store(false, Ordering::SeqCst);
        }
    }

    pub fn update_trim_bounds(&self, trim_start_ms: u64, trim_end_ms: u64, auto_trim: bool) {
        if let Some(st) = self.state.lock().as_mut() {
            let sr = st.audio.sample_rate as u128;
            let total_frames = st.audio.samples.len() / st.audio.channels as usize;
            let start_f = if auto_trim {
                ((trim_start_ms as u128 * sr) / 1000) as usize
            } else {
                0
            }
            .min(total_frames.saturating_sub(1));
            let end_f = if auto_trim && trim_end_ms > trim_start_ms {
                (((trim_end_ms as u128 * sr) / 1000) as usize).min(total_frames)
            } else {
                total_frames
            };
            st.trim_start_frame = start_f;
            st.trim_end_frame = end_f;
            if auto_trim && (st.cursor_frame as usize) < start_f {
                st.cursor_frame = start_f as f64;
            }
        }
    }

    pub fn set_volume(&self, volume: f32) {
        let v = volume.clamp(0.0, 1.0);
        *self.volume.lock() = v;
        if let Some(st) = self.state.lock().as_mut() {
            st.volume = v;
        }
    }

    pub fn set_speed(&self, speed: f32) {
        let s = speed.clamp(0.5, 2.0);
        *self.speed.lock() = s;
        if let Some(st) = self.state.lock().as_mut() {
            st.speed = s;
        }
    }

    pub fn set_eq(&self, eq: EqSettings) {
        *self.eq_settings.lock() = eq.clone();
        if let Some(st) = self.state.lock().as_mut() {
            let sr = st.audio.sample_rate;
            st.eq.update(sr, &eq);
        }
    }

    pub fn set_loudness_norm(&self, enabled: bool) {
        *self.loudness_enabled.lock() = enabled;
        if let Some(st) = self.state.lock().as_mut() {
            st.loudness_enabled = enabled;
            st.loudness_gain = compute_loudness_gain(st.audio.loudness_lufs, enabled);
        }
    }

    pub fn set_crossfade_ms(&self, ms: u32) {
        *self.crossfade_ms.lock() = ms.min(5000);
    }

    pub fn set_output_config(&self, mode: AudioOutputMode, device: Option<String>) {
        *self.output_mode.lock() = mode;
        *self.output_device.lock() = device;
    }

    pub fn position_ms(&self) -> u64 {
        let guard = self.state.lock();
        if let Some(st) = guard.as_ref() {
            ((st.cursor_frame as u128 * 1000) / st.audio.sample_rate as u128) as u64
        } else {
            0
        }
    }

    pub fn duration_ms(&self) -> u64 {
        let guard = self.state.lock();
        guard.as_ref().map(|st| st.audio.duration_ms).unwrap_or(0)
    }

    pub fn take_ended_flag(&self) -> bool {
        self.ended_flag.swap(false, Ordering::SeqCst)
    }

    pub fn latest_spectrum(&self, bins: usize) -> Vec<f32> {
        let ring = {
            let guard = self.state.lock();
            match guard.as_ref() {
                Some(st) if !st.paused && !st.finished => st.spectrum_ring.clone(),
                _ => return vec![0.0; bins],
            }
        };
        compute_spectrum_bins(&ring, bins)
    }
}
