pub mod acoustic;
pub mod fingerprint;
pub mod timeline;
pub mod title_cleaner;

use lemusic_audio::{downsample_to_16k_mono, DecodedAudio};
use lemusic_domain::{AnalysisMethod, MusicSegment, RecognitionResult};

pub use acoustic::{AcousticAnalysisOutput, AcousticDspClassifier, MusicClassifierBackend};
pub use fingerprint::{active_lyric_line, compute_perceptual_fingerprint, parse_lrc, LyricLine};
pub use timeline::{filter_music_chapters, parse_timeline_text};
pub use title_cleaner::clean_bili_title;

pub struct MusicRecognizer {
    backend: Box<dyn MusicClassifierBackend>,
}

impl Default for MusicRecognizer {
    fn default() -> Self {
        Self {
            backend: Box::new(AcousticDspClassifier),
        }
    }
}

impl MusicRecognizer {
    pub fn with_backend(backend: Box<dyn MusicClassifierBackend>) -> Self {
        Self { backend }
    }

    /// Run complete client-side automatic music recognition pipeline:
    /// L1 (Bilibili Chapters / Description / Top Comments) -> L2 (Local Acoustic DSP / ONNX)
    /// + Audio Style Embedding + Title Cleaning + Perceptual Fingerprint
    pub fn recognize(
        &self,
        source_id: &str,
        origin_title: &str,
        uploader: &str,
        description: &str,
        chapters: Vec<MusicSegment>,
        top_comments: &[String],
        decoded: Option<&DecodedAudio>,
        total_dur_ms: u64,
    ) -> RecognitionResult {
        let (cleaned_title, cleaned_artist) = clean_bili_title(origin_title, uploader);

        // L1a: Official Bilibili Chapters
        let mut l1_segments = filter_music_chapters(chapters);
        let mut method = AnalysisMethod::Chapter;

        // L1b: Video Description Timeline
        if l1_segments.is_empty() {
            l1_segments = parse_timeline_text(description, total_dur_ms, AnalysisMethod::Description);
            method = AnalysisMethod::Description;
        }

        // L1c: Top Comments Timeline ("空降指挥部")
        if l1_segments.is_empty() {
            for c in top_comments {
                let parsed = parse_timeline_text(c, total_dur_ms, AnalysisMethod::Comment);
                if !parsed.is_empty() {
                    l1_segments = parsed;
                    method = AnalysisMethod::Comment;
                    break;
                }
            }
        }

        // L2: Run local acoustic analyzer on 16kHz mono PCM for both segmentation & 32-dim embedding
        let (l2_out, chromaprint, loudness_lufs, waveform_peaks) = if let Some(audio) = decoded {
            let pcm_16k = downsample_to_16k_mono(audio);
            let out = self.backend.analyze_16k_mono(&pcm_16k);
            let (s_ms, e_ms) = if let Some(first) = l1_segments.first().or_else(|| out.segments.first()) {
                (first.start_ms, first.end_ms)
            } else {
                (0, audio.duration_ms)
            };
            let fp = compute_perceptual_fingerprint(&pcm_16k, s_ms, e_ms);
            (
                Some(out),
                if fp.is_empty() { None } else { Some(fp) },
                Some(audio.loudness_lufs),
                audio.waveform_peaks.clone(),
            )
        } else {
            (None, None, None, vec![])
        };

        let (final_segments, final_method, embedding) = if !l1_segments.is_empty() {
            (
                l1_segments,
                method,
                l2_out.map(|o| o.embedding),
            )
        } else if let Some(out) = l2_out {
            (out.segments, out.method, Some(out.embedding))
        } else {
            (
                vec![MusicSegment {
                    start_ms: 0,
                    end_ms: total_dur_ms,
                    confidence: 0.5,
                    suggested_title: None,
                    method: AnalysisMethod::AcousticAi,
                }],
                AnalysisMethod::AcousticAi,
                None,
            )
        };

        RecognitionResult {
            source_id: source_id.to_string(),
            method: final_method,
            segments: final_segments,
            cleaned_title,
            cleaned_artist,
            album: None,
            chromaprint,
            audio_embedding: embedding,
            loudness_lufs,
            lyric_content: None,
            waveform_peaks,
        }
    }
}
