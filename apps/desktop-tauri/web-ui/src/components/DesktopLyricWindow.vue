<script setup lang="ts">
import { onMounted, ref } from "vue";
import { Play, Pause, SkipBack, SkipForward, Lock, X } from "lucide-vue-next";
import { transport } from "../transport/coreTransport";
import type { PlaybackStatus } from "../types/core";

const lyricText = ref("LeMusic · 桌面悬浮歌词");
const subText = ref("");
const status = ref<PlaybackStatus>("stopped");
const fontSize = ref(28);
const locked = ref(false);

onMounted(async () => {
  document.documentElement.classList.add("lyric-window-mode");
  const snap = await transport.getSnapshot();
  status.value = snap.status;
  if (snap.current_track) {
    subText.value = `${snap.current_track.title} - ${snap.current_track.artist}`;
    lyricText.value = snap.current_lyric_line || subText.value;
  }

  await transport.subscribe((ev) => {
    if (ev.event === "player_snapshot") {
      status.value = ev.data.status;
      if (ev.data.current_track) {
        subText.value = `${ev.data.current_track.title} - ${ev.data.current_track.artist}`;
        if (ev.data.current_lyric_line) {
          lyricText.value = ev.data.current_lyric_line;
        } else {
          lyricText.value = subText.value;
        }
      }
    } else if (ev.event === "progress_tick" && ev.data.lyric_line) {
      lyricText.value = ev.data.lyric_line;
    }
  });
});

async function lockClickThrough() {
  locked.value = true;
  await transport.setLyricClickThrough(true);
}
</script>

<template>
  <div
    class="group w-full h-screen flex flex-col items-center justify-center px-4 rounded-2xl transition-colors"
    :class="locked ? 'bg-transparent' : 'hover:bg-black/45'"
    data-tauri-drag-region
  >
    <!-- Hover Toolbar (hidden when click-through locked) -->
    <div
      v-if="!locked"
      class="opacity-0 group-hover:opacity-100 transition-opacity flex items-center gap-3 mb-1 px-3 py-1 rounded-full bg-black/60 text-white text-xs"
    >
      <button @click="transport.dispatch({ type: 'prev_track' })" class="hover:text-[#1ECE9A] cursor-pointer">
        <SkipBack class="w-3.5 h-3.5" />
      </button>
      <button @click="transport.dispatch({ type: 'toggle_play_pause' })" class="hover:text-[#1ECE9A] cursor-pointer">
        <Pause v-if="status === 'playing'" class="w-3.5 h-3.5" />
        <Play v-else class="w-3.5 h-3.5" />
      </button>
      <button @click="transport.dispatch({ type: 'next_track' })" class="hover:text-[#1ECE9A] cursor-pointer">
        <SkipForward class="w-3.5 h-3.5" />
      </button>
      <button @click="fontSize = Math.max(18, fontSize - 2)" class="hover:text-[#1ECE9A] cursor-pointer">
        A-
      </button>
      <button @click="fontSize = Math.min(44, fontSize + 2)" class="hover:text-[#1ECE9A] cursor-pointer">
        A+
      </button>
      <button
        @click="lockClickThrough"
        class="hover:text-amber-300 flex items-center gap-1 cursor-pointer"
        title="锁定鼠标穿透（可在主界面重新点击“词”解锁）"
      >
        <Lock class="w-3.5 h-3.5" /> 穿透
      </button>
      <button @click="transport.toggleDesktopLyric()" class="hover:text-rose-400 cursor-pointer">
        <X class="w-3.5 h-3.5" />
      </button>
    </div>

    <!-- Crisp Outlined Emerald Desktop Lyric Line -->
    <div
      class="font-bold text-center leading-tight truncate max-w-full pointer-events-none"
      :style="{
        fontSize: `${fontSize}px`,
        color: '#1ECE9A',
        textShadow: '0 2px 6px rgba(0,0,0,0.9), 0 0 2px rgba(0,0,0,0.95)',
      }"
    >
      {{ lyricText }}
    </div>
  </div>
</template>
