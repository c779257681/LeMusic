import { defineStore } from "pinia";
import { computed, ref } from "vue";
import {
  AuthRequiredError,
  type AiQueryRewriteInfo,
  type AppCommand,
  type AppSettings,
  type ArtistCard,
  type AudioDeviceInfo,
  type AuthState,
  type BiliFavFolder,
  type CacheStats,
  type CloudConnectionStatus,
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
  type SearchDegradeInfo,
  type SearchMode,
  type SearchResponse,
  type SearchResultItem,
  type SearchScope,
  type SearchSort,
  type SearchSuggestion,
  type SearchVersionFilter,
  type ServerHealth,
  type TasteProfileSummary,
  type Track,
  type UnlistenFn,
  type UserProfile,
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
  | "settings"
  | "admin";

export interface ToastItem {
  id: number;
  level: string;
  message: string;
}

export interface SourcePickerState {
  loading: boolean;
  workKey: string;
  title: string;
  artist: string;
  album: string | null;
  durationMs: number | null;
  allowCovers: boolean;
  candidates: SearchResultItem[];
  error: string | null;
}

export interface ExpandedMultiPState {
  loading: boolean;
  tracks: Track[];
  error?: string;
}

const SEARCH_HISTORY_KEY = "lemusic_search_history_v1";
const MAX_SEARCH_HISTORY = 20;

function loadLocalSearchHistory(): string[] {
  if (typeof localStorage === "undefined") return [];
  try {
    const raw = localStorage.getItem(SEARCH_HISTORY_KEY);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed)
      ? parsed.filter((x): x is string => typeof x === "string" && x.trim().length > 0).slice(0, MAX_SEARCH_HISTORY)
      : [];
  } catch {
    return [];
  }
}

function saveLocalSearchHistory(items: string[]) {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(SEARCH_HISTORY_KEY, JSON.stringify(items.slice(0, MAX_SEARCH_HISTORY)));
  } catch {
    // ignore quota errors
  }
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
  const showCloudModal = ref(false);
  const showNewPlaylistModal = ref(false);
  const desktopLyricVisible = ref(false);
  const pipLyricActive = ref(false);
  const actionSheetTrack = ref<{ track: Track; playlistId?: string; showDislike?: boolean } | null>(null);

  // Web Auth, Cloud Account Sync & Multi-mode Playback
  const serverHealth = ref<ServerHealth | null>(null);
  const cloudStatus = ref<CloudConnectionStatus | null>(null);
  const currentUser = ref<UserProfile | null>(null);
  const needsAccessLogin = ref(false);
  const isMultiUserMode = computed(
    () => serverHealth.value?.auth_mode === "accounts" || Boolean(cloudStatus.value?.connected)
  );
  const isServerAdmin = computed(() => currentUser.value?.role === "admin");
  const canAccessAdmin = computed(
    () => !isMultiUserMode.value || isServerAdmin.value
  );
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
  // Dual-Track Search State (draft strictly decoupled from committedQuery to prevent URL history spam!)
  const searchDraft = ref("");
  const committedSearchQuery = ref("");
  const searchQuery = searchDraft; // Backward-compatible alias for input bindings
  const searchMusicOnly = ref(true);
  const searchMode = ref<SearchMode | null>(null);
  const activeSearchMode = ref<SearchMode>("music_catalog");
  const searchScope = ref<SearchScope>("all");
  const searchTid = ref<number | null>(null);
  const searchSort = ref<SearchSort>("smart");
  const searchVersion = ref<SearchVersionFilter>("all");
  const searchPage = ref<number>(1);
  const searchHasMore = ref<boolean>(false);
  const searchTotalEstimate = ref<number | null>(null);
  const searchResponse = ref<SearchResponse | null>(null);
  const searchItems = ref<SearchResultItem[]>([]);
  const searchLocalMatches = ref<SearchResultItem[]>([]);
  const searchArtistCard = ref<ArtistCard | null>(null);
  const searchDegrade = ref<SearchDegradeInfo | null>(null);
  const searchAiRewrite = ref<AiQueryRewriteInfo | null>(null);
  const searchError = ref<string | null>(null);
  const searchResults = ref<Track[]>([]);
  const searchSuggestions = ref<SearchSuggestion[]>([]);
  const loadingSuggest = ref(false);
  const searchHistory = ref<string[]>(loadLocalSearchHistory());
  const sourcePicker = ref<SourcePickerState | null>(null);
  const expandedMultiP = ref<Record<string, ExpandedMultiPState>>({});
  const pendingImportInput = ref("");

  const recentTracks = ref<Track[]>([]);
  const tasteSummary = ref<TasteProfileSummary | null>(null);
  const importJobs = ref<ImportJob[]>([]);
  const activeImportJobId = ref<string | null>(null);
  const activeImportItems = ref<ImportJobItem[]>([]);
  const settings = ref<AppSettings | null>(null);
  const audioDevices = ref<AudioDeviceInfo[]>([]);
  const cacheStats = ref<CacheStats | null>(null);

  const loadingSearch = ref(false);
  const loadingMoreSearch = ref(false);
  const loadingRecs = ref(false);
  const loadingRanking = ref(false);
  const toasts = ref<ToastItem[]>([]);
  let toastSeq = 0;
  let searchSeq = 0;
  let searchAbort: AbortController | null = null;
  let suggestSeq = 0;
  let suggestAbort: AbortController | null = null;
  let suggestDebounceTimer: number | null = null;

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
      if (getTransport().kind === "tauri") {
        cloudStatus.value = {
          connected: false,
          server_url: cloudStatus.value?.server_url ?? null,
          user: null,
          health: null,
        };
        currentUser.value = null;
        showCloudModal.value = true;
        pushToast("warning", err.message || "云端会话已过期，请重新登录");
      } else {
        needsAccessLogin.value = true;
      }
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

      if (cmd.type === "toggle_like") {
        const nextLiked = !cmd.payload.track.is_liked;
        syncSearchLikeState(cmd.payload.track.id, nextLiked);
      }

      if (playerMode.value === "web") {
        if (cmd.type === "update_settings") {
          ensureWebEngine().applySettings(cmd.payload.settings);
        } else if (cmd.type === "toggle_like") {
          const updated = await transport.getTrack(cmd.payload.track.id);
          if (updated) {
            ensureWebEngine().applyUpdatedTrack(updated);
            syncSearchLikeState(updated.id, updated.is_liked);
          }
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

  function syncSearchLikeState(trackId: string, liked: boolean) {
    for (const item of searchItems.value) {
      if (item.track.id === trackId) {
        item.track.is_liked = liked;
        if (liked) item.in_library = true;
      }
      for (const alt of item.alternatives) {
        if (alt.track.id === trackId) alt.track.is_liked = liked;
      }
    }
    for (const item of searchLocalMatches.value) {
      if (item.track.id === trackId) item.track.is_liked = liked;
    }
    for (const t of searchResults.value) {
      if (t.id === trackId) t.is_liked = liked;
    }
  }

  function addSearchHistory(q: string) {
    const clean = q.trim();
    if (!clean || clean.length > 60 || clean.startsWith("http://") || clean.startsWith("https://")) {
      return;
    }
    const next = [clean, ...searchHistory.value.filter((x) => x !== clean)].slice(0, MAX_SEARCH_HISTORY);
    searchHistory.value = next;
    saveLocalSearchHistory(next);
  }

  function removeSearchHistory(q: string) {
    searchHistory.value = searchHistory.value.filter((x) => x !== q);
    saveLocalSearchHistory(searchHistory.value);
  }

  function clearSearchHistory() {
    searchHistory.value = [];
    saveLocalSearchHistory([]);
  }

  function fetchSearchSuggestions(draft: string) {
    if (suggestDebounceTimer !== null) {
      window.clearTimeout(suggestDebounceTimer);
      suggestDebounceTimer = null;
    }
    const q = draft.trim();
    if (!q) {
      suggestAbort?.abort();
      searchSuggestions.value = [];
      loadingSuggest.value = false;
      return;
    }
    suggestDebounceTimer = window.setTimeout(async () => {
      const seq = ++suggestSeq;
      suggestAbort?.abort();
      const ctrl = new AbortController();
      suggestAbort = ctrl;
      loadingSuggest.value = true;
      try {
        const list = await getTransport().searchSuggest(q, ctrl.signal);
        if (seq !== suggestSeq) return;
        searchSuggestions.value = list;
      } catch (e) {
        if ((e as Error)?.name === "AbortError") return;
      } finally {
        if (seq === suggestSeq) loadingSuggest.value = false;
      }
    }, 220);
  }

  interface RunSearchOptions {
    query?: string;
    mode?: SearchMode | null;
    scope?: SearchScope;
    tid?: number | null;
    sort?: SearchSort;
    version?: SearchVersionFilter;
    append?: boolean;
    switchView?: boolean;
  }

  async function runSearch(input?: string | RunSearchOptions) {
    const transport = getTransport();
    const opts: RunSearchOptions = typeof input === "string" ? { query: input } : input ?? {};

    const q = (opts.query ?? searchDraft.value ?? committedSearchQuery.value).trim();
    if (!q) return;

    const append = Boolean(opts.append);
    const nextPage = append ? searchPage.value + 1 : 1;

    if (opts.mode !== undefined) searchMode.value = opts.mode;
    if (opts.scope !== undefined) {
      searchScope.value = opts.scope;
      searchMusicOnly.value = opts.scope === "music_zone" || opts.scope === "all";
    }
    if (opts.tid !== undefined) searchTid.value = opts.tid;
    if (opts.sort !== undefined) searchSort.value = opts.sort;
    if (opts.version !== undefined) searchVersion.value = opts.version;

    // Reset mode to auto when query string itself changes cleanly without explicit mode override
    const isNewQuery = q !== committedSearchQuery.value;
    if (isNewQuery && opts.mode === undefined && !append) {
      searchMode.value = null;
      searchTid.value = null;
      searchVersion.value = "all";
      if (searchScope.value === "all_zones" || searchScope.value === "music_zone") {
        searchScope.value = "all";
      }
    }

    searchDraft.value = q;
    committedSearchQuery.value = q;
    if (opts.switchView !== false) {
      activeView.value = "search";
    }

    // Cancel any in-flight suggestion & older search request to eliminate race conditions!
    suggestAbort?.abort();
    searchSuggestions.value = [];
    if (!append) {
      searchAbort?.abort();
      expandedMultiP.value = {};
    }
    const ctrl = new AbortController();
    searchAbort = ctrl;
    const seq = ++searchSeq;

    if (append) {
      if (loadingMoreSearch.value || !searchHasMore.value) return;
      loadingMoreSearch.value = true;
    } else {
      loadingSearch.value = true;
      searchError.value = null;
      addSearchHistory(q);
    }

    try {
      const resp = await transport.searchMusic(
        {
          query: q,
          mode: searchMode.value,
          scope: searchScope.value,
          tid: searchTid.value,
          sort: searchSort.value,
          version: searchVersion.value,
          page: nextPage,
          page_size: 20,
        },
        ctrl.signal
      );
      if (seq !== searchSeq) return;

      searchResponse.value = resp;
      activeSearchMode.value = resp.mode;
      searchPage.value = resp.page;
      searchHasMore.value = resp.has_more;
      searchTotalEstimate.value = resp.total_estimate;
      searchDegrade.value = resp.degrade;
      searchAiRewrite.value = resp.ai_rewrite ?? null;

      if (append) {
        const existingKeys = new Set(searchItems.value.map((i) => i.track.id));
        const merged = [...searchItems.value];
        for (const it of resp.items) {
          if (!existingKeys.has(it.track.id)) {
            existingKeys.add(it.track.id);
            merged.push(it);
          }
        }
        searchItems.value = merged;
      } else {
        searchItems.value = resp.items;
        searchLocalMatches.value = resp.local_matches;
        searchArtistCard.value = resp.artist_card;
      }
      searchResults.value = searchItems.value.map((i) => i.track);
    } catch (e) {
      if ((e as Error)?.name === "AbortError" || seq !== searchSeq) return;
      const msg = e instanceof Error ? e.message : String(e);
      if (!append) {
        searchError.value = msg;
      }
      handleError(e);
    } finally {
      if (seq === searchSeq) {
        loadingSearch.value = false;
        loadingMoreSearch.value = false;
      }
    }
  }

  async function loadMoreSearch() {
    if (!searchHasMore.value || loadingMoreSearch.value || loadingSearch.value) return;
    await runSearch({ append: true, switchView: false });
  }

  async function playSearchItem(item: SearchResultItem, list: SearchResultItem[] = searchItems.value) {
    const queue = list.map((x) => x.track);
    await dispatch({
      type: "play_search_result",
      payload: { track: item.track, replace_queue: queue },
    });
  }

  async function openSourcePicker(
    target:
      | SearchResultItem
      | {
          workKey: string;
          title: string;
          artist: string;
          album?: string | null;
          durationMs?: number | null;
        },
    allowCovers = false
  ) {
    const isItem = "track" in target;
    const workKey = isItem
      ? target.work_key ||
        (target.track.source_id.startsWith("work:")
          ? target.track.source_id.slice("work:".length)
          : `${target.track.artist}::${target.track.title}`)
      : target.workKey;
    const title = isItem ? target.track.title : target.title;
    const artist = isItem ? target.track.artist : target.artist;
    const album = isItem ? target.track.album : target.album ?? null;
    const durationMs = isItem
      ? target.track.total_dur_ms > 0
        ? target.track.total_dur_ms
        : null
      : target.durationMs ?? null;

    sourcePicker.value = {
      loading: true,
      workKey,
      title,
      artist,
      album,
      durationMs,
      allowCovers,
      candidates: [],
      error: null,
    };

    try {
      const res = await getTransport().resolveSearchSource({
        work_key: workKey,
        title,
        artist,
        album,
        reference_duration_ms: durationMs,
        allow_covers: allowCovers,
        force_refresh: true,
      });
      if (!sourcePicker.value || sourcePicker.value.workKey !== workKey) return;
      sourcePicker.value.candidates = res.candidates;
      sourcePicker.value.loading = false;
    } catch (e) {
      if (!sourcePicker.value || sourcePicker.value.workKey !== workKey) return;
      sourcePicker.value.error = e instanceof Error ? e.message : String(e);
      sourcePicker.value.loading = false;
    }
  }

  async function selectPinnedSource(candidate: SearchResultItem, playImmediately = true) {
    const picker = sourcePicker.value;
    if (!picker) return;
    try {
      const bound = await getTransport().pinSearchSource({
        work_key: picker.workKey,
        title: picker.title,
        artist: picker.artist,
        album: picker.album,
        track: candidate.track,
      });
      // Update matching search list entry in place
      for (const item of searchItems.value) {
        if (item.work_key === picker.workKey || item.track.source_id === `work:${picker.workKey}`) {
          item.track = { ...bound };
          item.source_status = "ready";
          if (!item.badges.includes("已指定音源")) {
            item.badges = ["已指定音源", ...item.badges.filter((b) => b !== "已就绪")];
          }
        }
      }
      sourcePicker.value = null;
      if (playImmediately) {
        await dispatch({
          type: "play_track",
          payload: { track: bound, replace_queue: null },
        });
      }
    } catch (e) {
      handleError(e);
    }
  }

  async function toggleExpandMultiP(bvid: string) {
    if (!bvid) return;
    if (expandedMultiP.value[bvid]) {
      const copy = { ...expandedMultiP.value };
      delete copy[bvid];
      expandedMultiP.value = copy;
      return;
    }
    expandedMultiP.value = {
      ...expandedMultiP.value,
      [bvid]: { loading: true, tracks: [] },
    };
    try {
      const tracks = await getTransport().expandVideoTracks(bvid);
      expandedMultiP.value = {
        ...expandedMultiP.value,
        [bvid]: { loading: false, tracks },
      };
    } catch (e) {
      expandedMultiP.value = {
        ...expandedMultiP.value,
        [bvid]: {
          loading: false,
          tracks: [],
          error: e instanceof Error ? e.message : String(e),
        },
      };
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

  async function setupAdminAccount(req: {
    username: string;
    display_name?: string;
    password: string;
    setup_password?: string;
  }) {
    const transport = getTransport();
    if (!transport.setupAdminAccount) return;
    currentUser.value = await transport.setupAdminAccount(req);
    needsAccessLogin.value = false;
    pushToast("success", `管理员账号 ${currentUser.value.display_name} 创建成功`);
    await init();
  }

  async function loginAccount(username: string, password: string) {
    const transport = getTransport();
    if (!transport.loginAccount) return;
    currentUser.value = await transport.loginAccount(username, password);
    needsAccessLogin.value = false;
    pushToast("success", `欢迎回来，${currentUser.value.display_name}`);
    await init();
  }

  async function registerAccount(req: {
    username: string;
    display_name?: string;
    password: string;
    invite_code?: string;
  }) {
    const transport = getTransport();
    if (!transport.registerAccount) return;
    currentUser.value = await transport.registerAccount(req);
    needsAccessLogin.value = false;
    pushToast("success", `账号 ${currentUser.value.display_name} 注册成功`);
    await init();
  }

  async function changeAccountPassword(currentPassword: string, newPassword: string) {
    const transport = getTransport();
    if (!transport.changeAccountPassword) return;
    await transport.changeAccountPassword(currentPassword, newPassword);
    pushToast("success", "密码修改成功，当前登录会话已刷新");
  }

  async function logoutAccount() {
    const transport = getTransport();
    if (transport.kind === "tauri" && transport.disconnectCloud) {
      await disconnectCloud();
      return;
    }
    try {
      await transport.logoutSession?.();
    } catch {
      // ignore network error on logout
    }
    webEngine?.stop();
    webEngine?.clearQueue();
    unsubscribeEvents?.();
    unsubscribeEvents = null;

    currentUser.value = null;
    authState.value = { status: "logged_out" };
    biliFavs.value = [];
    playlists.value = [];
    currentPlaylistDetail.value = null;
    recommendations.value = [];
    feedbackHistory.value = [];
    recentTracks.value = [];
    tasteSummary.value = null;
    importJobs.value = [];
    activeImportJobId.value = null;
    activeImportItems.value = [];
    settings.value = null;
    cacheStats.value = null;
    activeView.value = "recommend";

    if (transport.getHealth) {
      try {
        serverHealth.value = await transport.getHealth();
      } catch {
        // ignore
      }
    }
    needsAccessLogin.value = true;
    pushToast("info", "已退出当前账号");
  }

  async function probeCloudServer(serverUrl: string) {
    const transport = getTransport();
    if (!transport.probeCloudServer) {
      throw new Error("当前端不支持云端服务器连接");
    }
    return transport.probeCloudServer(serverUrl);
  }

  async function connectCloudLogin(serverUrl: string, username: string, password: string) {
    const transport = getTransport();
    if (!transport.connectCloudLogin) return;
    const status = await transport.connectCloudLogin(serverUrl, username, password);
    cloudStatus.value = status;
    currentUser.value = status.user;
    serverHealth.value = status.health;
    showCloudModal.value = false;
    pushToast("success", `已连接云端账号 ${status.user?.display_name ?? username}，设置与歌单已同步`);
    await init();
  }

  async function connectCloudSetup(req: {
    serverUrl: string;
    username: string;
    display_name?: string;
    password: string;
    setup_password?: string;
  }) {
    const transport = getTransport();
    if (!transport.connectCloudSetup) return;
    const status = await transport.connectCloudSetup(req);
    cloudStatus.value = status;
    currentUser.value = status.user;
    serverHealth.value = status.health;
    showCloudModal.value = false;
    pushToast("success", `管理员账号 ${status.user?.display_name ?? req.username} 初始化并连接成功`);
    await init();
  }

  async function connectCloudRegister(req: {
    serverUrl: string;
    username: string;
    display_name?: string;
    password: string;
    invite_code?: string;
  }) {
    const transport = getTransport();
    if (!transport.connectCloudRegister) return;
    const status = await transport.connectCloudRegister(req);
    cloudStatus.value = status;
    currentUser.value = status.user;
    serverHealth.value = status.health;
    showCloudModal.value = false;
    pushToast("success", `账号 ${status.user?.display_name ?? req.username} 注册并连接成功`);
    await init();
  }

  async function disconnectCloud() {
    const transport = getTransport();
    if (!transport.disconnectCloud) return;
    const status = await transport.disconnectCloud();
    cloudStatus.value = status;
    currentUser.value = null;
    serverHealth.value = null;
    pushToast("info", "已断开云端连接，切换回桌面端本地模式");
    await init();
  }

  async function syncCloudNow() {
    const transport = getTransport();
    if (!transport.syncCloudNow) return;
    await transport.syncCloudNow();
    authState.value = await transport.getAuthState();
    await Promise.all([refreshSettingsAndCache(), refreshLibrary(), refreshBiliFavs()]);
    pushToast("success", "已与云端同步最新设置、歌单与音源状态");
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
          case "settings_changed":
            settings.value = ev.data.settings;
            applyTheme(ev.data.settings.theme_mode === "dark");
            if (playerMode.value === "web") {
              ensureWebEngine().applySettings(ev.data.settings);
            }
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
          currentUser.value = health.current_user ?? null;
          shell.capabilities.supportsRemoteDesktopMode = health.remote_control_enabled;
          if (health.auth_required && !health.authenticated) {
            needsAccessLogin.value = true;
            return;
          }
          needsAccessLogin.value = false;
        } catch (e) {
          handleError(e);
          return;
        }
      }
      snapshot.value = ensureWebEngine().getSnapshot();
    } else {
      playerMode.value = "native";
      if (transport.getCloudStatus) {
        try {
          const status = await transport.getCloudStatus();
          cloudStatus.value = status;
          currentUser.value = status.connected ? status.user : null;
          serverHealth.value = status.connected ? status.health : null;
        } catch {
          cloudStatus.value = null;
          currentUser.value = null;
        }
      }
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
    showCloudModal,
    showNewPlaylistModal,
    desktopLyricVisible,
    pipLyricActive,
    actionSheetTrack,
    serverHealth,
    cloudStatus,
    currentUser,
    isMultiUserMode,
    isServerAdmin,
    canAccessAdmin,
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
    searchDraft,
    committedSearchQuery,
    searchQuery,
    searchMusicOnly,
    searchMode,
    activeSearchMode,
    searchScope,
    searchTid,
    searchSort,
    searchVersion,
    searchPage,
    searchHasMore,
    searchTotalEstimate,
    searchResponse,
    searchItems,
    searchLocalMatches,
    searchArtistCard,
    searchDegrade,
    searchAiRewrite,
    searchError,
    searchResults,
    searchSuggestions,
    loadingSuggest,
    searchHistory,
    sourcePicker,
    expandedMultiP,
    pendingImportInput,
    recentTracks,
    tasteSummary,
    importJobs,
    activeImportJobId,
    activeImportItems,
    settings,
    audioDevices,
    cacheStats,
    loadingSearch,
    loadingMoreSearch,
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
    loadMoreSearch,
    fetchSearchSuggestions,
    addSearchHistory,
    removeSearchHistory,
    clearSearchHistory,
    playSearchItem,
    openSourcePicker,
    selectPinnedSource,
    toggleExpandMultiP,
    openPlaylist,
    refreshImportJobs,
    selectImportJob,
    refreshSettingsAndCache,
    toggleDesktopLyric,
    switchPlayerMode,
    loginWithPassword,
    setupAdminAccount,
    loginAccount,
    registerAccount,
    changeAccountPassword,
    logoutAccount,
    probeCloudServer,
    connectCloudLogin,
    connectCloudSetup,
    connectCloudRegister,
    disconnectCloud,
    syncCloudNow,
    init,
  };
});
