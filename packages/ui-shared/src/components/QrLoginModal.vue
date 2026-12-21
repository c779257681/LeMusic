<script setup lang="ts">
import { onUnmounted, ref, watch } from "vue";
import { X, RefreshCw, ShieldCheck, CheckCircle2 } from "lucide-vue-next";
import { getShell, getTransport, useAppStore } from "@lemusic/app-state";
import type { QrLoginSession } from "@lemusic/core-sdk";

const store = useAppStore();
const shell = getShell();
const session = ref<QrLoginSession | null>(null);
const statusText = ref("请打开手机哔哩哔哩 App 扫描二维码");
const statusType = ref<"waiting" | "scanned" | "expired" | "success" | "error">("waiting");
const loading = ref(false);
let pollTimer: number | null = null;

function stopPolling() {
  if (pollTimer !== null) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

async function initQr() {
  stopPolling();
  loading.value = true;
  statusType.value = "waiting";
  statusText.value = "正在向哔哩哔哩请求登录二维码...";
  try {
    session.value = await getTransport().startQrLogin();
    statusText.value = "请打开手机哔哩哔哩 App 扫描二维码";
    pollTimer = window.setInterval(pollOnce, 2000);
  } catch (e) {
    statusType.value = "error";
    statusText.value = `生成二维码失败：${String(e)}`;
  } finally {
    loading.value = false;
  }
}

async function pollOnce() {
  if (!session.value) return;
  try {
    const res = await getTransport().pollQrLogin(session.value.qrcode_key);
    if (res.state === "waiting") {
      statusType.value = "waiting";
    } else if (res.state === "scanned") {
      statusType.value = "scanned";
      statusText.value = "已扫码！请在手机 B 站上点击“确认登录”";
    } else if (res.state === "expired") {
      statusType.value = "expired";
      statusText.value = "二维码已过期，请点击刷新重新扫码";
      stopPolling();
    } else if (res.state === "success") {
      statusType.value = "success";
      statusText.value = `登录成功！欢迎 ${res.user.uname}`;
      stopPolling();
      window.setTimeout(() => {
        store.showQrModal = false;
      }, 900);
    } else if (res.state === "error") {
      statusType.value = "error";
      statusText.value = res.message;
      stopPolling();
    }
  } catch {
    // ignore transient poll error
  }
}

watch(
  () => store.showQrModal,
  (open) => {
    if (open) initQr();
    else stopPolling();
  }
);

onUnmounted(stopPolling);
</script>

<template>
  <div
    v-if="store.showQrModal"
    class="fixed inset-0 z-50 bg-black/45 backdrop-blur-xs flex items-center justify-center p-4"
    @click.self="store.showQrModal = false"
  >
    <div
      class="w-full max-w-[380px] rounded-2xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] shadow-2xl p-6 space-y-4 relative"
    >
      <button
        @click="store.showQrModal = false"
        class="absolute top-4 right-4 p-1 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
      >
        <X class="w-4 h-4" />
      </button>

      <div class="text-center space-y-1">
        <h3 class="text-lg font-bold text-[var(--lm-text)]">扫码登录哔哩哔哩</h3>
        <p class="text-xs text-[var(--lm-text-secondary)]">
          普通账号解锁 <strong class="text-[var(--lm-accent)]">192K HQ</strong> · 大会员解锁
          <strong class="text-amber-500">Hi-Res 无损 FLAC</strong> 与私密收藏夹
        </p>
      </div>

      <div class="flex flex-col items-center justify-center py-2">
        <div
          class="relative w-52 h-52 rounded-xl bg-white p-2.5 border border-[var(--lm-border)] flex items-center justify-center overflow-hidden shadow-inner"
        >
          <div
            v-if="session && !loading"
            v-html="session.qr_svg"
            class="w-full h-full [&>svg]:w-full [&>svg]:h-full"
          ></div>
          <div v-else class="text-xs text-neutral-500">加载中...</div>

          <div
            v-if="statusType === 'expired'"
            @click="initQr"
            class="absolute inset-0 bg-black/65 text-white flex flex-col items-center justify-center gap-2 cursor-pointer"
          >
            <RefreshCw class="w-6 h-6" />
            <span class="text-xs font-medium">二维码已失效，点击刷新</span>
          </div>
          <div
            v-else-if="statusType === 'success'"
            class="absolute inset-0 bg-emerald-600/90 text-white flex flex-col items-center justify-center gap-2"
          >
            <CheckCircle2 class="w-8 h-8" />
            <span class="text-xs font-semibold">登录成功</span>
          </div>
        </div>

        <div
          class="mt-3 text-xs font-medium text-center"
          :class="
            statusType === 'scanned' || statusType === 'success'
              ? 'text-[var(--lm-accent)]'
              : statusType === 'error'
                ? 'text-rose-500'
                : 'text-[var(--lm-text-secondary)]'
          "
        >
          {{ statusText }}
        </div>
      </div>

      <div
        class="p-3 rounded-xl bg-[var(--lm-surface)] flex items-start gap-2 text-[11px] text-[var(--lm-text-secondary)] leading-relaxed"
      >
        <ShieldCheck class="w-4 h-4 text-[var(--lm-accent)] shrink-0 mt-0.5" />
        <span v-if="shell.capabilities.hostKind === 'desktop-tauri'">
          凭据仅加密保存于本机 <strong>Windows 凭据管理器 (DPAPI)</strong>，并严格限定仅发往 B 站官方域名。
        </span>
        <span v-else>
          凭据由你的自建 Rust 核心经 <strong>AES-256-GCM 加密存储</strong>，绝不向浏览器脚本暴露原始 Cookie。
        </span>
      </div>
    </div>
  </div>
</template>
