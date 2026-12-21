<script setup lang="ts">
import { onMounted, ref } from "vue";
import {
  Sliders,
  HardDrive,
  Download,
  Trash2,
  LogOut,
  Shield,
  Wifi,
  MonitorSpeaker,
  Smartphone,
} from "lucide-vue-next";
import { getShell, getTransport, useAppStore } from "@lemusic/app-state";
import type { AppSettings } from "@lemusic/core-sdk";
import { formatBytes } from "../utils/format";

const store = useAppStore();
const shell = getShell();
const localSettings = ref<AppSettings | null>(null);
const lanPort = ref(19730);
const lanPassword = ref("");
const lanBusy = ref(false);

const EQ_LABELS = ["31Hz", "62Hz", "125Hz", "250Hz", "500Hz", "1kHz", "2kHz", "4kHz", "8kHz", "16kHz"];
const EQ_PRESETS: Record<string, number[]> = {
  "默认平坦": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  "流行增强": [1, 2, 1, 0, -1, 1, 2, 2, 1, 1],
  "ACG / 人声": [-1, 0, 1, 2, 3, 3, 2, 1, 2, 2],
  "低音澎湃": [5, 4, 3, 1, 0, 0, 0, 1, 1, 0],
  "摇滚现场": [3, 2, 0, -1, 0, 1, 3, 4, 3, 2],
};

onMounted(async () => {
  await store.refreshSettingsAndCache();
  if (store.settings) {
    localSettings.value = JSON.parse(JSON.stringify(store.settings));
  }
});

async function saveSettings() {
  if (!localSettings.value) return;
  store.applyTheme(localSettings.value.theme_mode === "dark");
  await store.dispatch({
    type: "update_settings",
    payload: { settings: localSettings.value },
  });
  await store.refreshSettingsAndCache();
}

function applyPreset(name: string) {
  if (!localSettings.value) return;
  localSettings.value.eq.enabled = true;
  localSettings.value.eq.preset_name = name;
  localSettings.value.eq.gains_db = [...EQ_PRESETS[name]];
  saveSettings();
}

async function clearCache() {
  await store.dispatch({ type: "clear_audio_cache" });
  await store.refreshSettingsAndCache();
}

async function exportBackup() {
  try {
    const json = await getTransport().exportBackupJson();
    const blob = new Blob([json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `LeMusic-backup-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
    store.pushToast("success", "已导出歌单与设置备份 JSON");
  } catch (e) {
    store.pushToast("error", String(e));
  }
}

async function toggleLanServer() {
  if (!shell.capabilities.supportsLanServerHost) return;
  lanBusy.value = true;
  try {
    if (store.lanServerStatus?.running && shell.stopLanServer) {
      store.lanServerStatus = await shell.stopLanServer();
      store.pushToast("info", "已关闭局域网网页伴侣服务");
    } else if (shell.startLanServer) {
      store.lanServerStatus = await shell.startLanServer(
        lanPort.value,
        lanPassword.value.trim() || null
      );
      store.pushToast("success", "局域网网页伴侣服务已启动，手机浏览器可直接访问");
    }
  } catch (e) {
    store.pushToast("error", String(e));
  } finally {
    lanBusy.value = false;
  }
}
</script>

<template>
  <div v-if="localSettings" class="space-y-6 max-w-4xl">
    <h2 class="text-lg md:text-xl font-bold text-[var(--lm-text)]">音质引擎、多端连接与系统设置</h2>

    <!-- Bilibili Account Card -->
    <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] flex flex-wrap items-center justify-between gap-4">
      <div class="flex items-center gap-3 min-w-0">
        <div class="w-11 h-11 rounded-full overflow-hidden bg-[var(--lm-accent-soft)] flex items-center justify-center text-[var(--lm-accent)] font-bold shrink-0">
          <img
            v-if="store.authState.status === 'logged_in' && store.authState.user.face"
            :src="store.resolveCover(store.authState.user.face)"
            class="w-full h-full object-cover"
            referrerpolicy="no-referrer"
          />
          <Shield v-else class="w-5 h-5" />
        </div>
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)] flex flex-wrap items-center gap-1.5">
            <template v-if="store.authState.status === 'logged_in'">
              <span>{{ store.authState.user.uname }}</span>
              <span
                v-if="store.authState.user.vip_status === 1"
                class="px-1.5 py-0.5 rounded text-[10px] bg-amber-500/20 text-amber-500"
              >
                {{ store.authState.user.vip_label || "大会员 · Hi-Res" }}
              </span>
            </template>
            <template v-else>未登录哔哩哔哩账号（游客模式）</template>
          </div>
          <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
            {{
              store.authState.status === "logged_in"
                ? shell.capabilities.hostKind === "desktop-tauri"
                  ? "凭据已加密保存于 Windows 凭据管理器，已开启高音质与私密收藏夹同步"
                  : "凭据已由 Rust 核心经 AES-256-GCM 加密保存，浏览器端零暴露"
                : "扫码登录可稳定解锁 192K 高品质，大会员账号自动解锁 Hi-Res 无损 FLAC"
            }}
          </div>
        </div>
      </div>

      <button
        v-if="store.authState.status === 'logged_in'"
        @click="store.dispatch({ type: 'logout_bili' })"
        class="px-3.5 py-1.5 rounded-full border border-[var(--lm-border)] hover:border-rose-500 hover:text-rose-500 text-xs flex items-center gap-1 cursor-pointer"
      >
        <LogOut class="w-3.5 h-3.5" /> 退出登录
      </button>
      <button
        v-else
        @click="store.showQrModal = true"
        class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer"
      >
        立即扫码登录
      </button>
    </div>

    <!-- Desktop-Only: Embedded LAN Web Companion Host -->
    <div
      v-if="shell.capabilities.supportsLanServerHost"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3"
    >
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
          <Wifi class="w-4 h-4 text-[var(--lm-accent)]" />
          局域网网页伴侣（手机 / 平板 / 副机浏览器直连）
        </div>
        <button
          @click="toggleLanServer"
          :disabled="lanBusy"
          class="px-4 py-1.5 rounded-full text-xs font-semibold cursor-pointer transition-colors"
          :class="
            store.lanServerStatus?.running
              ? 'bg-rose-500/15 text-rose-500 hover:bg-rose-500/25'
              : 'bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white'
          "
        >
          {{ store.lanServerStatus?.running ? "停止局域网服务" : "开启局域网网页服务" }}
        </button>
      </div>
      <p class="text-xs text-[var(--lm-text-secondary)]">
        开启后，同一 Wi-Fi 下的手机或电脑浏览器可直接打开 LeMusic 网页端，共享本机曲库与歌单，支持<strong>手机本机流式播放</strong>或<strong>无线遥控本机 WASAPI 音箱</strong>。
      </p>
      <div v-if="!store.lanServerStatus?.running" class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
        <label class="space-y-1">
          <span class="text-[var(--lm-text-secondary)]">监听端口</span>
          <input
            type="number"
            min="1024"
            max="65535"
            v-model.number="lanPort"
            class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono"
          />
        </label>
        <label class="space-y-1">
          <span class="text-[var(--lm-text-secondary)]">访问口令（可选，留空为局域网免密）</span>
          <input
            type="password"
            v-model="lanPassword"
            placeholder="建议在公共 Wi-Fi 下设置口令"
            class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)]"
          />
        </label>
      </div>
      <div v-else class="p-3 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] space-y-1.5 text-xs">
        <div class="text-[var(--lm-accent)] font-semibold">
          服务运行中（{{ store.lanServerStatus.auth_required ? "已开启口令保护" : "局域网免密" }}）
        </div>
        <div v-for="u in store.lanServerStatus.urls" :key="u" class="font-mono text-[var(--lm-text)]">
          {{ u }}
        </div>
      </div>
    </div>

    <!-- Web-Only: Output Playback Mode Switcher -->
    <div
      v-if="shell.capabilities.supportsRemoteDesktopMode"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3"
    >
      <div class="text-sm font-bold text-[var(--lm-text)]">播放输出目标</div>
      <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
        <button
          @click="store.switchPlayerMode('web')"
          class="p-3 rounded-xl border text-left flex items-center gap-3 cursor-pointer"
          :class="
            store.playerMode === 'web'
              ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)]'
              : 'border-[var(--lm-border)] bg-[var(--lm-main-bg)]'
          "
        >
          <Smartphone class="w-5 h-5 text-[var(--lm-accent)] shrink-0" />
          <div>
            <div class="font-bold text-[var(--lm-text)]">本机浏览器播放</div>
            <div class="text-[var(--lm-text-secondary)]">独立队列，HTTP 206 流式播放，支持锁屏控制</div>
          </div>
        </button>
        <button
          @click="store.switchPlayerMode('remote')"
          class="p-3 rounded-xl border text-left flex items-center gap-3 cursor-pointer"
          :class="
            store.playerMode === 'remote'
              ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)]'
              : 'border-[var(--lm-border)] bg-[var(--lm-main-bg)]'
          "
        >
          <MonitorSpeaker class="w-5 h-5 text-[var(--lm-accent)] shrink-0" />
          <div>
            <div class="font-bold text-[var(--lm-text)]">遥控桌面端播放</div>
            <div class="text-[var(--lm-text-secondary)]">无线控制电脑端 WASAPI 音箱/耳机播放</div>
          </div>
        </button>
      </div>
    </div>

    <!-- Audio Quality & Auto Recognition -->
    <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-4">
      <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
        <Sliders class="w-4 h-4 text-[var(--lm-accent)]" />
        音频输出、高音质与自动音乐识别
      </div>

      <div class="grid grid-cols-1 sm:grid-cols-2 gap-4 text-xs">
        <label class="space-y-1">
          <span class="text-[var(--lm-text-secondary)]">首选音质策略</span>
          <select
            v-model="localSettings.quality_preference"
            @change="saveSettings"
            class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          >
            <option value="auto_highest">自动最高（大会员优先 Hi-Res 无损 FLAC）</option>
            <option value="hi_res_first">Hi-Res 优先</option>
            <option value="balanced192k">192K 高品质平衡（手机推荐）</option>
            <option value="data_saver">省流模式（132K / 64K）</option>
          </select>
        </label>

        <label v-if="shell.capabilities.hasLocalWasapiDevices" class="space-y-1">
          <span class="text-[var(--lm-text-secondary)]">Windows WASAPI 输出设备</span>
          <select
            v-model="localSettings.output_device"
            @change="saveSettings"
            class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          >
            <option :value="null">系统默认音频设备</option>
            <option v-for="dev in store.audioDevices" :key="dev.id" :value="dev.name">
              {{ dev.name }}{{ dev.is_default ? " (默认)" : "" }}
            </option>
          </select>
        </label>
      </div>

      <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs pt-1">
        <label class="flex items-center justify-between p-2.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] cursor-pointer">
          <span>EBU R128 响度均衡（统一不同视频音量）</span>
          <input type="checkbox" v-model="localSettings.loudness_norm_enabled" @change="saveSettings" class="accent-[var(--lm-accent)]" />
        </label>

        <label class="flex items-center justify-between p-2.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] cursor-pointer">
          <span>自动跳过 AI 识别的片头/片尾杂音</span>
          <input type="checkbox" v-model="localSettings.auto_trim_enabled" @change="saveSettings" class="accent-[var(--lm-accent)]" />
        </label>

        <label class="flex items-center justify-between p-2.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] cursor-pointer">
          <span>播放时后台自动识别并匹配歌词</span>
          <input type="checkbox" v-model="localSettings.auto_recognize_on_play" @change="saveSettings" class="accent-[var(--lm-accent)]" />
        </label>

        <div class="flex items-center justify-between p-2.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)]">
          <span>切歌淡入淡出 ({{ localSettings.crossfade_ms }}ms)</span>
          <input
            type="range"
            min="0"
            max="3000"
            step="200"
            v-model.number="localSettings.crossfade_ms"
            @change="saveSettings"
            class="w-24 accent-[var(--lm-accent)]"
          />
        </div>
      </div>
    </div>

    <!-- 10-Band Graphic EQ -->
    <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <label class="flex items-center gap-2 text-sm font-bold text-[var(--lm-text)] cursor-pointer">
          <input type="checkbox" v-model="localSettings.eq.enabled" @change="saveSettings" class="accent-[var(--lm-accent)]" />
          10 段专业均衡器（EQ）
        </label>
        <div class="flex flex-wrap gap-1.5">
          <button
            v-for="name in Object.keys(EQ_PRESETS)"
            :key="name"
            @click="applyPreset(name)"
            class="px-2.5 py-1 rounded-full text-[11px] border cursor-pointer"
            :class="
              localSettings.eq.preset_name === name && localSettings.eq.enabled
                ? 'bg-[var(--lm-accent)] text-white border-[var(--lm-accent)]'
                : 'bg-[var(--lm-main-bg)] text-[var(--lm-text-secondary)] border-[var(--lm-border)]'
            "
          >
            {{ name }}
          </button>
        </div>
      </div>

      <div class="overflow-x-auto pb-1">
        <div class="grid grid-cols-10 gap-2 pt-2 min-w-[460px]">
          <div v-for="(label, idx) in EQ_LABELS" :key="label" class="flex flex-col items-center gap-1">
            <span class="text-[10px] font-mono text-[var(--lm-accent)]">
              {{ localSettings.eq.gains_db[idx] > 0 ? "+" : "" }}{{ localSettings.eq.gains_db[idx] }}
            </span>
            <input
              type="range"
              min="-12"
              max="12"
              step="1"
              v-model.number="localSettings.eq.gains_db[idx]"
              @change="saveSettings"
              class="w-16 -rotate-90 my-6 accent-[var(--lm-accent)] cursor-pointer"
            />
            <span class="text-[10px] text-[var(--lm-text-muted)]">{{ label }}</span>
          </div>
        </div>
      </div>
    </div>

    <!-- Disk Cache & Backup -->
    <div
      v-if="store.cacheStats"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] flex flex-wrap items-center justify-between gap-4"
    >
      <div class="space-y-1 min-w-0">
        <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
          <HardDrive class="w-4 h-4 text-[var(--lm-accent)] shrink-0" />
          音频磁盘缓存（{{ store.cacheStats.is_portable ? "便携/容器卷" : "标准模式" }}）
        </div>
        <div class="text-xs text-[var(--lm-text-secondary)]">
          已缓存 {{ store.cacheStats.entry_count }} 首 · 占用
          <strong>{{ formatBytes(store.cacheStats.total_bytes) }}</strong> /
          {{ formatBytes(store.cacheStats.max_bytes) }}
        </div>
        <div class="text-[11px] font-mono text-[var(--lm-text-muted)] break-all">
          目录：{{ store.cacheStats.cache_dir }}
        </div>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button
          @click="exportBackup"
          class="px-3.5 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs flex items-center gap-1.5 cursor-pointer"
        >
          <Download class="w-3.5 h-3.5" /> 导出 JSON 备份
        </button>
        <button
          @click="clearCache"
          class="px-3.5 py-2 rounded-xl bg-rose-500/10 text-rose-500 hover:bg-rose-500/20 text-xs flex items-center gap-1.5 cursor-pointer"
        >
          <Trash2 class="w-3.5 h-3.5" /> 清空音频缓存
        </button>
      </div>
    </div>
  </div>
</template>
