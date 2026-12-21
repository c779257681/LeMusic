<script setup>
import { Play, Pause, SkipBack, SkipForward, ListMusic, Repeat, Repeat1, Shuffle, RotateCw, LoaderCircle } from 'lucide-vue-next'
const {p}=defineProps(['p'])
defineEmits(['queue'])
</script>
<template>
  <div class="controls">
    <button class="mode" :title="['顺序播放','单曲循环','随机播放'][p.mode]" @click="p.mode=(p.mode+1)%3">
      <component :is="[Repeat,Repeat1,Shuffle][p.mode]"/>
    </button>
    <button class="previous" title="上一首" @click="p.step(-1)"><SkipBack fill="currentColor"/></button>
    <button class="mainPlay" :title="p.error?'重试':p.playing?'暂停':'播放'" @click="p.toggle">
      <component :is="p.error?RotateCw:p.waiting?LoaderCircle:p.playing?Pause:Play" :class="{spin:p.waiting}" :fill="p.waiting||p.error?'none':'currentColor'"/>
    </button>
    <button class="next" title="下一首" @click="p.step(1)"><SkipForward fill="currentColor"/></button>
    <button title="播放队列" @click="$emit('queue')"><ListMusic/></button>
  </div>
</template>
