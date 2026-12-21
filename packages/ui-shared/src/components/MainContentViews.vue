<script setup lang="ts">
import { computed, ref } from "vue";
import {
  Sparkles,
  Heart,
  Clock,
  ArrowLeftRight,
  Plus,
  RefreshCw,
  Play,
  Radio,
  ListMusic,
  FolderHeart,
  Trash2,
  Settings,
  Search,
} from "lucide-vue-next";
import { useAppStore } from "@lemusic/app-state";
import type { Track } from "@lemusic/core-sdk";
import TrackList from "./TrackList.vue";
import ImportWorkbench from "./ImportWorkbench.vue";
import SettingsView from "./SettingsView.vue";

const store = useAppStore();
const newPlaylistName = ref("");
const newPlaylistDesc = ref("");
const playlistFilter = ref("");

const recTracks = computed(() => store.recommendations.map((r) => r.track));
const FEEDBACK_ACTION_LABELS: Record<string, string> = {
  more: "多推荐",
  less: "少推荐",
  less_artist: "少推歌手",
  dislike: "已屏蔽",
};

const recReasons = computed(() => {
  const m: Record<string, string> = {};
  for (const r of store.recommendations) {
    m[r.track.id] = [r.reason, r.source_tag].filter(Boolean).join(" · ");
  }
  return m;
});

const userPlaylists = computed(() =>
  store.playlists.filter((p) => p.origin_type !== "liked")
);

const likedPlaylist = computed(() =>
  store.playlists.find((p) => p.origin_type === "liked")
);

const filteredPlaylistTracks = computed(() => {
  const list = store.currentPlaylistDetail?.tracks ?? [];
  const q = playlistFilter.value.trim().toLowerCase();
  if (!q) return list;
  return list.filter(
    (t) =>
      t.title.toLowerCase().includes(q) ||
      t.artist.toLowerCase().includes(q) ||
      t.origin_title.toLowerCase().includes(q)
  );
});

const MUSIC_CHANNELS = [
  { rid: 3, label: "全站音乐榜" },
  { rid: 28, label: "原创音乐" },
  { rid: 31, label: "翻唱精选" },
  { rid: 30, label: "VOCALOID" },
  { rid: 59, label: "器乐演奏" },
  { rid: 29, label: "音乐现场" },
];

async function submitNewPlaylist() {
  if (!newPlaylistName.value.trim()) return;
  await store.dispatch({
    type: "create_playlist",
    payload: {
      name: newPlaylistName.value.trim(),
      description: newPlaylistDesc.value.trim(),
    },
  });
  newPlaylistName.value = "";
  newPlaylistDesc.value = "";
  store.showNewPlaylistModal = false;
}

function playAll(tracks: Track[]) {
  if (tracks.length === 0) return;
  store.dispatch({
    type: "play_track",
    payload: { track: tracks[0], replace_queue: tracks },
  });
}
</script>

<template>
  <!-- VIEW 1: Recommend -->
  <div v-if="store.activeView === 'recommend'" class="space-y-5 md:space-y-6">
    <div class="flex items-center justify-between gap-2">
      <div>
        <h1 class="text-xl md:text-2xl font-extrabold tracking-tight text-[var(--lm-text)]">
          Hi，今日为你推荐
        </h1>
        <p class="text-xs text-[var(--lm-text-secondary)] mt-1">
          按你的收藏、歌单和听歌偏好本地智能生成
        </p>
      </div>
      <button
        @click="store.feedback('refresh')"
        :disabled="store.loadingRecs"
        class="px-3.5 py-1.5 rounded-full bg-[var(--lm-surface)] hover:bg-[var(--lm-surface-hover)] border border-[var(--lm-border)] text-xs flex items-center gap-1.5 cursor-pointer shrink-0"
      >
        <RefreshCw class="w-3.5 h-3.5" :class="{ 'animate-spin': store.loadingRecs }" />
        换一批
      </button>
    </div>

    <div class="grid grid-cols-2 lg:grid-cols-4 gap-3 md:gap-4">
      <div
        @click="store.dispatch({ type: 'start_private_fm' })"
        class="p-3.5 md:p-4 rounded-2xl bg-gradient-to-br from-[#1ECE9A] to-[#0FA678] text-white cursor-pointer hover:brightness-105 transition-all shadow-md shadow-emerald-500/15 space-y-2.5 md:space-y-3"
      >
        <div class="flex items-center justify-between">
          <Radio class="w-5 h-5 md:w-6 md:h-6" />
          <span class="px-2 py-0.5 rounded-full bg-white/20 text-[10px] md:text-[11px] font-medium">
            无限连播
          </span>
        </div>
        <div>
          <div class="text-sm md:text-base font-bold">私人漫游 FM</div>
          <div class="text-[11px] md:text-xs text-white/80 mt-0.5 truncate">按你的口味无限续播</div>
        </div>
      </div>

      <div
        @click="playAll(recTracks)"
        class="p-3.5 md:p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer transition-all space-y-2.5 md:space-y-3"
      >
        <div class="flex items-center justify-between">
          <Sparkles class="w-5 h-5 md:w-6 md:h-6 text-[var(--lm-accent)]" />
          <span class="text-[11px] font-mono text-[var(--lm-text-muted)]">Daily 30</span>
        </div>
        <div>
          <div class="text-sm md:text-base font-bold text-[var(--lm-text)]">每日推荐歌单</div>
          <div class="text-[11px] md:text-xs text-[var(--lm-text-secondary)] mt-0.5 truncate">
            一键播放今日 {{ recTracks.length }} 首精选
          </div>
        </div>
      </div>

      <div
        @click="
          store.activeView = 'import';
          store.refreshImportJobs();
        "
        class="p-3.5 md:p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer transition-all space-y-2.5 md:space-y-3"
      >
        <div class="flex items-center justify-between">
          <ArrowLeftRight class="w-5 h-5 md:w-6 md:h-6 text-sky-500" />
          <span class="text-[11px] text-[var(--lm-text-muted)]">一键迁移</span>
        </div>
        <div>
          <div class="text-sm md:text-base font-bold text-[var(--lm-text)]">导入外部歌单</div>
          <div class="text-[11px] md:text-xs text-[var(--lm-text-secondary)] mt-0.5 truncate">
            网易云 / QQ / Spotify
          </div>
        </div>
      </div>

      <div
        @click="store.activeView = 'recent'"
        class="p-3.5 md:p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer transition-all space-y-2.5 md:space-y-3"
      >
        <div class="flex items-center justify-between">
          <Heart class="w-5 h-5 md:w-6 md:h-6 text-rose-500" />
          <span class="text-[11px] font-mono text-[var(--lm-text-muted)]">
            {{ store.tasteSummary?.total_listen_minutes ?? 0 }} 分钟
          </span>
        </div>
        <div>
          <div class="text-sm md:text-base font-bold text-[var(--lm-text)]">听歌画像</div>
          <div class="text-[11px] md:text-xs text-[var(--lm-text-secondary)] mt-0.5 truncate">
            {{
              store.tasteSummary?.top_artists[0]?.[0]
                ? `最常听：${store.tasteSummary.top_artists[0][0]}`
                : "已收藏 " + (store.tasteSummary?.liked_count ?? 0) + " 首音乐"
            }}
          </div>
        </div>
      </div>
    </div>

    <div class="space-y-3">
      <div class="flex items-center justify-between">
        <h2 class="text-base font-bold text-[var(--lm-text)]">精选推荐曲目</h2>
        <button
          @click="playAll(recTracks)"
          class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
        >
          <Play class="w-3.5 h-3.5 fill-current" /> 播放全部
        </button>
      </div>

      <div v-if="store.feedbackHistory.length" class="text-xs text-[var(--lm-text-secondary)]">
        <details>
          <summary class="cursor-pointer">管理推荐反馈（{{ store.feedbackHistory.length }}）</summary>
          <div class="max-h-40 overflow-auto mt-2 space-y-1">
            <div v-for="item in store.feedbackHistory" :key="item.track_id" class="flex items-center gap-3 py-1">
              <span class="px-1.5 py-0.5 rounded bg-[var(--lm-surface-hover)] text-[10px] shrink-0">
                {{ FEEDBACK_ACTION_LABELS[item.action] ?? item.action }}
              </span>
              <span class="truncate">
                {{ item.title }}<template v-if="item.artist && item.artist !== '未知歌手'"> · {{ item.artist }}</template>
              </span>
              <button
                class="text-[var(--lm-accent)] shrink-0 cursor-pointer"
                @click="store.feedback('undo', { id: item.track_id, title: item.title })"
              >
                撤销
              </button>
            </div>
          </div>
        </details>
      </div>

      <p v-if="!recTracks.length" class="text-sm text-[var(--lm-text-secondary)]">
        {{ store.loadingRecs ? "正在同步音乐账号，首次加载可能需要几秒…" : "暂时没有符合条件的曲目，请稍后点「换一批」重试。" }}
      </p>
      <TrackList v-else :tracks="recTracks" :reasons="recReasons" :show-dislike="true" />
    </div>
  </div>

  <!-- VIEW 2: Music Hall -->
  <div v-else-if="store.activeView === 'music_hall'" class="space-y-5">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-xl md:text-2xl font-extrabold text-[var(--lm-text)]">音乐馆 · B 站音乐热榜</h1>
      <button
        @click="playAll(store.rankingTracks)"
        class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
      >
        <Play class="w-3.5 h-3.5 fill-current" /> 播放全部
      </button>
    </div>

    <div class="flex items-center gap-2 overflow-x-auto pb-1 whitespace-nowrap">
      <button
        v-for="ch in MUSIC_CHANNELS"
        :key="ch.rid"
        @click="store.refreshRanking(ch.rid)"
        class="px-3.5 py-1.5 rounded-full text-xs border transition-colors cursor-pointer shrink-0"
        :class="
          store.rankingRid === ch.rid
            ? 'bg-[var(--lm-accent)] text-white border-[var(--lm-accent)] font-semibold'
            : 'bg-[var(--lm-surface)] text-[var(--lm-text-secondary)] border-[var(--lm-border)] hover:border-[var(--lm-accent)]'
        "
      >
        {{ ch.label }}
      </button>
    </div>

    <div v-if="store.loadingRanking" class="py-12 text-center text-xs text-[var(--lm-text-muted)]">
      正在拉取 B 站音乐区排行榜...
    </div>
    <TrackList v-else :tracks="store.rankingTracks" />
  </div>

  <!-- VIEW 3: Mobile "我的" Library Hub -->
  <div v-else-if="store.activeView === 'library'" class="space-y-5">
    <div class="flex items-center justify-between">
      <h1 class="text-xl font-extrabold text-[var(--lm-text)]">我的音乐</h1>
      <button
        @click="store.activeView = 'settings'"
        class="px-3 py-1.5 rounded-full bg-[var(--lm-surface)] border border-[var(--lm-border)] text-xs flex items-center gap-1.5"
      >
        <Settings class="w-3.5 h-3.5" /> 设置
      </button>
    </div>

    <div class="grid grid-cols-2 gap-3">
      <button
        @click="store.openPlaylist('system:liked')"
        class="p-3.5 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] text-left flex items-center gap-3"
      >
        <div class="w-10 h-10 rounded-xl bg-rose-500/15 text-rose-500 flex items-center justify-center shrink-0">
          <Heart class="w-5 h-5 fill-current" />
        </div>
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)]">我喜欢</div>
          <div class="text-xs text-[var(--lm-text-muted)]">{{ likedPlaylist?.track_count ?? 0 }} 首</div>
        </div>
      </button>

      <button
        @click="
          store.activeView = 'recent';
          store.refreshLibrary();
        "
        class="p-3.5 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] text-left flex items-center gap-3"
      >
        <div class="w-10 h-10 rounded-xl bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center shrink-0">
          <Clock class="w-5 h-5" />
        </div>
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)]">最近播放</div>
          <div class="text-xs text-[var(--lm-text-muted)]">{{ store.recentTracks.length }} 首</div>
        </div>
      </button>

      <button
        @click="
          store.activeView = 'import';
          store.refreshImportJobs();
        "
        class="p-3.5 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] text-left flex items-center gap-3 col-span-2"
      >
        <div class="w-10 h-10 rounded-xl bg-sky-500/15 text-sky-500 flex items-center justify-center shrink-0">
          <ArrowLeftRight class="w-5 h-5" />
        </div>
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)]">跨平台歌单导入</div>
          <div class="text-xs text-[var(--lm-text-muted)]">网易云 / QQ 音乐 / Spotify 链接或文本批量匹配</div>
        </div>
      </button>
    </div>

    <div class="space-y-2">
      <div class="flex items-center justify-between">
        <h2 class="text-sm font-bold text-[var(--lm-text)]">创建的歌单 ({{ userPlaylists.length }})</h2>
        <button
          @click="store.showNewPlaylistModal = true"
          class="px-3 py-1 rounded-full bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] text-xs font-semibold flex items-center gap-1"
        >
          <Plus class="w-3.5 h-3.5" /> 新建
        </button>
      </div>
      <div v-if="userPlaylists.length === 0" class="py-6 text-center text-xs text-[var(--lm-text-muted)] bg-[var(--lm-surface)] rounded-xl">
        暂无自建歌单，点右上角新建一个吧
      </div>
      <div v-else class="space-y-1.5">
        <button
          v-for="pl in userPlaylists"
          :key="pl.id"
          @click="store.openPlaylist(pl.id)"
          class="w-full p-3 rounded-xl bg-[var(--lm-surface)] border border-[var(--lm-border)] flex items-center justify-between text-left"
        >
          <span class="flex items-center gap-2.5 min-w-0">
            <ListMusic class="w-4 h-4 text-[var(--lm-accent)] shrink-0" />
            <span class="text-sm font-medium text-[var(--lm-text)] truncate">{{ pl.name }}</span>
          </span>
          <span class="text-xs text-[var(--lm-text-muted)] shrink-0">{{ pl.track_count }} 首</span>
        </button>
      </div>
    </div>

    <div class="space-y-2">
      <div class="flex items-center justify-between">
        <h2 class="text-sm font-bold text-[var(--lm-text)]">B 站收藏夹</h2>
        <button
          @click="store.authState.status === 'logged_in' ? store.refreshBiliFavs() : (store.showQrModal = true)"
          class="text-xs text-[var(--lm-accent)]"
        >
          {{ store.authState.status === "logged_in" ? "刷新" : "扫码登录" }}
        </button>
      </div>
      <div
        v-if="store.authState.status === 'logged_out'"
        @click="store.showQrModal = true"
        class="p-3 rounded-xl bg-[var(--lm-surface)] border border-dashed border-[var(--lm-border)] text-xs text-[var(--lm-text-secondary)]"
      >
        扫码登录同步公开/私密 B 站收藏夹并解锁高音质 →
      </div>
      <div v-else class="space-y-1.5">
        <button
          v-for="fav in store.biliFavs"
          :key="fav.id"
          @click="
            store.dispatch({
              type: 'import_bili_fav',
              payload: { media_id: fav.id, title: fav.title },
            })
          "
          class="w-full p-3 rounded-xl bg-[var(--lm-surface)] border border-[var(--lm-border)] flex items-center justify-between text-left"
        >
          <span class="flex items-center gap-2.5 min-w-0">
            <FolderHeart class="w-4 h-4 text-[var(--lm-accent)] shrink-0" />
            <span class="text-sm font-medium text-[var(--lm-text)] truncate">{{ fav.title }}</span>
          </span>
          <span class="text-xs text-[var(--lm-text-muted)] shrink-0">{{ fav.media_count }} 首</span>
        </button>
      </div>
    </div>
  </div>

  <!-- VIEW 4: Search Results -->
  <div v-else-if="store.activeView === 'search'" class="space-y-4">
    <!-- Mobile dedicated search box -->
    <div class="flex md:hidden items-center gap-2 px-3.5 py-2 rounded-full bg-[var(--lm-surface)] border border-[var(--lm-border)] focus-within:border-[var(--lm-accent)]">
      <Search class="w-4 h-4 text-[var(--lm-text-muted)] shrink-0" />
      <input
        v-model="store.searchQuery"
        @keyup.enter="store.runSearch()"
        placeholder="搜索歌曲、歌手或粘贴 BV 号..."
        class="w-full bg-transparent text-sm text-[var(--lm-text)] placeholder:text-[var(--lm-text-muted)] outline-none"
      />
      <button
        @click="store.runSearch()"
        class="px-3 py-1 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold shrink-0"
      >
        搜索
      </button>
    </div>

    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0">
        <h2 class="text-lg md:text-xl font-bold text-[var(--lm-text)] truncate">
          {{ store.searchQuery ? `搜索：“${store.searchQuery}”` : "搜索 B 站音乐" }}
        </h2>
        <p class="text-xs text-[var(--lm-text-muted)] mt-0.5">
          共找到 {{ store.searchResults.length }} 条（支持直接粘贴多 P 视频 BV 号与收藏夹链接）
        </p>
      </div>
      <div class="flex items-center gap-3">
        <label class="flex items-center gap-1.5 text-xs text-[var(--lm-text-secondary)] cursor-pointer">
          <input
            type="checkbox"
            v-model="store.searchMusicOnly"
            @change="store.runSearch()"
            class="accent-[var(--lm-accent)]"
          />
          仅音乐区
        </label>
        <button
          v-if="store.searchResults.length"
          @click="playAll(store.searchResults)"
          class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
        >
          <Play class="w-3.5 h-3.5 fill-current" /> 播放全部
        </button>
      </div>
    </div>

    <div v-if="store.loadingSearch" class="py-14 text-center text-xs text-[var(--lm-text-muted)]">
      正在通过 WBI 签名接口检索 B 站音源...
    </div>
    <TrackList v-else :tracks="store.searchResults" />
  </div>

  <!-- VIEW 5: Playlist Detail -->
  <div
    v-else-if="store.activeView === 'playlist' && store.currentPlaylistDetail"
    class="space-y-5"
  >
    <div class="flex flex-col sm:flex-row sm:items-end gap-4 md:gap-5">
      <div
        class="w-28 h-28 md:w-36 md:h-36 rounded-2xl overflow-hidden bg-gradient-to-br from-[#1ECE9A]/25 to-[#0FA678]/15 border border-[var(--lm-border)] shrink-0 flex items-center justify-center shadow-sm"
      >
        <img
          v-if="store.currentPlaylistDetail.playlist.cover_url"
          :src="store.resolveCover(store.currentPlaylistDetail.playlist.cover_url)"
          class="w-full h-full object-cover"
          referrerpolicy="no-referrer"
        />
        <Heart
          v-else-if="store.currentPlaylistDetail.playlist.origin_type === 'liked'"
          class="w-12 h-12 md:w-14 md:h-14 text-rose-500 fill-current"
        />
        <ListMusic v-else class="w-12 h-12 text-[var(--lm-accent)]" />
      </div>

      <div class="flex-1 min-w-0 space-y-2">
        <div class="flex items-center gap-2">
          <span class="px-2 py-0.5 rounded text-[11px] font-semibold bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] shrink-0">
            {{
              store.currentPlaylistDetail.playlist.origin_type === "bili_fav"
                ? "B站收藏夹"
                : store.currentPlaylistDetail.playlist.origin_type === "imported"
                  ? "跨平台迁移"
                  : "歌单"
            }}
          </span>
          <h1 class="text-xl md:text-2xl font-extrabold text-[var(--lm-text)] truncate">
            {{ store.currentPlaylistDetail.playlist.name }}
          </h1>
        </div>
        <p class="text-xs text-[var(--lm-text-secondary)]">
          {{ store.currentPlaylistDetail.playlist.description || "由 LeMusic 统一曲库管理" }}
          · 共 {{ store.currentPlaylistDetail.tracks.length }} 首
        </p>

        <div class="flex flex-wrap items-center gap-2.5 pt-1">
          <button
            @click="playAll(filteredPlaylistTracks)"
            class="px-5 py-2 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer shadow-sm"
          >
            <Play class="w-3.5 h-3.5 fill-current" /> 播放全部
          </button>
          <input
            v-model="playlistFilter"
            placeholder="在歌单内搜索..."
            class="px-3 py-1.5 rounded-full text-xs bg-[var(--lm-surface)] border border-[var(--lm-border)] outline-none focus:border-[var(--lm-accent)] w-40 md:w-44"
          />
          <button
            v-if="store.currentPlaylistDetail.playlist.id !== 'system:liked'"
            @click="
              store.dispatch({
                type: 'delete_playlist',
                payload: { playlist_id: store.currentPlaylistDetail.playlist.id },
              });
              store.activeView = 'recommend';
            "
            class="px-3 py-1.5 rounded-full text-xs text-[var(--lm-text-secondary)] hover:text-rose-500 hover:bg-rose-500/10 flex items-center gap-1 cursor-pointer"
          >
            <Trash2 class="w-3.5 h-3.5" /> 删除歌单
          </button>
        </div>
      </div>
    </div>

    <TrackList
      :tracks="filteredPlaylistTracks"
      :playlist-id="store.currentPlaylistDetail.playlist.id"
    />
  </div>

  <!-- VIEW 6: Recent Plays & Taste Summary -->
  <div v-else-if="store.activeView === 'recent'" class="space-y-5">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h1 class="text-xl md:text-2xl font-extrabold text-[var(--lm-text)]">最近播放 &amp; 听歌画像</h1>
        <p class="text-xs text-[var(--lm-text-secondary)] mt-1">
          累计播放 {{ store.tasteSummary?.total_plays ?? 0 }} 次 · 共
          {{ store.tasteSummary?.total_listen_minutes ?? 0 }} 分钟 · 活跃时段
          {{ store.tasteSummary?.peak_hour ?? 21 }}:00
        </p>
      </div>
      <button
        @click="playAll(store.recentTracks)"
        class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
      >
        <Play class="w-3.5 h-3.5 fill-current" /> 播放全部
      </button>
    </div>
    <div class="flex gap-2 flex-wrap text-xs">
      <span
        v-for="[tag] in store.tasteSummary?.top_tags"
        :key="tag"
        class="rounded-full px-3 py-1 bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]"
      >
        {{ tag }}
      </span>
      <span v-if="!store.tasteSummary?.top_tags.length" class="text-[var(--lm-text-muted)]">
        收藏或听完几首歌后，这里会显示你的音乐偏好。
      </span>
    </div>
    <TrackList :tracks="store.recentTracks" />
  </div>

  <!-- VIEW 7: Import Workbench -->
  <ImportWorkbench v-else-if="store.activeView === 'import'" />

  <!-- VIEW 8: Settings -->
  <SettingsView v-else-if="store.activeView === 'settings'" />

  <!-- Shared Modal: Create Playlist -->
  <div
    v-if="store.showNewPlaylistModal"
    class="fixed inset-0 z-50 bg-black/45 flex items-center justify-center p-4"
    @click.self="store.showNewPlaylistModal = false"
  >
    <div class="w-full max-w-xs rounded-2xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] p-5 space-y-3 shadow-2xl">
      <h3 class="text-base font-bold text-[var(--lm-text)]">新建歌单</h3>
      <input
        v-model="newPlaylistName"
        @keyup.enter="submitNewPlaylist"
        placeholder="输入歌单名称"
        class="w-full px-3 py-2 rounded-xl text-xs bg-[var(--lm-surface)] border border-[var(--lm-border)] outline-none focus:border-[var(--lm-accent)]"
      />
      <input
        v-model="newPlaylistDesc"
        placeholder="歌单简介（可选）"
        class="w-full px-3 py-2 rounded-xl text-xs bg-[var(--lm-surface)] border border-[var(--lm-border)] outline-none focus:border-[var(--lm-accent)]"
      />
      <div class="flex justify-end gap-2 pt-2">
        <button
          @click="store.showNewPlaylistModal = false"
          class="px-3.5 py-1.5 rounded-lg text-xs text-[var(--lm-text-secondary)] hover:bg-[var(--lm-surface-hover)] cursor-pointer"
        >
          取消
        </button>
        <button
          @click="submitNewPlaylist"
          class="px-4 py-1.5 rounded-lg bg-[var(--lm-accent)] text-white text-xs font-semibold cursor-pointer"
        >
          创建
        </button>
      </div>
    </div>
  </div>

  <!-- Toast Stack -->
  <div class="fixed top-16 right-4 md:right-6 z-50 space-y-2 pointer-events-none max-w-[calc(100vw-2rem)]">
    <div
      v-for="t in store.toasts"
      :key="t.id"
      class="px-4 py-2.5 rounded-xl text-xs font-medium shadow-lg border backdrop-blur-md"
      :class="
        t.level === 'error'
          ? 'bg-rose-600/95 text-white border-rose-400/40'
          : t.level === 'warning'
            ? 'bg-amber-500/95 text-white border-amber-300/40'
            : t.level === 'success'
              ? 'bg-[#1ECE9A]/95 text-white border-emerald-300/40'
              : 'bg-[var(--lm-main-bg)]/95 text-[var(--lm-text)] border-[var(--lm-border)]'
      "
    >
      {{ t.message }}
    </div>
  </div>
</template>
