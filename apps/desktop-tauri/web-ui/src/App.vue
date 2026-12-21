<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import {
  Search,
  Sparkles,
  Disc,
  Heart,
  Clock,
  ArrowLeftRight,
  HardDrive,
  Plus,
  RefreshCw,
  Sun,
  Moon,
  Settings,
  Minus,
  Square,
  X,
  Play,
  Radio,
  ListMusic,
  FolderHeart,
  Trash2,
  User,
} from "lucide-vue-next";
import { useAppStore } from "./stores/app";
import { transport } from "./transport/coreTransport";
import TrackTable from "./components/TrackTable.vue";
import PlayerBar from "./components/PlayerBar.vue";
import RightDrawer from "./components/RightDrawer.vue";
import ImmersivePlayer from "./components/ImmersivePlayer.vue";
import QrLoginModal from "./components/QrLoginModal.vue";
import ImportWorkbench from "./components/ImportWorkbench.vue";
import SettingsView from "./components/SettingsView.vue";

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

let dailyTimer: number | undefined;
onMounted(() => {
  store.init();
  let lastDay = new Date().toDateString();
  dailyTimer = window.setInterval(() => {
    const day = new Date().toDateString();
    if (day !== lastDay && !store.loadingRecs) {
      lastDay = day;
      store.refreshRecommendations();
    }
  }, 60_000);
});
onUnmounted(() => window.clearInterval(dailyTimer));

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

function toggleTheme() {
  const nextDark = !store.isDark;
  store.applyTheme(nextDark);
  if (store.settings) {
    const updated = { ...store.settings, theme_mode: nextDark ? "dark" : "light" };
    store.dispatch({ type: "update_settings", payload: { settings: updated } });
  }
}

function playAll(tracks: typeof recTracks.value) {
  if (tracks.length === 0) return;
  store.dispatch({
    type: "play_track",
    payload: { track: tracks[0], replace_queue: tracks },
  });
}
</script>

<template>
  <div class="h-screen w-screen flex flex-col bg-[var(--lm-main-bg)] text-[var(--lm-text)] overflow-hidden">
    <!-- Top Section: QQ Music Classic Left Sidebar + Right Workspace -->
    <div class="flex-1 flex min-h-0 overflow-hidden">
      <!-- Left Fixed Navigation Sidebar (216px, #F6F6F6 Light / #171718 Dark) -->
      <aside
        class="w-[216px] shrink-0 bg-[var(--lm-sidebar-bg)] border-r border-[var(--lm-border)] flex flex-col select-none"
      >
        <!-- Brand Header (Drag Region) -->
        <div
          class="h-14 px-5 flex items-center gap-2.5 shrink-0"
          data-tauri-drag-region
        >
          <div
            class="w-7 h-7 rounded-lg bg-gradient-to-br from-[#1ECE9A] to-[#0FB580] flex items-center justify-center text-white font-black text-sm shadow-sm pointer-events-none"
          >
            ♪
          </div>
          <span class="text-base font-extrabold tracking-tight text-[var(--lm-text)] pointer-events-none">
            LeMusic
          </span>
          <span class="text-[10px] px-1.5 py-0.5 rounded bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] font-semibold pointer-events-none">
            B站源
          </span>
        </div>

        <!-- Scrollable Nav Groups -->
        <nav class="flex-1 overflow-y-auto px-3 pb-4 space-y-5 text-[13px]">
          <!-- Group 1: 在线音乐 -->
          <div class="space-y-1">
            <div class="px-2.5 text-[11px] font-medium text-[var(--lm-text-muted)] mb-1.5">
              在线音乐
            </div>
            <button
              @click="store.activeView = 'recommend'"
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'recommend'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
            >
              <Sparkles class="w-4 h-4" />
              <span>推荐</span>
            </button>

            <button
              @click="store.activeView = 'music_hall'"
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'music_hall'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
            >
              <Disc class="w-4 h-4" />
              <span>音乐馆</span>
            </button>

            <button
              @click="store.dispatch({ type: 'start_private_fm' })"
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)] transition-colors cursor-pointer"
            >
              <Radio class="w-4 h-4 text-[var(--lm-accent)]" />
              <span>私人漫游 FM</span>
            </button>
          </div>

          <!-- Group 2: 我的音乐 -->
          <div class="space-y-1">
            <div class="px-2.5 text-[11px] font-medium text-[var(--lm-text-muted)] mb-1.5">
              我的音乐
            </div>
            <button
              @click="store.openPlaylist('system:liked')"
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'playlist' && store.activePlaylistId === 'system:liked'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
            >
              <Heart class="w-4 h-4" />
              <span>我喜欢</span>
            </button>

            <button
              @click="store.activeView = 'recent'; store.refreshLibrary()"
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'recent'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
            >
              <Clock class="w-4 h-4" />
              <span>最近播放</span>
            </button>

            <button
              @click="
                store.activeView = 'import';
                store.refreshImportJobs();
              "
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'import'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
            >
              <ArrowLeftRight class="w-4 h-4" />
              <span>导入外部歌单</span>
            </button>

            <button
              @click="store.activeView = 'settings'"
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'settings'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
            >
              <HardDrive class="w-4 h-4" />
              <span>本地和缓存</span>
            </button>
          </div>

          <!-- Group 3: 创建的歌单 -->
          <div class="space-y-1">
            <div class="px-2.5 flex items-center justify-between text-[11px] font-medium text-[var(--lm-text-muted)] mb-1">
              <span>创建的歌单</span>
              <button
                @click="store.showNewPlaylistModal = true"
                class="p-0.5 rounded hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
                title="新建歌单"
              >
                <Plus class="w-3.5 h-3.5" />
              </button>
            </div>
            <button
              v-for="pl in userPlaylists"
              :key="pl.id"
              @click="store.openPlaylist(pl.id)"
              class="w-full px-3 py-1.5 rounded-lg flex items-center justify-between gap-2 transition-colors cursor-pointer"
              :class="
                store.activeView === 'playlist' && store.activePlaylistId === pl.id
                  ? 'bg-[var(--lm-accent)] text-white font-semibold'
                  : 'text-[var(--lm-text-secondary)] hover:bg-[var(--lm-surface-hover)] hover:text-[var(--lm-text)]'
              "
            >
              <span class="flex items-center gap-2 min-w-0">
                <ListMusic class="w-3.5 h-3.5 shrink-0" />
                <span class="truncate">{{ pl.name }}</span>
              </span>
              <span class="text-[11px] opacity-70 shrink-0">{{ pl.track_count }}</span>
            </button>
          </div>

          <!-- Group 4: B站个人收藏夹（扫码登录后自动拉取） -->
          <div class="space-y-1">
            <div class="px-2.5 flex items-center justify-between text-[11px] font-medium text-[var(--lm-text-muted)] mb-1">
              <span>B 站收藏夹</span>
              <button
                @click="store.authState.status === 'logged_in' ? store.refreshBiliFavs() : (store.showQrModal = true)"
                class="p-0.5 rounded hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
                title="刷新或登录同步收藏夹"
              >
                <RefreshCw class="w-3 h-3" />
              </button>
            </div>
            <div
              v-if="store.authState.status === 'logged_out'"
              @click="store.showQrModal = true"
              class="mx-1 p-2.5 rounded-xl bg-[var(--lm-surface)] border border-dashed border-[var(--lm-border)] text-[11px] text-[var(--lm-text-secondary)] hover:border-[var(--lm-accent)] cursor-pointer"
            >
              扫码登录同步公开/私密收藏夹并解锁 Hi-Res 音质 →
            </div>
            <button
              v-for="fav in store.biliFavs"
              :key="fav.id"
              @click="
                store.dispatch({
                  type: 'import_bili_fav',
                  payload: { media_id: fav.id, title: fav.title },
                })
              "
              class="w-full px-3 py-1.5 rounded-lg flex items-center justify-between gap-2 text-[var(--lm-text-secondary)] hover:bg-[var(--lm-surface-hover)] hover:text-[var(--lm-text)] transition-colors cursor-pointer"
              title="点击同步导入为本地歌单"
            >
              <span class="flex items-center gap-2 min-w-0">
                <FolderHeart class="w-3.5 h-3.5 shrink-0 text-[var(--lm-accent)]" />
                <span class="truncate">{{ fav.title }}</span>
              </span>
              <span class="text-[11px] opacity-70 shrink-0">{{ fav.media_count }}</span>
            </button>
          </div>
        </nav>
      </aside>

      <!-- Right Main Area: Custom Frameless Top Titlebar + Scrollable View -->
      <div class="flex-1 flex flex-col min-w-0 overflow-hidden">
        <!-- QQ Music Style Top Header Bar (56px, Frameless Drag Region) -->
        <header
          class="h-14 px-6 shrink-0 flex items-center justify-between gap-4 border-b border-[var(--lm-border)]/70"
          data-tauri-drag-region
        >
          <!-- Pill Search Bar (Keywords / BV / b23.tv / Bili Fav URL) -->
          <div class="flex items-center gap-3 flex-1 max-w-md">
            <div
              class="flex-1 flex items-center gap-2 px-3.5 py-1.5 rounded-full bg-[var(--lm-surface)] border border-transparent focus-within:border-[var(--lm-accent)] transition-colors"
            >
              <Search class="w-4 h-4 text-[var(--lm-text-muted)] shrink-0" />
              <input
                v-model="store.searchQuery"
                @keyup.enter="store.runSearch()"
                placeholder="搜索歌曲、歌手，或粘贴 B 站 BV 号 / 收藏夹链接..."
                class="w-full bg-transparent text-xs text-[var(--lm-text)] placeholder:text-[var(--lm-text-muted)] outline-none"
              />
            </div>
          </div>

          <!-- Right: Bilibili Login Avatar + Theme + Settings + Windows Controls -->
          <div class="flex items-center gap-2.5 shrink-0">
            <button
              @click="store.authState.status === 'logged_in' ? (store.activeView = 'settings') : (store.showQrModal = true)"
              class="flex items-center gap-2 px-2.5 py-1 rounded-full hover:bg-[var(--lm-surface-hover)] transition-colors cursor-pointer"
              title="管理哔哩哔哩账号（解锁 192K / Hi-Res 无损）"
            >
              <div class="w-6 h-6 rounded-full overflow-hidden bg-[var(--lm-accent-soft)] flex items-center justify-center text-[var(--lm-accent)]">
                <img
                  v-if="store.authState.status === 'logged_in' && store.authState.user.face"
                  :src="store.authState.user.face"
                  class="w-full h-full object-cover"
                  referrerpolicy="no-referrer"
                />
                <User v-else class="w-3.5 h-3.5" />
              </div>
              <span class="text-xs font-medium text-[var(--lm-text)] max-w-[110px] truncate">
                {{ store.authState.status === "logged_in" ? store.authState.user.uname : "扫码登录" }}
              </span>
              <span
                v-if="store.authState.status === 'logged_in' && store.authState.user.vip_status === 1"
                class="px-1.5 py-0.2 rounded text-[10px] font-bold bg-amber-500/20 text-amber-500"
              >
                Hi-Res
              </span>
            </button>

            <button
              @click="toggleTheme"
              class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="切换浅色 / 暗黑主题"
            >
              <Sun v-if="store.isDark" class="w-4 h-4" />
              <Moon v-else class="w-4 h-4" />
            </button>

            <button
              @click="store.activeView = 'settings'"
              class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="系统与音质设置"
            >
              <Settings class="w-4 h-4" />
            </button>

            <div class="w-[1px] h-4 bg-[var(--lm-border)] mx-1"></div>

            <!-- Native Window Controls -->
            <button
              @click="transport.minimizeWindow()"
              class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="最小化"
            >
              <Minus class="w-4 h-4" />
            </button>
            <button
              @click="transport.toggleMaximizeWindow()"
              class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="最大化 / 还原"
            >
              <Square class="w-3.5 h-3.5" />
            </button>
            <button
              @click="transport.closeWindow()"
              class="p-1.5 rounded-lg hover:bg-rose-500 hover:text-white text-[var(--lm-text-secondary)] transition-colors cursor-pointer"
              title="最小化到托盘"
            >
              <X class="w-4 h-4" />
            </button>
          </div>
        </header>

        <!-- Scrollable Main Canvas -->
        <main class="flex-1 overflow-y-auto px-7 py-6">
          <!-- VIEW 1: QQ Music Iconic "Hi，今日为你推荐" -->
          <div v-if="store.activeView === 'recommend'" class="space-y-6">
            <div class="flex items-center justify-between">
              <div>
                <h1 class="text-2xl font-extrabold tracking-tight text-[var(--lm-text)]">
                  Hi，今日为你推荐
                </h1>
                <p class="text-xs text-[var(--lm-text-secondary)] mt-1">
                  从音乐厂牌投稿中，按你的收藏和听歌偏好挑选
                </p>
              </div>
              <button
                @click="store.feedback('refresh')" :disabled="store.loadingRecs"
                class="px-3.5 py-1.5 rounded-full bg-[var(--lm-surface)] hover:bg-[var(--lm-surface-hover)] border border-[var(--lm-border)] text-xs flex items-center gap-1.5 cursor-pointer"
              >
                <RefreshCw class="w-3.5 h-3.5" :class="{ 'animate-spin': store.loadingRecs }" />
                换一批
              </button>
            </div>

            <!-- 4 Signature Feature Cards -->
            <div class="grid grid-cols-2 lg:grid-cols-4 gap-4">
              <div
                @click="store.dispatch({ type: 'start_private_fm' })"
                class="p-4 rounded-2xl bg-gradient-to-br from-[#1ECE9A] to-[#0FA678] text-white cursor-pointer hover:brightness-105 transition-all shadow-md shadow-emerald-500/15 space-y-3"
              >
                <div class="flex items-center justify-between">
                  <Radio class="w-6 h-6" />
                  <span class="px-2 py-0.5 rounded-full bg-white/20 text-[11px] font-medium">
                    无限连播
                  </span>
                </div>
                <div>
                  <div class="text-base font-bold">私人漫游 FM</div>
                  <div class="text-xs text-white/80 mt-0.5">按你的端侧口味无限续播</div>
                </div>
              </div>

              <div
                @click="playAll(recTracks)"
                class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer transition-all space-y-3"
              >
                <div class="flex items-center justify-between">
                  <Sparkles class="w-6 h-6 text-[var(--lm-accent)]" />
                  <span class="text-xs font-mono text-[var(--lm-text-muted)]">Daily 30</span>
                </div>
                <div>
                  <div class="text-base font-bold text-[var(--lm-text)]">每日推荐歌单</div>
                  <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
                    一键播放今日 {{ recTracks.length }} 首精选
                  </div>
                </div>
              </div>

              <div
                @click="
                  store.activeView = 'import';
                  store.refreshImportJobs();
                "
                class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer transition-all space-y-3"
              >
                <div class="flex items-center justify-between">
                  <ArrowLeftRight class="w-6 h-6 text-sky-500" />
                  <span class="text-xs text-[var(--lm-text-muted)]">一键迁移</span>
                </div>
                <div>
                  <div class="text-base font-bold text-[var(--lm-text)]">导入外部歌单</div>
                  <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
                    网易云 / QQ / Spotify 精准匹配
                  </div>
                </div>
              </div>

              <div
                @click="store.activeView = 'recent'"
                class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer transition-all space-y-3"
              >
                <div class="flex items-center justify-between">
                  <Heart class="w-6 h-6 text-rose-500" />
                  <span class="text-xs font-mono text-[var(--lm-text-muted)]">
                    {{ store.tasteSummary?.total_listen_minutes ?? 0 }} 分钟
                  </span>
                </div>
                <div>
                  <div class="text-base font-bold text-[var(--lm-text)]">本地听歌画像</div>
                  <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5 truncate">
                    {{
                      store.tasteSummary?.top_artists[0]?.[0]
                        ? `最常听：${store.tasteSummary.top_artists[0][0]}`
                        : "已收藏 " + (store.tasteSummary?.liked_count ?? 0) + " 首音乐"
                    }}
                  </div>
                </div>
              </div>
            </div>

            <!-- Recommended Tracks Table -->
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
                  <div class="max-h-40 overflow-auto mt-2">
                    <div
                      v-for="item in store.feedbackHistory"
                      :key="item.track_id"
                      class="flex items-center gap-3 py-1"
                    >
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
              <TrackTable v-else :tracks="recTracks" :reasons="recReasons" :show-dislike="true" />
            </div>
          </div>

          <!-- VIEW 2: Music Hall (Bilibili Music Zone Rankings) -->
          <div v-else-if="store.activeView === 'music_hall'" class="space-y-5">
            <div class="flex flex-wrap items-center justify-between gap-3">
              <h1 class="text-2xl font-extrabold text-[var(--lm-text)]">音乐馆 · B 站音乐热榜</h1>
              <button
                @click="playAll(store.rankingTracks)"
                class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
              >
                <Play class="w-3.5 h-3.5 fill-current" /> 播放全部
              </button>
            </div>

            <div class="flex flex-wrap gap-2">
              <button
                v-for="ch in MUSIC_CHANNELS"
                :key="ch.rid"
                @click="store.refreshRanking(ch.rid)"
                class="px-3.5 py-1.5 rounded-full text-xs border transition-colors cursor-pointer"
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
            <TrackTable v-else :tracks="store.rankingTracks" />
          </div>

          <!-- VIEW 3: Search Results -->
          <div v-else-if="store.activeView === 'search'" class="space-y-4">
            <div class="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h2 class="text-xl font-bold text-[var(--lm-text)]">
                  搜索结果：“{{ store.searchQuery }}”
                </h2>
                <p class="text-xs text-[var(--lm-text-muted)] mt-0.5">
                  共找到 {{ store.searchResults.length }} 条（支持直接粘贴多 P 视频 BV 号自动拆分分集）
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
                  仅搜 B 站音乐区
                </label>
                <button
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
            <TrackTable v-else :tracks="store.searchResults" />
          </div>

          <!-- VIEW 4: Playlist Detail (QQ Music Signature Header) -->
          <div
            v-else-if="store.activeView === 'playlist' && store.currentPlaylistDetail"
            class="space-y-5"
          >
            <div class="flex items-end gap-5">
              <div
                class="w-36 h-36 rounded-2xl overflow-hidden bg-gradient-to-br from-[#1ECE9A]/25 to-[#0FA678]/15 border border-[var(--lm-border)] shrink-0 flex items-center justify-center shadow-sm"
              >
                <img
                  v-if="store.currentPlaylistDetail.playlist.cover_url"
                  :src="store.currentPlaylistDetail.playlist.cover_url"
                  class="w-full h-full object-cover"
                  referrerpolicy="no-referrer"
                />
                <Heart
                  v-else-if="store.currentPlaylistDetail.playlist.origin_type === 'liked'"
                  class="w-14 h-14 text-rose-500 fill-current"
                />
                <ListMusic v-else class="w-12 h-12 text-[var(--lm-accent)]" />
              </div>

              <div class="flex-1 min-w-0 space-y-2.5">
                <div class="flex items-center gap-2">
                  <span class="px-2 py-0.5 rounded text-[11px] font-semibold bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]">
                    {{
                      store.currentPlaylistDetail.playlist.origin_type === "bili_fav"
                        ? "B站收藏夹"
                        : store.currentPlaylistDetail.playlist.origin_type === "imported"
                          ? "跨平台迁移"
                          : "本地歌单"
                    }}
                  </span>
                  <h1 class="text-2xl font-extrabold text-[var(--lm-text)] truncate">
                    {{ store.currentPlaylistDetail.playlist.name }}
                  </h1>
                </div>
                <p class="text-xs text-[var(--lm-text-secondary)]">
                  {{ store.currentPlaylistDetail.playlist.description || "由 LeMusic 纯客户端本地管理" }}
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
                    class="px-3 py-1.5 rounded-full text-xs bg-[var(--lm-surface)] border border-[var(--lm-border)] outline-none focus:border-[var(--lm-accent)] w-44"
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

            <TrackTable
              :tracks="filteredPlaylistTracks"
              :playlist-id="store.currentPlaylistDetail.playlist.id"
            />
          </div>

          <!-- VIEW 5: Recent Plays & Local Taste Stats -->
          <div v-else-if="store.activeView === 'recent'" class="space-y-5">
            <div class="flex items-center justify-between">
              <div>
                <h1 class="text-2xl font-extrabold text-[var(--lm-text)]">最近播放 & 听歌画像</h1>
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
              <span v-for="[tag] in store.tasteSummary?.top_tags" :key="tag"
                class="rounded-full px-3 py-1 bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]">{{ tag }}</span>
              <span v-if="!store.tasteSummary?.top_tags.length">收藏或听完几首歌后，这里会显示你的音乐偏好。</span>
            </div>
            <TrackTable :tracks="store.recentTracks" />
          </div>

          <!-- VIEW 6: Cross-Platform Playlist Import Workbench -->
          <ImportWorkbench v-else-if="store.activeView === 'import'" />

          <!-- VIEW 7: Settings, WASAPI, 10-Band EQ & Disk Cache -->
          <SettingsView v-else-if="store.activeView === 'settings'" />
        </main>
      </div>
    </div>

    <!-- Bottom Fixed QQ Music Player Bar -->
    <PlayerBar />

    <!-- Slide-out Right Queue & AI Recognition Drawer -->
    <RightDrawer />

    <!-- Slide-up Full-Screen Immersive Lyric Player -->
    <ImmersivePlayer />

    <!-- Bilibili QR Login Modal -->
    <QrLoginModal />

    <!-- Create New Playlist Modal -->
    <div
      v-if="store.showNewPlaylistModal"
      class="fixed inset-0 z-50 bg-black/45 flex items-center justify-center p-4"
      @click.self="store.showNewPlaylistModal = false"
    >
      <div class="w-80 rounded-2xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] p-5 space-y-3 shadow-2xl">
        <h3 class="text-base font-bold text-[var(--lm-text)]">新建本地歌单</h3>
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

    <!-- Toast Notifications -->
    <div class="fixed top-16 right-6 z-50 space-y-2 pointer-events-none">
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
  </div>
</template>
