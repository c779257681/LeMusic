<script setup lang="ts">
import { X, Play, Check, RefreshCw, ShieldCheck } from "lucide-vue-next";
import { useAppStore } from "@lemusic/app-state";
import type { SearchResultItem } from "@lemusic/core-sdk";
import { formatMs } from "../utils/format";

const store = useAppStore();

function close() {
  store.sourcePicker = null;
}

function toggleAllowCovers() {
  const p = store.sourcePicker;
  if (!p) return;
  void store.openSourcePicker(
    {
      workKey: p.workKey,
      title: p.title,
      artist: p.artist,
      album: p.album,
      durationMs: p.durationMs,
    },
    !p.allowCovers
  );
}

function previewCandidate(cand: SearchResultItem) {
  void store.dispatch({
    type: "play_track",
    payload: { track: cand.track, replace_queue: null },
  });
}

function formatPlays(n: number): string {
  if (!n) return "";
  if (n >= 100_000_000) return `${(n / 100_000_000).toFixed(1)}亿`;
  if (n >= 10_000) return `${(n / 10_000).toFixed(1)}万`;
  return String(n);
}
</script>

<template>
  <div
    v-if="store.sourcePicker"
    class="fixed inset-0 z-50 bg-black/50 flex items-end md:items-center justify-center md:p-4"
    @click.self="close"
  >
    <div
      class="w-full md:max-w-xl rounded-t-2xl md:rounded-2xl bg-[var(--lm-main-bg)] border-t md:border border-[var(--lm-border)] shadow-2xl max-h-[82vh] flex flex-col overflow-hidden safe-pb"
    >
      <div class="px-4 py-3.5 border-b border-[var(--lm-border)] flex items-center justify-between gap-3">
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)] truncate">
            切换音源 · {{ store.sourcePicker.title }}
          </div>
          <div class="text-xs text-[var(--lm-text-muted)] truncate mt-0.5">
            {{ store.sourcePicker.artist }}
            <template v-if="store.sourcePicker.durationMs">
              · 标准时长 {{ formatMs(store.sourcePicker.durationMs) }}
            </template>
          </div>
        </div>
        <button
          @click="close"
          aria-label="关闭"
          class="w-8 h-8 rounded-full hover:bg-[var(--lm-surface-hover)] flex items-center justify-center text-[var(--lm-text-secondary)] cursor-pointer shrink-0"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <div class="px-4 py-2 bg-[var(--lm-surface)]/60 border-b border-[var(--lm-border)]/70 flex items-center justify-between gap-2 text-xs">
        <label class="flex items-center gap-1.5 text-[var(--lm-text-secondary)] cursor-pointer">
          <input
            type="checkbox"
            :checked="store.sourcePicker.allowCovers"
            @change="toggleAllowCovers"
            class="accent-[var(--lm-accent)]"
          />
          允许高质量翻唱 / Live 候选
        </label>
        <span class="text-[11px] text-[var(--lm-text-muted)]">选用后将永久记忆该曲音源</span>
      </div>

      <div class="flex-1 overflow-y-auto p-3 space-y-2">
        <div
          v-if="store.sourcePicker.loading"
          class="py-12 text-center text-xs text-[var(--lm-text-muted)] flex items-center justify-center gap-2"
        >
          <RefreshCw class="w-4 h-4 animate-spin text-[var(--lm-accent)]" />
          正在按歌名、歌手与原曲时长精准匹配候选音源...
        </div>

        <div
          v-else-if="store.sourcePicker.error"
          class="py-10 text-center text-xs text-rose-500 px-4"
        >
          {{ store.sourcePicker.error }}
        </div>

        <div
          v-else-if="store.sourcePicker.candidates.length === 0"
          class="py-10 text-center text-xs text-[var(--lm-text-muted)] space-y-2"
        >
          <div>暂未找到匹配的候选音源</div>
          <button
            @click="
              const q = `${store.sourcePicker?.artist ?? ''} ${store.sourcePicker?.title ?? ''}`.trim();
              close();
              store.runSearch({ query: q, mode: 'bili_direct', scope: 'all_zones' });
            "
            class="px-3.5 py-1.5 rounded-full bg-[var(--lm-accent)] text-white text-xs font-medium cursor-pointer"
          >
            前往 B 站全站直搜
          </button>
        </div>

        <div
          v-else
          v-for="(cand, idx) in store.sourcePicker.candidates"
          :key="cand.track.id + '-' + idx"
          class="p-2.5 rounded-xl bg-[var(--lm-surface)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)]/60 flex items-center gap-3 transition-colors"
        >
          <div class="w-12 h-12 rounded-lg overflow-hidden bg-[var(--lm-main-bg)] shrink-0">
            <img
              v-if="cand.track.cover_url"
              :src="store.resolveCover(cand.track.cover_url)"
              class="w-full h-full object-cover"
              referrerpolicy="no-referrer"
            />
          </div>

          <div class="min-w-0 flex-1 space-y-1">
            <div class="flex items-center gap-1.5 min-w-0">
              <span class="text-xs font-semibold text-[var(--lm-text)] truncate" :title="cand.track.origin_title">
                {{ cand.track.origin_title || cand.track.title }}
              </span>
            </div>
            <div class="flex flex-wrap items-center gap-1.5 text-[11px] text-[var(--lm-text-muted)]">
              <span class="inline-flex items-center gap-0.5 text-[var(--lm-text-secondary)]">
                <ShieldCheck v-if="cand.is_verified_label" class="w-3 h-3 text-[var(--lm-accent)]" />
                UP: {{ cand.uploader || cand.track.artist }}
              </span>
              <span v-if="cand.track.total_dur_ms">· {{ formatMs(cand.track.total_dur_ms) }}</span>
              <span v-if="cand.play_count">· {{ formatPlays(cand.play_count) }}播放</span>
              <span class="px-1.5 py-0.2 rounded bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] font-mono text-[10px]">
                {{ Math.round(cand.rank_score) }}分
              </span>
              <span
                v-for="badge in cand.badges.slice(0, 2)"
                :key="badge"
                class="px-1.5 py-0.2 rounded bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[10px]"
              >
                {{ badge }}
              </span>
            </div>
          </div>

          <div class="flex items-center gap-1.5 shrink-0">
            <button
              @click="previewCandidate(cand)"
              class="p-2 rounded-lg bg-[var(--lm-main-bg)] hover:bg-[var(--lm-surface-hover)] border border-[var(--lm-border)] text-[var(--lm-text-secondary)] cursor-pointer"
              title="试听该音源"
            >
              <Play class="w-3.5 h-3.5 fill-current" />
            </button>
            <button
              @click="store.selectPinnedSource(cand, true)"
              class="px-3 py-1.5 rounded-lg bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
            >
              <Check class="w-3.5 h-3.5" /> 选用
            </button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
