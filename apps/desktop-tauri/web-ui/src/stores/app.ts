import { defineStore } from "pinia";
import { ref } from "vue";
import { transport } from "../transport/coreTransport";
import type {
  AppCommand,
  AppSettings,
  AudioDeviceInfo,
  AuthState,
  BiliFavFolder,
  CacheStats,
  ImportJob,
  ImportJobItem,
  PlayerSnapshot,
  Playlist,
  PlaylistDetail,
  RecognitionResult,
  RecommendationFeedbackEntry,
  RecommendationItem,
  TasteProfileSummary,
  Track,
} from "../types/core";

export type MainView =
  | "recommend"
  | "music_hall"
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

export const useAppStore = defineStore("app", () => {
  // Navigation
  const activeView = ref<MainView>("recommend");
  const activePlaylistId = ref<string>("system:liked");
  const isDark = ref(false);

  // Overlays & Drawers
  const showImmersive = ref(false);
  const showDrawer = ref(false);
  const drawerTab = ref<"queue" | "ai">("queue");
  const showQrModal = ref(false);
  const showNewPlaylistModal = ref(false);
  const desktopLyricVisible = ref(false);

  // Core reactive state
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

  function pushToast(level: string, message: string) {
    const id = ++toastSeq;
    toasts.value.push({ id, level, message });
    setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id);
    }, 3400);
  }

  function applyTheme(dark: boolean) {
    isDark.value = dark;
    document.documentElement.classList.toggle("dark", dark);
  }

  async function dispatch(cmd: AppCommand) {
    try {
      await transport.dispatch(cmd);
    } catch (err) {
      pushToast("error", String(err));
    }
  }

  async function refreshLibrary() {
    try {
      playlists.value = await transport.getPlaylists();
      if (activeView.value === "playlist" && activePlaylistId.value) {
        currentPlaylistDetail.value = await transport.getPlaylistDetail(activePlaylistId.value);
      }
      recentTracks.value = await transport.getRecentTracks(100);
      tasteSummary.value = await transport.getTasteSummary();
      feedbackHistory.value = await transport.listRecommendationFeedback();
    } catch (e) {
      console.error(e);
    }
  }

  async function refreshBiliFavs() {
    if (authState.value.status === "logged_in") {
      try {
        biliFavs.value = await transport.listBiliFavs();
      } catch (e) {
        console.error(e);
      }
    } else {
      biliFavs.value = [];
    }
  }

  const feedbackHistory = ref<RecommendationFeedbackEntry[]>([]);
  async function feedback(action: string, track?: Pick<Track, "id" | "title">) {
    if (loadingRecs.value) return;
    loadingRecs.value = true;
    try {
      await transport.dispatch(
        action === "dislike" && track
          ? { type: "dislike_track", payload: { track_id: track.id } }
          : { type: "recommendation_feedback", payload: { track_id: track?.id ?? "", action } }
      );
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
      pushToast("error", String(err));
    } finally {
      loadingRecs.value = false;
    }
  }

  async function refreshRecommendations(seedBvid?: string | null) {
    loadingRecs.value = true;
    try {
      recommendations.value = await transport.getDailyRecommendations(30, seedBvid);
    } catch (e) {
      pushToast("warning", `拉取推荐失败：${String(e)}`);
    } finally {
      loadingRecs.value = false;
    }
  }

  async function refreshRanking(rid = rankingRid.value) {
    rankingRid.value = rid;
    loadingRanking.value = true;
    try {
      rankingTracks.value = await transport.getMusicRanking(rid);
    } catch (e) {
      pushToast("warning", `加载音乐馆榜单失败：${String(e)}`);
    } finally {
      loadingRanking.value = false;
    }
  }

  async function runSearch(query?: string) {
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
      pushToast("error", `搜索失败：${String(e)}`);
    } finally {
      loadingSearch.value = false;
    }
  }

  async function openPlaylist(playlistId: string) {
    activePlaylistId.value = playlistId;
    activeView.value = "playlist";
    try {
      currentPlaylistDetail.value = await transport.getPlaylistDetail(playlistId);
    } catch (e) {
      pushToast("error", String(e));
    }
  }

  async function refreshImportJobs() {
    try {
      importJobs.value = await transport.listImportJobs();
      if (!activeImportJobId.value && importJobs.value.length > 0) {
        activeImportJobId.value = importJobs.value[0].id;
      }
      if (activeImportJobId.value) {
        activeImportItems.value = await transport.listImportJobItems(activeImportJobId.value);
      }
    } catch (e) {
      console.error(e);
    }
  }

  async function selectImportJob(jobId: string) {
    activeImportJobId.value = jobId;
    activeImportItems.value = await transport.listImportJobItems(jobId);
  }

  async function refreshSettingsAndCache() {
    try {
      settings.value = await transport.getSettings();
      audioDevices.value = await transport.listAudioDevices();
      cacheStats.value = await transport.getCacheStats();
      applyTheme(settings.value.theme_mode === "dark");
    } catch (e) {
      console.error(e);
    }
  }

  async function toggleDesktopLyric() {
    try {
      desktopLyricVisible.value = await transport.toggleDesktopLyric();
    } catch (e) {
      pushToast("error", String(e));
    }
  }

  async function init() {
    snapshot.value = await transport.getSnapshot();
    authState.value = await transport.getAuthState();
    await refreshSettingsAndCache();
    await refreshLibrary();
    await refreshBiliFavs();
    await refreshImportJobs();
    refreshRecommendations();
    refreshRanking(3);

    await transport.subscribe((ev) => {
      switch (ev.event) {
        case "player_snapshot":
          snapshot.value = ev.data;
          break;
        case "progress_tick":
          snapshot.value.position_ms = ev.data.position_ms;
          snapshot.value.duration_ms = ev.data.duration_ms;
          snapshot.value.current_lyric_line = ev.data.lyric_line;
          break;
        case "spectrum_frame":
          spectrumBins.value = ev.data.bins;
          break;
        case "recognition_completed":
          lastRecognition.value = ev.data.result;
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
    });
  }

  return {
    activeView,
    activePlaylistId,
    isDark,
    showImmersive,
    showDrawer,
    drawerTab,
    showQrModal,
    showNewPlaylistModal,
    desktopLyricVisible,
    snapshot,
    spectrumBins,
    lastRecognition,
    authState,
    biliFavs,
    playlists,
    currentPlaylistDetail,
    recommendations,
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
    dispatch,
    refreshLibrary,
    refreshBiliFavs,
    feedbackHistory,
    feedback,
    refreshRecommendations,
    refreshRanking,
    runSearch,
    openPlaylist,
    refreshImportJobs,
    selectImportJob,
    refreshSettingsAndCache,
    toggleDesktopLyric,
    init,
  };
});
