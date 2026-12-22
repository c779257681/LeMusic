<script setup lang="ts">
import { computed, onMounted, onUnmounted } from "vue";
import {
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
  Radio,
  ListMusic,
  FolderHeart,
  User,
  Cloud,
  ShieldCheck,
} from "lucide-vue-next";
import { getShell, useAppStore } from "@lemusic/app-state";
import {
  MainContentViews,
  PlayerBar,
  QueueAndAiDrawer,
  ImmersivePlayer,
  QrLoginModal,
  CloudAccountModal,
  SearchBarDropdown,
  SourcePickerModal,
} from "@lemusic/ui-shared";

const store = useAppStore();
const shell = getShell();

const userPlaylists = computed(() =>
  store.playlists.filter((p) => p.origin_type !== "liked")
);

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

function toggleTheme() {
  const nextDark = !store.isDark;
  store.applyTheme(nextDark);
  if (store.settings) {
    const updated = { ...store.settings, theme_mode: nextDark ? "dark" : "light" };
    store.dispatch({ type: "update_settings", payload: { settings: updated } });
  }
}
</script>

<template>
  <div class="h-screen w-screen flex flex-col bg-[var(--lm-main-bg)] text-[var(--lm-text)] overflow-hidden">
    <div class="flex-1 flex min-h-0 overflow-hidden">
      <!-- Desktop Classic Fixed Sidebar (216px) -->
      <aside class="w-[216px] shrink-0 bg-[var(--lm-sidebar-bg)] border-r border-[var(--lm-border)] flex flex-col select-none">
        <div class="h-14 px-5 flex items-center gap-2.5 shrink-0" data-tauri-drag-region>
          <div class="w-7 h-7 rounded-lg bg-gradient-to-br from-[#1ECE9A] to-[#0FB580] flex items-center justify-center text-white font-black text-sm shadow-sm pointer-events-none">
            ♪
          </div>
          <span class="text-base font-extrabold tracking-tight text-[var(--lm-text)] pointer-events-none">
            LeMusic
          </span>
        </div>

        <nav class="flex-1 overflow-y-auto px-3 pb-4 space-y-5 text-[13px]">
          <div class="space-y-1">
            <div class="px-2.5 text-[11px] font-medium text-[var(--lm-text-muted)] mb-1.5">在线音乐</div>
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

          <div class="space-y-1">
            <div class="px-2.5 text-[11px] font-medium text-[var(--lm-text-muted)] mb-1.5">我的音乐</div>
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
              @click="
                store.activeView = 'recent';
                store.refreshLibrary();
              "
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
            <button
              v-if="store.canAccessAdmin"
              @click="store.activeView = 'admin'"
              class="w-full px-3 py-2 rounded-lg flex items-center gap-2.5 transition-colors cursor-pointer"
              :class="
                store.activeView === 'admin'
                  ? 'bg-[var(--lm-accent)] text-white font-semibold shadow-sm'
                  : 'text-[var(--lm-text)] hover:bg-[var(--lm-surface-hover)]'
              "
            >
              <ShieldCheck class="w-4 h-4" :class="store.activeView === 'admin' ? '' : 'text-[var(--lm-accent)]'" />
              <span>{{ store.isMultiUserMode ? "管理控制台" : "AI 模型管理" }}</span>
            </button>
          </div>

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

          <div class="space-y-1">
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

      <!-- Right Main Workspace -->
      <div class="flex-1 flex flex-col min-w-0 overflow-hidden">
        <!-- Custom Frameless Desktop Titlebar -->
        <header
          class="h-14 px-6 shrink-0 flex items-center justify-between gap-4 border-b border-[var(--lm-border)]/70"
          data-tauri-drag-region
        >
          <div class="flex items-center gap-3 flex-1 max-w-md min-w-0">
            <SearchBarDropdown />
          </div>

          <div class="flex items-center gap-2.5 shrink-0">
            <button
              v-if="!store.cloudStatus?.connected"
              @click="store.showCloudModal = true"
              class="flex items-center gap-1.5 px-2.5 py-1 rounded-full border border-[var(--lm-border)] hover:border-[var(--lm-accent)] hover:text-[var(--lm-accent)] text-xs text-[var(--lm-text-secondary)] transition-colors cursor-pointer"
              title="连接云端服务器，与手机/浏览器共用账户与设置"
            >
              <Cloud class="w-3.5 h-3.5" />
              <span>云端同步</span>
            </button>

            <button
              @click="
                store.currentUser || store.authState.status === 'logged_in'
                  ? (store.activeView = 'settings')
                  : (store.showQrModal = true)
              "
              class="flex items-center gap-2 px-2.5 py-1 rounded-full hover:bg-[var(--lm-surface-hover)] transition-colors cursor-pointer"
              title="账号与音源设置"
            >
              <div class="relative w-6 h-6 rounded-full overflow-hidden bg-[var(--lm-accent-soft)] flex items-center justify-center text-[var(--lm-accent)] text-xs font-bold">
                <img
                  v-if="store.authState.status === 'logged_in' && store.authState.user.face"
                  :src="store.authState.user.face"
                  class="w-full h-full object-cover"
                  referrerpolicy="no-referrer"
                />
                <span v-else-if="store.currentUser">
                  {{ store.currentUser.display_name.slice(0, 1).toUpperCase() }}
                </span>
                <User v-else class="w-3.5 h-3.5" />
              </div>
              <span class="text-xs font-medium text-[var(--lm-text)] max-w-[120px] truncate flex items-center gap-1">
                <span
                  v-if="store.cloudStatus?.connected"
                  class="inline-block w-1.5 h-1.5 rounded-full bg-[var(--lm-accent)] shrink-0"
                  title="已连接云端账户"
                ></span>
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

            <template v-if="shell.capabilities.hasCustomWindowControls">
              <div class="w-[1px] h-4 bg-[var(--lm-border)] mx-1"></div>
              <button
                @click="shell.minimizeWindow?.()"
                class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
                title="最小化"
              >
                <Minus class="w-4 h-4" />
              </button>
              <button
                @click="shell.toggleMaximizeWindow?.()"
                class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
                title="最大化 / 还原"
              >
                <Square class="w-3.5 h-3.5" />
              </button>
              <button
                @click="shell.closeWindow?.()"
                class="p-1.5 rounded-lg hover:bg-rose-500 hover:text-white text-[var(--lm-text-secondary)] transition-colors cursor-pointer"
                title="最小化到托盘"
              >
                <X class="w-4 h-4" />
              </button>
            </template>
          </div>
        </header>

        <main class="flex-1 overflow-y-auto px-7 py-6">
          <MainContentViews />
        </main>
      </div>
    </div>

    <PlayerBar />
    <QueueAndAiDrawer />
    <ImmersivePlayer />
    <SourcePickerModal />
    <QrLoginModal />
    <CloudAccountModal />
  </div>
</template>
