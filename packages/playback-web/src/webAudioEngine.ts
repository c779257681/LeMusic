import type {
  AppSettings,
  CoreTransport,
  EqSettings,
  PlaybackStatus,
  PlayerSnapshot,
  PlayEventType,
  QualityTier,
  RepeatMode,
  Track,
} from "@lemusic/core-sdk";

const EQ_FREQS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const VOL_STORAGE_KEY = "lemusic_web_volume";
const MODE_STORAGE_KEY = "lemusic_web_repeat_mode";

export interface WebPlaybackCallbacks {
  onSnapshot(snapshot: PlayerSnapshot): void;
  onSpectrum(bins: number[]): void;
  onToast(level: string, message: string): void;
}

function parseActiveLyric(
  raw: string | null,
  posMs: number,
  trimStartMs: number,
  offsetMs: number
): string | null {
  if (!raw) return null;
  const adj = Math.max(0, posMs - trimStartMs + offsetMs);
  const re = /\[(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]/g;
  let bestTime = -1;
  let bestText: string | null = null;
  for (const row of raw.split(/\r?\n/)) {
    const text = row.replace(re, "").trim();
    if (!text) continue;
    re.lastIndex = 0;
    let m: RegExpExecArray | null;
    while ((m = re.exec(row)) !== null) {
      const min = parseInt(m[1], 10);
      const sec = parseInt(m[2], 10);
      const fracStr = m[3] || "0";
      const frac =
        parseInt(fracStr, 10) *
        (fracStr.length === 1 ? 100 : fracStr.length === 2 ? 10 : 1);
      const t = (min * 60 + sec) * 1000 + frac;
      if (t <= adj && t >= bestTime) {
        bestTime = t;
        bestText = text;
      }
    }
  }
  return bestText;
}

function isMobileBrowser(): boolean {
  if (typeof navigator === "undefined") return false;
  return /Android|iPhone|iPad|iPod|Mobile/i.test(navigator.userAgent);
}

function isIosSafari(): boolean {
  if (typeof navigator === "undefined") return false;
  return /iPhone|iPad|iPod/i.test(navigator.userAgent);
}

/**
 * Independent Web / Mobile HTML5 Audio playback engine.
 * - Uses HTMLAudioElement consuming HTTP 206 Range streams (preserves mobile lock-screen/background audio).
 * - Automatically negotiates FLAC vs 192K AAC compatibility (iOS Safari safe).
 * - Applies AI Auto-Trim (trim_start_ms / trim_end_ms), Media Session API, and optional Web Audio EQ/FFT.
 * - Reports real accumulated listen duration back to Core SQLite so recommendations stay unified.
 */
export class WebAudioPlaybackEngine {
  private readonly audio: HTMLAudioElement;
  private readonly transport: CoreTransport;
  private readonly callbacks: WebPlaybackCallbacks;

  private queue: Track[] = [];
  private currentIndex: number | null = null;
  private status: PlaybackStatus = "stopped";
  private volume = 0.85;
  private speed = 1.0;
  private repeatMode: RepeatMode = "list_loop";
  private activeQuality: QualityTier | null = null;
  private availableQualities: QualityTier[] = [];
  private qualityOverride: QualityTier | null = null;
  private loudnessNormEnabled = true;
  private autoTrimEnabled = true;
  private crossfadeMs = 600;
  private eq: EqSettings = {
    enabled: false,
    preset_name: "默认平坦",
    gains_db: Array(10).fill(0),
  };
  private waveformPeaks: number[] = [];
  private isPrivateFm = false;
  private currentFromSearch = false;
  private preResolvingWorkKey: string | null = null;

  // Listen duration tracking (immune to progress bar seeking / OS sleep spikes)
  private accumulatedListenMs = 0;
  private lastListenTs: number | null = null;
  private loadSeq = 0;
  private trimEndTriggered = false;
  private appliedStartTrim = false;
  private tickTimer: number | null = null;

  // Optional Web Audio API DSP graph (attached lazily; bypassed on mobile unless EQ enabled)
  private audioCtx: AudioContext | null = null;
  private sourceNode: MediaElementAudioSourceNode | null = null;
  private eqNodes: BiquadFilterNode[] = [];
  private gainNode: GainNode | null = null;
  private analyser: AnalyserNode | null = null;
  private freqBuf: Uint8Array<ArrayBuffer> | null = null;

  constructor(transport: CoreTransport, callbacks: WebPlaybackCallbacks) {
    this.transport = transport;
    this.callbacks = callbacks;
    this.audio = new Audio();
    this.audio.preload = "auto";
    this.audio.crossOrigin = "use-credentials";

    const rawVol = localStorage.getItem(VOL_STORAGE_KEY);
    if (rawVol !== null) {
      const savedVol = Number(rawVol);
      if (Number.isFinite(savedVol) && savedVol >= 0 && savedVol <= 1) {
        this.volume = savedVol;
      }
    }
    const savedMode = localStorage.getItem(MODE_STORAGE_KEY) as RepeatMode | null;
    if (
      savedMode &&
      ["list_loop", "single_loop", "shuffle", "sequential"].includes(savedMode)
    ) {
      this.repeatMode = savedMode;
    }
    this.audio.volume = this.volume;

    this.bindAudioEvents();
    this.bindMediaSession();
    this.tickTimer = window.setInterval(() => this.onTick(), 150);
  }

  destroy() {
    if (this.tickTimer !== null) {
      clearInterval(this.tickTimer);
      this.tickTimer = null;
    }
    this.audio.pause();
    this.audio.removeAttribute("src");
    this.audio.load();
    this.audioCtx?.close().catch(() => {});
  }

  applySettings(settings: AppSettings) {
    this.loudnessNormEnabled = settings.loudness_norm_enabled;
    this.autoTrimEnabled = settings.auto_trim_enabled;
    this.crossfadeMs = settings.crossfade_ms;
    this.eq = {
      enabled: settings.eq.enabled,
      preset_name: settings.eq.preset_name,
      gains_db: [...settings.eq.gains_db],
    };
    this.syncDspGraph();
    this.emitSnapshot();
  }

  getSnapshot(): PlayerSnapshot {
    const cur = this.currentTrack();
    const posMs = this.positionMs();
    const durMs = this.durationMs();
    const lyricLine = cur
      ? parseActiveLyric(cur.lyric_content, posMs, cur.trim_start_ms, cur.lyric_offset_ms)
      : null;

    return {
      status: this.status,
      current_track: cur,
      queue: [...this.queue],
      current_index: this.currentIndex,
      position_ms: posMs,
      duration_ms: durMs,
      volume: this.volume,
      speed: this.speed,
      repeat_mode: this.repeatMode,
      active_quality: this.activeQuality,
      available_qualities: [...this.availableQualities],
      loudness_norm_enabled: this.loudnessNormEnabled,
      auto_trim_enabled: this.autoTrimEnabled,
      crossfade_ms: this.crossfadeMs,
      eq: { ...this.eq, gains_db: [...this.eq.gains_db] },
      waveform_peaks: [...this.waveformPeaks],
      current_lyric_line: lyricLine,
    };
  }

  applyUpdatedTrack(updated: Track) {
    let touched = false;
    for (let i = 0; i < this.queue.length; i++) {
      if (this.queue[i].id === updated.id) {
        this.queue[i] = { ...this.queue[i], ...updated };
        touched = true;
      }
    }
    if (touched) {
      this.updateMediaSessionMetadata();
      this.syncLoudnessGain();
      this.emitSnapshot();
    }
  }

  updateTrackLikeState(trackId: string, liked: boolean) {
    let touched = false;
    for (const q of this.queue) {
      if (q.id === trackId) {
        q.is_liked = liked;
        touched = true;
      }
    }
    if (touched) this.emitSnapshot();
  }

  async playTrack(track: Track, replaceQueue: Track[] | null, isSearch = false) {
    this.reportPreviousIfNeeded();
    this.isPrivateFm = false;

    if (replaceQueue && replaceQueue.length > 0) {
      this.queue = replaceQueue.map((t) => ({ ...t }));
      const idx = this.queue.findIndex((t) => t.id === track.id);
      this.currentIndex = idx >= 0 ? idx : 0;
    } else {
      const existing = this.queue.findIndex((t) => t.id === track.id);
      if (existing >= 0) {
        this.currentIndex = existing;
      } else {
        this.queue.push({ ...track });
        this.currentIndex = this.queue.length - 1;
      }
    }

    // Do NOT report SearchPlay at 0ms; settle ONLY after >= 30s & >= 50% effective listen!
    this.currentFromSearch = isSearch;
    await this.loadAndPlayIndex(this.currentIndex);
  }

  async playQueueIndex(index: number) {
    if (index < 0 || index >= this.queue.length) return;
    this.reportPreviousIfNeeded();
    await this.loadAndPlayIndex(index);
  }

  async startPrivateFm() {
    this.reportPreviousIfNeeded();
    const recs = await this.transport.nextFmTracks(5, null, []);
    if (recs.length === 0) {
      this.callbacks.onToast("warning", "暂未拉取到可用推荐歌曲，请稍后重试");
      return;
    }
    this.isPrivateFm = true;
    this.queue = recs.map((r) => ({ ...r.track }));
    this.currentIndex = 0;
    this.callbacks.onToast("success", "私人漫游 FM 已开启");
    await this.loadAndPlayIndex(0);
  }

  async togglePlayPause() {
    if (this.status === "playing") {
      this.pause();
    } else if (this.status === "paused") {
      await this.resume();
    } else if (this.currentIndex !== null && this.queue[this.currentIndex]) {
      await this.loadAndPlayIndex(this.currentIndex);
    }
  }

  pause() {
    this.flushListenElapsed();
    this.audio.pause();
    if (this.status === "playing") {
      this.status = "paused";
      this.lastListenTs = null;
      this.updateMediaSessionState();
      this.emitSnapshot();
    }
  }

  async resume() {
    if (!this.audio.src && this.currentIndex !== null) {
      await this.loadAndPlayIndex(this.currentIndex);
      return;
    }
    this.maybeAttachDspGraph();
    if (this.audioCtx?.state === "suspended") {
      await this.audioCtx.resume().catch(() => {});
    }
    try {
      await this.audio.play();
      this.status = "playing";
      this.lastListenTs = performance.now();
      this.updateMediaSessionState();
      this.emitSnapshot();
    } catch (err) {
      if ((err as Error)?.name === "NotAllowedError") {
        this.callbacks.onToast("info", "浏览器限制自动播放，请再次点击播放键");
      } else {
        this.callbacks.onToast("error", `播放失败：${String(err)}`);
      }
      this.status = "paused";
      this.emitSnapshot();
    }
  }

  stop() {
    this.reportPreviousIfNeeded();
    this.audio.pause();
    this.audio.currentTime = 0;
    this.status = "stopped";
    this.lastListenTs = null;
    this.updateMediaSessionState();
    this.emitSnapshot();
  }

  async nextTrack(manual = true) {
    if (manual) {
      this.reportPreviousIfNeeded();
    }
    if (this.queue.length === 0) return;
    const curIdx = this.currentIndex ?? 0;
    const cur = this.queue[curIdx];

    if (this.isPrivateFm && cur) {
      const remaining = this.queue.length - curIdx - 1;
      if (manual || remaining <= 2) {
        const seed = manual ? null : cur.bvid;
        const excludeIds = this.queue.slice(Math.max(0, curIdx - 12), curIdx + 1).map((t) => t.id);
        try {
          const recs = await this.transport.nextFmTracks(5, seed, excludeIds);
          this.queue = [...this.queue.slice(0, curIdx + 1), ...recs.map((r) => ({ ...r.track }))];
        } catch {
          // keep existing tail if network hiccups
        }
      }
      if (curIdx + 1 < this.queue.length) {
        await this.loadAndPlayIndex(curIdx + 1);
      } else {
        this.stop();
        this.callbacks.onToast("info", "暂时没有更多符合偏好的曲目");
      }
      return;
    }

    const len = this.queue.length;
    let nextIdx: number | null;
    if (this.repeatMode === "shuffle" && len > 1) {
      const cand = Math.floor(Math.random() * len);
      nextIdx = cand === curIdx ? (curIdx + 1) % len : cand;
    } else if (this.repeatMode === "sequential" && !manual && curIdx + 1 >= len) {
      nextIdx = null;
    } else {
      nextIdx = (curIdx + 1) % len;
    }

    if (nextIdx !== null) {
      await this.loadAndPlayIndex(nextIdx);
    } else {
      this.stop();
    }
  }

  async prevTrack() {
    this.reportPreviousIfNeeded();
    if (this.queue.length === 0) return;
    const curIdx = this.currentIndex ?? 0;
    const prevIdx = curIdx === 0 ? this.queue.length - 1 : curIdx - 1;
    await this.loadAndPlayIndex(prevIdx);
  }

  seek(positionMs: number) {
    if (!Number.isFinite(this.audio.duration) || this.audio.duration <= 0) return;
    const clampedSec = Math.max(0, Math.min(this.audio.duration, positionMs / 1000));
    this.audio.currentTime = clampedSec;
    this.trimEndTriggered = false;
    this.updateMediaSessionPosition();
    this.emitSnapshot();
  }

  setVolume(vol: number) {
    this.volume = Math.max(0, Math.min(1, vol));
    this.audio.volume = this.volume;
    localStorage.setItem(VOL_STORAGE_KEY, String(this.volume));
    this.emitSnapshot();
  }

  setSpeed(speed: number) {
    this.speed = Math.max(0.5, Math.min(2.0, speed));
    this.audio.playbackRate = this.speed;
    this.updateMediaSessionPosition();
    this.emitSnapshot();
  }

  setRepeatMode(mode: RepeatMode) {
    this.repeatMode = mode;
    localStorage.setItem(MODE_STORAGE_KEY, mode);
    this.emitSnapshot();
  }

  async setQualityOverride(quality: QualityTier) {
    this.qualityOverride = quality;
    if (this.currentIndex !== null) {
      const resumeMs = this.positionMs();
      await this.loadAndPlayIndex(this.currentIndex, resumeMs);
    }
  }

  setEq(eq: EqSettings) {
    this.eq = { ...eq, gains_db: [...eq.gains_db] };
    this.syncDspGraph();
    this.emitSnapshot();
  }

  enqueueNext(track: Track) {
    const insertAt =
      this.currentIndex !== null ? Math.min(this.currentIndex + 1, this.queue.length) : this.queue.length;
    this.queue.splice(insertAt, 0, { ...track });
    this.callbacks.onToast("success", "已添加到下一首播放");
    this.emitSnapshot();
  }

  removeFromQueue(index: number) {
    if (index < 0 || index >= this.queue.length) return;
    this.queue.splice(index, 1);
    if (this.currentIndex !== null) {
      if (index < this.currentIndex) {
        this.currentIndex -= 1;
      } else if (index === this.currentIndex) {
        if (this.queue.length === 0) {
          this.currentIndex = null;
          this.stop();
          return;
        }
        this.currentIndex = Math.min(index, this.queue.length - 1);
      }
    }
    this.emitSnapshot();
  }

  clearQueue() {
    this.audio.pause();
    this.audio.removeAttribute("src");
    this.audio.load();
    this.queue = [];
    this.currentIndex = null;
    this.status = "stopped";
    this.isPrivateFm = false;
    this.accumulatedListenMs = 0;
    this.lastListenTs = null;
    this.emitSnapshot();
  }

  private currentTrack(): Track | null {
    if (this.currentIndex === null) return null;
    return this.queue[this.currentIndex] ?? null;
  }

  private positionMs(): number {
    return Number.isFinite(this.audio.currentTime)
      ? Math.max(0, Math.floor(this.audio.currentTime * 1000))
      : 0;
  }

  private durationMs(): number {
    const audioDur =
      Number.isFinite(this.audio.duration) && this.audio.duration > 0
        ? Math.floor(this.audio.duration * 1000)
        : 0;
    const trackDur = this.currentTrack()?.total_dur_ms ?? 0;
    return Math.max(audioDur, trackDur);
  }

  private canBrowserPlayFlac(): boolean {
    if (isIosSafari()) return false;
    return this.audio.canPlayType("audio/flac") !== "";
  }

  private async loadAndPlayIndex(index: number, startAtMs?: number) {
    const track = this.queue[index];
    if (!track) return;

    const seq = ++this.loadSeq;
    this.currentIndex = index;
    this.status = "loading";
    this.accumulatedListenMs = 0;
    this.lastListenTs = null;
    this.trimEndTriggered = false;
    this.appliedStartTrim = false;
    this.emitSnapshot();

    try {
      let playable = track;
      if (!playable.bvid && playable.source_id.startsWith("work:")) {
        const workKey = playable.source_id.slice("work:".length);
        const resolved = await this.transport.resolveSearchSource({
          work_key: workKey,
          title: playable.title,
          artist: playable.artist,
          album: playable.album,
          reference_duration_ms: playable.total_dur_ms > 0 ? playable.total_dur_ms : null,
          allow_covers: false,
          force_refresh: false,
        });
        if (seq !== this.loadSeq) return;
        if (!resolved.selected) {
          this.status = "stopped";
          this.callbacks.onToast(
            "warning",
            `暂未找到《${playable.title}》的匹配原版音源，可点击“切换音源”或切至 B 站直搜`
          );
          this.emitSnapshot();
          return;
        }
        if (resolved.confidence === "medium") {
          this.callbacks.onToast(
            "info",
            `已为《${playable.title}》匹配可用版本，可在更多菜单切换音源`
          );
        }
        playable = resolved.selected;
        this.queue[index] = { ...playable };
      }

      const prepared = await this.transport.prepareTrackAudio(
        playable,
        this.qualityOverride,
        this.canBrowserPlayFlac()
      );
      if (seq !== this.loadSeq) return;

      this.queue[index] = { ...prepared.track };
      this.activeQuality = prepared.quality;
      this.availableQualities = prepared.available_qualities;
      this.waveformPeaks = prepared.waveform_peaks;

      this.syncLoudnessGain();
      this.updateMediaSessionMetadata();

      this.audio.src = prepared.stream_url;
      this.audio.playbackRate = this.speed;
      this.audio.volume = this.volume;

      if (startAtMs !== undefined && startAtMs > 0) {
        this.appliedStartTrim = true;
        this.audio.addEventListener(
          "loadedmetadata",
          () => {
            if (seq === this.loadSeq) {
              this.audio.currentTime = startAtMs / 1000;
            }
          },
          { once: true }
        );
      }

      this.maybeAttachDspGraph();
      if (this.audioCtx?.state === "suspended") {
        await this.audioCtx.resume().catch(() => {});
      }

      await this.audio.play();
      if (seq !== this.loadSeq) return;
      this.status = "playing";
      this.lastListenTs = performance.now();
      this.updateMediaSessionState();
      this.emitSnapshot();
    } catch (err) {
      if (seq !== this.loadSeq) return;
      if ((err as Error)?.name === "NotAllowedError") {
        this.status = "paused";
        this.callbacks.onToast("info", "请轻点播放按钮开始播放");
      } else {
        this.status = "stopped";
        this.callbacks.onToast("error", `加载音频失败：${String(err)}`);
      }
      this.emitSnapshot();
    }
  }

  private bindAudioEvents() {
    this.audio.addEventListener("loadedmetadata", () => {
      const cur = this.currentTrack();
      if (
        cur &&
        !this.appliedStartTrim &&
        this.autoTrimEnabled &&
        cur.trim_start_ms > 500
      ) {
        this.appliedStartTrim = true;
        this.audio.currentTime = cur.trim_start_ms / 1000;
      }
      this.updateMediaSessionPosition();
      this.emitSnapshot();
    });

    this.audio.addEventListener("playing", () => {
      this.status = "playing";
      this.lastListenTs = performance.now();
      this.updateMediaSessionState();
      this.emitSnapshot();
    });

    this.audio.addEventListener("waiting", () => {
      this.flushListenElapsed();
      this.status = "loading";
      this.emitSnapshot();
    });

    this.audio.addEventListener("pause", () => {
      this.flushListenElapsed();
      if (this.status === "playing" || this.status === "loading") {
        this.status = "paused";
      }
      this.lastListenTs = null;
      this.updateMediaSessionState();
      this.emitSnapshot();
    });

    this.audio.addEventListener("ended", () => {
      void this.handleTrackEnded();
    });

    this.audio.addEventListener("error", () => {
      if (!this.currentTrack()) return;
      this.flushListenElapsed();
      this.status = "stopped";
      this.callbacks.onToast("error", "音频流播放异常，请重试或切换下一首");
      this.emitSnapshot();
    });
  }

  private async handleTrackEnded() {
    this.flushListenElapsed();
    const cur = this.currentTrack();
    if (cur) {
      const eff = Math.max(1, (cur.trim_end_ms || cur.total_dur_ms || this.durationMs()) - cur.trim_start_ms);
      const listened = Math.min(this.accumulatedListenMs, eff);
      const rate = Math.min(1, Math.max(0, listened / eff));
      const eventType: PlayEventType =
        this.repeatMode === "single_loop" && rate >= 0.5 ? "repeat" : "complete";
      const fromSearch = this.currentFromSearch;
      this.currentFromSearch = false;
      this.accumulatedListenMs = 0;
      this.lastListenTs = null;
      void this.transport
        .reportPlaybackEvent({
          track: cur,
          listen_ms: listened,
          completion_rate: Math.max(rate, 0.95),
          event_type: eventType,
        })
        .catch(() => {});
      if (fromSearch && listened >= 30_000 && rate >= 0.5) {
        void this.transport
          .reportPlaybackEvent({
            track: cur,
            listen_ms: listened,
            completion_rate: Math.max(rate, 0.95),
            event_type: "search_play",
          })
          .catch(() => {});
      }
    }

    if (this.repeatMode === "single_loop" && this.currentIndex !== null) {
      await this.loadAndPlayIndex(this.currentIndex);
    } else {
      await this.nextTrack(false);
    }
  }

  private flushListenElapsed() {
    if (this.status === "playing" && this.lastListenTs !== null) {
      const now = performance.now();
      const raw = Math.max(0, now - this.lastListenTs);
      const capped = Math.min(raw, 2000);
      this.accumulatedListenMs += Math.round(capped * this.speed);
      this.lastListenTs = now;
    } else {
      this.lastListenTs = null;
    }
  }

  private reportPreviousIfNeeded() {
    this.flushListenElapsed();
    const cur = this.currentTrack();
    if (!cur || this.status === "stopped" || this.status === "loading") return;
    if (this.accumulatedListenMs < 500) return;

    const eff = Math.max(1, (cur.trim_end_ms || cur.total_dur_ms || this.durationMs()) - cur.trim_start_ms);
    const listened = Math.min(this.accumulatedListenMs, eff);
    const rate = Math.min(1, Math.max(0, listened / eff));
    const fromSearch = this.currentFromSearch;
    this.currentFromSearch = false;
    this.accumulatedListenMs = 0;
    this.lastListenTs = null;

    void this.transport
      .reportPlaybackEvent({
        track: cur,
        listen_ms: listened,
        completion_rate: rate,
        event_type: rate < 0.5 ? "skip" : "complete",
      })
      .catch(() => {});
    if (fromSearch && listened >= 30_000 && rate >= 0.5) {
      void this.transport
        .reportPlaybackEvent({
          track: cur,
          listen_ms: listened,
          completion_rate: rate,
          event_type: "search_play",
        })
        .catch(() => {});
    }
  }

  private onTick() {
    if (this.status !== "playing") return;
    this.flushListenElapsed();

    const cur = this.currentTrack();
    const posMs = this.positionMs();
    if (
      cur &&
      this.autoTrimEnabled &&
      !this.trimEndTriggered &&
      cur.trim_end_ms > cur.trim_start_ms + 2000 &&
      cur.total_dur_ms > 0 &&
      cur.trim_end_ms + 500 < cur.total_dur_ms &&
      posMs >= cur.trim_end_ms
    ) {
      this.trimEndTriggered = true;
      void this.handleTrackEnded();
      return;
    }

    // Pre-resolve ONLY the single next LazyPending catalog track 15s before end (zero burst!)
    if (cur && this.currentIndex !== null) {
      const endTarget =
        this.autoTrimEnabled && cur.trim_end_ms > cur.trim_start_ms
          ? cur.trim_end_ms
          : this.durationMs();
      if (endTarget > 20_000 && endTarget - posMs <= 15_000) {
        const nextIdx = this.currentIndex + 1;
        const nextTrack = this.queue[nextIdx];
        if (
          nextTrack &&
          !nextTrack.bvid &&
          nextTrack.source_id.startsWith("work:") &&
          this.preResolvingWorkKey !== nextTrack.source_id
        ) {
          this.preResolvingWorkKey = nextTrack.source_id;
          const workKey = nextTrack.source_id.slice("work:".length);
          void this.transport
            .resolveSearchSource({
              work_key: workKey,
              title: nextTrack.title,
              artist: nextTrack.artist,
              album: nextTrack.album,
              reference_duration_ms: nextTrack.total_dur_ms > 0 ? nextTrack.total_dur_ms : null,
              allow_covers: false,
              force_refresh: false,
            })
            .then((res) => {
              if (res.selected && this.queue[nextIdx]?.source_id === nextTrack.source_id) {
                this.queue[nextIdx] = { ...res.selected };
              }
            })
            .catch(() => {})
            .finally(() => {
              if (this.preResolvingWorkKey === nextTrack.source_id) {
                this.preResolvingWorkKey = null;
              }
            });
        }
      }
    }

    if (this.analyser && this.freqBuf) {
      this.analyser.getByteFrequencyData(this.freqBuf);
      const bins: number[] = [];
      const count = 28;
      const step = Math.max(1, Math.floor(this.freqBuf.length / count));
      for (let i = 0; i < count; i++) {
        bins.push((this.freqBuf[i * step] ?? 0) / 255);
      }
      this.callbacks.onSpectrum(bins);
    }

    this.emitSnapshot();
  }

  private maybeAttachDspGraph() {
    if (this.audioCtx) return;
    // On mobile, keep pure <audio> pipeline unless EQ is explicitly enabled (avoids lock-screen AudioContext suspension)
    if (isMobileBrowser() && !this.eq.enabled) return;
    if (typeof window === "undefined") return;
    const AudioCtx =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;

    try {
      const ctx = new AudioCtx();
      const source = ctx.createMediaElementSource(this.audio);
      const filters = EQ_FREQS.map((freq, idx) => {
        const f = ctx.createBiquadFilter();
        f.type = idx === 0 ? "lowshelf" : idx === EQ_FREQS.length - 1 ? "highshelf" : "peaking";
        f.frequency.value = freq;
        f.Q.value = 1.2;
        f.gain.value = this.eq.enabled ? this.eq.gains_db[idx] ?? 0 : 0;
        return f;
      });
      const gain = ctx.createGain();
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 128;
      analyser.smoothingTimeConstant = 0.78;

      let prev: AudioNode = source;
      for (const f of filters) {
        prev.connect(f);
        prev = f;
      }
      prev.connect(gain);
      gain.connect(analyser);
      analyser.connect(ctx.destination);

      this.audioCtx = ctx;
      this.sourceNode = source;
      this.eqNodes = filters;
      this.gainNode = gain;
      this.analyser = analyser;
      this.freqBuf = new Uint8Array(analyser.frequencyBinCount);
      this.syncLoudnessGain();
    } catch {
      // Fallback safely to native <audio> output
    }
  }

  private syncDspGraph() {
    if (this.eq.enabled && !this.audioCtx) {
      this.maybeAttachDspGraph();
    }
    for (let i = 0; i < this.eqNodes.length; i++) {
      this.eqNodes[i].gain.value = this.eq.enabled ? this.eq.gains_db[i] ?? 0 : 0;
    }
    this.syncLoudnessGain();
  }

  private syncLoudnessGain() {
    if (!this.gainNode) return;
    const lufs = this.currentTrack()?.loudness_lufs;
    if (!this.loudnessNormEnabled || lufs == null || !Number.isFinite(lufs)) {
      this.gainNode.gain.value = 1.0;
      return;
    }
    const deltaDb = Math.max(-12, Math.min(6, -14 - lufs));
    this.gainNode.gain.value = Math.pow(10, deltaDb / 20);
  }

  private bindMediaSession() {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    const ms = navigator.mediaSession;
    const safeHandle = (action: MediaSessionAction, fn: MediaSessionActionHandler) => {
      try {
        ms.setActionHandler(action, fn);
      } catch {
        // unsupported action in this browser
      }
    };
    safeHandle("play", () => void this.resume());
    safeHandle("pause", () => this.pause());
    safeHandle("previoustrack", () => void this.prevTrack());
    safeHandle("nexttrack", () => void this.nextTrack(true));
    safeHandle("seekto", (details) => {
      if (details.seekTime != null) {
        this.seek(details.seekTime * 1000);
      }
    });
  }

  private updateMediaSessionMetadata() {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    const cur = this.currentTrack();
    if (!cur || typeof MediaMetadata === "undefined") return;
    const cover = this.transport.resolveProxyCoverUrl
      ? this.transport.resolveProxyCoverUrl(cur.cover_url)
      : this.transport.resolveCoverUrl(cur.cover_url);
    navigator.mediaSession.metadata = new MediaMetadata({
      title: cur.title,
      artist: cur.artist,
      album: cur.album || "LeMusic",
      artwork: cover ? [{ src: cover, sizes: "512x512" }] : [],
    });
  }

  private updateMediaSessionState() {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    navigator.mediaSession.playbackState =
      this.status === "playing" ? "playing" : this.status === "paused" ? "paused" : "none";
    this.updateMediaSessionPosition();
  }

  private updateMediaSessionPosition() {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    if (typeof navigator.mediaSession.setPositionState !== "function") return;
    const durSec = this.durationMs() / 1000;
    const posSec = Math.min(durSec, this.positionMs() / 1000);
    if (durSec > 0 && Number.isFinite(durSec) && Number.isFinite(posSec)) {
      try {
        navigator.mediaSession.setPositionState({
          duration: durSec,
          playbackRate: this.speed,
          position: posSec,
        });
      } catch {
        // ignore out-of-range position state
      }
    }
  }

  private emitSnapshot() {
    this.callbacks.onSnapshot(this.getSnapshot());
  }
}
