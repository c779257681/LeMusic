<script setup lang="ts">
import { computed, ref } from "vue";
import {
  X,
  ListPlus,
  Heart,
  Plus,
  Sparkles,
  ExternalLink,
  Trash2,
  ThumbsDown,
  ThumbsUp,
  Shuffle,
} from "lucide-vue-next";
import { getShell, useAppStore } from "@lemusic/app-state";

const store = useAppStore();
const showPlaylists = ref(false);

const entry = computed(() => store.actionSheetTrack);
const customPlaylists = computed(() =>
  store.playlists.filter((p) => p.origin_type !== "liked")
);

function close() {
  showPlaylists.value = false;
  store.actionSheetTrack = null;
}

function addToPlaylist(playlistId: string) {
  if (!entry.value) return;
  store.dispatch({
    type: "add_track_to_playlist",
    payload: { playlist_id: playlistId, track: entry.value.track },
  });
  close();
}
</script>

<template>
  <div
    v-if="entry"
    class="fixed inset-0 z-50 bg-black/45 flex items-end justify-center"
    @click.self="close"
  >
    <div
      class="w-full max-w-lg rounded-t-2xl bg-[var(--lm-main-bg)] border-t border-[var(--lm-border)] p-4 safe-pb space-y-2 shadow-2xl max-h-[80vh] overflow-y-auto"
    >
      <div class="flex items-center justify-between gap-2 pb-2 border-b border-[var(--lm-border)]">
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)] truncate">{{ entry.track.title }}</div>
          <div class="text-xs text-[var(--lm-text-muted)] truncate">{{ entry.track.artist }}</div>
        </div>
        <button
          @click="close"
          aria-label="关闭"
          class="w-9 h-9 flex items-center justify-center rounded-full hover:bg-[var(--lm-surface-hover)]"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <template v-if="showPlaylists">
        <div class="text-xs font-semibold text-[var(--lm-text-secondary)] py-1">选择目标歌单</div>
        <button
          @click="
            close();
            store.showNewPlaylistModal = true;
          "
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-accent)] font-medium"
        >
          <Plus class="w-4 h-4" /> 新建歌单
        </button>
        <button
          v-for="pl in customPlaylists"
          :key="pl.id"
          @click="addToPlaylist(pl.id)"
          class="w-full flex items-center justify-between px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
        >
          <span class="truncate">{{ pl.name }}</span>
          <span class="text-xs text-[var(--lm-text-muted)]">{{ pl.track_count }} 首</span>
        </button>
      </template>

      <template v-else>
        <button
          @click="
            store.dispatch({ type: 'enqueue_next', payload: { track: entry.track } });
            close();
          "
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
        >
          <ListPlus class="w-4 h-4 text-[var(--lm-accent)]" /> 下一首播放
        </button>
        <button
          @click="
            store.dispatch({ type: 'toggle_like', payload: { track: entry.track } });
            close();
          "
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
        >
          <Heart class="w-4 h-4" :class="entry.track.is_liked ? 'text-rose-500 fill-current' : ''" />
          {{ entry.track.is_liked ? "取消收藏" : "加入我喜欢" }}
        </button>
        <button
          @click="showPlaylists = true"
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
        >
          <Plus class="w-4 h-4" /> 添加到歌单
        </button>
        <button
          @click="
            store.dispatch({
              type: 'trigger_recognition',
              payload: { track_id: entry.track.id, force: true },
            });
            close();
          "
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
        >
          <Sparkles class="w-4 h-4 text-[var(--lm-accent)]" /> 触发 AI 音乐识别与歌词匹配
        </button>
        <button
          @click="
            store.openSourcePicker({
              workKey: entry.track.source_id.startsWith('work:')
                ? entry.track.source_id.slice(5)
                : `${entry.track.artist}::${entry.track.title}`,
              title: entry.track.title,
              artist: entry.track.artist,
              album: entry.track.album,
              durationMs: entry.track.total_dur_ms > 0 ? entry.track.total_dur_ms : null,
            });
            close();
          "
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
        >
          <Shuffle class="w-4 h-4 text-[var(--lm-accent)]" /> 切换音源版本（Top 5 候选）
        </button>
        <button
          v-if="entry.track.bvid"
          @click="
            getShell().openExternalUrl(`https://www.bilibili.com/video/${entry.track.bvid}`);
            close();
          "
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
        >
          <ExternalLink class="w-4 h-4" /> 打开原页面
        </button>
        <template v-if="entry.showDislike">
          <button
            @click="
              store.feedback('more', entry.track);
              close();
            "
            class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-[var(--lm-text)]"
          >
            <ThumbsUp class="w-4 h-4 text-[var(--lm-accent)]" /> 多推荐类似歌曲
          </button>
          <button
            @click="
              store.feedback('dislike', entry.track);
              close();
            "
            class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-[var(--lm-surface-hover)] text-sm text-rose-500"
          >
            <ThumbsDown class="w-4 h-4" /> 不再推荐这首歌
          </button>
        </template>
        <button
          v-if="entry.playlistId && entry.playlistId !== 'system:liked'"
          @click="
            store.dispatch({
              type: 'remove_track_from_playlist',
              payload: { playlist_id: entry.playlistId, track_id: entry.track.id },
            });
            close();
          "
          class="w-full flex items-center gap-3 px-3 py-3 rounded-xl hover:bg-rose-500/10 text-sm text-rose-500"
        >
          <Trash2 class="w-4 h-4" /> 从歌单移出
        </button>
      </template>
    </div>
  </div>
</template>
