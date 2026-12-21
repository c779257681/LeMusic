<script setup lang="ts">
import { useAppStore } from "@lemusic/app-state";
import type { Track } from "@lemusic/core-sdk";

const props = defineProps<{ track: Track }>();
const store = useAppStore();

function change(event: Event) {
  const select = event.target as HTMLSelectElement;
  if (select.value) store.feedback(select.value, props.track);
  select.value = "";
}
</script>

<template>
  <select
    aria-label="调整这首歌的推荐偏好"
    title="调整推荐偏好"
    :disabled="store.loadingRecs"
    class="w-14 text-xs bg-transparent cursor-pointer hover:text-[var(--lm-accent)]"
    @click.stop
    @dblclick.stop
    @change="change"
  >
    <option value="" disabled selected>反馈</option>
    <option value="more">多推荐类似歌曲</option>
    <option value="less">少推荐类似歌曲</option>
    <option value="less_artist" :disabled="track.artist === '未知歌手'">少推荐这位歌手</option>
    <option value="dislike">不再推荐这首歌</option>
  </select>
</template>

<style scoped>
option {
  background: var(--lm-surface);
  color: var(--lm-text);
}
</style>
