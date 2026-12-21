<script setup lang="ts">
import { computed, ref } from "vue";
import {
  ArrowLeftRight,
  Play,
  Pause,
  CheckCircle2,
  AlertCircle,
  XCircle,
  Check,
} from "lucide-vue-next";
import { useAppStore } from "../stores/app";
import type { BiliSearchCandidate, ImportMatchStatus } from "../types/core";
import { formatMs } from "../utils/format";

const store = useAppStore();
const sourceInput = ref("");
const customName = ref("");
const allowCovers = ref(false);
const preferOfficial = ref(true);
const filterStatus = ref<"all" | ImportMatchStatus>("all");

const activeJob = computed(
  () => store.importJobs.find((j) => j.id === store.activeImportJobId) ?? null
);

const searchErrors = computed(() =>
  store.activeImportItems.filter(i => i.job_id === activeJob.value?.id && i.match_status === "search_error").length
);

function retryFailed() {
  if (!activeJob.value) return;
  filterStatus.value = "all";
  return store.dispatch({
    type: "retry_failed_imports",
    payload: {
      job_id: activeJob.value.id,
      preference: { allow_covers: allowCovers.value, prefer_official: preferOfficial.value, auto_accept_score: 75 },
    },
  });
}

const filteredItems = computed(() => {
  if (filterStatus.value === "all") return store.activeImportItems;
  return store.activeImportItems.filter((i) => i.match_status === filterStatus.value);
});

async function submitImport() {
  if (!sourceInput.value.trim()) {
    store.pushToast("warning", "请先粘贴歌单链接或文字歌单");
    return;
  }
  await store.dispatch({
    type: "start_external_import",
    payload: {
      source_input: sourceInput.value,
      playlist_name: customName.value.trim() || null,
      preference: {
        allow_covers: allowCovers.value,
        prefer_official: preferOfficial.value,
        auto_accept_score: 75.0,
      },
    },
  });
  sourceInput.value = "";
  customName.value = "";
}

function previewCandidate(c: BiliSearchCandidate) {
  store.dispatch({
    type: "play_track",
    payload: {
      track: {
        id: `bili:${c.bvid}:p1`,
        source_id: `bili:${c.bvid}`,
        bvid: c.bvid,
        cid: c.cid,
        part_index: 1,
        title: c.title,
        origin_title: c.title,
        artist: c.uploader,
        album: "试听候选音源",
        cover_url: c.cover_url,
        total_dur_ms: c.duration_ms,
        trim_start_ms: 0,
        trim_end_ms: c.duration_ms,
        loudness_lufs: null,
        chromaprint: null,
        audio_embedding: null,
        lyric_content: null,
        lyric_offset_ms: 0,
        analysis_status: "pending",
        analysis_method: null,
        quality_tier: null,
        is_user_edited: false,
        is_liked: false,
        is_invalid: false,
        created_at: Math.floor(Date.now() / 1000),
      },
      replace_queue: null,
    },
  });
}
</script>

<template>
  <div class="space-y-6">
    <div>
      <h2 class="text-xl font-bold text-[var(--lm-text)] flex items-center gap-2">
        <ArrowLeftRight class="w-5 h-5 text-[var(--lm-accent)]" />
        跨平台歌单导入与 B 站智能匹配工作台
      </h2>
      <p class="text-xs text-[var(--lm-text-secondary)] mt-1">
        支持粘贴 <strong>网易云 / QQ 音乐 / Spotify 公开歌单链接</strong>，或直接粘贴
        <strong>文字歌单（每行“歌名 - 歌手”）/ M3U8 / CSV / JSON</strong>，端侧 100 分制算法自动匹配 B 站高音质原版音源并剔除教学/鬼畜。
      </p>
    </div>

    <!-- Import Input Card -->
    <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3">
      <div class="flex flex-wrap items-center gap-3">
        <input
          v-model="customName"
          placeholder="目标歌单名称（可选，留空自动沿用原歌单名）"
          class="flex-1 min-w-[220px] px-3 py-2 rounded-xl text-xs bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
        />
        <label class="flex items-center gap-1.5 text-xs text-[var(--lm-text-secondary)] cursor-pointer">
          <input type="checkbox" v-model="preferOfficial" class="accent-[var(--lm-accent)]" />
          优先官方 / Hi-Res 原版
        </label>
        <label class="flex items-center gap-1.5 text-xs text-[var(--lm-text-secondary)] cursor-pointer">
          <input type="checkbox" v-model="allowCovers" class="accent-[var(--lm-accent)]" />
          允许高质量翻唱
        </label>
      </div>

      <textarea
        v-model="sourceInput"
        rows="4"
        placeholder="示例 1：粘贴 https://music.163.com/#/playlist?id=... 或 https://y.qq.com/n/ryqq/playlist/...&#10;示例 2：按行粘贴文字歌单：&#10;晴天 - 周杰伦&#10;夜に駆ける - YOASOBI&#10;富士山下 - 陈奕迅"
        class="w-full p-3 rounded-xl text-xs bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)] resize-y font-mono"
      ></textarea>

      <div class="flex items-center justify-between">
        <span class="text-[11px] text-[var(--lm-text-muted)]">
          内置防风控限速队列与断点续传，扫码登录 B 站账号可进一步提升匹配稳定性
        </span>
        <button
          @click="submitImport"
          class="px-5 py-2 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer shadow-sm"
        >
          开始解析并自动匹配
        </button>
      </div>
    </div>

    <!-- Active Jobs & Review Workbench -->
    <div v-if="store.importJobs.length > 0" class="space-y-4">
      <div class="flex flex-wrap items-center gap-2">
        <button
          v-for="job in store.importJobs"
          :key="job.id"
          @click="store.selectImportJob(job.id)"
          class="px-3 py-1.5 rounded-full text-xs border transition-colors cursor-pointer"
          :class="
            store.activeImportJobId === job.id
              ? 'bg-[var(--lm-accent)] text-white border-[var(--lm-accent)] font-medium'
              : 'bg-[var(--lm-surface)] text-[var(--lm-text-secondary)] border-[var(--lm-border)]'
          "
        >
          {{ job.target_playlist_name }} ({{ job.processed_count }}/{{ job.total_count }})
        </button>
      </div>

      <!-- Active Job Status Banner -->
      <div
        v-if="activeJob"
        class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3"
      >
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div class="text-sm font-bold text-[var(--lm-text)]">
              {{ activeJob.target_playlist_name }}
              <span class="ml-2 text-xs font-normal text-[var(--lm-text-muted)]">
                来源: {{ activeJob.platform }} · 状态: {{ activeJob.status }}
              </span>
            </div>
            <div class="flex flex-wrap items-center gap-4 mt-1 text-xs">
              <span class="text-emerald-500">自动入库: {{ activeJob.auto_ok_count }}</span>
              <span class="text-amber-500">待确认: {{ activeJob.review_count }}</span>
              <span class="text-rose-500">未匹配: {{ Math.max(0, activeJob.failed_count - searchErrors) }}</span>
              <span class="text-orange-500">搜索异常: {{ searchErrors }}</span>
            </div>
          </div>

          <div class="flex items-center gap-2">
            <button
              v-if="activeJob.status !== 'running' && activeJob.failed_count > 0"
              @click="retryFailed"
              title="使用当前匹配设置重试未匹配和搜索异常的歌曲"
              class="px-3 py-1.5 rounded-lg bg-[var(--lm-accent)] text-white text-xs cursor-pointer"
            >
              {{ activeJob.status === 'paused' ? '重试并继续' : '重试失败歌曲' }} ({{ activeJob.failed_count }})
            </button>
            <button
              v-if="activeJob.status === 'running'"
              @click="store.dispatch({ type: 'pause_import_job', payload: { job_id: activeJob.id } })"
              class="px-3 py-1.5 rounded-lg bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-xs flex items-center gap-1 cursor-pointer"
            >
              <Pause class="w-3.5 h-3.5" /> 暂停队列
            </button>
            <button
              v-else-if="activeJob.status === 'paused'"
              @click="store.dispatch({ type: 'resume_import_job', payload: { job_id: activeJob.id } })"
              class="px-3 py-1.5 rounded-lg bg-[var(--lm-accent)] text-white text-xs flex items-center gap-1 cursor-pointer"
            >
              <Play class="w-3.5 h-3.5" /> 继续匹配
            </button>
          </div>
        </div>

        <!-- Progress bar -->
        <div class="h-2 rounded-full bg-[var(--lm-border)] overflow-hidden">
          <div
            class="h-full bg-[var(--lm-accent)] transition-all duration-300"
            :style="{
              width: `${activeJob.total_count ? (activeJob.processed_count / activeJob.total_count) * 100 : 0}%`,
            }"
          ></div>
        </div>

        <!-- Filter Tabs -->
        <div class="flex items-center gap-2 pt-1 text-xs">
          <button
            v-for="tab in [
              { id: 'all', label: '全部条目' },
              { id: 'review', label: '待人工确认' },
              { id: 'search_error', label: '搜索异常' },
              { id: 'failed', label: '未匹配' },
              { id: 'auto_ok', label: '已自动入库' },
            ]"
            :key="tab.id"
            @click="filterStatus = tab.id as any"
            class="px-2.5 py-1 rounded-lg cursor-pointer"
            :class="
              filterStatus === tab.id
                ? 'bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] font-semibold'
                : 'text-[var(--lm-text-secondary)] hover:bg-[var(--lm-surface-hover)]'
            "
          >
            {{ tab.label }}
          </button>
        </div>

        <!-- Item List with Top 5 Candidates -->
        <div class="space-y-2.5 max-h-[380px] overflow-y-auto pr-1">
          <div
            v-for="item in filteredItems"
            :key="item.id"
            class="p-3 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] space-y-2"
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2 min-w-0">
                <CheckCircle2 v-if="item.match_status === 'auto_ok'" class="w-4 h-4 text-emerald-500 shrink-0" />
                <AlertCircle v-else-if="item.match_status === 'review'" class="w-4 h-4 text-amber-500 shrink-0" />
                <XCircle v-else-if="item.match_status === 'failed'" class="w-4 h-4 text-rose-500 shrink-0" />
                <span class="text-xs font-semibold text-[var(--lm-text)] truncate">
                  {{ item.raw_title }}
                </span>
                <span class="text-xs text-[var(--lm-text-muted)] truncate">
                  {{ item.raw_artist }}
                </span>
              </div>
              <span v-if="item.match_status === 'search_error'" class="text-xs text-orange-500">搜索异常</span>
              <span v-else class="text-[11px] font-mono text-[var(--lm-text-muted)] shrink-0">
                匹配分 {{ item.match_score.toFixed(0) }}
              </span>
            </div>

            <!-- Candidates for Review / Switching -->
            <div v-if="item.candidates.length > 0 && item.match_status !== 'auto_ok'" class="space-y-1 pl-6">
              <div
                v-for="cand in item.candidates"
                :key="cand.bvid"
                class="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-[var(--lm-surface)] text-xs"
              >
                <div class="min-w-0 flex-1">
                  <div class="truncate text-[var(--lm-text)]">{{ cand.title }}</div>
                  <div class="text-[10px] text-[var(--lm-text-muted)]">
                    UP: {{ cand.uploader }} · {{ formatMs(cand.duration_ms) }} · {{ cand.match_score.toFixed(0) }}分
                    <span v-if="cand.score_reason">({{ cand.score_reason }})</span>
                  </div>
                </div>
                <div class="flex items-center gap-1.5 shrink-0">
                  <button
                    @click="previewCandidate(cand)"
                    class="px-2 py-1 rounded bg-[var(--lm-main-bg)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-[11px] flex items-center gap-1 cursor-pointer"
                  >
                    <Play class="w-3 h-3" /> 试听
                  </button>
                  <button
                    @click="
                      store.dispatch({
                        type: 'select_import_candidate',
                        payload: { item_id: item.id, bvid: cand.bvid },
                      })
                    "
                    class="px-2 py-1 rounded bg-[var(--lm-accent)] text-white text-[11px] flex items-center gap-1 cursor-pointer"
                  >
                    <Check class="w-3 h-3" /> 选用
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
