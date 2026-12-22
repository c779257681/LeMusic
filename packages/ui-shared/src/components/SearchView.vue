<script setup lang="ts">
import { computed, ref } from "vue";
import {
  Search,
  X,
  Play,
  Heart,
  ListPlus,
  Plus,
  ExternalLink,
  MoreHorizontal,
  Shuffle,
  Layers,
  ChevronDown,
  ChevronUp,
  AlertTriangle,
  ArrowLeftRight,
  Clock,
  Trash2,
  User,
  Link2,
  ShieldCheck,
  RefreshCw,
  Disc3,
  FolderHeart,
  Sparkles,
} from "lucide-vue-next";
import { getShell, useAppStore } from "@lemusic/app-state";
import type {
  SearchMode,
  SearchResultItem,
  SearchScope,
  SearchSort,
  SearchSuggestion,
  SearchVersionFilter,
  Track,
} from "@lemusic/core-sdk";
import { formatMs } from "../utils/format";

const store = useAppStore();
const mobileFocused = ref(false);
const addMenuId = ref<string | null>(null);
const expandedAlts = ref<Record<string, boolean>>({});
const showLocalMatches = ref(true);

const currentTrackId = computed(() => store.snapshot.current_track?.id ?? null);
const customPlaylists = computed(() =>
  store.playlists.filter((p) => p.origin_type !== "liked")
);
const topArtists = computed(() =>
  (store.tasteSummary?.top_artists ?? []).slice(0, 8).map(([name]) => name)
);

const isDirectResource = computed(() => {
  const intent = store.searchResponse?.intent;
  return (
    intent === "bili_video" ||
    intent === "bili_fav" ||
    intent === "bili_space" ||
    intent === "external_playlist_hint"
  );
});

const hasCommitted = computed(() => store.committedSearchQuery.trim().length > 0);

const SORT_OPTIONS: { id: SearchSort; label: string }[] = [
  { id: "smart", label: "综合推荐" },
  { id: "play_count", label: "播放最多" },
  { id: "latest", label: "最新发布" },
  { id: "favorites", label: "最多收藏" },
];

const VERSION_OPTIONS: { id: SearchVersionFilter; label: string }[] = [
  { id: "all", label: "全部版本" },
  { id: "original_only", label: "原版优先" },
  { id: "live", label: "现场 Live" },
  { id: "cover", label: "翻唱" },
  { id: "instrumental", label: "伴奏/纯音乐" },
];

const SCOPE_OPTIONS_BILI: { id: SearchScope; label: string }[] = [
  { id: "all", label: "音乐区优先" },
  { id: "all_zones", label: "全站视频" },
  { id: "local", label: "仅本地曲库" },
];

/** Pure-text segmented highlighter (ZERO v-html, 100% XSS safe). */
function splitHighlight(text: string, query: string): { text: string; hit: boolean }[] {
  const q = query.trim();
  if (!text || !q) return [{ text, hit: false }];
  const terms = q
    .split(/\s+/)
    .map((s) => s.trim())
    .filter((s) => s.length >= 1)
    .slice(0, 4);
  if (terms.length === 0) return [{ text, hit: false }];

  const escaped = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const re = new RegExp(`(${escaped.join("|")})`, "gi");
  const parts = text.split(re);
  return parts
    .filter((p) => p.length > 0)
    .map((part) => ({
      text: part,
      hit: terms.some((t) => part.toLowerCase() === t.toLowerCase()),
    }));
}

function formatPlays(n: number): string {
  if (!n) return "";
  if (n >= 100_000_000) return `${(n / 100_000_000).toFixed(1)}亿`;
  if (n >= 10_000) return `${(n / 10_000).toFixed(1)}万`;
  return String(n);
}

function submitMobile(q?: string) {
  const target = (q ?? store.searchDraft).trim();
  if (!target) return;
  mobileFocused.value = false;
  void store.runSearch({ query: target });
}

function pickMobileSuggestion(s: SearchSuggestion) {
  mobileFocused.value = false;
  if (s.kind === "local_track" && s.track) {
    void store.dispatch({
      type: "play_track",
      payload: { track: s.track, replace_queue: null },
    });
    return;
  }
  if (s.kind === "artist") {
    void store.runSearch({ query: s.text, mode: "music_catalog" });
    return;
  }
  submitMobile(s.text);
}

function switchMode(mode: SearchMode) {
  if (!hasCommitted.value) return;
  const nextScope: SearchScope =
    mode === "music_catalog" && store.searchScope !== "local"
      ? "all"
      : store.searchScope === "local"
        ? "all"
        : store.searchScope;
  void store.runSearch({
    query: store.committedSearchQuery,
    mode,
    scope: nextScope,
    sort: mode === "music_catalog" ? "smart" : store.searchSort,
  });
}

function switchScope(scope: SearchScope) {
  if (!hasCommitted.value) return;
  void store.runSearch({
    query: store.committedSearchQuery,
    mode: scope === "local" ? "music_catalog" : store.activeSearchMode,
    scope,
  });
}

function switchSort(sort: SearchSort) {
  if (!hasCommitted.value) return;
  void store.runSearch({
    query: store.committedSearchQuery,
    mode: "bili_direct",
    sort,
  });
}

function switchVersion(version: SearchVersionFilter) {
  if (!hasCommitted.value) return;
  void store.runSearch({
    query: store.committedSearchQuery,
    mode: store.activeSearchMode,
    version,
  });
}

function playAllItems(list: SearchResultItem[]) {
  if (list.length === 0) return;
  void store.playSearchItem(list[0], list);
}

function playExpandedPart(part: Track, allParts: Track[]) {
  void store.dispatch({
    type: "play_search_result",
    payload: { track: part, replace_queue: allParts },
  });
}

function openBili(track: Track) {
  if (!track.bvid) return;
  getShell().openExternalUrl(`https://www.bilibili.com/video/${track.bvid}`);
}

function openMobileActions(item: SearchResultItem) {
  store.actionSheetTrack = {
    track: item.track,
  };
}

function jumpToExternalImport() {
  const url = store.searchResponse?.collection_ref || store.committedSearchQuery;
  store.pendingImportInput = url;
  store.activeView = "import";
  void store.refreshImportJobs();
}

function importCurrentFav() {
  const refId = Number(store.searchResponse?.collection_ref);
  if (!Number.isFinite(refId) || refId <= 0) return;
  void store.dispatch({
    type: "import_bili_fav",
    payload: {
      media_id: refId,
      title: store.searchResponse?.collection_title ?? null,
    },
  });
}

function toggleAlts(id: string) {
  expandedAlts.value = {
    ...expandedAlts.value,
    [id]: !expandedAlts.value[id],
  };
}
</script>

<template>
  <div class="space-y-4">
    <!-- Mobile Dedicated Search Input -->
    <div class="md:hidden space-y-2">
      <div
        class="flex items-center gap-2 px-3.5 py-2 rounded-full bg-[var(--lm-surface)] border transition-colors"
        :class="mobileFocused ? 'border-[var(--lm-accent)]' : 'border-[var(--lm-border)]'"
      >
        <Search class="w-4 h-4 text-[var(--lm-text-muted)] shrink-0" />
        <input
          v-model="store.searchDraft"
          type="search"
          enterkeyhint="search"
          @focus="mobileFocused = true"
          @input="store.fetchSearchSuggestions(store.searchDraft)"
          @keyup.enter="submitMobile()"
          placeholder="搜索歌手、歌名或粘贴 BV / 歌单链接..."
          class="w-full bg-transparent text-sm text-[var(--lm-text)] placeholder:text-[var(--lm-text-muted)] outline-none"
        />
        <button
          v-if="store.searchDraft"
          @click="
            store.searchDraft = '';
            store.searchSuggestions = [];
          "
          type="button"
          class="p-1 text-[var(--lm-text-muted)]"
          aria-label="清空"
        >
          <X class="w-4 h-4" />
        </button>
        <button
          @click="submitMobile()"
          class="px-3 py-1 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold shrink-0"
        >
          搜索
        </button>
      </div>

      <!-- Mobile Live Suggestions while typing -->
      <div
        v-if="mobileFocused && store.searchDraft.trim() && store.searchSuggestions.length > 0"
        class="rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] divide-y divide-[var(--lm-border)]/50 overflow-hidden"
      >
        <button
          v-for="(s, idx) in store.searchSuggestions"
          :key="s.kind + ':' + s.text + ':' + idx"
          @click="pickMobileSuggestion(s)"
          class="w-full px-3.5 py-2.5 text-left flex items-center gap-2.5 active:bg-[var(--lm-surface-hover)]"
        >
          <Link2 v-if="s.kind === 'intent_link'" class="w-4 h-4 text-[var(--lm-accent)] shrink-0" />
          <User v-else-if="s.kind === 'artist'" class="w-4 h-4 text-[var(--lm-accent)] shrink-0" />
          <Play v-else-if="s.kind === 'local_track'" class="w-4 h-4 text-emerald-500 shrink-0 fill-current" />
          <Search v-else class="w-4 h-4 text-[var(--lm-text-muted)] shrink-0" />
          <div class="min-w-0 flex-1">
            <div class="text-xs font-medium text-[var(--lm-text)] truncate">{{ s.text }}</div>
            <div v-if="s.subtext" class="text-[11px] text-[var(--lm-text-muted)] truncate">{{ s.subtext }}</div>
          </div>
        </button>
      </div>
    </div>

    <!-- Empty Initial State (No query submitted yet): History + Local Top Artists -->
    <div v-if="!hasCommitted" class="space-y-6 py-2">
      <div v-if="store.searchHistory.length > 0" class="space-y-2.5">
        <div class="flex items-center justify-between text-xs text-[var(--lm-text-secondary)]">
          <span class="font-semibold flex items-center gap-1.5">
            <Clock class="w-3.5 h-3.5 text-[var(--lm-accent)]" /> 最近搜索
          </span>
          <button
            @click="store.clearSearchHistory()"
            class="text-[var(--lm-text-muted)] hover:text-rose-500 flex items-center gap-1 cursor-pointer"
          >
            <Trash2 class="w-3.5 h-3.5" /> 清空历史
          </button>
        </div>
        <div class="flex flex-wrap gap-2">
          <span
            v-for="h in store.searchHistory"
            :key="h"
            @click="submitMobile(h)"
            class="inline-flex items-center gap-1.5 pl-3 pr-2 py-1.5 rounded-full bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs text-[var(--lm-text)] cursor-pointer"
          >
            <span>{{ h }}</span>
            <button
              @click.stop="store.removeSearchHistory(h)"
              class="text-[var(--lm-text-muted)] hover:text-rose-500 cursor-pointer"
              aria-label="删除"
            >
              <X class="w-3 h-3" />
            </button>
          </span>
        </div>
      </div>

      <div v-if="topArtists.length > 0" class="space-y-2.5">
        <div class="text-xs font-semibold text-[var(--lm-text-secondary)]">常听歌手</div>
        <div class="flex flex-wrap gap-2">
          <button
            v-for="art in topArtists"
            :key="art"
            @click="store.runSearch({ query: art, mode: 'music_catalog' })"
            class="px-3.5 py-1.5 rounded-full bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] text-xs font-semibold hover:brightness-95 cursor-pointer"
          >
            {{ art }}
          </button>
        </div>
      </div>

      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-2 text-xs text-[var(--lm-text-secondary)]">
        <div class="font-semibold text-[var(--lm-text)]">智能双轨搜索支持</div>
        <ul class="space-y-1 list-disc list-inside text-[var(--lm-text-muted)]">
          <li>搜<strong>歌手 / 歌名</strong>：默认走标准曲目目录，去除串烧合集、AI 翻唱与教学噪音，歌名歌手清晰准确，播放时按原曲时长精准匹配高音质音源且支持一键换源</li>
          <li>切<strong>B 站直搜</strong>：查找特定 UP 主翻唱、Live 现场、歌回、VOCALOID 或按播放量/最新排序</li>
          <li>直接粘贴 <strong>BV / AV / b23.tv 分享口令 / 收藏夹 / UP 主主页 / 网易云或 QQ 歌单链接</strong> 自动识别</li>
        </ul>
      </div>
    </div>

    <!-- Active Search View -->
    <template v-else>
      <!-- Header & Dual-Track Switcher -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="min-w-0">
          <h2 class="text-lg md:text-xl font-bold text-[var(--lm-text)] truncate">
            <template v-if="store.searchResponse?.collection_title && isDirectResource">
              {{ store.searchResponse.collection_title }}
            </template>
            <template v-else>
              搜索：“{{ store.committedSearchQuery }}”
            </template>
          </h2>
          <p class="text-xs text-[var(--lm-text-muted)] mt-0.5">
            <template v-if="store.loadingSearch">正在检索中...</template>
            <template v-else-if="store.searchResponse?.intent === 'external_playlist_hint'">
              检测到 {{ store.searchResponse.external_platform }} 外部歌单链接
            </template>
            <template v-else>
              已加载 {{ store.searchItems.length }} 首
              <template v-if="store.searchTotalEstimate && store.searchTotalEstimate > store.searchItems.length">
                / 约 {{ store.searchTotalEstimate }} 条
              </template>
              <template v-if="store.activeSearchMode === 'music_catalog' && !isDirectResource">
                · 标准曲库模式（点击播放自动匹配最佳音源，支持一键换源）
              </template>
              <template v-else-if="!isDirectResource">
                · B 站增强直搜模式
              </template>
            </template>
          </p>
        </div>

        <div class="flex items-center gap-2 shrink-0">
          <button
            v-if="store.searchResponse?.intent === 'bili_fav'"
            @click="importCurrentFav"
            class="px-3.5 py-1.5 rounded-full bg-[var(--lm-surface)] hover:bg-[var(--lm-surface-hover)] border border-[var(--lm-border)] text-xs font-medium flex items-center gap-1.5 cursor-pointer"
          >
            <FolderHeart class="w-3.5 h-3.5 text-[var(--lm-accent)]" /> 整夹导入为歌单
          </button>
          <button
            v-if="store.searchItems.length > 0"
            @click="playAllItems(store.searchItems)"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer shadow-sm"
          >
            <Play class="w-3.5 h-3.5 fill-current" /> 播放全部
          </button>
        </div>
      </div>

      <!-- Dual-Track Tabs (for keyword queries) -->
      <div
        v-if="!isDirectResource"
        class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--lm-border)] pb-2.5"
      >
        <div class="flex items-center gap-2">
          <button
            @click="switchMode('music_catalog')"
            class="px-3.5 py-1.5 rounded-full text-xs font-semibold transition-colors cursor-pointer"
            :class="
              store.activeSearchMode === 'music_catalog' && store.searchScope !== 'local'
                ? 'bg-[var(--lm-accent)] text-white shadow-sm'
                : 'bg-[var(--lm-surface)] text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)] border border-[var(--lm-border)]'
            "
          >
            歌曲 / 歌手（推荐）
          </button>
          <button
            @click="switchMode('bili_direct')"
            class="px-3.5 py-1.5 rounded-full text-xs font-semibold transition-colors cursor-pointer"
            :class="
              store.activeSearchMode === 'bili_direct' && store.searchScope !== 'local'
                ? 'bg-[var(--lm-accent)] text-white shadow-sm'
                : 'bg-[var(--lm-surface)] text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)] border border-[var(--lm-border)]'
            "
          >
            B 站直搜 / 翻唱与现场
          </button>
          <button
            @click="switchScope('local')"
            class="px-3 py-1.5 rounded-full text-xs font-medium transition-colors cursor-pointer"
            :class="
              store.searchScope === 'local'
                ? 'bg-[var(--lm-accent)] text-white shadow-sm'
                : 'bg-[var(--lm-surface)] text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)] border border-[var(--lm-border)]'
            "
          >
            仅本地曲库
          </button>
        </div>
      </div>

      <!-- AI Natural-Language Query Rewrite Banner -->
      <div
        v-if="store.searchAiRewrite && !isDirectResource"
        class="p-3 rounded-2xl bg-[var(--lm-accent-soft)] border border-[var(--lm-accent)]/30 flex flex-wrap items-center justify-between gap-2 text-xs"
      >
        <div class="flex flex-wrap items-center gap-2 min-w-0">
          <Sparkles class="w-4 h-4 text-[var(--lm-accent)] shrink-0" />
          <span class="font-semibold text-[var(--lm-text)]">
            AI 语义理解：已按「{{ store.searchAiRewrite.effective_query }}」检索
          </span>
          <span v-if="store.searchAiRewrite.reason" class="text-[var(--lm-text-secondary)]">
            · {{ store.searchAiRewrite.reason }}
          </span>
          <span
            v-for="tag in store.searchAiRewrite.tags"
            :key="tag"
            class="px-2 py-0.5 rounded-full bg-[var(--lm-main-bg)]/80 text-[var(--lm-accent)] text-[10px] font-medium"
          >
            #{{ tag }}
          </span>
        </div>
      </div>

      <!-- Filter & Sort Pills -->
      <div
        v-if="!isDirectResource && store.searchScope !== 'local'"
        class="flex items-center gap-2 overflow-x-auto pb-1 whitespace-nowrap text-xs"
      >
        <!-- BiliDirect Scope & Sort -->
        <template v-if="store.activeSearchMode === 'bili_direct'">
          <button
            v-for="sc in SCOPE_OPTIONS_BILI.slice(0, 2)"
            :key="sc.id"
            @click="switchScope(sc.id)"
            class="px-3 py-1 rounded-full border transition-colors cursor-pointer shrink-0"
            :class="
              store.searchScope === sc.id || (sc.id === 'all' && store.searchScope === 'music_zone')
                ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] font-semibold'
                : 'border-[var(--lm-border)] bg-[var(--lm-surface)] text-[var(--lm-text-secondary)]'
            "
          >
            {{ sc.label }}
          </button>
          <span class="w-[1px] h-4 bg-[var(--lm-border)] shrink-0"></span>
          <button
            v-for="st in SORT_OPTIONS"
            :key="st.id"
            @click="switchSort(st.id)"
            class="px-3 py-1 rounded-full border transition-colors cursor-pointer shrink-0"
            :class="
              store.searchSort === st.id
                ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] font-semibold'
                : 'border-[var(--lm-border)] bg-[var(--lm-surface)] text-[var(--lm-text-secondary)]'
            "
          >
            {{ st.label }}
          </button>
          <span class="w-[1px] h-4 bg-[var(--lm-border)] shrink-0"></span>
        </template>

        <!-- Version Chips -->
        <button
          v-for="v in VERSION_OPTIONS"
          :key="v.id"
          @click="switchVersion(v.id)"
          class="px-3 py-1 rounded-full border transition-colors cursor-pointer shrink-0"
          :class="
            store.searchVersion === v.id
              ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] font-semibold'
              : 'border-[var(--lm-border)] bg-[var(--lm-surface)] text-[var(--lm-text-secondary)]'
          "
        >
          {{ v.label }}
        </button>
      </div>

      <!-- External Playlist Import Hint Card -->
      <div
        v-if="store.searchResponse?.intent === 'external_playlist_hint'"
        class="p-5 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-accent)]/40 flex flex-wrap items-center justify-between gap-4"
      >
        <div class="flex items-center gap-3.5 min-w-0">
          <div class="w-11 h-11 rounded-xl bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center shrink-0">
            <ArrowLeftRight class="w-5 h-5" />
          </div>
          <div class="min-w-0">
            <div class="text-sm font-bold text-[var(--lm-text)]">
              识别到 {{ store.searchResponse.external_platform }} 歌单链接
            </div>
            <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5 truncate">
              使用「跨平台歌单导入工作台」可批量自动匹配高音质音源并支持断点续传
            </div>
          </div>
        </div>
        <button
          @click="jumpToExternalImport"
          class="px-4 py-2 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer shrink-0"
        >
          前往导入工作台 →
        </button>
      </div>

      <!-- Degrade / Rate-Limit Recovery Banner -->
      <div
        v-if="store.searchDegrade"
        class="p-3.5 rounded-xl bg-amber-500/10 border border-amber-500/30 flex flex-wrap items-center justify-between gap-3 text-xs"
      >
        <div class="flex items-center gap-2 text-amber-600 dark:text-amber-400 min-w-0">
          <AlertTriangle class="w-4 h-4 shrink-0" />
          <span>
            {{ store.searchDegrade.message }}
            <template v-if="store.searchDegrade.retry_after_sec">
              （建议等待 {{ store.searchDegrade.retry_after_sec }} 秒）
            </template>
          </span>
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <button
            v-if="store.searchDegrade.reason === 'rate_limited' && store.authState.status === 'logged_out'"
            @click="store.showQrModal = true"
            class="px-3 py-1 rounded-full bg-[var(--lm-accent)] text-white font-medium cursor-pointer"
          >
            扫码登录缓解风控
          </button>
          <button
            @click="store.runSearch({ query: store.committedSearchQuery })"
            class="px-3 py-1 rounded-full bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] cursor-pointer"
          >
            重试
          </button>
        </div>
      </div>

      <!-- Artist Direct Card -->
      <div
        v-if="store.searchArtistCard && !store.loadingSearch"
        class="p-4 rounded-2xl bg-gradient-to-r from-[var(--lm-accent-soft)] via-[var(--lm-surface)] to-[var(--lm-surface)] border border-[var(--lm-border)] flex flex-wrap items-center justify-between gap-4"
      >
        <div class="flex items-center gap-3.5 min-w-0">
          <div class="w-14 h-14 rounded-full overflow-hidden bg-[var(--lm-accent)]/20 border-2 border-[var(--lm-accent)]/40 flex items-center justify-center shrink-0">
            <img
              v-if="store.searchArtistCard.avatar_url"
              :src="store.resolveCover(store.searchArtistCard.avatar_url)"
              class="w-full h-full object-cover"
              referrerpolicy="no-referrer"
            />
            <span v-else class="text-xl font-extrabold text-[var(--lm-accent)]">
              {{ store.searchArtistCard.name.slice(0, 1) }}
            </span>
          </div>
          <div class="min-w-0">
            <div class="flex items-center gap-2">
              <span class="px-1.5 py-0.5 rounded text-[10px] font-bold bg-[var(--lm-accent)] text-white">
                歌手
              </span>
              <span class="text-base font-extrabold text-[var(--lm-text)] truncate">
                {{ store.searchArtistCard.name }}
              </span>
            </div>
            <div class="text-xs text-[var(--lm-text-secondary)] mt-1 truncate">
              <template v-if="store.searchArtistCard.aliases.length">
                {{ store.searchArtistCard.aliases.slice(0, 3).join(" / ") }} ·
              </template>
              代表单曲 {{ store.searchArtistCard.catalog_track_count ?? store.searchItems.length }} 首
              <template v-if="store.searchArtistCard.local_track_count > 0">
                · 你的曲库已有 {{ store.searchArtistCard.local_track_count }} 首
              </template>
            </div>
          </div>
        </div>
        <button
          v-if="store.searchItems.length > 0"
          @click="playAllItems(store.searchItems)"
          class="px-4 py-2 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer shadow-sm shrink-0"
        >
          <Play class="w-3.5 h-3.5 fill-current" /> 播放热门单曲
        </button>
      </div>

      <!-- Collapsible Local Matches Strip -->
      <div
        v-if="store.searchLocalMatches.length > 0 && store.searchScope !== 'local' && !store.loadingSearch"
        class="rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] overflow-hidden"
      >
        <button
          @click="showLocalMatches = !showLocalMatches"
          class="w-full px-3.5 py-2.5 flex items-center justify-between text-xs font-semibold text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)] cursor-pointer"
        >
          <span class="flex items-center gap-1.5">
            <Disc3 class="w-4 h-4 text-[var(--lm-accent)]" />
            你的曲库中已有 {{ store.searchLocalMatches.length }} 首相关歌曲
          </span>
          <ChevronUp v-if="showLocalMatches" class="w-4 h-4 text-[var(--lm-text-muted)]" />
          <ChevronDown v-else class="w-4 h-4 text-[var(--lm-text-muted)]" />
        </button>
        <div v-if="showLocalMatches" class="divide-y divide-[var(--lm-border)]/50 border-t border-[var(--lm-border)]/60">
          <div
            v-for="lm in store.searchLocalMatches"
            :key="'local-' + lm.track.id"
            @click="store.playSearchItem(lm, store.searchLocalMatches)"
            class="px-3.5 py-2 flex items-center gap-3 hover:bg-[var(--lm-surface-hover)] cursor-pointer"
          >
            <div class="w-8 h-8 rounded overflow-hidden bg-[var(--lm-main-bg)] shrink-0">
              <img
                v-if="lm.track.cover_url"
                :src="store.resolveCover(lm.track.cover_url)"
                class="w-full h-full object-cover"
                referrerpolicy="no-referrer"
              />
            </div>
            <div class="min-w-0 flex-1">
              <div class="text-xs font-medium text-[var(--lm-text)] truncate">{{ lm.track.title }}</div>
              <div class="text-[11px] text-[var(--lm-text-muted)] truncate">{{ lm.track.artist }}</div>
            </div>
            <span class="text-[11px] font-mono text-[var(--lm-text-muted)] shrink-0">
              {{ formatMs(lm.track.total_dur_ms) }}
            </span>
          </div>
        </div>
      </div>

      <!-- Loading Skeleton -->
      <div v-if="store.loadingSearch" class="space-y-2 py-2">
        <div
          v-for="i in 6"
          :key="i"
          class="h-14 rounded-xl bg-[var(--lm-surface)] animate-pulse"
        ></div>
      </div>

      <!-- Error State -->
      <div
        v-else-if="store.searchError && store.searchItems.length === 0"
        class="py-12 px-4 text-center space-y-3 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)]"
      >
        <div class="text-sm font-semibold text-[var(--lm-text)]">搜索暂时遇到异常</div>
        <div class="text-xs text-[var(--lm-text-muted)]">{{ store.searchError }}</div>
        <div class="flex items-center justify-center gap-2 pt-1">
          <button
            @click="store.runSearch({ query: store.committedSearchQuery })"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold cursor-pointer"
          >
            重新搜索
          </button>
          <button
            @click="switchScope('local')"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-xs text-[var(--lm-text)] cursor-pointer"
          >
            仅搜索本地曲库
          </button>
        </div>
      </div>

      <!-- Empty Result State -->
      <div
        v-else-if="store.searchItems.length === 0 && store.searchResponse?.intent !== 'external_playlist_hint'"
        class="py-12 px-4 text-center space-y-3 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)]"
      >
        <div class="text-sm font-semibold text-[var(--lm-text)]">
          未找到与 “{{ store.committedSearchQuery }}” 匹配的歌曲
        </div>
        <div class="text-xs text-[var(--lm-text-muted)]">
          可以尝试切换到全站搜索、切换另一搜索轨道或检查关键词拼写
        </div>
        <div class="flex flex-wrap items-center justify-center gap-2 pt-1">
          <button
            v-if="store.activeSearchMode === 'music_catalog'"
            @click="switchMode('bili_direct')"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold cursor-pointer"
          >
            改用 B 站直搜
          </button>
          <button
            v-if="store.searchScope !== 'all_zones'"
            @click="switchScope('all_zones')"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold cursor-pointer"
          >
            在全站重新搜索
          </button>
          <button
            v-if="store.searchVersion !== 'all'"
            @click="switchVersion('all')"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-xs text-[var(--lm-text)] cursor-pointer"
          >
            清除版本筛选
          </button>
        </div>
      </div>

      <!-- Main Result List -->
      <div v-else-if="store.searchItems.length > 0" class="w-full space-y-2">
        <!-- Expand to all zones suggestion strip -->
        <div
          v-if="store.searchResponse?.suggest_expand_all_zones"
          class="px-3.5 py-2 rounded-xl bg-[var(--lm-surface)] border border-[var(--lm-border)] flex items-center justify-between gap-2 text-xs"
        >
          <span class="text-[var(--lm-text-secondary)]">音乐区结果较少，要不要在全站继续查找？</span>
          <button
            @click="switchScope('all_zones')"
            class="px-3 py-1 rounded-full bg-[var(--lm-accent)] text-white font-semibold cursor-pointer shrink-0"
          >
            扩展至全站搜索
          </button>
        </div>

        <!-- PC 12-Col Header -->
        <div
          class="hidden md:grid grid-cols-12 gap-2 px-3 py-2 text-xs border-b border-[var(--lm-border)] text-[var(--lm-text-muted)]"
        >
          <div class="col-span-5 pl-1">歌曲</div>
          <div class="col-span-3">歌手 / UP主</div>
          <div class="col-span-3">专辑 / 音源状态</div>
          <div class="col-span-1 text-right pr-1">时长</div>
        </div>

        <div class="divide-y divide-[var(--lm-border)]/50">
          <div
            v-for="(item, idx) in store.searchItems"
            :key="item.track.id + '-' + idx"
            class="group relative rounded-lg transition-colors"
            :class="{
              'bg-[var(--lm-accent-soft)]': currentTrackId === item.track.id,
              'ring-1 ring-[var(--lm-accent)]':
                store.searchResponse?.highlight_part === item.track.part_index &&
                store.searchResponse?.intent === 'bili_video',
            }"
          >
            <!-- MOBILE CARD (< 768px) -->
            <div
              @click="store.playSearchItem(item, store.searchItems)"
              class="flex md:hidden items-center gap-3 px-2 py-2.5 min-h-[64px] active:bg-[var(--lm-surface-hover)] cursor-pointer"
            >
              <div class="w-11 h-11 rounded-lg overflow-hidden shrink-0 bg-[var(--lm-surface)]">
                <img
                  v-if="item.track.cover_url"
                  :src="store.resolveCover(item.track.cover_url)"
                  class="w-full h-full object-cover"
                  referrerpolicy="no-referrer"
                  loading="lazy"
                />
                <div v-else class="w-full h-full flex items-center justify-center text-[var(--lm-accent)] font-bold">
                  ♪
                </div>
              </div>

              <div class="min-w-0 flex-1">
                <div class="flex items-center gap-1.5 min-w-0">
                  <span
                    class="text-sm font-medium truncate"
                    :class="currentTrackId === item.track.id ? 'text-[var(--lm-accent)] font-semibold' : 'text-[var(--lm-text)]'"
                  >
                    <template
                      v-for="(seg, si) in splitHighlight(item.track.title, store.committedSearchQuery)"
                      :key="si"
                    >
                      <span :class="seg.hit ? 'text-[var(--lm-accent)] font-semibold' : ''">{{ seg.text }}</span>
                    </template>
                  </span>
                  <span
                    v-for="badge in item.badges.slice(0, 2)"
                    :key="badge"
                    class="shrink-0 px-1 rounded text-[10px] font-medium border leading-tight"
                    :class="
                      badge === '官方厂牌' || badge === '官方MV'
                        ? 'border-[var(--lm-accent)]/60 text-[var(--lm-accent)]'
                        : badge === 'AI翻唱'
                          ? 'border-rose-500/50 text-rose-500'
                          : 'border-[var(--lm-border)] text-[var(--lm-text-muted)]'
                    "
                  >
                    {{ badge }}
                  </span>
                </div>
                <div class="text-xs text-[var(--lm-text-muted)] truncate mt-0.5">
                  {{ item.track.artist }}
                  <template v-if="item.track.album && item.track.album !== 'B站音乐'"> · {{ item.track.album }}</template>
                  <template v-else-if="item.play_count"> · {{ formatPlays(item.play_count) }}播放</template>
                </div>
              </div>

              <button
                @click.stop="store.openSourcePicker(item)"
                class="w-9 h-9 flex items-center justify-center rounded-full text-[var(--lm-text-secondary)] shrink-0"
                title="切换音源"
                aria-label="切换音源"
              >
                <Shuffle class="w-4 h-4" />
              </button>

              <button
                @click.stop="store.dispatch({ type: 'toggle_like', payload: { track: item.track } })"
                class="w-9 h-9 flex items-center justify-center rounded-full text-[var(--lm-text-secondary)] shrink-0"
                :class="{ 'text-rose-500': item.track.is_liked }"
                aria-label="我喜欢"
              >
                <Heart class="w-4 h-4" :class="{ 'fill-current': item.track.is_liked }" />
              </button>

              <button
                @click.stop="openMobileActions(item)"
                class="w-9 h-9 flex items-center justify-center rounded-full text-[var(--lm-text-secondary)] shrink-0"
                aria-label="更多操作"
              >
                <MoreHorizontal class="w-5 h-5" />
              </button>
            </div>

            <!-- PC / DESKTOP 12-COL ROW (>= 768px) -->
            <div
              @dblclick="store.playSearchItem(item, store.searchItems)"
              class="hidden md:grid grid-cols-12 gap-2 items-center px-3 py-2.5 cursor-default hover:bg-[var(--lm-surface-hover)] rounded-lg"
            >
              <!-- Col 1: Cover + Title + Badges + Hover Actions -->
              <div class="col-span-5 flex items-center gap-3 min-w-0">
                <div class="relative w-10 h-10 rounded-md overflow-hidden shrink-0 bg-[var(--lm-surface)]">
                  <img
                    v-if="item.track.cover_url"
                    :src="store.resolveCover(item.track.cover_url)"
                    class="w-full h-full object-cover"
                    referrerpolicy="no-referrer"
                    loading="lazy"
                  />
                  <div v-else class="w-full h-full flex items-center justify-center text-[var(--lm-accent)] font-bold">
                    ♪
                  </div>
                  <button
                    @click.stop="store.playSearchItem(item, store.searchItems)"
                    class="absolute inset-0 bg-black/40 opacity-0 group-hover:opacity-100 transition-opacity flex items-center justify-center text-white cursor-pointer"
                    title="立即播放"
                  >
                    <Play class="w-4 h-4 fill-current" />
                  </button>
                </div>

                <div class="min-w-0 flex-1">
                  <div class="flex items-center gap-1.5 min-w-0">
                    <span
                      class="text-sm font-medium truncate"
                      :class="currentTrackId === item.track.id ? 'text-[var(--lm-accent)]' : 'text-[var(--lm-text)]'"
                      :title="item.track.origin_title || item.track.title"
                    >
                      <template
                        v-for="(seg, si) in splitHighlight(item.track.title, store.committedSearchQuery)"
                        :key="si"
                      >
                        <span :class="seg.hit ? 'text-[var(--lm-accent)] font-semibold' : ''">{{ seg.text }}</span>
                      </template>
                    </span>

                    <span
                      v-for="badge in item.badges.slice(0, 3)"
                      :key="badge"
                      class="shrink-0 px-1 py-0.2 rounded text-[10px] font-medium border leading-tight"
                      :class="
                        badge === '官方厂牌' || badge === '官方MV'
                          ? 'border-[var(--lm-accent)]/60 bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]'
                          : badge === 'AI翻唱'
                            ? 'border-rose-500/50 text-rose-500'
                            : badge === '在曲库中' || badge === '已就绪' || badge === '已指定音源'
                              ? 'border-emerald-500/50 text-emerald-600 dark:text-emerald-400'
                              : 'border-[var(--lm-border)] text-[var(--lm-text-muted)]'
                      "
                    >
                      {{ badge }}
                    </span>

                    <span
                      v-if="item.title_confidence === 'raw_fallback'"
                      class="shrink-0 px-1 rounded text-[10px] bg-[var(--lm-surface)] text-[var(--lm-text-muted)]"
                      title="原标题未含标准曲名格式，悬停可查看完整原始标题"
                    >
                      原标题
                    </span>
                  </div>

                  <!-- Hover Quick Actions -->
                  <div class="hidden group-hover:flex items-center gap-2 mt-0.5 text-[var(--lm-text-secondary)]">
                    <button
                      @click.stop="store.playSearchItem(item, store.searchItems)"
                      class="hover:text-[var(--lm-accent)] cursor-pointer"
                      title="立即播放"
                    >
                      <Play class="w-3.5 h-3.5" />
                    </button>
                    <button
                      @click.stop="store.dispatch({ type: 'toggle_like', payload: { track: item.track } })"
                      class="hover:text-rose-500 cursor-pointer"
                      :class="{ 'text-rose-500': item.track.is_liked }"
                      title="我喜欢"
                    >
                      <Heart class="w-3.5 h-3.5" :class="{ 'fill-current': item.track.is_liked }" />
                    </button>
                    <button
                      @click.stop="store.dispatch({ type: 'enqueue_next', payload: { track: item.track } })"
                      class="hover:text-[var(--lm-accent)] cursor-pointer"
                      title="下一首播放"
                    >
                      <ListPlus class="w-3.5 h-3.5" />
                    </button>
                    <button
                      @click.stop="addMenuId = addMenuId === item.track.id ? null : item.track.id"
                      class="hover:text-[var(--lm-accent)] cursor-pointer"
                      title="添加到歌单"
                    >
                      <Plus class="w-3.5 h-3.5" />
                    </button>
                    <button
                      @click.stop="store.openSourcePicker(item)"
                      class="hover:text-[var(--lm-accent)] flex items-center gap-0.5 text-[11px] cursor-pointer"
                      title="切换 / 试听其他 Top 5 音源版本"
                    >
                      <Shuffle class="w-3.5 h-3.5" /> 换源
                    </button>
                    <button
                      v-if="item.track.bvid && !isDirectResource"
                      @click.stop="store.toggleExpandMultiP(item.track.bvid)"
                      class="hover:text-[var(--lm-accent)] flex items-center gap-0.5 text-[11px] cursor-pointer"
                      title="查看 / 展开该视频全部分 P"
                    >
                      <Layers class="w-3.5 h-3.5" /> 分P
                    </button>
                    <button
                      v-if="item.track.bvid"
                      @click.stop="openBili(item.track)"
                      class="hover:text-[var(--lm-accent)] cursor-pointer"
                      title="打开原页面"
                    >
                      <ExternalLink class="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>

                <!-- Add to Playlist Popover -->
                <div
                  v-if="addMenuId === item.track.id"
                  class="absolute left-56 top-10 z-30 w-48 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] shadow-lg"
                  @click.stop
                >
                  <div class="px-3 py-1 text-[11px] font-medium text-[var(--lm-text-muted)]">添加到歌单</div>
                  <div v-if="customPlaylists.length === 0" class="px-3 py-2 text-xs text-[var(--lm-text-muted)]">
                    暂无自建歌单
                  </div>
                  <button
                    v-for="pl in customPlaylists"
                    :key="pl.id"
                    @click="
                      store.dispatch({
                        type: 'add_track_to_playlist',
                        payload: { playlist_id: pl.id, track: item.track },
                      });
                      addMenuId = null;
                    "
                    class="w-full text-left px-3 py-1.5 text-xs hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text)] truncate cursor-pointer"
                  >
                    {{ pl.name }}
                  </button>
                </div>
              </div>

              <!-- Col 2: Artist / Uploader -->
              <div class="col-span-3 min-w-0">
                <div class="text-xs text-[var(--lm-text-secondary)] truncate flex items-center gap-1">
                  <ShieldCheck
                    v-if="item.is_verified_label"
                    class="w-3.5 h-3.5 text-[var(--lm-accent)] shrink-0"
                    title="已核验官方音乐厂牌"
                  />
                  <span class="truncate">{{ item.track.artist }}</span>
                </div>
                <div
                  v-if="item.uploader && item.artist_reliable && item.uploader !== item.track.artist"
                  class="text-[11px] text-[var(--lm-text-muted)] truncate"
                >
                  UP: {{ item.uploader }}
                </div>
              </div>

              <!-- Col 3: Album / Source Metadata + Alternatives Toggle -->
              <div class="col-span-3 text-xs text-[var(--lm-text-muted)] min-w-0 space-y-0.5">
                <div class="truncate">
                  <template v-if="item.track.album && item.track.album !== 'B站音乐'">
                    《{{ item.track.album }}》
                  </template>
                  <template v-else-if="item.source_status === 'lazy_pending'">
                    标准曲库 · 点击自动匹配音源
                  </template>
                  <template v-else-if="item.play_count">
                    {{ formatPlays(item.play_count) }} 播放
                  </template>
                  <template v-else>单曲</template>
                </div>
                <button
                  v-if="item.alternatives.length > 0"
                  @click.stop="toggleAlts(item.track.id)"
                  class="text-[11px] text-[var(--lm-accent)] hover:underline flex items-center gap-0.5 cursor-pointer"
                >
                  另有 {{ item.alternatives.length }} 个版本
                  <ChevronUp v-if="expandedAlts[item.track.id]" class="w-3 h-3" />
                  <ChevronDown v-else class="w-3 h-3" />
                </button>
              </div>

              <!-- Col 4: Duration + Heart -->
              <div class="col-span-1 flex items-center justify-end gap-2 pr-1">
                <button
                  v-if="item.track.is_liked"
                  @click.stop="store.dispatch({ type: 'toggle_like', payload: { track: item.track } })"
                  class="text-rose-500 cursor-pointer"
                  title="已收藏"
                >
                  <Heart class="w-3.5 h-3.5 fill-current" />
                </button>
                <span class="text-xs font-mono text-[var(--lm-text-muted)]">
                  {{ formatMs(item.track.total_dur_ms) }}
                </span>
              </div>
            </div>

            <!-- Inline Expanded Multi-P Sub-List -->
            <div
              v-if="item.track.bvid && store.expandedMultiP[item.track.bvid]"
              class="mx-3 mb-2.5 p-2.5 rounded-xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-1.5 text-xs"
            >
              <div class="flex items-center justify-between text-[11px] text-[var(--lm-text-muted)]">
                <span>视频分 P 列表（{{ item.track.bvid }}）</span>
                <button
                  @click="store.toggleExpandMultiP(item.track.bvid!)"
                  class="hover:text-[var(--lm-text)] cursor-pointer"
                >
                  收起
                </button>
              </div>
              <div v-if="store.expandedMultiP[item.track.bvid].loading" class="py-3 text-center text-[var(--lm-text-muted)]">
                正在读取视频分 P...
              </div>
              <div v-else-if="store.expandedMultiP[item.track.bvid].error" class="py-2 text-rose-500">
                {{ store.expandedMultiP[item.track.bvid].error }}
              </div>
              <div v-else class="max-h-56 overflow-y-auto divide-y divide-[var(--lm-border)]/50">
                <div
                  v-for="part in store.expandedMultiP[item.track.bvid].tracks"
                  :key="part.id"
                  @click="playExpandedPart(part, store.expandedMultiP[item.track.bvid!].tracks)"
                  class="py-1.5 px-2 rounded hover:bg-[var(--lm-surface-hover)] flex items-center justify-between gap-2 cursor-pointer"
                >
                  <span class="truncate text-[var(--lm-text)]">
                    <span class="font-mono text-[var(--lm-accent)] mr-1.5">P{{ part.part_index }}</span>
                    {{ part.title }}
                  </span>
                  <span class="font-mono text-[11px] text-[var(--lm-text-muted)] shrink-0">
                    {{ formatMs(part.total_dur_ms) }}
                  </span>
                </div>
              </div>
            </div>

            <!-- Inline Folded Same-Song Alternatives -->
            <div
              v-if="expandedAlts[item.track.id] && item.alternatives.length > 0"
              class="mx-3 mb-2.5 p-2.5 rounded-xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-1 text-xs"
            >
              <div class="text-[11px] text-[var(--lm-text-muted)] mb-1">同曲其他音源版本</div>
              <div
                v-for="alt in item.alternatives"
                :key="alt.track.id"
                @click="store.playSearchItem(alt, [alt, ...item.alternatives])"
                class="py-1.5 px-2 rounded hover:bg-[var(--lm-surface-hover)] flex items-center justify-between gap-2 cursor-pointer"
              >
                <div class="min-w-0 flex-1 truncate">
                  <span class="text-[var(--lm-text)]">{{ alt.track.origin_title || alt.track.title }}</span>
                  <span class="text-[11px] text-[var(--lm-text-muted)] ml-2">UP: {{ alt.uploader }}</span>
                </div>
                <span class="font-mono text-[11px] text-[var(--lm-text-muted)] shrink-0">
                  {{ formatMs(alt.track.total_dur_ms) }}
                </span>
              </div>
            </div>
          </div>
        </div>

        <!-- Pagination Load More -->
        <div v-if="store.searchHasMore" class="pt-4 pb-2 flex justify-center">
          <button
            @click="store.loadMoreSearch()"
            :disabled="store.loadingMoreSearch"
            class="px-6 py-2 rounded-full bg-[var(--lm-surface)] hover:bg-[var(--lm-surface-hover)] border border-[var(--lm-border)] text-xs font-medium text-[var(--lm-text)] flex items-center gap-2 cursor-pointer disabled:opacity-60"
          >
            <RefreshCw v-if="store.loadingMoreSearch" class="w-3.5 h-3.5 animate-spin text-[var(--lm-accent)]" />
            <span>{{ store.loadingMoreSearch ? "正在加载下一页..." : "加载更多结果" }}</span>
          </button>
        </div>
      </div>
    </template>
  </div>
</template>
