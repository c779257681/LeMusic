<script setup lang="ts">
import { computed, ref } from "vue";
import {
  Play,
  Heart,
  Plus,
  Sparkles,
  ExternalLink,
  ListPlus,
  Trash2,
  ThumbsDown,
} from "lucide-vue-next";
import { useAppStore } from "../stores/app";
import { transport } from "../transport/coreTransport";
import type { Track } from "../types/core";
import { formatMs, methodLabel, qualityLabel } from "../utils/format";

const props = defineProps<{
  tracks: Track[];
  reasons?: Record<string, string>;
  playlistId?: string;
  showDislike?: boolean;
}>();

const store = useAppStore();
const addMenuTrackId = ref<string | null>(null);

const currentTrackId = computed(() => store.snapshot.current_track?.id ?? null);
const customPlaylists = computed(() =>
  store.playlists.filter((p) => p.origin_type !== "liked")
);

function playRow(track: Track) {
  store.dispatch({
    type: "play_track",
    payload: { track, replace_queue: props.tracks },
  });
}

function isTrimmed(t: Track): boolean {
  return (
    t.trim_start_ms > 1500 ||
    (t.total_dur_ms > 0 && t.total_dur_ms - t.trim_end_ms > 1500)
  );
}

function openBili(track: Track) {
  if (!track.bvid) return;
  transport.openExternalUrl(`https://www.bilibili.com/video/${track.bvid}`);
}
</script>

<template>
  <div class="w-full">
    <div
      class="grid grid-cols-12 gap-2 px-3 py-2 text-xs border-b border-[var(--lm-border)] text-[var(--lm-text-muted)]"
    >
      <div class="col-span-6 pl-1">歌曲</div>
      <div class="col-span-3">歌手 / UP主</div>
      <div class="col-span-2">来源 / 推荐</div>
      <div class="col-span-1 text-right pr-1">时长</div>
    </div>

    <div
      v-if="tracks.length === 0"
      class="py-16 text-center text-sm text-[var(--lm-text-muted)]"
    >
      暂无曲目，试试在上方搜索歌曲、粘贴 B 站 BV 号或导入外部歌单
    </div>

    <div v-else class="divide-y divide-[var(--lm-border)]/50">
      <div
        v-for="(track, idx) in tracks"
        :key="track.id + '-' + idx"
        @dblclick="playRow(track)"
        class="group relative grid grid-cols-12 gap-2 items-center px-3 py-2.5 rounded-lg transition-colors cursor-default hover:bg-[var(--lm-surface-hover)]"
        :class="{
          'bg-[var(--lm-accent-soft)]': currentTrackId === track.id,
        }"
      >
        <!-- Song Title & Micro-badges -->
        <div class="col-span-6 flex items-center gap-3 min-w-0">
          <div class="relative w-10 h-10 rounded-md overflow-hidden shrink-0 bg-[var(--lm-surface)]">
            <img
              v-if="track.cover_url"
              :src="track.cover_url"
              class="w-full h-full object-cover"
              referrerpolicy="no-referrer"
              loading="lazy"
            />
            <button
              @click.stop="playRow(track)"
              class="absolute inset-0 bg-black/40 opacity-0 group-hover:opacity-100 transition-opacity flex items-center justify-center text-white cursor-pointer"
              title="播放"
            >
              <Play class="w-4 h-4 fill-current" />
            </button>
          </div>

          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-1.5 min-w-0">
              <span
                class="text-sm font-medium truncate"
                :class="
                  currentTrackId === track.id
                    ? 'text-[var(--lm-accent)]'
                    : 'text-[var(--lm-text)]'
                "
                :title="track.origin_title"
              >
                {{ track.title }}
              </span>

              <!-- QQ Music style crisp quality & AI badges -->
              <span
                v-if="track.quality_tier"
                class="shrink-0 px-1 py-0.2 rounded text-[10px] font-semibold border leading-tight"
                :class="
                  track.quality_tier === 'hi_res'
                    ? 'border-amber-500/70 text-amber-500'
                    : 'border-[var(--lm-accent)]/70 text-[var(--lm-accent)]'
                "
              >
                {{ qualityLabel(track.quality_tier) }}
              </span>

              <span
                v-if="isTrimmed(track)"
                class="shrink-0 px-1 py-0.2 rounded text-[10px] font-medium bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] leading-tight"
                :title="`已自动裁剪 (${methodLabel(track.analysis_method)})：${formatMs(track.trim_start_ms)} - ${formatMs(track.trim_end_ms)}`"
              >
                AI裁剪
              </span>
            </div>

            <!-- Hover Action Strip (QQ Music signature) -->
            <div
              class="hidden group-hover:flex items-center gap-1.5 mt-0.5 text-[var(--lm-text-secondary)]"
            >
              <button
                @click.stop="playRow(track)"
                class="hover:text-[var(--lm-accent)] cursor-pointer"
                title="立即播放"
              >
                <Play class="w-3.5 h-3.5" />
              </button>
              <button
                @click.stop="store.dispatch({ type: 'toggle_like', payload: { track } })"
                class="hover:text-rose-500 cursor-pointer"
                :class="{ 'text-rose-500': track.is_liked }"
                title="我喜欢"
              >
                <Heart class="w-3.5 h-3.5" :class="{ 'fill-current': track.is_liked }" />
              </button>
              <button
                @click.stop="store.dispatch({ type: 'enqueue_next', payload: { track } })"
                class="hover:text-[var(--lm-accent)] cursor-pointer"
                title="下一首播放"
              >
                <ListPlus class="w-3.5 h-3.5" />
              </button>
              <button
                @click.stop="
                  addMenuTrackId = addMenuTrackId === track.id ? null : track.id
                "
                class="hover:text-[var(--lm-accent)] cursor-pointer"
                title="添加到歌单"
              >
                <Plus class="w-3.5 h-3.5" />
              </button>
              <button
                @click.stop="
                  store.dispatch({
                    type: 'trigger_recognition',
                    payload: { track_id: track.id, force: true },
                  })
                "
                class="hover:text-[var(--lm-accent)] cursor-pointer"
                title="触发端侧 AI 自动音乐识别与裁剪"
              >
                <Sparkles class="w-3.5 h-3.5" />
              </button>
              <button
                v-if="track.bvid"
                @click.stop="openBili(track)"
                class="hover:text-[var(--lm-accent)] cursor-pointer"
                title="前往 B 站原视频支持 UP 主"
              >
                <ExternalLink class="w-3.5 h-3.5" />
              </button>
              <button
                v-if="showDislike"
                @click.stop="
                  store.dispatch({ type: 'dislike_track', payload: { track_id: track.id } })
                "
                class="hover:text-amber-500 cursor-pointer"
                title="不喜欢 / 减少相似推荐"
              >
                <ThumbsDown class="w-3.5 h-3.5" />
              </button>
              <button
                v-if="playlistId && playlistId !== 'system:liked'"
                @click.stop="
                  store.dispatch({
                    type: 'remove_track_from_playlist',
                    payload: { playlist_id: playlistId, track_id: track.id },
                  })
                "
                class="hover:text-rose-500 cursor-pointer"
                title="从歌单移除"
              >
                <Trash2 class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <!-- Inline Add-to-Playlist Popover -->
          <div
            v-if="addMenuTrackId === track.id"
            class="absolute left-56 top-10 z-30 w-48 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] shadow-lg"
            @click.stop
          >
            <div class="px-3 py-1 text-[11px] font-medium text-[var(--lm-text-muted)]">
              添加到歌单
            </div>
            <div v-if="customPlaylists.length === 0" class="px-3 py-2 text-xs text-[var(--lm-text-muted)]">
              暂无自建歌单
            </div>
            <button
              v-for="pl in customPlaylists"
              :key="pl.id"
              @click="
                store.dispatch({
                  type: 'add_track_to_playlist',
                  payload: { playlist_id: pl.id, track },
                });
                addMenuTrackId = null;
              "
              class="w-full text-left px-3 py-1.5 text-xs hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text)] truncate cursor-pointer"
            >
              {{ pl.name }}
            </button>
          </div>
        </div>

        <!-- Artist -->
        <div class="col-span-3 text-xs text-[var(--lm-text-secondary)] truncate">
          {{ track.artist }}
        </div>

        <!-- Source / Recommendation Reason -->
        <div class="col-span-2 text-xs text-[var(--lm-text-muted)] truncate">
          <span
            v-if="reasons?.[track.id]"
            class="px-1.5 py-0.5 rounded bg-[var(--lm-surface)] text-[11px] text-[var(--lm-text-secondary)]"
          >
            {{ reasons[track.id] }}
          </span>
          <span v-else>{{ track.album || track.bvid || "B站音源" }}</span>
        </div>

        <!-- Duration -->
        <div class="col-span-1 text-right text-xs font-mono text-[var(--lm-text-muted)] pr-1">
          {{ formatMs(track.trim_end_ms > track.trim_start_ms ? track.trim_end_ms - track.trim_start_ms : track.total_dur_ms) }}
        </div>
      </div>
    </div>
  </div>
</template>
