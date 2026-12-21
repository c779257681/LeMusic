import { defineStore } from "pinia";
import { ref } from "vue";
import {
  AuthRequiredError,
  type AppCommand,
  type AppSettings,
  type AudioDeviceInfo,
  type AuthState,
  type BiliFavFolder,
  type CacheStats,
  type ImportJob,
  type ImportJobItem,
  type LanServerStatus,
  type PlayerMode,
  type PlayerSnapshot,
  type Playlist,
  type PlaylistDetail,
  type RecognitionResult,
  type RecommendationFeedbackEntry,
  type RecommendationItem,
  type ServerHealth,
  type TasteProfileSummary,
  type Track,
  type UnlistenFn,
} from "@lemusic/core-sdk";
import { WebAudioPlaybackEngine } from "@lemusic/playback-web";
import { getShell, getTransport } from "./runtime";

export type MainView =
  | "recommend"
  | "music_hall"
  | "library"
  | "search"
  | "playlist"
  | "recent"
  | "import"
  | "settings";

export interface ToastItem {
  id: number;
  level: string;
  message: string;
}

const LOCAL_PLAYBACK_COMMANDS = new Set<AppCommand["type"]>([
  "play_track",
  "play_queue_index",
  "toggle_play_pause",
  "pause",
  "resume",
  "stop",
  "next_track",
  "prev_track",
  "seek",
  "set_volume",
  "set_speed",
  "set_repeat_mode",
  "set_quality_override",
  "set_eq",
  "enqueue_next",
  "remove_from_queue",
  "clear_queue",
  "play_search_result",
  "start_private_fm",
]);

export const useAppStore = defineStore("app", () => {
  // Navigation & Responsive UI
  const activeView = ref<MainView>("recommend");
  const activePlaylistId = ref<string>("system:liked");
  const isDark = ref(false);
  const viewportWidth = ref(typeof window !== "undefined" ? window.innerWidth : 1280);

  // Overlays & Modals
  const showImmersive = ref(false);
  const showDrawer = ref(false);
  const drawerTab = ref<"queue" | "ai">("queue");
  const showQrModal = ref(false);
  const showNewPlaylistModal = ref(false);
  const desktopLyricVisible = ref(false);
  const pipLyricActive = ref(false);
  const actionSheetTrack = ref<{ track: Track; playlistId?: string; showDislike?: boolean } | null>(null);

  // Web Auth & Multi-mode Playback
  const serverHealth = ref<ServerHealth | null>(null);
  const needsAccessLogin = ref(false);
  const playerMode = ref<PlayerMode>("native");
  const lanServerStatus = ref<LanServerStatus | null>(null);

  // Core Reactive State
  const snapshot = ref<PlayerSnapshot>({
    status: "stopped",
    current_track: null,
    queue: [],
    current_index: null,
    position_ms: 0,
    duration_ms: 0,
    volume: 0.85,
    speed: 1.0,
    repeat_mode: "list_loop",
    active_quality: null,
    available_qualities: [],
    loudness_norm_enabled: true,
    auto_trim_enabled: true,
    crossfade_ms: 600,
    eq: { enabled: false, preset_name: "默认平坦", gains_db: Array(10).fill(0) },
    waveform_peaks: [],
    current_lyric_line: null,
  });

  const spectrumBins = ref<number[]>(Array(28).fill(0));
  const lastRecognition = ref<RecognitionResult | null>(null);
  const authState = ref<AuthState>({ status: "logged_out" });
  const biliFavs = ref<BiliFavFolder[]>([]);
  const playlists = ref<Playlist[]>([]);
  const currentPlaylistDetail = ref<PlaylistDetail | null>(null);
  const recommendations = ref<RecommendationItem[]>([]);
  const feedbackHistory = ref<RecommendationFeedbackEntry[]>([]);
  const rankingTracks = ref<Track[]>([]);
  const rankingRid = ref<number>(3);
  const searchQuery = ref("");
  const searchMusicOnly = ref(true);
  const searchResults = ref<Track[]>([]);
  const recentTracks = ref<Track[]>([]);
  const tasteSummary = ref<TasteProfileSummary | null>(null);
  const importJobs = ref<ImportJob[]>([]);
  const activeImportJobId = ref<string | null>(null);
  const activeImportItems = ref<ImportJobItem[]>([]);
  const settings = ref<AppSettings | null>(null);
  const audioDevices = ref<AudioDeviceInfo[]>([]);
  const cacheStats = ref<CacheStats | null>(null);

  const loadingSearch = ref(false);
  const loadingRecs = ref(false);
  const loadingRanking = ref(false);
  const toasts = ref<ToastItem[]>([]);
  let toastSeq = 0;

  let webEngine: WebAudioPlaybackEngine | null = null;
  let unsubscribeEvents: UnlistenFn | null = null;

  function ensureWebEngine(): WebAudioPlaybackEngine {
    if (!webEngine) {
      webEngine = new WebAudioPlaybackEngine(getTransport(), {
        onSnapshot(snap) {
          if (playerMode.value === "web") {
            snapshot.value = snap;
          }
        },
        onSpectrum(bins) {
          if (playerMode.value === "web") {
            spectrumBins.value = bins;
          }
        },
        onToast(level, message) {
          pushToast(level, message);
        },
      });
    }
    return webEngine;
  }

  function pushToast(level: string, message: string) {
    const id = ++toastSeq;
    toasts.value.push({ id, level, message });
    window.setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id);
    }, 3400);
  }

  function applyTheme(dark: boolean) {
    isDark.value = dark;
    document.documentElement.classList.toggle("dark", dark);
  }

  function resolveCover(rawUrl: string | null | undefined): string {
    if (!rawUrl) return "";
    return getTransport().resolveCoverUrl(rawUrl);
  }

  function handleError(err: unknown) {
    if (err instanceof AuthRequiredError) {
      needsAccessLogin.value = true;
      return;
    }
    pushToast("error", err instanceof Error ? err.message : String(err));
  }

  async function dispatch(cmd: AppCommand) {
    const transport = getTransport();
    try {
      // Mode B: Web local browser playback handles playback commands locally via WebAudioPlaybackEngine
      if (playerMode.value === "web" && LOCAL_PLAYBACK_COMMANDS.has(cmd.type)) {
        const engine = ensureWebEngine();
        switch (cmd.type) {
          case "play_track":
            await engine.playTrack(cmd.payload.track, cmd.payload.replace_queue, false);
            return;
          case "play_search_result":
            await engine.playTrack(cmd.payload.track, cmd.payload.replace_queue, true);
            return;
          case "play_queue_index":
            await engine.playQueueIndex(cmd.payload.index);
            return;
          case "toggle_play_pause":
            await engine.togglePlayPause();
            return;
          case "pause":
            engine.pause();
            return;
          case "resume":
            await engine.resume();
            return;
          case "stop":
            engine.stop();
            return;
          case "next_track":
            await engine.nextTrack(true);
            return;
          case "prev_track":
            await engine.prevTrack();
            return;
          case "seek":
            engine.seek(cmd.payload.position_ms);
            return;
          case "set_volume":
            engine.setVolume(cmd.payload.volume);
            return;
          case "set_speed":
            engine.setSpeed(cmd.payload.speed);
            return;
          case "set_repeat_mode":
            engine.setRepeatMode(cmd.payload.mode);
            return;
          case "set_quality_override":
            await engine.setQualityOverride(cmd.payload.quality);
            return;
          case "set_eq":
            engine.setEq(cmd.payload.eq);
            return;
          case "enqueue_next":
            engine.enqueueNext(cmd.payload.track);
            return;
          case "remove_from_queue":
            engine.removeFromQueue(cmd.payload.index);
            return;
          case "clear_queue":
            engine.clearQueue();
            return;
          case "start_private_fm":
            await engine.startPrivateFm();
            return;
        }
      }

      // Mode C: Remote control forwards playback commands to desktop host
      if (
        playerMode.value === "remote" &&
        LOCAL_PLAYBACK_COMMANDS.has(cmd.type) &&
        transport.dispatchRemoteCommand
      ) {
        await transport.dispatchRemoteCommand(cmd);
        return;
      }

      // Shared domain commands (playlists, likes, AI trim/metadata, import, settings, Bili auth)
      await transport.dispatch(cmd);

      if (playerMode.value === "web") {
        if (cmd.type === "update_settings") {
          ensureWebEngine().applySettings(cmd.payload.settings);
        } else if (cmd.type === "toggle_like") {
          const updated = await transport.getTrack(cmd.payload.track.id);
          if (updated) ensureWebEngine().applyUpdatedTrack(updated);
        } else if (cmd.type === "update_track_trim" || cmd.type === "update_track_metadata") {
          const updated = await transport.getTrack(cmd.payload.track_id);
          if (updated) ensureWebEngine().applyUpdatedTrack(updated);
        }
      }
    } catch (err) {
      handleError(err);
    }
  }

  async function refreshLibrary() {
    const transport = getTransport();
    try {
      playlists.value = await transport.getPlaylists();
      if (activeView.value === "playlist" && activePlaylistId.value) {
        currentPlaylistDetail.value = await transport.getPlaylistDetail(activePlaylistId.value);
      }
      recentTracks.value = await transport.getRecentTracks(100);
      tasteSummary.value = await transport.getTasteSummary();
      feedbackHistory.value = await transport.listRecommendationFeedback();
    } catch (e) {
      if (e instanceof AuthRequiredError) needsAccessLogin.value = true;
    }
  }

  async function refreshBiliFavs() {
    const transport = getTransport();
    if (authState.value.status === "logged_in") {
      try {
        biliFavs.value = await transport.listBiliFavs();
      } catch {
        // ignore transient errors
      }
    } else {
      biliFavs.value = [];
    }
  }

  async function feedback(action: string, track?: Pick<Track, "id" | "title">) {
    const transport = getTransport();
    if (loadingRecs.value) return;
    loadingRecs.value = true;
    try {
      await transport.dispatch(
        action === "dislike" && track
          ? { type: "dislike_track", payload: { track_id: track.id } }
          : { type: "recommendation_feedback", payload: { track_id: track?.id ?? "", action } }
      );
      if (
        action === "dislike" &&
        track &&
        playerMode.value === "web" &&
        snapshot.value.current_track?.id === track.id
      ) {
        await ensureWebEngine().nextTrack(true);
      }
      if (action === "refresh") {
        const previous = new Set(recommendations.value.map((r) => r.track.id));
        const next = await transport.getDailyRecommendations(30, null);
        const added = next.filter((r) => !previous.has(r.track.id)).length;
        recommendations.value = next;
        if (added) {
          pushToast("success", `已换入 ${added} 首歌曲`);
        } else {
          pushToast(
            "info",
            next.length > 1 ? "暂无其他符合条件的歌曲，已调整顺序" : "暂无其他符合条件的歌曲"
          );
        }
      } else {
        await Promise.all([refreshRecommendations(), refreshLibrary()]);
      }
    } catch (err) {
      handleError(err);
    } finally {
      loadingRecs.value = false;
    }
  }

  async function refreshRecommendations(seedBvid?: string | null) {
    const transport = getTransport();
    loadingRecs.value = true;
    try {
      recommendations.value = await transport.getDailyRecommendations(30, seedBvid);
    } catch (e) {
      if (e instanceof AuthRequiredError) {
        needsAccessLogin.value = true;
      } else {
        pushToast("warning", `拉取推荐失败：${String(e)}`);
      }
    } finally {
      loadingRecs.value = false;
    }
  }

  async function refreshRanking(rid = rankingRid.value) {
    const transport = getTransport();
    rankingRid.value = rid;
    loadingRanking.value = true;
    try {
      rankingTracks.value = await transport.getMusicRanking(rid);
    } catch (e) {
      if (e instanceof AuthRequiredError) {
        needsAccessLogin.value = true;
      } else {
        pushToast("warning", `加载音乐馆榜单失败：${String(e)}`);
      }
    } finally {
      loadingRanking.value = false;
    }
  }

  async function runSearch(query?: string) {
    const transport = getTransport();
    const q = (query ?? searchQuery.value).trim();
    if (!q) return;
    searchQuery.value = q;
    activeView.value = "search";
    loadingSearch.value = true;
    try {
      searchResults.value = await transport.searchOrParse(q, searchMusicOnly.value, "totalrank", 1);
      if (searchResults.value.length === 0) {
        pushToast("info", "未搜索到相关曲目，可尝试关闭“仅音乐区”");
      }
    } catch (e) {
      handleError(e);
    } finally {
      loadingSearch.value = false;
    }
  }

  async function openPlaylist(playlistId: string) {
    const transport = getTransport();
    activePlaylistId.value = playlistId;
    activeView.value = "playlist";
    try {
      currentPlaylistDetail.value = await transport.getPlaylistDetail(playlistId);
    } catch (e) {
      handleError(e);
    }
  }

  async function refreshImportJobs() {
    const transport = getTransport();
    try {
      importJobs.value = await transport.listImportJobs();
      if (!activeImportJobId.value && importJobs.value.length > 0) {
        activeImportJobId.value = importJobs.value[0].id;
      }
      if (activeImportJobId.value) {
        activeImportItems.value = await transport.listImportJobItems(activeImportJobId.value);
      }
    } catch {
      // ignore
    }
  }

  async function selectImportJob(jobId: string) {
    const transport = getTransport();
    activeImportJobId.value = jobId;
    activeImportItems.value = await transport.listImportJobItems(jobId);
  }

  async function refreshSettingsAndCache() {
    const transport = getTransport();
    const shell = getShell();
    try {
      settings.value = await transport.getSettings();
      if (shell.capabilities.hasLocalWasapiDevices) {
        audioDevices.value = await transport.listAudioDevices();
      }
      cacheStats.value = await transport.getCacheStats();
      applyTheme(settings.value.theme_mode === "dark");
      if (playerMode.value === "web" && settings.value) {
        ensureWebEngine().applySettings(settings.value);
      }
      if (shell.capabilities.supportsLanServerHost && shell.getLanServerStatus) {
        lanServerStatus.value = await shell.getLanServerStatus();
      }
    } catch (e) {
      if (e instanceof AuthRequiredError) needsAccessLogin.value = true;
    }
  }

  async function toggleDesktopLyric() {
    const shell = getShell();
    try {
      if (shell.capabilities.hasDesktopLyricWindow && shell.toggleDesktopLyric) {
        desktopLyricVisible.value = await shell.toggleDesktopLyric();
      } else if (shell.capabilities.hasDocumentPipLyric && shell.togglePipLyric) {
        pipLyricActive.value = await shell.togglePipLyric(() => ({
          title: snapshot.value.current_track?.title ?? "",
          artist: snapshot.value.current_track?.artist ?? "",
          line: snapshot.value.current_lyric_line ?? "",
        }));
      }
    } catch (e) {
      handleError(e);
    }
  }

  async function switchPlayerMode(target: "web" | "remote") {
    const transport = getTransport();
    const shell = getShell();
    if (transport.kind !== "http") return;
    if (target === "remote" && !shell.capabilities.supportsRemoteDesktopMode) {
      pushToast("warning", "当前服务端未开启桌面遥控模式");
      return;
    }
    if (target === "remote") {
      webEngine?.pause();
      playerMode.value = "remote";
      if (transport.getRemoteSnapshot) {
        snapshot.value = await transport.getRemoteSnapshot();
      }
      await resubscribeEvents();
      pushToast("success", "已切换至桌面端遥控模式（声音在电脑端播放）");
    } else {
      playerMode.value = "web";
      snapshot.value = ensureWebEngine().getSnapshot();
      await resubscribeEvents();
      pushToast("success", "已切换至本机浏览器播放模式");
    }
  }

  async function loginWithPassword(password: string) {
    const transport = getTransport();
    if (!transport.loginSession) return;
    await transport.loginSession(password);
    needsAccessLogin.value = false;
    pushToast("success", "访问口令验证通过");
    await init();
  }

  async function resubscribeEvents() {
    const transport = getTransport();
    unsubscribeEvents?.();
    unsubscribeEvents = await transport.subscribe(
      (ev) => {
        switch (ev.event) {
          case "player_snapshot":
            if (playerMode.value !== "web") {
              snapshot.value = ev.data;
            }
            break;
          case "progress_tick":
            if (playerMode.value !== "web") {
              snapshot.value.position_ms = ev.data.position_ms;
              snapshot.value.duration_ms = ev.data.duration_ms;
              snapshot.value.current_lyric_line = ev.data.lyric_line;
            }
            break;
          case "spectrum_frame":
            if (playerMode.value !== "web") {
              spectrumBins.value = ev.data.bins;
            }
            break;
          case "recognition_completed":
            lastRecognition.value = ev.data.result;
            if (playerMode.value === "web") {
              transport.getTrack(ev.data.track_id).then((updated) => {
                if (updated) ensureWebEngine().applyUpdatedTrack(updated);
              });
            }
            break;
          case "import_job_updated": {
            const idx = importJobs.value.findIndex((j) => j.id === ev.data.job.id);
            if (idx >= 0) {
              importJobs.value[idx] = ev.data.job;
            } else {
              importJobs.value.unshift(ev.data.job);
              activeImportJobId.value = ev.data.job.id;
            }
            if (activeImportJobId.value === ev.data.job.id) {
              transport
                .listImportJobItems(ev.data.job.id)
                .then((items) => (activeImportItems.value = items));
            }
            break;
          }
          case "auth_state_changed":
            authState.value = ev.data.auth;
            refreshBiliFavs();
            break;
          case "library_changed":
            refreshLibrary();
            break;
          case "toast":
            pushToast(ev.data.level, ev.data.message);
            break;
        }
      },
      { remote: playerMode.value === "remote" }
    );
  }

  async function init() {
    const transport = getTransport();
    const shell = getShell();

    if (transport.kind === "http") {
      playerMode.value = "web";
      if (transport.getHealth) {
        try {
          const health = await transport.getHealth();
          serverHealth.value = health;
          shell.capabilities.supportsRemoteDesktopMode = health.remote_control_enabled;
          if (health.auth_required && !health.authenticated) {
            needsAccessLogin.value = true;
            return;
          }
        } catch (e) {
          handleError(e);
          return;
        }
      }
      snapshot.value = ensureWebEngine().getSnapshot();
    } else {
      playerMode.value = "native";
      snapshot.value = await transport.getSnapshot();
    }

    try {
      authState.value = await transport.getAuthState();
      await refreshSettingsAndCache();
      await refreshLibrary();
      await refreshBiliFavs();
      await refreshImportJobs();
      refreshRecommendations();
      refreshRanking(3);
      await resubscribeEvents();
    } catch (e) {
      handleError(e);
    }
  }

  return {
    activeView,
    activePlaylistId,
    isDark,
    viewportWidth,
    showImmersive,
    showDrawer,
    drawerTab,
    showQrModal,
    showNewPlaylistModal,
    desktopLyricVisible,
    pipLyricActive,
    actionSheetTrack,
    serverHealth,
    needsAccessLogin,
    playerMode,
    lanServerStatus,
    snapshot,
    spectrumBins,
    lastRecognition,
    authState,
    biliFavs,
    playlists,
    currentPlaylistDetail,
    recommendations,
    feedbackHistory,
    rankingTracks,
    rankingRid,
    searchQuery,
    searchMusicOnly,
    searchResults,
    recentTracks,
    tasteSummary,
    importJobs,
    activeImportJobId,
    activeImportItems,
    settings,
    audioDevices,
    cacheStats,
    loadingSearch,
    loadingRecs,
    loadingRanking,
    toasts,
    pushToast,
    applyTheme,
    resolveCover,
    dispatch,
    refreshLibrary,
    refreshBiliFavs,
    feedback,
    refreshRecommendations,
    refreshRanking,
    runSearch,
    openPlaylist,
    refreshImportJobs,
    selectImportJob,
    refreshSettingsAndCache,
    toggleDesktopLyric,
    switchPlayerMode,
    loginWithPassword,
    init,
  };
});
