<script setup lang="ts">
import { ref } from "vue";
import { Lock } from "lucide-vue-next";
import { useAppStore } from "@lemusic/app-state";

const store = useAppStore();
const password = ref("");
const errorMsg = ref("");
const loading = ref(false);

async function submit() {
  if (!password.value.trim()) return;
  loading.value = true;
  errorMsg.value = "";
  try {
    await store.loginWithPassword(password.value);
    password.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : "访问口令验证失败";
  } finally {
    loading.value = false;
  }
}
</script>

<template>
  <div
    v-if="store.needsAccessLogin"
    class="fixed inset-0 z-50 bg-[var(--lm-main-bg)]/95 backdrop-blur-md flex items-center justify-center p-4"
  >
    <form
      @submit.prevent="submit"
      class="w-full max-w-sm rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] p-6 space-y-4 shadow-2xl"
    >
      <div class="flex items-center gap-3">
        <div class="w-10 h-10 rounded-xl bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center">
          <Lock class="w-5 h-5" />
        </div>
        <div>
          <h2 class="text-base font-bold text-[var(--lm-text)]">访问 LeMusic 私人服务</h2>
          <p class="text-xs text-[var(--lm-text-secondary)]">请输入部署时配置的访问口令</p>
        </div>
      </div>

      <input
        v-model="password"
        type="password"
        autofocus
        autocomplete="current-password"
        placeholder="输入访问口令..."
        class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
      />

      <p v-if="errorMsg" class="text-xs text-rose-500">{{ errorMsg }}</p>

      <button
        type="submit"
        :disabled="loading"
        class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
      >
        {{ loading ? "正在验证..." : "进入播放器" }}
      </button>
    </form>
  </div>
</template>
