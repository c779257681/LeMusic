<script setup lang="ts">
import { computed, onMounted, onUnmounted } from "vue";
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
  Radio,
  ListMusic,
  FolderHeart,
  User,
  ChevronLeft,
  ChevronRight,
  Library,
  MonitorSpeaker,
  Smartphone,
  ShieldCheck,
} from "lucide-vue-next";
import { getShell, useAppStore } from "@lemusic/app-state";
import {
  MainContentViews,
  PlayerBar,
  QueueAndAiDrawer,
  ImmersivePlayer,
  TrackActionSheet,
  QrLoginModal,
  AccessLoginModal,
  SearchBarDropdown,
  SourcePickerModal,
} from "@lemusic/ui-shared";
import { useWebUrlRouter } from "./router";

const store = useAppStore();
const shell = getShell();
const router = useWebUrlRouter();

const userPlaylists = computed(() =>
  store.playlists.filter((p) => p.origin_type !== "liked")
);

let dailyTimer: number | undefined;

function onKeyDown(e: KeyboardEvent) {
  if (e.code !== "Space") return;
  const tag = (e.target as HTMLElement | null)?.tagName;
  if (tag && ["INPUT", "TEXTAREA", "SELECT", "BUTTON"].includes(tag)) return;
  if (!store.snapshot.current_track) return;
  e.preventDefault();
  store.dispatch({ type: "toggle_play_pause" });
}

function onResize() {
  store.viewportWidth = window.innerWidth;
}

onMounted(async () => {
  window.addEventListener("keydown", onKeyDown);
  window.addEventListener("resize", onResize);
  await store.init();
  if (!store.needsAccessLogin) {
    await router.applyLocation();
  }
  let lastDay = new Date().toDateString();
  dailyTimer = window.setInterval(() => {
    const day = new Date().toDateString();
    if (day !== lastDay && !store.loadingRecs) {
      lastDay = day;
      store.refreshRecommendations();
    }
  }, 60_000);
});

onUnmounted(() => {
  window.clearInterval(dailyTimer);
  window.removeEventListener("keydown", onKeyDown);
  window.removeEventListener("resize", onResize);
  router.dispose();
});

function toggleTheme() {
  const nextDark = !store.isDark;
  store.applyTheme(nextDark);
  if (store.settings) {
    const updated = { ...store.settings, theme_mode: nextDark ? "dark" : "light" };
    store.dispatch({ type: "update_settings", payload: { settings: updated } });
  }
}

function toggleOutputMode() {
  store.switchPlayerMode(store.playerMode === "remote" ? "web" : "remote");
}
</script>

<template>
  <div class="h-screen supports-[height:100dvh]:h-dvh w-screen flex flex-col bg-[var(--lm-main-bg)] text-[var(--lm-text)] overflow-hidden">
    <!-- Top Workspace: Tablet/PC Sidebar + Main Column -->
    <div class="flex-1 flex min-h-0 overflow-hidden">
      <!-- Left Sidebar: hidden on Mobile (<768px), Icon Rail on Tablet (768~1023px), Full 216px on PC (>=1024px) -->
      <aside
        class="hidden md:flex md:w-[72px] lg:w-[216px] shrink-0 bg-[var(--lm-sidebar-bg)] border-r border-[var(--lm-border)] flex-col select-none transition-all"
      >
        <div class="h-14 px-4 lg:px-5 flex items-center justify-center lg:justify-start gap-2.5 shrink-0">
          <div class="w-7 h-7 rounded-lg bg-gradient-to-br from-[#1ECE9A] to-[#0FB580] flex items-center justify-center text-white font-black text-sm shadow-sm shrink-0">
            ♪
          </div>
          <span class="hidden lg:inline text-base font-extrabold tracking-tight text-[var(--lm-text)]">
            LeMusic
          </span>
        </div>

        <nav class="flex-1 overflow-y-auto px-2 lg:px-3 pb-4 space-y-5 text-[13px]">
          <div class="space-y-1">
            <div class="hidden lg:block px-2.5 text-[11px] font-medium text-[var(--lm-text-muted)] mb-1.5">
              在线音乐
            </div>
            <button
              @click="store.activeView = 'recommend'"
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'recommend'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
              title="推荐"
            >
              <Sparkles class="w-4 h-4 shrink-0" />
              <span class="hidden lg:inline">推荐</span>
            </button>
            <button
              @click="store.activeView = 'music_hall'"
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'music_hall'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
              title="音乐馆"
            >
              <Disc class="w-4 h-4 shrink-0" />
              <span class="hidden lg:inline">音乐馆</span>
            </button>
            <button
              @click="store.dispatch({ type: 'start_private_fm' })"
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)] transition-colors cursor-pointer"
              title="私人漫游 FM"
            >
              <Radio class="w-4 h-4 text-[var(--lm-accent)] shrink-0" />
              <span class="hidden lg:inline">私人漫游 FM</span>
            </button>
          </div>

          <div class="space-y-1">
            <div class="hidden lg:block px-2.5 text-[11px] font-medium text-[var(--lm-text-muted)] mb-1.5">
              我的音乐
            </div>
            <button
              @click="store.openPlaylist('system:liked')"
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'playlist' && store.activePlaylistId === 'system:liked'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
              title="我喜欢"
            >
              <Heart class="w-4 h-4 shrink-0" />
              <span class="hidden lg:inline">我喜欢</span>
            </button>
            <button
              @click="
                store.activeView = 'recent';
                store.refreshLibrary();
              "
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'recent'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
              title="最近播放"
            >
              <Clock class="w-4 h-4 shrink-0" />
              <span class="hidden lg:inline">最近播放</span>
            </button>
            <button
              @click="
                store.activeView = 'import';
                store.refreshImportJobs();
              "
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'import'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
              title="导入外部歌单"
            >
              <ArrowLeftRight class="w-4 h-4 shrink-0" />
              <span class="hidden lg:inline">导入外部歌单</span>
            </button>
            <button
              @click="store.activeView = 'settings'"
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'settings'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
              title="设置与缓存"
            >
              <HardDrive class="w-4 h-4 shrink-0" />
              <span class="hidden lg:inline">设置与缓存</span>
            </button>
            <button
              v-if="store.canAccessAdmin"
              @click="store.activeView = 'admin'"
              class="w-full px-2 lg:px-3 py-2 rounded-lg flex items-center justify-center lg:justify-start gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'admin'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
              title="管理员控制台与 AI 配置"
            >
              <ShieldCheck class="w-4 h-4 shrink-0" :class="store.activeView === 'admin' ? '' : 'text-[var(--lm-accent)]'" />
              <span class="hidden lg:inline">{{ store.isMultiUserMode ? "管理控制台" : "AI 模型管理" }}</span>
            </button>
          </div>

          <div class="hidden lg:block space-y-1">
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

          <div class="hidden lg:block space-y-1">
            <div class="px-2.5 flex items-center justify-between text-[11px] font-medium text-[var(--lm-text-muted)] mb-1">
              <span>同步收藏夹</span>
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
              扫码登录同步收藏夹并解锁高音质 →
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

      <!-- Right Main Workspace -->
      <div class="flex-1 flex flex-col min-w-0 overflow-hidden">
        <!-- Header: Adaptive Mobile Compact Bar <-> PC Search & History Bar -->
        <header class="h-14 px-3 md:px-6 safe-pt shrink-0 flex items-center justify-between gap-2 md:gap-4 border-b border-[var(--lm-border)]/70">
          <!-- Mobile Brand -->
          <div class="flex md:hidden items-center gap-2 shrink-0">
            <div class="w-7 h-7 rounded-lg bg-gradient-to-br from-[#1ECE9A] to-[#0FB580] flex items-center justify-center text-white font-black text-sm">
              ♪
            </div>
            <span class="text-base font-extrabold tracking-tight text-[var(--lm-text)]">LeMusic</span>
          </div>

          <!-- PC/Tablet History Arrows + Pill Search Bar -->
          <div class="hidden md:flex items-center gap-2 flex-1 max-w-lg min-w-0">
            <button
              @click="router.back()"
              class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="后退"
            >
              <ChevronLeft class="w-4 h-4" />
            </button>
            <button
              @click="router.forward()"
              class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="前进"
            >
              <ChevronRight class="w-4 h-4" />
            </button>
            <SearchBarDropdown />
          </div>

          <!-- Right Actions (No desktop - □ × chrome!) -->
          <div class="flex items-center gap-1.5 md:gap-2.5 shrink-0">
            <!-- Mobile Output Target Switcher (when Desktop LAN Host is active) -->
            <button
              v-if="shell.capabilities.supportsRemoteDesktopMode"
              @click="toggleOutputMode"
              class="flex md:hidden items-center gap-1 px-2.5 py-1 rounded-full text-[11px] font-medium border"
              :class="
                store.playerMode === 'remote'
                  ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]'
                  : 'border-[var(--lm-border)] text-[var(--lm-text-secondary)]'
              "
            >
              <MonitorSpeaker v-if="store.playerMode === 'remote'" class="w-3.5 h-3.5" />
              <Smartphone v-else class="w-3.5 h-3.5" />
              <span>{{ store.playerMode === "remote" ? "桌面端" : "本机" }}</span>
            </button>

            <button
              @click="
                store.currentUser || store.authState.status === 'logged_in'
                  ? (store.activeView = 'settings')
                  : (store.showQrModal = true)
              "
              class="flex items-center gap-1.5 px-2 py-1 rounded-full hover:bg-[var(--lm-surface-hover)] transition-colors cursor-pointer"
              title="账号与音源设置"
            >
              <div class="w-6 h-6 rounded-full overflow-hidden bg-[var(--lm-accent-soft)] flex items-center justify-center text-[var(--lm-accent)] text-xs font-bold">
                <img
                  v-if="store.authState.status === 'logged_in' && store.authState.user.face"
                  :src="store.resolveCover(store.authState.user.face)"
                  class="w-full h-full object-cover"
                  referrerpolicy="no-referrer"
                />
                <span v-else-if="store.currentUser">
                  {{ store.currentUser.display_name.slice(0, 1).toUpperCase() }}
                </span>
                <User v-else class="w-3.5 h-3.5" />
              </div>
              <span class="hidden sm:inline text-xs font-medium text-[var(--lm-text)] max-w-[110px] truncate">
                {{
                  store.currentUser
                    ? store.currentUser.display_name
                    : store.authState.status === "logged_in"
                      ? store.authState.user.uname
                      : "扫码登录"
                }}
              </span>
              <span
                v-if="store.authState.status === 'logged_in' && store.authState.user.vip_status === 1"
                class="hidden sm:inline px-1.5 py-0.2 rounded text-[10px] font-bold bg-amber-500/20 text-amber-500"
              >
                Hi-Res
              </span>
            </button>

            <button
              @click="toggleTheme"
              class="w-9 h-9 md:w-auto md:h-auto md:p-1.5 flex items-center justify-center rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="切换浅色 / 暗黑主题"
            >
              <Sun v-if="store.isDark" class="w-4 h-4" />
              <Moon v-else class="w-4 h-4" />
            </button>

            <button
              @click="store.activeView = 'settings'"
              class="hidden md:flex p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="系统与音质设置"
            >
              <Settings class="w-4 h-4" />
            </button>
          </div>
        </header>

        <!-- Optional Admin Site Notice Banner -->
        <div
          v-if="store.serverHealth?.site_notice"
          class="px-4 md:px-6 py-1.5 text-xs bg-[var(--lm-accent-soft)] text-[var(--lm-text)] border-b border-[var(--lm-accent)]/20 flex items-center gap-2 shrink-0"
        >
          <Sparkles class="w-3.5 h-3.5 text-[var(--lm-accent)] shrink-0" />
          <span class="truncate">{{ store.serverHealth.site_notice }}</span>
        </div>

        <!-- Scrollable Shared Content Canvas -->
        <main class="flex-1 overflow-y-auto px-4 md:px-7 py-4 md:py-6">
          <MainContentViews />
        </main>
      </div>
    </div>

    <!-- Adaptive Player Bar (Mini bar on Mobile / Full QQ Music bar on PC) -->
    <PlayerBar />

    <!-- MOBILE (< 768px): Fixed Bottom 4-Tab Navigation Bar -->
    <nav
      class="md:hidden grid grid-cols-4 border-t border-[var(--lm-border)] bg-[var(--lm-sidebar-bg)] safe-pb shrink-0 z-20"
      aria-label="主导航"
    >
      <button
        @click="store.activeView = 'recommend'"
        class="h-14 flex flex-col items-center justify-center gap-0.5 text-[11px]"
        :class="store.activeView === 'recommend' ? 'text-[var(--lm-accent)] font-semibold' : 'text-[var(--lm-text-secondary)]'"
      >
        <Sparkles class="w-5 h-5" />
        <span>推荐</span>
      </button>
      <button
        @click="store.activeView = 'music_hall'"
        class="h-14 flex flex-col items-center justify-center gap-0.5 text-[11px]"
        :class="store.activeView === 'music_hall' ? 'text-[var(--lm-accent)] font-semibold' : 'text-[var(--lm-text-secondary)]'"
      >
        <Disc class="w-5 h-5" />
        <span>音乐馆</span>
      </button>
      <button
        @click="store.activeView = 'library'"
        class="h-14 flex flex-col items-center justify-center gap-0.5 text-[11px]"
        :class="
          ['library', 'playlist', 'recent', 'import', 'settings', 'admin'].includes(store.activeView)
            ? 'text-[var(--lm-accent)] font-semibold'
            : 'text-[var(--lm-text-secondary)]'
        "
      >
        <Library class="w-5 h-5" />
        <span>我的</span>
      </button>
      <button
        @click="store.activeView = 'search'"
        class="h-14 flex flex-col items-center justify-center gap-0.5 text-[11px]"
        :class="store.activeView === 'search' ? 'text-[var(--lm-accent)] font-semibold' : 'text-[var(--lm-text-secondary)]'"
      >
        <Search class="w-5 h-5" />
        <span>搜索</span>
      </button>
    </nav>

    <!-- Shared Overlays -->
    <QueueAndAiDrawer />
    <ImmersivePlayer />
    <TrackActionSheet />
    <SourcePickerModal />
    <QrLoginModal />
    <AccessLoginModal />
  </div>
</template>
