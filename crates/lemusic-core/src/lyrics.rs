use super::*;
use lemusic_ai::{AiLyricsVerifyInput, LyricsVerifyCandidate};
use lemusic_provider::lyrics::{match_lyrics, search_lyric_candidates, timed};

impl LeMusicCore {
    pub(super) fn spawn_lyrics(self: &Arc<Self>, track: Track, force: bool) {
        if !force
            && track
                .lyric_content
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        {
            return;
        }
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let Some(content) = core.resolve_lyrics(&track).await else {
                return;
            };
            if core.storage.save_lyrics(&track, &content).unwrap_or(false) {
                {
                    let mut pb = core.playback.lock();
                    for item in &mut pb.queue {
                        if item.id == track.id
                            && item.title == track.title
                            && item.artist == track.artist
                        {
                            item.lyric_content = Some(content.clone());
                        }
                    }
                }
                core.emit_snapshot();
                core.emit(CoreEvent::LibraryChanged);
            }
        });
    }

    async fn resolve_lyrics(&self, t: &Track) -> Option<String> {
        let client = self.provider.public_client();
        let end = if t.trim_end_ms > t.trim_start_ms {
            t.trim_end_ms
        } else {
            t.total_dur_ms
        };
        let ms = end.saturating_sub(t.trim_start_ms);
        let original = if t.id.contains(":seg") {
            &t.title
        } else {
            &t.origin_title
        };
        let artist =
            if !t.is_user_edited && !original.to_lowercase().contains(&t.artist.to_lowercase()) {
                ""
            } else {
                &t.artist
            };
        let mut found = match_lyrics(client, &t.title, artist, original, ms).await;
        if found.is_none() && !t.is_user_edited && !artist.is_empty() && original.contains(" - ") {
            found = match_lyrics(client, artist, &t.title, original, ms).await;
        }
        // AI Task 3 (lyrics_verify): Verify ambiguous/missing/untimed lyrics across all 4 sources
        let needs_ai_verify = found.is_none()
            || artist.is_empty()
            || found.as_deref().is_some_and(|s| !timed(s));
        if needs_ai_verify {
            if let Some(ai) = self.active_ai() {
                let cands = search_lyric_candidates(client, &t.title, artist, original, ms).await;
                if !cands.is_empty() {
                    let best_rule = cands[0].rule_score;
                    let gap = cands
                        .get(1)
                        .map(|c| best_rule.saturating_sub(c.rule_score))
                        .unwrap_or(100);
                    let lv_input = AiLyricsVerifyInput {
                        title: t.title.clone(),
                        artist: artist.to_string(),
                        origin_title: original.to_string(),
                        duration_sec: ms / 1000,
                        candidates: cands
                            .iter()
                            .enumerate()
                            .map(|(i, c)| LyricsVerifyCandidate {
                                index: i,
                                source: c.source.to_string(),
                                title: c.title.clone(),
                                artist: c.artist.clone(),
                                duration_sec: c.duration_sec,
                                rule_score: c.rule_score,
                                is_synced: c.is_synced,
                                preview: c.content.chars().take(180).collect(),
                            })
                            .collect(),
                    };
                    let force_verify = found.is_none();
                    if let Some(ver) = ai
                        .verify_lyrics(&lv_input, best_rule, gap, force_verify)
                        .await
                    {
                        if let Some(idx) = ver.selected_index {
                            if let Some(picked) = cands.get(idx) {
                                found = Some(picked.content.clone());
                            }
                        } else if ver.confidence >= 0.7 {
                            // AI explicitly determined none of the candidates match this track
                            found = None;
                        }
                    }
                }
            }
        }
        if t.lyric_offset_ms != 0 && found.as_deref().is_some_and(timed) {
            return found;
        }
        if let (Some(bvid), Some(cid)) = (&t.bvid, t.cid) {
            if let Some(sub) = self
                .provider
                .lyric_subtitles(bvid, cid, t.trim_start_ms, end)
                .await
            {
                if let Some(lrc) = found.as_deref().filter(|s| timed(s)) {
                    return align(lrc, &sub).or(found);
                }
                return Some(sub);
            }
        }
        if found.is_some() {
            return found;
        }
        let key = std::env::var("LEMUSIC_ACOUSTID_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let model =
            std::env::var_os("LEMUSIC_WHISPER_MODEL").filter(|p| std::path::Path::new(p).is_file());
        if (key.is_none() && model.is_none()) || !(10_000..=900_000).contains(&ms) {
            return None;
        }
        let audio = {
            let pb = self.playback.lock();
            if pb.queue.get(pb.current_index?)?.id != t.id {
                return None;
            }
            pb.current_decoded.clone()?
        };
        let start = t.trim_start_ms;
        let wav = tokio::task::spawn_blocking(move || {
            let pcm = lemusic_audio::downsample_to_16k_mono(&audio);
            let samples = pcm.get((start as usize) * 16..((end as usize) * 16).min(pcm.len()))?;
            Some(wave(samples))
        })
        .await
        .ok()??;
        if let Some(key) = key {
            if let Some(out) = run_tool("LEMUSIC_FPCALC", &["-json", "-"], wav.clone(), 20).await {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&out) {
                    if let Some(fp) = v["fingerprint"].as_str() {
                        if let Ok(Some((name, singer, _))) =
                            lemusic_provider::lookup_acoustid(client, ms / 1000, fp, Some(&key))
                                .await
                        {
                            if let Some(raw) =
                                match_lyrics(client, &name, &singer, original, ms).await
                            {
                                return Some(raw);
                            }
                        }
                    }
                }
            }
        }
        let model = model?;
        let _permit = TRANSCRIBE.try_acquire().ok()?;
        let output = run_tool(
            "LEMUSIC_WHISPER_CLI",
            &["-m", model.to_str()?, "-l", "auto", "-np", "-f", "-"],
            wav,
            180,
        )
        .await?;
        transcript(&output)
    }
}

static TRANSCRIBE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

// Optional local tools receive only PCM for the selected song through stdin.
async fn run_tool(var: &str, args: &[&str], wav: Vec<u8>, secs: u64) -> Option<String> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    let path = std::path::PathBuf::from(std::env::var_os(var)?);
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    let mut cmd = tokio::process::Command::new(path);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let output = tokio::time::timeout(Duration::from_secs(secs), async move {
        let send = async move {
            let _ = input.write_all(&wav).await;
        };
        tokio::join!(send, child.wait_with_output()).1
    })
    .await
    .ok()?
    .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn wave(pcm: &[f32]) -> Vec<u8> {
    let size = pcm.len() as u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + size).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend(16000u32.to_le_bytes());
    b.extend(32000u32.to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend(size.to_le_bytes());
    for &sample in pcm {
        b.extend(((sample.clamp(-1., 1.) * 32767.) as i16).to_le_bytes())
    }
    b
}

fn transcript(raw: &str) -> Option<String> {
    let lines = raw
        .lines()
        .filter_map(|line| {
            let (range, words) = line.trim().strip_prefix('[')?.split_once(']')?;
            let (start, _) = range.split_once(" --> ")?;
            let (h, rest) = start.split_once(':')?;
            let (m, sec) = rest.split_once(':')?;
            let min = h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?;
            let text = words.trim();
            if text.is_empty() || text.starts_with(['[', '(']) {
                return None;
            }
            Some(format!("[{min:02}:{sec}]【AI 转录】{text}"))
        })
        .collect::<Vec<_>>();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

// Fit an offset and tempo only when several unique lines agree across the song.
fn align(raw: &str, sub: &str) -> Option<String> {
    let lyrics = lemusic_recognizer::parse_lrc(raw);
    let captions = lemusic_recognizer::parse_lrc(sub);
    let unique = |lines: &[lemusic_recognizer::LyricLine]| {
        let mut index = HashMap::new();
        for line in lines {
            let key: String = line
                .text
                .split(" / ")
                .next()?
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            if key.chars().count() >= 4 {
                index
                    .entry(key)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(line.time_ms as f64));
            }
        }
        Some(index)
    };
    let map = unique(&captions)?;
    let mut pairs: Vec<_> = unique(&lyrics)?
        .into_iter()
        .filter_map(|(k, v)| Some((v?, (*map.get(&k)?)?)))
        .collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    if pairs.len() < 4 {
        return None;
    }
    let (x, y) = pairs[0];
    let (last, finish) = *pairs.last()?;
    if last - x < 30000. {
        return None;
    }
    let rate = (finish - y) / (last - x);
    let shift = y - rate * x;
    if !(0.75..=1.35).contains(&rate)
        || shift.abs() > 30000.
        || pairs
            .iter()
            .filter(|(a, b)| (a * rate + shift - b).abs() < 800.)
            .count()
            * 5
            < pairs.len() * 4
    {
        return None;
    }
    Some(
        lyrics
            .iter()
            .map(|line| {
                let at = (line.time_ms as f64 * rate + shift).round() as u64;
                format!(
                    "[{:02}:{:02}.{:03}]{}",
                    at / 60000,
                    at / 1000 % 60,
                    at % 1000,
                    line.text
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aligns_only_consistent_anchors() {
        let raw = "[00:01]第一句歌词\n[00:12]第二句歌词\n[00:24]第三句歌词\n[00:36]第四句歌词";
        let sub = "[00:04]第一句歌词\n[00:15]第二句歌词\n[00:27]第三句歌词\n[00:39]第四句歌词";
        assert!(align(raw, sub).unwrap().starts_with("[00:04.000]"));
        assert!(align(raw, &sub.replace("00:15", "00:23")).is_none());
    }
    #[test]
    fn local_audio_and_timestamps() {
        let b = wave(&[0., 1., -1.]);
        assert_eq!(&b[36..40], b"data");
        assert_eq!(b.len(), 50);
        assert_eq!(
            transcript("[00:01:05.100 --> 00:01:09.000] 歌词").as_deref(),
            Some("[01:05.100]【AI 转录】歌词")
        );
        assert!(transcript("[00:00:00.000 --> 00:01:00.000] [Music]").is_none());
    }
}
