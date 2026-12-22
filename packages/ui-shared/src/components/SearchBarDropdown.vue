<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { Search, X, Clock, User, Play, Link2, Trash2 } from "lucide-vue-next";
import { useAppStore } from "@lemusic/app-state";
import type { SearchSuggestion } from "@lemusic/core-sdk";

const store = useAppStore();
const inputRef = ref<HTMLInputElement | null>(null);
const containerRef = ref<HTMLElement | null>(null);
const isOpen = ref(false);
const activeIdx = ref(-1);

const topArtists = computed(() =>
  (store.tasteSummary?.top_artists ?? []).slice(0, 6).map(([name]) => name)
);

const hasDraft = computed(() => store.searchDraft.trim().length > 0);

function onInput() {
  isOpen.value = true;
  activeIdx.value = -1;
  store.fetchSearchSuggestions(store.searchDraft);
}

function onFocus() {
  isOpen.value = true;
  if (store.searchDraft.trim()) {
    store.fetchSearchSuggestions(store.searchDraft);
  }
}

function clearDraft() {
  store.searchDraft = "";
  store.searchSuggestions = [];
  activeIdx.value = -1;
  inputRef.value?.focus();
}

function submitQuery(q?: string) {
  const target = (q ?? store.searchDraft).trim();
  if (!target) return;
  isOpen.value = false;
  activeIdx.value = -1;
  inputRef.value?.blur();
  void store.runSearch({ query: target });
}

function pickSuggestion(s: SearchSuggestion) {
  isOpen.value = false;
  activeIdx.value = -1;
  if (s.kind === "local_track" && s.track) {
    void store.dispatch({
      type: "play_track",
      payload: { track: s.track, replace_queue: null },
    });
    return;
  }
  if (s.kind === "artist") {
    void store.runSearch({ query: s.text, mode: "music_catalog" });
    return;
  }
  submitQuery(s.text);
}

function onKeyDown(e: KeyboardEvent) {
  if (e.key === "Escape") {
    isOpen.value = false;
    activeIdx.value = -1;
    inputRef.value?.blur();
    return;
  }
  const list = store.searchSuggestions;
  if (!isOpen.value || list.length === 0) {
    if (e.key === "Enter") {
      submitQuery();
    }
    return;
  }
  if (e.key === "ArrowDown") {
    e.preventDefault();
    activeIdx.value = (activeIdx.value + 1) % list.length;
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    activeIdx.value = activeIdx.value <= 0 ? list.length - 1 : activeIdx.value - 1;
  } else if (e.key === "Enter") {
    e.preventDefault();
    if (activeIdx.value >= 0 && list[activeIdx.value]) {
      pickSuggestion(list[activeIdx.value]);
    } else {
      submitQuery();
    }
  }
}

function onGlobalKeyDown(e: KeyboardEvent) {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    inputRef.value?.focus();
    inputRef.value?.select();
    isOpen.value = true;
    return;
  }
  if (e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey) {
    const tag = (e.target as HTMLElement | null)?.tagName;
    if (tag && ["INPUT", "TEXTAREA", "SELECT"].includes(tag)) return;
    e.preventDefault();
    inputRef.value?.focus();
    inputRef.value?.select();
    isOpen.value = true;
  }
}

function onOutsideClick(e: MouseEvent) {
  if (containerRef.value && !containerRef.value.contains(e.target as Node)) {
    isOpen.value = false;
  }
}

onMounted(() => {
  window.addEventListener("keydown", onGlobalKeyDown);
  document.addEventListener("mousedown", onOutsideClick);
});

onUnmounted(() => {
  window.removeEventListener("keydown", onGlobalKeyDown);
  document.removeEventListener("mousedown", onOutsideClick);
});
</script>

<template>
  <div ref="containerRef" class="relative flex-1 max-w-md min-w-0">
    <div
      class="flex items-center gap-2 px-3.5 py-1.5 rounded-full bg-[var(--lm-surface)] border transition-colors"
      :class="isOpen ? 'border-[var(--lm-accent)]' : 'border-transparent'"
    >
      <Search class="w-4 h-4 text-[var(--lm-text-muted)] shrink-0" />
      <input
        ref="inputRef"
        v-model="store.searchDraft"
        type="search"
        enterkeyhint="search"
        @input="onInput"
        @focus="onFocus"
        @keydown="onKeyDown"
        placeholder="搜索歌曲、歌手或粘贴 BV / 歌单链接 (Ctrl+K)"
        class="w-full bg-transparent text-xs text-[var(--lm-text)] placeholder:text-[var(--lm-text-muted)] outline-none"
      />
      <button
        v-if="hasDraft"
        @click="clearDraft"
        type="button"
        aria-label="清空输入"
        class="p-0.5 rounded-full hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-muted)] cursor-pointer shrink-0"
      >
        <X class="w-3.5 h-3.5" />
      </button>
    </div>

    <!-- Dropdown Popover -->
    <div
      v-if="isOpen"
      class="absolute left-0 right-0 top-11 z-40 rounded-2xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] shadow-xl overflow-hidden max-h-[420px] overflow-y-auto"
    >
      <!-- Empty draft: Recent Search History + Local Top Artists -->
      <div v-if="!hasDraft" class="p-3.5 space-y-3">
        <div v-if="store.searchHistory.length > 0" class="space-y-2">
          <div class="flex items-center justify-between text-[11px] text-[var(--lm-text-muted)]">
            <span class="flex items-center gap-1 font-medium">
              <Clock class="w-3 h-3" /> 最近搜索
            </span>
            <button
              @click="store.clearSearchHistory()"
              class="hover:text-rose-500 flex items-center gap-0.5 cursor-pointer"
            >
              <Trash2 class="w-3 h-3" /> 清空
            </button>
          </div>
          <div class="flex flex-wrap gap-1.5">
            <span
              v-for="h in store.searchHistory"
              :key="h"
              class="group inline-flex items-center gap-1 pl-2.5 pr-1.5 py-1 rounded-full bg-[var(--lm-surface)] hover:bg-[var(--lm-surface-hover)] text-xs text-[var(--lm-text)] cursor-pointer"
              @click="submitQuery(h)"
            >
              <span class="max-w-[140px] truncate">{{ h }}</span>
              <button
                @click.stop="store.removeSearchHistory(h)"
                class="opacity-60 hover:opacity-100 hover:text-rose-500 p-0.5 cursor-pointer"
                aria-label="删除历史"
              >
                <X class="w-3 h-3" />
              </button>
            </span>
          </div>
        </div>

        <div v-if="topArtists.length > 0" class="space-y-2">
          <div class="text-[11px] font-medium text-[var(--lm-text-muted)]">常听歌手</div>
          <div class="flex flex-wrap gap-1.5">
            <button
              v-for="art in topArtists"
              :key="art"
              @click="submitQuery(art)"
              class="px-2.5 py-1 rounded-full bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] text-xs font-medium hover:brightness-95 cursor-pointer"
            >
              {{ art }}
            </button>
          </div>
        </div>

        <div class="text-[11px] text-[var(--lm-text-muted)] pt-1 border-t border-[var(--lm-border)]/60">
          支持搜索歌手代表作、歌名，或直接粘贴 BV / AV / b23.tv / 收藏夹 / 网易云与 QQ 歌单链接
        </div>
      </div>

      <!-- Non-empty draft: Grouped live suggestions -->
      <div v-else class="py-1.5">
        <button
          @click="submitQuery()"
          class="w-full px-3.5 py-2 text-left text-xs hover:bg-[var(--lm-surface-hover)] flex items-center gap-2 text-[var(--lm-accent)] font-medium cursor-pointer"
        >
          <Search class="w-3.5 h-3.5 shrink-0" />
          <span class="truncate">搜索 “{{ store.searchDraft.trim() }}”</span>
        </button>

        <div v-if="store.searchSuggestions.length > 0" class="border-t border-[var(--lm-border)]/50 mt-1 pt-1">
          <button
            v-for="(s, idx) in store.searchSuggestions"
            :key="s.kind + ':' + s.text + ':' + idx"
            @click="pickSuggestion(s)"
            class="w-full px-3.5 py-2 text-left flex items-center gap-2.5 transition-colors cursor-pointer"
            :class="
              idx === activeIdx
                ? 'bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]'
                : 'hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text)]'
            "
          >
            <Link2 v-if="s.kind === 'intent_link'" class="w-3.5 h-3.5 text-[var(--lm-accent)] shrink-0" />
            <User v-else-if="s.kind === 'artist'" class="w-3.5 h-3.5 text-[var(--lm-accent)] shrink-0" />
            <Play v-else-if="s.kind === 'local_track'" class="w-3.5 h-3.5 text-emerald-500 shrink-0 fill-current" />
            <Search v-else class="w-3.5 h-3.5 text-[var(--lm-text-muted)] shrink-0" />

            <div class="min-w-0 flex-1">
              <div class="text-xs font-medium truncate">{{ s.text }}</div>
              <div v-if="s.subtext" class="text-[11px] text-[var(--lm-text-muted)] truncate">
                {{ s.subtext }}
              </div>
            </div>
            <span
              v-if="s.kind === 'local_track'"
              class="text-[10px] px-1.5 py-0.5 rounded bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] shrink-0"
            >
              直达播放
            </span>
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
