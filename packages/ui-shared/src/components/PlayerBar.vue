<script setup lang="ts">
import { computed, ref } from "vue";
import {
  Play,
  Pause,
  SkipBack,
  SkipForward,
  Repeat,
  Repeat1,
  Shuffle,
  Volume2,
  VolumeX,
  Heart,
  ListMusic,
  Sparkles,
  ChevronUp,
  SlidersHorizontal,
  Loader2,
  ThumbsUp,
  MonitorSpeaker,
  Smartphone,
} from "lucide-vue-next";
import { getShell, useAppStore } from "@lemusic/app-state";
import type { QualityTier, RepeatMode } from "@lemusic/core-sdk";
import { formatMs, qualityLabel } from "../utils/format";
import RecommendationFeedback from "./RecommendationFeedback.vue";

const store = useAppStore();
const shell = getShell();
const showQualityMenu = ref(false);
const showVolumePopover = ref(false);
const progressHovered = ref(false);

const snap = computed(() => store.snapshot);
const track = computed(() => snap.value.current_track);

const showLyricToggle = computed(
  () => shell.capabilities.hasDesktopLyricWindow || shell.capabilities.hasDocumentPipLyric
);
const lyricToggleActive = computed(
  () => store.desktopLyricVisible || store.pipLyricActive
);

const progressPct = computed(() => {
  if (!snap.value.duration_ms) return 0;
  return Math.min(100, Math.max(0, (snap.value.position_ms / snap.value.duration_ms) * 100));
});

const trimStartPct = computed(() => {
  if (!track.value || !snap.value.duration_ms) return 0;
  return Math.min(100, (track.value.trim_start_ms / snap.value.duration_ms) * 100);
});

const trimEndPct = computed(() => {
  if (!track.value || !snap.value.duration_ms || track.value.trim_end_ms <= 0) return 100;
  return Math.min(100, (track.value.trim_end_ms / snap.value.duration_ms) * 100);
});

function onProgressClick(e: MouseEvent) {
  const el = e.currentTarget as HTMLElement;
  const rect = el.getBoundingClientRect();
  const ratio = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
  const targetMs = Math.floor(ratio * snap.value.duration_ms);
  store.dispatch({ type: "seek", payload: { position_ms: targetMs } });
}

function cycleRepeatMode() {
  const order: RepeatMode[] = ["list_loop", "single_loop", "shuffle", "sequential"];
  const idx = order.indexOf(snap.value.repeat_mode);
  const next = order[(idx + 1) % order.length];
  store.dispatch({ type: "set_repeat_mode", payload: { mode: next } });
}

function selectQuality(q: QualityTier) {
  showQualityMenu.value = false;
  store.dispatch({ type: "set_quality_override", payload: { quality: q } });
}

function onVolumeChange(e: Event) {
  const val = parseFloat((e.target as HTMLInputElement).value);
  store.dispatch({ type: "set_volume", payload: { volume: val } });
}

function openAiDrawer() {
  store.drawerTab = "ai";
  store.showDrawer = true;
}

function toggleQueueDrawer() {
  if (store.showDrawer && store.drawerTab === "queue") {
    store.showDrawer = false;
  } else {
    store.drawerTab = "queue";
    store.showDrawer = true;
  }
}

function toggleOutputTarget() {
  const next = store.playerMode === "remote" ? "web" : "remote";
  store.switchPlayerMode(next);
}
</script>

<template>
  <!-- MOBILE (< 768px): Compact Floating Mini Player Bar -->
  <div
    v-if="track"
    class="md:hidden shrink-0 bg-[var(--lm-player-bg)] border-t border-[var(--lm-border)] relative z-20"
  >
    <div class="h-[2px] w-full bg-[var(--lm-border)] overflow-hidden">
      <div class="h-full bg-[var(--lm-accent)]" :style="{ width: `${progressPct}%` }"></div>
    </div>
    <div class="h-14 px-3 flex items-center justify-between gap-2">
      <button
        @click="store.showImmersive = true"
        class="flex items-center gap-2.5 min-w-0 flex-1 text-left"
      >
        <div class="w-10 h-10 rounded-lg overflow-hidden shrink-0 bg-[var(--lm-surface)]">
          <img
            v-if="track.cover_url"
            :src="store.resolveCover(track.cover_url)"
            class="w-full h-full object-cover"
            referrerpolicy="no-referrer"
          />
          <div v-else class="w-full h-full flex items-center justify-center text-[var(--lm-accent)] font-bold">
            ♪
          </div>
        </div>
        <div class="min-w-0 flex-1">
          <div class="text-sm font-semibold text-[var(--lm-text)] truncate">{{ track.title }}</div>
          <div class="text-[11px] text-[var(--lm-text-muted)] truncate">
            {{ snap.current_lyric_line || track.artist }}
          </div>
        </div>
      </button>

      <div class="flex items-center gap-1 shrink-0">
        <button
          @click="store.dispatch({ type: 'toggle_play_pause' })"
          class="w-10 h-10 rounded-full bg-[var(--lm-accent)] text-white flex items-center justify-center shadow-sm active:scale-95"
          aria-label="播放或暂停"
        >
          <Loader2 v-if="snap.status === 'loading'" class="w-5 h-5 animate-spin" />
          <Pause v-else-if="snap.status === 'playing'" class="w-5 h-5 fill-current" />
          <Play v-else class="w-5 h-5 fill-current ml-0.5" />
        </button>
        <button
          @click="toggleQueueDrawer"
          class="w-10 h-10 flex items-center justify-center text-[var(--lm-text-secondary)]"
          aria-label="播放队列"
        >
          <ListMusic class="w-5 h-5" />
        </button>
      </div>
    </div>
  </div>

  <!-- DESKTOP / PC (>= 768px): Signature QQ Music Full-Width Slim Progress Bar -->
  <footer
    class="hidden md:block relative h-[74px] shrink-0 bg-[var(--lm-player-bg)] border-t border-[var(--lm-border)] select-none z-20"
  >
    <div
      @mouseenter="progressHovered = true"
      @mouseleave="progressHovered = false"
      @click="onProgressClick"
      class="absolute -top-[3px] left-0 right-0 h-[10px] cursor-pointer flex items-center group"
    >
      <div
        class="relative w-full transition-all duration-150 bg-[var(--lm-border)] overflow-hidden"
        :class="progressHovered ? 'h-[5px]' : 'h-[2px]'"
      >
        <div
          v-if="trimStartPct > 0.5 && snap.auto_trim_enabled"
          class="absolute inset-y-0 left-0 bg-amber-400/35"
          :style="{ width: `${trimStartPct}%` }"
          title="AI 已识别跳过片头非音乐段"
        ></div>
        <div
          v-if="trimEndPct < 99.5 && snap.auto_trim_enabled"
          class="absolute inset-y-0 right-0 bg-amber-400/35"
          :style="{ width: `${100 - trimEndPct}%` }"
          title="AI 已识别跳过片尾非音乐段"
        ></div>
        <div
          class="absolute inset-y-0 left-0 bg-[var(--lm-accent)]"
          :style="{ width: `${progressPct}%` }"
        ></div>
      </div>
      <div
        v-if="progressHovered"
        class="absolute w-3 h-3 rounded-full bg-[var(--lm-accent)] shadow -translate-x-1/2 pointer-events-none"
        :style="{ left: `${progressPct}%` }"
      ></div>
    </div>

    <div class="h-full px-5 flex items-center justify-between gap-4">
      <!-- Left: Album Cover + Track Meta -->
      <div class="flex items-center gap-3 w-[32%] min-w-0">
        <button
          @click="if (track) store.showImmersive = true;"
          class="relative w-12 h-12 rounded-lg overflow-hidden shrink-0 bg-[var(--lm-surface)] group cursor-pointer shadow-sm"
          title="展开沉浸式歌词页"
        >
          <img
            v-if="track?.cover_url"
            :src="store.resolveCover(track.cover_url)"
            class="w-full h-full object-cover"
            referrerpolicy="no-referrer"
          />
          <div
            v-else
            class="w-full h-full flex items-center justify-center text-[var(--lm-accent)] font-bold text-lg"
          >
            ♪
          </div>
          <div
            v-if="track"
            class="absolute inset-0 bg-black/45 opacity-0 group-hover:opacity-100 transition-opacity flex items-center justify-center text-white"
          >
            <ChevronUp class="w-5 h-5" />
          </div>
        </button>

        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-1.5 min-w-0">
            <span class="text-sm font-medium text-[var(--lm-text)] truncate">
              {{ track?.title || "LeMusic · 发现 B 站好声音" }}
            </span>
            <span v-if="track" class="text-xs text-[var(--lm-text-muted)] truncate shrink-0">
              - {{ track.artist }}
            </span>
          </div>

          <div class="flex items-center gap-3 mt-1 text-[var(--lm-text-secondary)]">
            <RecommendationFeedback v-if="track" :track="track" />
            <button
              v-if="track"
              @click="store.dispatch({ type: 'toggle_like', payload: { track } })"
              class="hover:text-rose-500 transition-colors cursor-pointer"
              :class="{ 'text-rose-500': track.is_liked }"
              title="我喜欢"
            >
              <Heart class="w-4 h-4" :class="{ 'fill-current': track.is_liked }" />
            </button>
            <button
              v-if="track"
              @click="openAiDrawer"
              class="flex items-center gap-1 text-[11px] hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
              title="查看或微调 AI 音乐识别区间"
            >
              <Sparkles class="w-3.5 h-3.5 text-[var(--lm-accent)]" />
              <span class="hidden lg:inline">AI识别</span>
            </button>
            <button
              v-if="track?.bvid && store.authState.status === 'logged_in'"
              @click="store.dispatch({ type: 'like_bili_video', payload: { bvid: track.bvid } })"
              class="hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
              title="为 B 站原视频点赞支持 UP 主"
            >
              <ThumbsUp class="w-3.5 h-3.5" />
            </button>
            <span v-if="track" class="text-[11px] font-mono text-[var(--lm-text-muted)] ml-1 hidden xl:inline">
              {{ formatMs(snap.position_ms) }} / {{ formatMs(snap.duration_ms) }}
            </span>
          </div>
        </div>
      </div>

      <!-- Center: Transport Controls -->
      <div class="flex items-center gap-4">
        <button
          @click="cycleRepeatMode"
          class="text-[var(--lm-text-secondary)] hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
          :title="`循环模式: ${snap.repeat_mode}`"
        >
          <Repeat1 v-if="snap.repeat_mode === 'single_loop'" class="w-4 h-4 text-[var(--lm-accent)]" />
          <Shuffle v-else-if="snap.repeat_mode === 'shuffle'" class="w-4 h-4 text-[var(--lm-accent)]" />
          <Repeat v-else class="w-4 h-4" />
        </button>

        <button
          @click="store.dispatch({ type: 'prev_track' })"
          class="text-[var(--lm-text)] hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
          title="上一首"
        >
          <SkipBack class="w-5 h-5 fill-current" />
        </button>

        <button
          @click="store.dispatch({ type: 'toggle_play_pause' })"
          class="w-10 h-10 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white flex items-center justify-center shadow-md shadow-emerald-500/20 transition-transform active:scale-95 cursor-pointer"
          title="播放 / 暂停"
        >
          <Loader2 v-if="snap.status === 'loading'" class="w-5 h-5 animate-spin" />
          <Pause v-else-if="snap.status === 'playing'" class="w-5 h-5 fill-current" />
          <Play v-else class="w-5 h-5 fill-current ml-0.5" />
        </button>

        <button
          @click="store.dispatch({ type: 'next_track' })"
          class="text-[var(--lm-text)] hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
          title="下一首"
        >
          <SkipForward class="w-5 h-5 fill-current" />
        </button>

        <div class="relative flex items-center">
          <button
            @click="showVolumePopover = !showVolumePopover"
            class="text-[var(--lm-text-secondary)] hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
            title="音量"
          >
            <VolumeX v-if="snap.volume === 0" class="w-4 h-4" />
            <Volume2 v-else class="w-4 h-4" />
          </button>
          <div
            v-if="showVolumePopover"
            class="absolute bottom-9 left-1/2 -translate-x-1/2 px-3 py-3 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] shadow-xl flex flex-col items-center gap-2 z-40"
          >
            <input
              type="range"
              min="0"
              max="1"
              step="0.02"
              :value="snap.volume"
              @input="onVolumeChange"
              class="w-24 accent-[var(--lm-accent)] cursor-pointer"
            />
            <span class="text-[11px] font-mono text-[var(--lm-text-muted)]">
              {{ Math.round(snap.volume * 100) }}%
            </span>
          </div>
        </div>
      </div>

      <!-- Right: Output Switch, Quality, EQ, Lyric Toggle, Queue -->
      <div class="flex items-center justify-end gap-2.5 w-[32%]">
        <button
          v-if="shell.capabilities.supportsRemoteDesktopMode"
          @click="toggleOutputTarget"
          class="px-2 py-0.5 rounded-full text-[11px] font-medium border flex items-center gap-1 cursor-pointer transition-colors"
          :class="
            store.playerMode === 'remote'
              ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]'
              : 'border-[var(--lm-border)] text-[var(--lm-text-secondary)] hover:border-[var(--lm-accent)]'
          "
          title="切换播放输出：本机浏览器播放 ↔ 遥控桌面端播放"
        >
          <MonitorSpeaker v-if="store.playerMode === 'remote'" class="w-3.5 h-3.5" />
          <Smartphone v-else class="w-3.5 h-3.5" />
          <span>{{ store.playerMode === "remote" ? "桌面端" : "本机" }}</span>
        </button>

        <div class="relative">
          <button
            @click="showQualityMenu = !showQualityMenu"
            class="px-2 py-0.5 rounded-full text-[11px] font-semibold border transition-colors cursor-pointer"
            :class="
              snap.active_quality === 'hi_res'
                ? 'border-amber-500 text-amber-500 bg-amber-500/10'
                : 'border-[var(--lm-accent)] text-[var(--lm-accent)] bg-[var(--lm-accent-soft)]'
            "
            title="切换音质（登录 B 站解锁 192K / 大会员解锁 Hi-Res 无损）"
          >
            {{ qualityLabel(snap.active_quality) }}
          </button>
          <div
            v-if="showQualityMenu"
            class="absolute bottom-9 right-0 w-44 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] shadow-xl z-40"
          >
            <div class="px-3 py-1 text-[11px] text-[var(--lm-text-muted)]">切换当前曲目音质</div>
            <button
              v-for="q in (snap.available_qualities.length ? snap.available_qualities : ['hi_res', 'high192k', 'medium132k', 'low64k']) as QualityTier[]"
              :key="q"
              @click="selectQuality(q)"
              class="w-full px-3 py-1.5 text-left text-xs flex items-center justify-between hover:bg-[var(--lm-surface-hover)] cursor-pointer"
              :class="snap.active_quality === q ? 'text-[var(--lm-accent)] font-semibold' : 'text-[var(--lm-text)]'"
            >
              <span>{{ qualityLabel(q) }}</span>
              <span class="text-[10px] text-[var(--lm-text-muted)]">
                {{ q === "hi_res" ? "无损 FLAC" : q === "high192k" ? "192K" : q === "medium132k" ? "132K" : "64K" }}
              </span>
            </button>
          </div>
        </div>

        <button
          @click="store.activeView = 'settings'"
          class="text-[var(--lm-text-secondary)] hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
          :class="{ 'text-[var(--lm-accent)]': snap.eq.enabled }"
          title="10 段均衡器与音效设置"
        >
          <SlidersHorizontal class="w-4 h-4" />
        </button>

        <button
          v-if="showLyricToggle"
          @click="store.toggleDesktopLyric()"
          class="px-1.5 py-0.5 rounded text-xs font-bold transition-colors cursor-pointer border"
          :class="
            lyricToggleActive
              ? 'border-[var(--lm-accent)] text-[var(--lm-accent)] bg-[var(--lm-accent-soft)]'
              : 'border-transparent text-[var(--lm-text-secondary)] hover:text-[var(--lm-accent)]'
          "
          :title="shell.capabilities.hasDesktopLyricWindow ? '打开 / 关闭桌面悬浮穿透歌词' : '打开 / 关闭画中画悬浮歌词'"
        >
          词
        </button>

        <button
          @click="toggleQueueDrawer"
          class="flex items-center gap-1 text-[var(--lm-text-secondary)] hover:text-[var(--lm-accent)] transition-colors cursor-pointer"
          :class="{ 'text-[var(--lm-accent)]': store.showDrawer }"
          title="播放队列与 AI 识别面板"
        >
          <ListMusic class="w-4 h-4" />
          <span class="text-xs font-mono">{{ snap.queue.length }}</span>
        </button>
      </div>
    </div>
  </footer>
</template>
