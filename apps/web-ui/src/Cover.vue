<script setup>
import { Music2 } from 'lucide-vue-next'
import { ref, watch } from 'vue'
const props=defineProps({src:String})
const failed=ref(false)
watch(()=>props.src,()=>failed.value=false)
</script>
<template>
  <span class="cover">
    <img v-if="src && !failed" :src="src" alt="" loading="lazy" referrerpolicy="no-referrer" @error="failed=true">
    <Music2 v-else/>
  </span>
</template>
