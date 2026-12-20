use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use lemusic_domain::{
    AudioDeviceInfo, AudioOutputBackend, AudioOutputMode, AudioStreamHandle, DomainError,
    DomainResult,
};

struct CpalStreamWrapper {
    stream: Stream,
}

// SAFETY: cpal::Stream on Windows WASAPI is owned by one controller behind a Mutex
unsafe impl Send for CpalStreamWrapper {}

impl AudioStreamHandle for CpalStreamWrapper {
    fn play(&self) -> DomainResult<()> {
        self.stream
            .play()
            .map_err(|e| DomainError::Audio(format!("启动 WASAPI 音频流失败: {e}")))
    }

    fn pause(&self) -> DomainResult<()> {
        self.stream
            .pause()
            .map_err(|e| DomainError::Audio(format!("暂停 WASAPI 音频流失败: {e}")))
    }
}

/// Windows WASAPI AudioOutputBackend with automatic sample-rate / channel adaptation
pub struct WindowsWasapiBackend;

impl WindowsWasapiBackend {
    fn pick_device(&self, preferred_name: Option<&str>) -> DomainResult<Device> {
        let host = cpal::default_host();
        if let Some(target) = preferred_name.filter(|s| !s.trim().is_empty()) {
            if let Ok(devs) = host.output_devices() {
                for d in devs {
                    if let Ok(name) = d.name() {
                        if name == target {
                            return Ok(d);
                        }
                    }
                }
            }
        }
        host.default_output_device()
            .ok_or_else(|| DomainError::Audio("未检测到可用的 Windows 音频输出设备".into()))
    }
}

impl AudioOutputBackend for WindowsWasapiBackend {
    fn list_devices(&self) -> DomainResult<Vec<AudioDeviceInfo>> {
        let host = cpal::default_host();
        let default_name = host
            .default_output_device()
            .and_then(|d| d.name().ok())
            .unwrap_or_default();
        let mut out = Vec::new();
        if let Ok(devs) = host.output_devices() {
            for d in devs {
                if let Ok(name) = d.name() {
                    out.push(AudioDeviceInfo {
                        id: name.clone(),
                        is_default: name == default_name,
                        name,
                    });
                }
            }
        }
        Ok(out)
    }

    fn start_stream(
        &self,
        src_rate: u32,
        src_channels: u16,
        _mode: AudioOutputMode,
        device_name: Option<&str>,
        mut producer: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> DomainResult<Box<dyn AudioStreamHandle>> {
        let device = self.pick_device(device_name)?;
        let default_cfg = device
            .default_output_config()
            .map_err(|e| DomainError::Audio(format!("获取默认 WASAPI 配置失败: {e}")))?;

        let out_rate = default_cfg.sample_rate().0;
        let out_channels = default_cfg.channels() as usize;
        let in_channels = src_channels.max(1) as usize;
        let sample_format = default_cfg.sample_format();
        let stream_cfg: StreamConfig = default_cfg.into();

        // Real-time linear resampler state so 44.1kHz / 48kHz / 96kHz sources play pitch-accurately on any Windows device
        let ratio = src_rate as f64 / out_rate as f64;
        let mut src_buf: Vec<f32> = Vec::new();
        let mut src_pos_frames: f64 = 0.0;

        let mut render_f32 = move |out: &mut [f32]| {
            let out_frames = out.len() / out_channels;
            if src_rate == out_rate && in_channels == out_channels {
                producer(out);
                return;
            }

            let needed_src_frames = ((out_frames as f64) * ratio).ceil() as usize + 4;
            let available_frames = src_buf.len() / in_channels;
            let current_int = src_pos_frames.floor() as usize;

            if available_frames.saturating_sub(current_int) < needed_src_frames {
                // Compact consumed samples
                if current_int > 0 {
                    let drop_samples = (current_int * in_channels).min(src_buf.len());
                    src_buf.drain(0..drop_samples);
                    src_pos_frames -= current_int as f64;
                }
                let pull_frames = (needed_src_frames * 2).max(1024);
                let old_len = src_buf.len();
                src_buf.resize(old_len + pull_frames * in_channels, 0.0);
                producer(&mut src_buf[old_len..]);
            }

            let avail_f = src_buf.len() / in_channels;
            for f in 0..out_frames {
                let i0 = (src_pos_frames.floor() as usize).min(avail_f.saturating_sub(1));
                let i1 = (i0 + 1).min(avail_f.saturating_sub(1));
                let frac = (src_pos_frames - src_pos_frames.floor()) as f32;

                for oc in 0..out_channels {
                    let ic = oc.min(in_channels - 1);
                    let s0 = src_buf[i0 * in_channels + ic];
                    let s1 = src_buf[i1 * in_channels + ic];
                    out[f * out_channels + oc] = s0 + (s1 - s0) * frac;
                }
                src_pos_frames += ratio;
            }
        };

        let err_fn = |err| tracing::error!("WASAPI 音频回调异常: {err}");

        let stream = match sample_format {
            SampleFormat::F32 => device
                .build_output_stream(&stream_cfg, move |data: &mut [f32], _| render_f32(data), err_fn, None)
                .map_err(|e| DomainError::Audio(e.to_string()))?,
            SampleFormat::I16 => {
                let mut tmp = Vec::new();
                device
                    .build_output_stream(
                        &stream_cfg,
                        move |data: &mut [i16], _| {
                            tmp.resize(data.len(), 0.0);
                            render_f32(&mut tmp);
                            for (dst, &src) in data.iter_mut().zip(tmp.iter()) {
                                *dst = (src.clamp(-1.0, 1.0) * 32767.0) as i16;
                            }
                        },
                        err_fn,
                        None,
                    )
                    .map_err(|e| DomainError::Audio(e.to_string()))?
            }
            SampleFormat::U16 => {
                let mut tmp = Vec::new();
                device
                    .build_output_stream(
                        &stream_cfg,
                        move |data: &mut [u16], _| {
                            tmp.resize(data.len(), 0.0);
                            render_f32(&mut tmp);
                            for (dst, &src) in data.iter_mut().zip(tmp.iter()) {
                                *dst = ((src.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16;
                            }
                        },
                        err_fn,
                        None,
                    )
                    .map_err(|e| DomainError::Audio(e.to_string()))?
            }
            other => {
                return Err(DomainError::Audio(format!(
                    "不支持的 WASAPI 采样格式: {other:?}"
                )));
            }
        };

        Ok(Box::new(CpalStreamWrapper { stream }))
    }
}
