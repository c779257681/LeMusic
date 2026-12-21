<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { X, Trash2, Sparkles, Scissors, RotateCcw, Save } from "lucide-vue-next";
import { useAppStore } from "@lemusic/app-state";
import { formatMs, methodLabel } from "../utils/format";

const store = useAppStore();
const snap = computed(() => store.snapshot);
const curTrack = computed(() => snap.value.current_track);

const trimStart = ref(0);
const trimEnd = ref(0);
const editTitle = ref("");
const editArtist = ref("");
const editOffset = ref(0);

watch(
  curTrack,
  (t) => {
    if (!t) return;
    trimStart.value = t.trim_start_ms;
    trimEnd.value = t.trim_end_ms || t.total_dur_ms;
    editTitle.value = t.title;
    editArtist.value = t.artist;
    editOffset.value = t.lyric_offset_ms;
  },
  { immediate: true }
);

function saveTrim() {
  if (!curTrack.value) return;
  store.dispatch({
    type: "update_track_trim",
    payload: {
      track_id: curTrack.value.id,
      trim_start_ms: Math.min(trimStart.value, trimEnd.value - 3000),
      trim_end_ms: Math.max(trimEnd.value, trimStart.value + 3000),
    },
  });
}

function resetTrim() {
  if (!curTrack.value) return;
  trimStart.value = 0;
  trimEnd.value = curTrack.value.total_dur_ms;
  saveTrim();
}

function saveMeta() {
  if (!curTrack.value) return;
  store.dispatch({
    type: "update_track_metadata",
    payload: {
      track_id: curTrack.value.id,
      title: editTitle.value.trim() || curTrack.value.title,
      artist: editArtist.value.trim() || curTrack.value.artist,
      album: curTrack.value.album,
      lyric_offset_ms: editOffset.value,
    },
  });
}

function splitToPlaylist() {
  if (!curTrack.value) return;
  store.dispatch({
    type: "split_track_into_playlist",
    payload: {
      source_track_id: curTrack.value.id,
      playlist_name: `${curTrack.value.title} (AI拆分歌单)`,
    },
  });
}
</script>

<template>
  <transition name="fade">
    <div v-if="store.showDrawer" class="fixed inset-0 z-30 flex items-end md:items-stretch md:justify-end">
      <!-- Backdrop (click outside closes on mobile & desktop) -->
      <div class="fixed inset-0 bg-black/35 md:bg-transparent" @click="store.showDrawer = false"></div>

      <!-- Drawer Panel: Bottom Sheet on Mobile (< 768px) / Right 360px Drawer on Desktop (>= 768px) -->
      <div
        class="relative z-10 w-full md:w-[360px] max-h-[78vh] md:max-h-none md:h-[calc(100vh-74px)] rounded-t-2xl md:rounded-none bg-[var(--lm-main-bg)] border-t md:border-t-0 md:border-l border-[var(--lm-border)] shadow-2xl flex flex-col safe-pb"
      >
        <div class="h-14 px-4 flex items-center justify-between border-b border-[var(--lm-border)] shrink-0">
          <div class="flex items-center gap-4 text-sm font-semibold">
            <button
              @click="store.drawerTab = 'queue'"
              class="pb-1 border-b-2 transition-colors cursor-pointer"
              :class="
                store.drawerTab === 'queue'
                  ? 'border-[var(--lm-accent)] text-[var(--lm-accent)]'
                  : 'border-transparent text-[var(--lm-text-secondary)]'
              "
            >
              播放队列 ({{ snap.queue.length }})
            </button>
            <button
              @click="store.drawerTab = 'ai'"
              class="pb-1 border-b-2 transition-colors flex items-center gap-1 cursor-pointer"
              :class="
                store.drawerTab === 'ai'
                  ? 'border-[var(--lm-accent)] text-[var(--lm-accent)]'
                  : 'border-transparent text-[var(--lm-text-secondary)]'
              "
            >
              <Sparkles class="w-3.5 h-3.5" />
              AI 识别与裁剪
            </button>
          </div>
          <button
            @click="store.showDrawer = false"
            class="w-9 h-9 flex items-center justify-center rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <!-- Tab 1: Queue -->
        <div v-if="store.drawerTab === 'queue'" class="flex-1 flex flex-col min-h-0">
          <div class="px-4 py-2 flex items-center justify-between text-xs text-[var(--lm-text-muted)] border-b border-[var(--lm-border)]/60">
            <span>共 {{ snap.queue.length }} 首歌曲</span>
            <button
              @click="store.dispatch({ type: 'clear_queue' })"
              class="flex items-center gap-1 hover:text-rose-500 cursor-pointer"
            >
              <Trash2 class="w-3.5 h-3.5" />
              清空队列
            </button>
          </div>
          <div class="flex-1 overflow-y-auto px-2 py-2 space-y-1">
            <div
              v-for="(item, idx) in snap.queue"
              :key="item.id + '-' + idx"
              class="group flex items-center justify-between gap-2 px-3 py-2.5 rounded-lg hover:bg-[var(--lm-surface-hover)] cursor-pointer"
              :class="{ 'bg-[var(--lm-accent-soft)]': snap.current_index === idx }"
            >
              <div
                class="min-w-0 flex-1"
                @click="store.dispatch({ type: 'play_queue_index', payload: { index: idx } })"
              >
                <div
                  class="text-xs font-medium truncate"
                  :class="snap.current_index === idx ? 'text-[var(--lm-accent)]' : 'text-[var(--lm-text)]'"
                >
                  {{ item.title }}
                </div>
                <div class="text-[11px] text-[var(--lm-text-muted)] truncate">
                  {{ item.artist }}
                </div>
              </div>
              <button
                @click.stop="store.dispatch({ type: 'remove_from_queue', payload: { index: idx } })"
                class="md:opacity-0 md:group-hover:opacity-100 p-1.5 text-[var(--lm-text-muted)] hover:text-rose-500 cursor-pointer"
              >
                <X class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        </div>

        <!-- Tab 2: AI Auto Recognition & Trim -->
        <div v-else class="flex-1 overflow-y-auto p-4 space-y-4">
          <div v-if="!curTrack" class="py-12 text-center text-xs text-[var(--lm-text-muted)]">
            播放任意 B 站视频后，将自动完成纯音乐区间识别与歌名清洗
          </div>

          <template v-else>
            <div class="p-3 rounded-xl bg-[var(--lm-surface)] space-y-2">
              <div class="flex items-center justify-between">
                <span class="text-xs font-semibold text-[var(--lm-text)]">自动识别状态</span>
                <span class="px-2 py-0.5 rounded-full text-[11px] font-medium bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]">
                  {{ methodLabel(curTrack.analysis_method) }}
                </span>
              </div>
              <div class="text-[11px] text-[var(--lm-text-muted)] truncate">
                原视频标题：{{ curTrack.origin_title }}
              </div>
              <div class="flex items-center justify-between text-[11px] text-[var(--lm-text-secondary)]">
                <span>响度：{{ curTrack.loudness_lufs ? curTrack.loudness_lufs.toFixed(1) + " LUFS" : "分析中" }}</span>
                <button
                  @click="
                    store.dispatch({
                      type: 'trigger_recognition',
                      payload: { track_id: curTrack.id, force: true },
                    })
                  "
                  class="text-[var(--lm-accent)] hover:underline cursor-pointer"
                >
                  重新识别
                </button>
              </div>
            </div>

            <div class="space-y-2">
              <div class="flex items-center justify-between text-xs">
                <span class="font-semibold text-[var(--lm-text)]">音乐片段区间微调</span>
                <span class="font-mono text-[11px] text-[var(--lm-accent)]">
                  {{ formatMs(trimStart) }} - {{ formatMs(trimEnd) }}
                </span>
              </div>

              <div class="relative h-14 rounded-lg bg-[var(--lm-surface)] px-1 flex items-center gap-[2px] overflow-hidden">
                <div
                  v-for="(pk, i) in snap.waveform_peaks.length ? snap.waveform_peaks : Array(48).fill(0.3)"
                  :key="i"
                  class="flex-1 rounded-full transition-colors"
                  :style="{ height: `${Math.max(12, pk * 90)}%` }"
                  :class="
                    (i / (snap.waveform_peaks.length || 48)) * curTrack.total_dur_ms >= trimStart &&
                    (i / (snap.waveform_peaks.length || 48)) * curTrack.total_dur_ms <= trimEnd
                      ? 'bg-[var(--lm-accent)]'
                      : 'bg-[var(--lm-text-muted)]/30'
                  "
                ></div>
              </div>

              <div class="space-y-2 text-xs">
                <label class="block">
                  <div class="flex justify-between text-[11px] text-[var(--lm-text-secondary)] mb-1">
                    <span>片头起点（跳过开场白）</span>
                    <span class="font-mono">{{ formatMs(trimStart) }}</span>
                  </div>
                  <input
                    type="range"
                    min="0"
                    :max="Math.max(curTrack.total_dur_ms, 1000)"
                    step="500"
                    v-model.number="trimStart"
                    class="w-full accent-[var(--lm-accent)] cursor-pointer"
                  />
                </label>
                <label class="block">
                  <div class="flex justify-between text-[11px] text-[var(--lm-text-secondary)] mb-1">
                    <span>片尾终点（跳过三连求赞）</span>
                    <span class="font-mono">{{ formatMs(trimEnd) }}</span>
                  </div>
                  <input
                    type="range"
                    min="0"
                    :max="Math.max(curTrack.total_dur_ms, 1000)"
                    step="500"
                    v-model.number="trimEnd"
                    class="w-full accent-[var(--lm-accent)] cursor-pointer"
                  />
                </label>
              </div>

              <div class="flex items-center gap-2 pt-1">
                <button
                  @click="saveTrim"
                  class="flex-1 py-2 rounded-lg bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-medium flex items-center justify-center gap-1 cursor-pointer"
                >
                  <Scissors class="w-3.5 h-3.5" /> 保存裁剪区间
                </button>
                <button
                  @click="resetTrim"
                  class="px-3 py-2 rounded-lg bg-[var(--lm-surface)] hover:bg-[var(--lm-surface-hover)] text-xs text-[var(--lm-text-secondary)] flex items-center gap-1 cursor-pointer"
                >
                  <RotateCcw class="w-3.5 h-3.5" /> 恢复
                </button>
              </div>
            </div>

            <div
              v-if="store.lastRecognition && store.lastRecognition.segments.length >= 2"
              class="p-3 rounded-xl border border-[var(--lm-accent)]/40 bg-[var(--lm-accent-soft)] space-y-2"
            >
              <div class="text-xs font-semibold text-[var(--lm-accent)]">
                检测到 {{ store.lastRecognition.segments.length }} 首独立音乐片段（歌回 / 合集）
              </div>
              <div class="max-h-28 overflow-y-auto space-y-1 text-[11px] text-[var(--lm-text-secondary)]">
                <div v-for="(seg, idx) in store.lastRecognition.segments" :key="idx" class="flex justify-between">
                  <span class="truncate">{{ idx + 1 }}. {{ seg.suggested_title || `片段 ${idx + 1}` }}</span>
                  <span class="font-mono shrink-0 ml-2">{{ formatMs(seg.start_ms) }}</span>
                </div>
              </div>
              <button
                @click="splitToPlaylist"
                class="w-full py-2 rounded-lg bg-[var(--lm-accent)] text-white text-xs font-medium cursor-pointer"
              >
                一键拆分为虚拟单曲歌单
              </button>
            </div>

            <div class="pt-3 border-t border-[var(--lm-border)] space-y-2.5">
              <div class="text-xs font-semibold text-[var(--lm-text)]">自定义歌名与歌词校准</div>
              <input
                v-model="editTitle"
                placeholder="歌名"
                class="w-full px-3 py-2 rounded-lg text-xs bg-[var(--lm-surface)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
              />
              <input
                v-model="editArtist"
                placeholder="歌手"
                class="w-full px-3 py-2 rounded-lg text-xs bg-[var(--lm-surface)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
              />
              <div class="flex items-center justify-between gap-2 text-xs">
                <span class="text-[var(--lm-text-secondary)]">歌词偏移 (ms)</span>
                <input
                  type="number"
                  step="500"
                  v-model.number="editOffset"
                  class="w-28 px-2.5 py-1.5 rounded-lg bg-[var(--lm-surface)] border border-[var(--lm-border)] text-right font-mono text-[var(--lm-text)]"
                />
              </div>
              <button
                @click="saveMeta"
                class="w-full py-2 rounded-lg bg-[var(--lm-surface)] hover:bg-[var(--lm-accent)] hover:text-white text-xs font-medium flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
              >
                <Save class="w-3.5 h-3.5" /> 保存歌名与歌词偏移
              </button>
            </div>
          </template>
        </div>
      </div>
    </div>
  </transition>
</template>
