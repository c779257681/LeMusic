<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  ChevronDown,
  Play,
  Pause,
  SkipBack,
  SkipForward,
  Heart,
  Sparkles,
  Disc3,
} from "lucide-vue-next";
import { useAppStore } from "../stores/app";
import { formatMs, methodLabel, parseLrcLines, qualityLabel } from "../utils/format";

const store = useAppStore();
const snap = computed(() => store.snapshot);
const track = computed(() => snap.value.current_track);
const vinylMode = ref(false);
const lyricContainer = ref<HTMLElement | null>(null);

const lyricLines = computed(() => parseLrcLines(track.value?.lyric_content ?? null));

const activeLineIdx = computed(() => {
  if (!track.value || lyricLines.value.length === 0) return -1;
  const adj = Math.max(
    0,
    snap.value.position_ms - track.value.trim_start_ms + track.value.lyric_offset_ms
  );
  let idx = -1;
  for (let i = 0; i < lyricLines.value.length; i++) {
    if (lyricLines.value[i].time_ms <= adj) idx = i;
    else break;
  }
  return idx;
});

watch(activeLineIdx, (idx) => {
  if (idx < 0 || !lyricContainer.value) return;
  const el = lyricContainer.value.children[idx] as HTMLElement | undefined;
  if (el) {
    el.scrollIntoView({ behavior: "smooth", block: "center" });
  }
});

function seekToLyric(lineTimeMs: number) {
  if (!track.value) return;
  const target = Math.max(0, lineTimeMs + track.value.trim_start_ms - track.value.lyric_offset_ms);
  store.dispatch({ type: "seek", payload: { position_ms: target } });
}
</script>

<template>
  <transition name="slide-up">
    <div
      v-if="store.showImmersive && track"
      class="fixed inset-0 z-40 flex flex-col overflow-hidden text-white select-none bg-[#121619]"
    >
      <!-- Dynamic Blurred Album Cover Glow Backdrop -->
      <div
        v-if="track.cover_url"
        class="absolute inset-0 bg-cover bg-center scale-125 blur-3xl opacity-35 transition-all duration-700"
        :style="{ backgroundImage: `url(${track.cover_url})` }"
      ></div>
      <div class="absolute inset-0 bg-gradient-to-b from-black/50 via-black/45 to-black/80"></div>

      <!-- Top Bar -->
      <div class="relative z-10 h-14 px-6 flex items-center justify-between" data-tauri-drag-region>
        <button
          @click="store.showImmersive = false"
          class="p-2 rounded-full bg-white/10 hover:bg-white/20 transition-colors cursor-pointer"
          title="收起沉浸播放页"
        >
          <ChevronDown class="w-5 h-5" />
        </button>

        <div class="flex items-center gap-2 text-xs text-white/70">
          <span class="px-2 py-0.5 rounded-full bg-white/10">
            {{ qualityLabel(snap.active_quality) }}
          </span>
          <span class="px-2 py-0.5 rounded-full bg-emerald-500/20 text-emerald-300 flex items-center gap-1">
            <Sparkles class="w-3 h-3" />
            {{ methodLabel(track.analysis_method) }}
          </span>
          <button
            @click="vinylMode = !vinylMode"
            class="px-2.5 py-0.5 rounded-full bg-white/10 hover:bg-white/20 flex items-center gap-1 cursor-pointer"
          >
            <Disc3 class="w-3.5 h-3.5" />
            {{ vinylMode ? "切回方形封面" : "黑胶模式" }}
          </button>
        </div>
      </div>

      <!-- Main Split: Cover + Spectrum | Scrolling Synced Lyrics -->
      <div class="relative z-10 flex-1 grid grid-cols-12 gap-8 px-12 py-4 items-center min-h-0">
        <!-- Left: Cover & Real-Time Audio Spectrum -->
        <div class="col-span-5 flex flex-col items-center justify-center gap-6">
          <div
            class="relative w-72 h-72 shadow-2xl overflow-hidden transition-all duration-500"
            :class="
              vinylMode
                ? [
                    'rounded-full border-[14px] border-neutral-900 ring-2 ring-white/15',
                    snap.status === 'playing' ? 'animate-vinyl' : 'animate-vinyl-paused',
                  ]
                : 'rounded-2xl ring-1 ring-white/15'
            "
          >
            <img
              v-if="track.cover_url"
              :src="track.cover_url"
              class="w-full h-full object-cover"
              referrerpolicy="no-referrer"
            />
          </div>

          <!-- 28-bin Real-Time FFT Spectrum Visualizer -->
          <div class="w-72 h-12 flex items-end justify-center gap-1">
            <div
              v-for="(v, i) in store.spectrumBins"
              :key="i"
              class="w-1.5 rounded-full bg-gradient-to-t from-emerald-500 to-teal-300 transition-all duration-75"
              :style="{ height: `${Math.max(8, v * 100)}%`, opacity: 0.45 + v * 0.55 }"
            ></div>
          </div>
        </div>

        <!-- Right: Title + Large Centered Scrolling Lyrics -->
        <div class="col-span-7 flex flex-col h-full min-h-0">
          <div class="mb-5">
            <h2 class="text-2xl font-bold tracking-tight truncate">{{ track.title }}</h2>
            <p class="text-sm text-white/65 mt-1">
              {{ track.artist }} · {{ track.album || "哔哩哔哩音源" }}
            </p>
          </div>

          <div
            ref="lyricContainer"
            class="flex-1 overflow-y-auto pr-4 space-y-5 py-24"
          >
            <div
              v-if="lyricLines.length === 0 && track.lyric_content"
              class="whitespace-pre-wrap leading-loose text-white/85"
            >{{ track.lyric_content }}</div>
            <div
              v-else-if="lyricLines.length === 0"
              class="text-white/55 text-base py-12"
            >
              暂无歌词，可在识别面板校正歌名和歌手后重试
            </div>
            <div
              v-for="(line, i) in lyricLines"
              :key="i"
              @click="seekToLyric(line.time_ms)"
              class="transition-all duration-200 cursor-pointer leading-relaxed"
              :class="
                i === activeLineIdx
                  ? 'text-2xl font-bold text-[#1ECE9A] scale-[1.01] origin-left'
                  : 'text-base text-white/55 hover:text-white/85'
              "
            >
              {{ line.text }}
            </div>
          </div>
        </div>
      </div>

      <!-- Bottom Immersive Controls -->
      <div class="relative z-10 px-12 pb-6 pt-2 flex items-center justify-between">
        <div class="text-xs font-mono text-white/60 w-36">
          {{ formatMs(snap.position_ms) }} / {{ formatMs(snap.duration_ms) }}
        </div>
        <div class="flex items-center gap-6">
          <button
            @click="store.dispatch({ type: 'toggle_like', payload: { track } })"
            class="text-white/75 hover:text-rose-400 cursor-pointer"
            :class="{ 'text-rose-400': track.is_liked }"
          >
            <Heart class="w-5 h-5" :class="{ 'fill-current': track.is_liked }" />
          </button>
          <button
            @click="store.dispatch({ type: 'prev_track' })"
            class="text-white/85 hover:text-white cursor-pointer"
          >
            <SkipBack class="w-6 h-6 fill-current" />
          </button>
          <button
            @click="store.dispatch({ type: 'toggle_play_pause' })"
            class="w-12 h-12 rounded-full bg-[#1ECE9A] hover:bg-[#18b988] text-white flex items-center justify-center shadow-lg cursor-pointer"
          >
            <Pause v-if="snap.status === 'playing'" class="w-6 h-6 fill-current" />
            <Play v-else class="w-6 h-6 fill-current ml-0.5" />
          </button>
          <button
            @click="store.dispatch({ type: 'next_track' })"
            class="text-white/85 hover:text-white cursor-pointer"
          >
            <SkipForward class="w-6 h-6 fill-current" />
          </button>
        </div>
        <div class="w-36 flex justify-end">
          <button
            @click="
              store.showImmersive = false;
              store.drawerTab = 'ai';
              store.showDrawer = true;
            "
            class="px-3 py-1 rounded-full bg-white/10 hover:bg-white/20 text-xs cursor-pointer"
          >
            微调裁剪 / 偏移
          </button>
        </div>
      </div>
    </div>
  </transition>
</template>

<style scoped>
.slide-up-enter-active,
.slide-up-leave-active {
  transition: transform 0.28s cubic-bezier(0.22, 1, 0.36, 1), opacity 0.24s ease;
}
.slide-up-enter-from,
.slide-up-leave-to {
  transform: translateY(100%);
  opacity: 0.4;
}
</style>
