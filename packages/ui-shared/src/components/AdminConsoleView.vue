<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import {
  ShieldCheck,
  Cpu,
  Route,
  Activity,
  Users,
  Settings2,
  Plus,
  Trash2,
  Pencil,
  Check,
  X,
  RefreshCw,
  Eye,
  EyeOff,
  Zap,
  RotateCcw,
  Sparkles,
  Copy,
  Ban,
  CheckCircle2,
  User as UserIcon,
  AlertTriangle,
  HardDrive,
  ChevronDown,
  ChevronUp,
  Play,
  KeyRound,
  Lock,
} from "lucide-vue-next";
import { getTransport, useAppStore } from "@lemusic/app-state";
import type {
  AdminSystemConfig,
  AiAdminOverview,
  AiCallLogEntry,
  AiGlobalConfig,
  AiPlaygroundResponse,
  AiProviderConfig,
  AiProviderUpsert,
  AiTaskKind,
  AiTaskRouteConfig,
  AiTestResult,
  InviteCodeInfo,
  UserProfile,
  UserRole,
} from "@lemusic/core-sdk";
import { formatBytes } from "../utils/format";

type AdminTab = "providers" | "routes" | "usage" | "users" | "system";

const store = useAppStore();
const activeTab = ref<AdminTab>("providers");
const loading = ref(false);

// ---- AI Overview State ----
const overview = ref<AiAdminOverview | null>(null);
const globalForm = ref<AiGlobalConfig>({
  enabled: false,
  daily_limit: 500,
  max_concurrency: 3,
  circuit_breaker_threshold: 5,
  circuit_breaker_cooldown_secs: 300,
  cache_ttl_hours: 720,
  allow_member_ai_assist: true,
});
const savingGlobal = ref(false);

// ---- Provider Form & Test State ----
interface ProviderPreset {
  id: string;
  label: string;
  name: string;
  base_url: string;
  default_model: string;
  models: string[];
  env_var_name: string;
  hint: string;
}

const PROVIDER_PRESETS: ProviderPreset[] = [
  {
    id: "deepseek",
    label: "DeepSeek",
    name: "DeepSeek",
    base_url: "https://api.deepseek.com",
    default_model: "deepseek-chat",
    models: ["deepseek-chat", "deepseek-reasoner"],
    env_var_name: "LEMUSIC_DEEPSEEK_KEY",
    hint: "高性价比推荐，兼容 OpenAI 接口",
  },
  {
    id: "openai",
    label: "OpenAI",
    name: "OpenAI",
    base_url: "https://api.openai.com/v1",
    default_model: "gpt-4o-mini",
    models: ["gpt-4o-mini", "gpt-4.1-mini", "gpt-4o"],
    env_var_name: "LEMUSIC_OPENAI_KEY",
    hint: "官方或中转 OpenAI 兼容服务",
  },
  {
    id: "qwen",
    label: "通义千问",
    name: "通义千问 (DashScope)",
    base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    default_model: "qwen-plus",
    models: ["qwen-turbo", "qwen-plus", "qwen-max"],
    env_var_name: "LEMUSIC_QWEN_KEY",
    hint: "阿里云百炼 OpenAI 兼容模式",
  },
  {
    id: "moonshot",
    label: "Moonshot (Kimi)",
    name: "Moonshot",
    base_url: "https://api.moonshot.cn/v1",
    default_model: "moonshot-v1-8k",
    models: ["moonshot-v1-8k", "kimi-k2-0711-preview"],
    env_var_name: "LEMUSIC_MOONSHOT_KEY",
    hint: "月之暗面 Kimi API",
  },
  {
    id: "zhipu",
    label: "智谱 GLM",
    name: "智谱 GLM",
    base_url: "https://open.bigmodel.cn/api/paas/v4",
    default_model: "glm-4-flash",
    models: ["glm-4-flash", "glm-4-air", "glm-4-plus"],
    env_var_name: "LEMUSIC_ZHIPU_KEY",
    hint: "智谱开放平台 OpenAI 兼容接口",
  },
  {
    id: "ollama",
    label: "Ollama 本地",
    name: "Ollama 本地模型",
    base_url: "http://127.0.0.1:11434/v1",
    default_model: "qwen2.5:7b",
    models: ["qwen2.5:7b", "llama3.1:8b", "deepseek-r1:8b"],
    env_var_name: "",
    hint: "完全离线零费用，API Key 可留空",
  },
  {
    id: "custom",
    label: "自定义兼容",
    name: "自定义 OpenAI 兼容",
    base_url: "",
    default_model: "",
    models: [],
    env_var_name: "",
    hint: "vLLM / OneAPI / OpenRouter 等任意 OpenAI 协议服务",
  },
];

const showProviderForm = ref(false);
const editingProviderId = ref<string | null>(null);
const editingHasKey = ref(false);
const editingKeySource = ref<string>("none");
const showApiKeyText = ref(false);
const savingProvider = ref(false);
const providerForm = ref({
  name: "DeepSeek",
  preset: "deepseek",
  base_url: "https://api.deepseek.com",
  api_key: "",
  clear_api_key: false,
  default_model: "deepseek-chat",
  timeout_secs: 20,
  enabled: true,
  env_var_name: "LEMUSIC_DEEPSEEK_KEY",
});

const testingId = ref<string | null>(null);
const testResults = ref<Record<string, AiTestResult>>({});
const formTestBusy = ref(false);
const formTestResult = ref<AiTestResult | null>(null);

// ---- Task Routes & Playground State ----
const TASK_META: Record<
  AiTaskKind,
  { title: string; desc: string; showGap: boolean; sampleInput: string; sampleUploader: string; sampleExtra: string }
> = {
  title_parse: {
    title: "B 站标题智能解析",
    desc: "规则解析置信度低或歌手不明确时，从标题、UP 主和简介抽取纯净歌名、歌手与版本标签。",
    showGap: false,
    sampleInput: "【4K Hi-Res无损】把这首夜に駆ける送给失眠的你(完整纯享版) #日系神曲",
    sampleUploader: "深夜音乐搬运站",
    sampleExtra: "原唱 YOASOBI，收录于专辑 THE BOOK",
  },
  match_rerank: {
    title: "歌单与音源 Top 5 重排",
    desc: "导入外部歌单或目录懒绑定音源时，若规则最高分不足或 Top1/Top2 分差过小，由 AI 复核排序。",
    showGap: true,
    sampleInput: "夜に駆ける",
    sampleUploader: "YOASOBI",
    sampleExtra: "YOASOBI - 奔向夜晚 吉他教学扒谱\n【官方MV】YOASOBI「夜に駆ける」Official Music Video\n夜に駆ける 钢琴翻弹 cover",
  },
  lyrics_verify: {
    title: "歌词候选核验纠偏",
    desc: "缺少可靠歌手、规则未命中或仅命中无时间轴歌词时，核验多源候选歌词避免张冠李戴。",
    showGap: true,
    sampleInput: "晴天",
    sampleUploader: "周杰伦",
    sampleExtra: "[00:28.50]故事的小黄花 从出生那年就飘着",
  },
  query_rewrite: {
    title: "自然语言搜索改写",
    desc: "识别情绪、场景、模糊记忆等自然语言搜索（如「适合下雨天听的民谣」），改写为检索词与标签。",
    showGap: false,
    sampleInput: "推荐几首适合下雨天深夜写代码听的温柔民谣或轻音乐",
    sampleUploader: "",
    sampleExtra: "",
  },
  tag_extract: {
    title: "语义情绪与风格打标",
    desc: "规则提取标签过少时，从系统 115 个标准标签词表中补充情绪/曲风/场景语义标签以增强推荐。",
    showGap: false,
    sampleInput: "成都",
    sampleUploader: "赵雷",
    sampleExtra: "和我在成都的街头走一走，直到所有的灯都熄灭了也不停留",
  },
};

const routeDrafts = ref<Record<string, AiTaskRouteConfig>>({});
const expandedPrompts = ref<Record<string, boolean>>({});
const savingRouteTask = ref<string | null>(null);

const pgTask = ref<AiTaskKind>("title_parse");
const pgInput = ref(TASK_META.title_parse.sampleInput);
const pgUploader = ref(TASK_META.title_parse.sampleUploader);
const pgExtra = ref(TASK_META.title_parse.sampleExtra);
const pgBusy = ref(false);
const pgResult = ref<AiPlaygroundResponse | null>(null);

// ---- Logs & Cache State ----
const logs = ref<AiCallLogEntry[]>([]);
const loadingLogs = ref(false);
const logTaskFilter = ref<string>("all");
const expandedLogId = ref<number | null>(null);
const clearingCache = ref(false);

// ---- Users & Invites State (Multi-user mode) ----
const adminUsers = ref<UserProfile[]>([]);
const adminInvites = ref<InviteCodeInfo[]>([]);
const loadingUsers = ref(false);
const inviteNote = ref("");
const inviteMaxUses = ref(1);
const inviteExpireHours = ref<number>(168);
const copiedCode = ref<string | null>(null);
const showNewUserForm = ref(false);
const newUserName = ref("");
const newUserDisplay = ref("");
const newUserPass = ref("");
const newUserRole = ref<UserRole>("member");
const resetTargetId = ref<string | null>(null);
const resetPasswordVal = ref("");

// ---- System Config State ----
const sysConfig = ref<AdminSystemConfig | null>(null);
const sysForm = ref({
  registration_mode: "invite_only",
  site_notice: "",
  ai_enabled: false,
  allow_member_ai_assist: true,
});
const savingSys = ref(false);

const hasAnyConfiguredKey = computed(() =>
  (overview.value?.providers ?? []).some((p) => p.enabled && (p.has_api_key || p.preset === "ollama"))
);

const quotaRatio = computed(() => {
  const st = overview.value?.stats;
  if (!st || !st.daily_limit) return 0;
  return Math.min(100, Math.round((st.today_calls / st.daily_limit) * 100));
});

const currentPresetModels = computed(() => {
  return PROVIDER_PRESETS.find((p) => p.id === providerForm.value.preset)?.models ?? [];
});

onMounted(async () => {
  if (store.canAccessAdmin) {
    await refreshAll();
  }
});

watch(
  () => store.canAccessAdmin,
  (allowed) => {
    if (allowed) {
      void refreshAll();
    }
  }
);

watch(activeTab, (tab) => {
  if (tab === "usage" && logs.value.length === 0) {
    void refreshLogs();
  } else if (tab === "users" && store.isMultiUserMode && store.isServerAdmin) {
    void refreshUsersAndInvites();
  } else if (tab === "system") {
    void refreshSystemConfig();
  }
});

async function refreshAll() {
  loading.value = true;
  try {
    await Promise.all([
      refreshOverview(),
      refreshSystemConfig(),
      store.isMultiUserMode && store.isServerAdmin ? refreshUsersAndInvites() : Promise.resolve(),
    ]);
    if (activeTab.value === "usage") {
      await refreshLogs();
    }
  } finally {
    loading.value = false;
  }
}

async function refreshOverview() {
  const t = getTransport();
  if (!t.adminAiGetOverview) return;
  try {
    const ov = await t.adminAiGetOverview();
    overview.value = ov;
    globalForm.value = { ...ov.config };
    const nextDrafts: Record<string, AiTaskRouteConfig> = {};
    for (const r of ov.routes) {
      nextDrafts[r.task] = { ...r };
    }
    routeDrafts.value = nextDrafts;
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function refreshLogs() {
  const t = getTransport();
  if (!t.adminAiListLogs) return;
  loadingLogs.value = true;
  try {
    const filter = logTaskFilter.value === "all" ? null : (logTaskFilter.value as AiTaskKind);
    logs.value = await t.adminAiListLogs(filter, 80);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    loadingLogs.value = false;
  }
}

async function refreshSystemConfig() {
  const t = getTransport();
  void store.refreshSettingsAndCache();
  if (!t.adminGetSystemConfig) return;
  try {
    const cfg = await t.adminGetSystemConfig();
    sysConfig.value = cfg;
    sysForm.value = {
      registration_mode: cfg.registration_mode,
      site_notice: cfg.site_notice,
      ai_enabled: cfg.ai_enabled,
      allow_member_ai_assist: cfg.allow_member_ai_assist,
    };
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

// ---- Provider CRUD ----

function openCreateProvider(presetId = "deepseek") {
  const preset = PROVIDER_PRESETS.find((p) => p.id === presetId) ?? PROVIDER_PRESETS[0];
  editingProviderId.value = null;
  editingHasKey.value = false;
  editingKeySource.value = "none";
  showApiKeyText.value = false;
  formTestResult.value = null;
  providerForm.value = {
    name: preset.name,
    preset: preset.id,
    base_url: preset.base_url,
    api_key: "",
    clear_api_key: false,
    default_model: preset.default_model,
    timeout_secs: 20,
    enabled: true,
    env_var_name: preset.env_var_name,
  };
  showProviderForm.value = true;
}

function openEditProvider(p: AiProviderConfig) {
  editingProviderId.value = p.id;
  editingHasKey.value = p.has_api_key;
  editingKeySource.value = p.api_key_source;
  showApiKeyText.value = false;
  formTestResult.value = null;
  providerForm.value = {
    name: p.name,
    preset: p.preset,
    base_url: p.base_url,
    api_key: "",
    clear_api_key: false,
    default_model: p.default_model,
    timeout_secs: p.timeout_secs,
    enabled: p.enabled,
    env_var_name: p.env_var_name ?? "",
  };
  showProviderForm.value = true;
}

function applyPresetToForm(presetId: string) {
  const preset = PROVIDER_PRESETS.find((p) => p.id === presetId);
  if (!preset) return;
  providerForm.value.preset = preset.id;
  if (!editingProviderId.value) {
    providerForm.value.name = preset.name;
  }
  if (preset.base_url) providerForm.value.base_url = preset.base_url;
  if (preset.default_model) providerForm.value.default_model = preset.default_model;
  providerForm.value.env_var_name = preset.env_var_name;
}

async function saveProvider() {
  const t = getTransport();
  if (!t.adminAiUpsertProvider) return;
  if (!providerForm.value.name.trim() || !providerForm.value.base_url.trim() || !providerForm.value.default_model.trim()) {
    store.pushToast("warning", "请填写提供商名称、Base URL 和默认模型");
    return;
  }
  savingProvider.value = true;
  try {
    const payload: AiProviderUpsert = {
      id: editingProviderId.value ?? undefined,
      name: providerForm.value.name.trim(),
      preset: providerForm.value.preset,
      base_url: providerForm.value.base_url.trim(),
      api_key: providerForm.value.api_key.trim() || undefined,
      clear_api_key: providerForm.value.clear_api_key,
      default_model: providerForm.value.default_model.trim(),
      timeout_secs: Number(providerForm.value.timeout_secs) || 20,
      enabled: providerForm.value.enabled,
      env_var_name: providerForm.value.env_var_name.trim() || null,
    };
    await t.adminAiUpsertProvider(payload);
    showProviderForm.value = false;
    await refreshOverview();
    store.pushToast("success", "模型提供商已保存（API Key 已加密存储）");
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    savingProvider.value = false;
  }
}

async function deleteProvider(p: AiProviderConfig) {
  const t = getTransport();
  if (!t.adminAiDeleteProvider) return;
  if (!window.confirm(`确定删除模型提供商「${p.name}」吗？绑定到该提供商的任务将需要重新指定模型。`)) {
    return;
  }
  try {
    await t.adminAiDeleteProvider(p.id);
    await refreshOverview();
    store.pushToast("info", `已删除提供商 ${p.name}`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function testSavedProvider(p: AiProviderConfig) {
  const t = getTransport();
  if (!t.adminAiTestProvider) return;
  testingId.value = p.id;
  try {
    const res = await t.adminAiTestProvider({ provider_id: p.id });
    testResults.value[p.id] = res;
    if (res.ok) {
      store.pushToast("success", `${p.name} 连接正常（${res.latency_ms}ms · ${res.model}）`);
    } else {
      store.pushToast("error", `${p.name} 测试失败：${res.error || "未知错误"}`);
    }
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    testingId.value = null;
  }
}

async function testFormProvider() {
  const t = getTransport();
  if (!t.adminAiTestProvider) return;
  formTestBusy.value = true;
  formTestResult.value = null;
  try {
    const res = await t.adminAiTestProvider({
      provider_id: editingProviderId.value,
      base_url: providerForm.value.base_url.trim(),
      api_key: providerForm.value.api_key.trim() || null,
      model: providerForm.value.default_model.trim(),
      timeout_secs: Number(providerForm.value.timeout_secs) || 20,
      env_var_name: providerForm.value.env_var_name.trim() || null,
    });
    formTestResult.value = res;
  } catch (e) {
    formTestResult.value = {
      ok: false,
      latency_ms: 0,
      model: providerForm.value.default_model,
      reply_preview: "",
      error: e instanceof Error ? e.message : String(e),
    };
  } finally {
    formTestBusy.value = false;
  }
}

// ---- Global AI Config, Routes, Cache, Circuit Breaker, Playground ----

async function saveGlobalConfig() {
  const t = getTransport();
  if (!t.adminAiUpdateConfig) return;
  savingGlobal.value = true;
  try {
    const saved = await t.adminAiUpdateConfig({ ...globalForm.value });
    if (overview.value) {
      overview.value.config = saved;
    }
    globalForm.value = { ...saved };
    sysForm.value.ai_enabled = saved.enabled;
    sysForm.value.allow_member_ai_assist = saved.allow_member_ai_assist;
    if (store.serverHealth) {
      store.serverHealth.ai_enabled = saved.enabled;
    }
    store.pushToast("success", saved.enabled ? "AI 辅助已启用并保存策略" : "AI 治理策略已保存");
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    savingGlobal.value = false;
  }
}

async function toggleMasterAi() {
  globalForm.value.enabled = !globalForm.value.enabled;
  await saveGlobalConfig();
}

async function saveTaskRoute(task: AiTaskKind) {
  const t = getTransport();
  const draft = routeDrafts.value[task];
  if (!t.adminAiUpdateRoute || !draft) return;
  savingRouteTask.value = task;
  try {
    const updated = await t.adminAiUpdateRoute(task, {
      enabled: draft.enabled,
      provider_id: draft.provider_id || null,
      model_override: draft.model_override?.trim() || null,
      temperature: Number(draft.temperature),
      timeout_secs: draft.timeout_secs ? Number(draft.timeout_secs) : null,
      confidence_threshold: Number(draft.confidence_threshold),
      score_gap_threshold: Number(draft.score_gap_threshold),
      custom_prompt: draft.custom_prompt?.trim() || null,
    });
    routeDrafts.value[task] = { ...updated };
    store.pushToast("success", `已保存「${TASK_META[task].title}」路由配置`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    savingRouteTask.value = null;
  }
}

function resetTaskPrompt(task: AiTaskKind) {
  const draft = routeDrafts.value[task];
  if (!draft) return;
  draft.custom_prompt = null;
}

function loadPlaygroundSample(task: AiTaskKind) {
  pgTask.value = task;
  pgInput.value = TASK_META[task].sampleInput;
  pgUploader.value = TASK_META[task].sampleUploader;
  pgExtra.value = TASK_META[task].sampleExtra;
  pgResult.value = null;
}

async function runPlayground() {
  const t = getTransport();
  if (!t.adminAiPlayground) return;
  if (!pgInput.value.trim()) {
    store.pushToast("warning", "请输入测试内容");
    return;
  }
  pgBusy.value = true;
  pgResult.value = null;
  try {
    pgResult.value = await t.adminAiPlayground({
      task: pgTask.value,
      input: pgInput.value.trim(),
      uploader: pgUploader.value.trim() || null,
      extra: pgExtra.value.trim() || null,
    });
    void refreshOverview();
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    pgBusy.value = false;
  }
}

async function clearAiCache(task: AiTaskKind | null = null) {
  const t = getTransport();
  if (!t.adminAiClearCache) return;
  clearingCache.value = true;
  try {
    const res = await t.adminAiClearCache(task);
    await refreshOverview();
    store.pushToast("success", `已清空 ${res.cleared} 条 AI 结果缓存`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    clearingCache.value = false;
  }
}

async function resetCircuitBreaker() {
  const t = getTransport();
  if (!t.adminAiResetCircuitBreaker) return;
  try {
    await t.adminAiResetCircuitBreaker();
    await refreshOverview();
    store.pushToast("success", "已重置 AI 熔断器状态");
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

// ---- Users & Invites Management ----

async function refreshUsersAndInvites() {
  const t = getTransport();
  if (!t.adminListUsers || !t.adminListInvites) return;
  loadingUsers.value = true;
  try {
    const [users, invites] = await Promise.all([t.adminListUsers(), t.adminListInvites()]);
    adminUsers.value = users;
    adminInvites.value = invites;
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    loadingUsers.value = false;
  }
}

async function createInvite() {
  const t = getTransport();
  if (!t.adminCreateInvite) return;
  try {
    const created = await t.adminCreateInvite({
      note: inviteNote.value.trim(),
      max_uses: inviteMaxUses.value,
      expires_in_hours: inviteExpireHours.value > 0 ? inviteExpireHours.value : null,
    });
    inviteNote.value = "";
    adminInvites.value.unshift(created);
    await copyInvite(created.code);
    store.pushToast("success", `已生成邀请码 ${created.code} 并复制到剪贴板`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function copyInvite(code: string) {
  try {
    await navigator.clipboard.writeText(code);
    copiedCode.value = code;
    window.setTimeout(() => {
      if (copiedCode.value === code) copiedCode.value = null;
    }, 1800);
  } catch {
    store.pushToast("info", `邀请码：${code}`);
  }
}

async function revokeInvite(code: string) {
  const t = getTransport();
  if (!t.adminRevokeInvite) return;
  try {
    await t.adminRevokeInvite(code);
    await refreshUsersAndInvites();
    store.pushToast("info", `已撤销邀请码 ${code}`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function createAdminUser() {
  const t = getTransport();
  if (!t.adminCreateUser) return;
  if (!newUserName.value.trim() || newUserPass.value.length < 6) {
    store.pushToast("warning", "请输入用户名，且初始密码不少于 6 位");
    return;
  }
  try {
    await t.adminCreateUser({
      username: newUserName.value.trim(),
      display_name: newUserDisplay.value.trim() || undefined,
      password: newUserPass.value,
      role: newUserRole.value,
    });
    newUserName.value = "";
    newUserDisplay.value = "";
    newUserPass.value = "";
    newUserRole.value = "member";
    showNewUserForm.value = false;
    await refreshUsersAndInvites();
    store.pushToast("success", "成员账号已创建");
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function toggleDisableUser(u: UserProfile) {
  const t = getTransport();
  if (!t.adminUpdateUser) return;
  try {
    await t.adminUpdateUser(u.id, { disabled: !u.disabled });
    await refreshUsersAndInvites();
    store.pushToast("info", u.disabled ? `已恢复账号 ${u.username}` : `已禁用账号 ${u.username}`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function toggleUserRole(u: UserProfile) {
  const t = getTransport();
  if (!t.adminUpdateUser) return;
  const nextRole: UserRole = u.role === "admin" ? "member" : "admin";
  try {
    await t.adminUpdateUser(u.id, { role: nextRole });
    await refreshUsersAndInvites();
    store.pushToast("success", `已将 ${u.username} 设为${nextRole === "admin" ? "管理员" : "普通成员"}`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function submitResetUserPassword(u: UserProfile) {
  const t = getTransport();
  if (!t.adminUpdateUser) return;
  if (resetPasswordVal.value.length < 6) {
    store.pushToast("warning", "新密码长度至少 6 位");
    return;
  }
  try {
    await t.adminUpdateUser(u.id, { new_password: resetPasswordVal.value });
    resetTargetId.value = null;
    resetPasswordVal.value = "";
    store.pushToast("success", `已重置 ${u.username} 的登录密码`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

async function deleteUser(u: UserProfile) {
  const t = getTransport();
  if (!t.adminDeleteUser) return;
  if (!window.confirm(`确定删除成员「${u.display_name} (@${u.username})」吗？其个人歌单和播放记录将被永久清除。`)) {
    return;
  }
  try {
    await t.adminDeleteUser(u.id);
    await refreshUsersAndInvites();
    store.pushToast("info", `已删除账号 ${u.username}`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

// ---- System Config ----

async function saveSystemConfig() {
  const t = getTransport();
  if (!t.adminUpdateSystemConfig) return;
  savingSys.value = true;
  try {
    const saved = await t.adminUpdateSystemConfig({
      registration_mode: sysForm.value.registration_mode,
      site_notice: sysForm.value.site_notice,
      ai_enabled: sysForm.value.ai_enabled,
      allow_member_ai_assist: sysForm.value.allow_member_ai_assist,
    });
    sysConfig.value = saved;
    globalForm.value.enabled = saved.ai_enabled;
    globalForm.value.allow_member_ai_assist = saved.allow_member_ai_assist;
    if (overview.value) {
      overview.value.config.enabled = saved.ai_enabled;
      overview.value.config.allow_member_ai_assist = saved.allow_member_ai_assist;
    }
    if (store.serverHealth) {
      store.serverHealth.registration_mode = saved.registration_mode;
      store.serverHealth.ai_enabled = saved.ai_enabled;
      store.serverHealth.site_notice = saved.site_notice || null;
    }
    store.pushToast("success", "系统管理配置已保存并立即生效");
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    savingSys.value = false;
  }
}

async function clearSharedAudioCache() {
  await store.dispatch({ type: "clear_audio_cache" });
  await store.refreshSettingsAndCache();
}

// ---- Format Helpers ----

function formatDate(ts: number | null): string {
  if (!ts) return "从未";
  const d = new Date(ts * 1000);
  return d.toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function isInviteExpired(inv: InviteCodeInfo): boolean {
  if (!inv.expires_at) return false;
  return Date.now() / 1000 > inv.expires_at;
}

function statusBadgeClass(status: string): string {
  switch (status) {
    case "ok":
      return "bg-emerald-500/15 text-emerald-500";
    case "cache_hit":
      return "bg-sky-500/15 text-sky-500";
    case "error":
      return "bg-rose-500/15 text-rose-500";
    case "fallback":
    case "rate_limited":
    case "circuit_open":
      return "bg-amber-500/15 text-amber-500";
    default:
      return "bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)]";
  }
}

function statusLabel(status: string): string {
  switch (status) {
    case "ok":
      return "成功";
    case "cache_hit":
      return "命中缓存";
    case "error":
      return "请求失败";
    case "fallback":
      return "回退规则";
    case "rate_limited":
      return "触发限流";
    case "circuit_open":
      return "熔断跳过";
    default:
      return status;
  }
}
</script>

<template>
  <!-- Non-admin guard -->
  <div
    v-if="!store.canAccessAdmin"
    class="max-w-lg mx-auto my-12 p-6 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] text-center space-y-3"
  >
    <div class="w-12 h-12 mx-auto rounded-2xl bg-rose-500/15 text-rose-500 flex items-center justify-center">
      <Lock class="w-6 h-6" />
    </div>
    <h2 class="text-base font-bold text-[var(--lm-text)]">需要管理员权限</h2>
    <p class="text-xs text-[var(--lm-text-secondary)]">
      当前账号为普通成员，无法访问模型配置与系统管理控制台。如需调整权限，请联系站长管理员。
    </p>
    <button
      @click="store.activeView = 'recommend'"
      class="px-4 py-2 rounded-full bg-[var(--lm-accent)] text-white text-xs font-semibold cursor-pointer"
    >
      返回首页
    </button>
  </div>

  <!-- Admin Console Workspace -->
  <div v-else class="space-y-5 max-w-5xl pb-8">
    <!-- Top Header -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="flex items-center gap-3">
        <div class="w-10 h-10 rounded-2xl bg-gradient-to-br from-[#1ECE9A] to-[#0FB580] text-white flex items-center justify-center shadow-sm shrink-0">
          <ShieldCheck class="w-5 h-5" />
        </div>
        <div>
          <h1 class="text-lg md:text-xl font-extrabold text-[var(--lm-text)] flex items-center gap-2">
            <span>{{ store.isMultiUserMode ? "管理员控制台" : "AI 模型与系统管理" }}</span>
            <span
              class="px-2 py-0.5 rounded-full text-[11px] font-semibold"
              :class="
                globalForm.enabled
                  ? 'bg-emerald-500/15 text-emerald-500'
                  : 'bg-[var(--lm-surface-hover)] text-[var(--lm-text-muted)]'
              "
            >
              AI 辅助：{{ globalForm.enabled ? "已开启" : "未开启" }}
            </span>
          </h1>
          <p class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
            配置 DeepSeek / OpenAI / 本地大模型 API、任务路由阈值、用量限额与服务端策略
          </p>
        </div>
      </div>

      <div class="flex items-center gap-2">
        <button
          @click="toggleMasterAi"
          :disabled="savingGlobal"
          class="px-3.5 py-1.5 rounded-full text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition-colors"
          :class="
            globalForm.enabled
              ? 'bg-rose-500/15 text-rose-500 hover:bg-rose-500/25'
              : 'bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white'
          "
        >
          <Sparkles class="w-3.5 h-3.5" />
          {{ globalForm.enabled ? "关闭 AI 辅助" : "开启 AI 辅助" }}
        </button>
        <button
          @click="refreshAll"
          :disabled="loading"
          class="px-3 py-1.5 rounded-full border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs flex items-center gap-1.5 cursor-pointer text-[var(--lm-text)]"
        >
          <RefreshCw class="w-3.5 h-3.5" :class="{ 'animate-spin': loading }" /> 刷新
        </button>
      </div>
    </div>

    <!-- First-Time Setup Guide Banner -->
    <div
      v-if="overview && (!hasAnyConfiguredKey || !globalForm.enabled)"
      class="p-3.5 rounded-2xl bg-[var(--lm-accent-soft)] border border-[var(--lm-accent)]/30 flex flex-wrap items-center justify-between gap-3 text-xs"
    >
      <div class="space-y-0.5 min-w-0">
        <div class="font-bold text-[var(--lm-text)] flex items-center gap-1.5">
          <Sparkles class="w-4 h-4 text-[var(--lm-accent)]" />
          <span>快速启用 DeepSeek AI 辅助（3 步完成）</span>
        </div>
        <div class="text-[var(--lm-text-secondary)]">
          ① 在下方点击 DeepSeek「编辑」填入 API Key（服务端 AES-256-GCM 加密存储） → ② 点击「测试连接」验证 → ③ 点击右上角「开启 AI 辅助」
        </div>
      </div>
      <button
        v-if="!hasAnyConfiguredKey && overview.providers[0]"
        @click="activeTab = 'providers'; openEditProvider(overview.providers[0])"
        class="px-3.5 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white font-semibold shrink-0 cursor-pointer"
      >
        立即填入 DeepSeek Key
      </button>
    </div>

    <!-- Navigation Tabs -->
    <div class="flex items-center gap-1.5 overflow-x-auto pb-1 no-scrollbar border-b border-[var(--lm-border)]">
      <button
        @click="activeTab = 'providers'"
        class="px-3.5 py-2 rounded-t-xl text-xs font-semibold flex items-center gap-1.5 shrink-0 cursor-pointer border-b-2 transition-colors"
        :class="
          activeTab === 'providers'
            ? 'border-[var(--lm-accent)] text-[var(--lm-accent)] bg-[var(--lm-surface)]'
            : 'border-transparent text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)]'
        "
      >
        <Cpu class="w-3.5 h-3.5" /> 模型提供商
      </button>
      <button
        @click="activeTab = 'routes'"
        class="px-3.5 py-2 rounded-t-xl text-xs font-semibold flex items-center gap-1.5 shrink-0 cursor-pointer border-b-2 transition-colors"
        :class="
          activeTab === 'routes'
            ? 'border-[var(--lm-accent)] text-[var(--lm-accent)] bg-[var(--lm-surface)]'
            : 'border-transparent text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)]'
        "
      >
        <Route class="w-3.5 h-3.5" /> 任务路由与测试
      </button>
      <button
        @click="activeTab = 'usage'"
        class="px-3.5 py-2 rounded-t-xl text-xs font-semibold flex items-center gap-1.5 shrink-0 cursor-pointer border-b-2 transition-colors"
        :class="
          activeTab === 'usage'
            ? 'border-[var(--lm-accent)] text-[var(--lm-accent)] bg-[var(--lm-surface)]'
            : 'border-transparent text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)]'
        "
      >
        <Activity class="w-3.5 h-3.5" /> 用量、限额与日志
      </button>
      <button
        v-if="store.isMultiUserMode && store.isServerAdmin"
        @click="activeTab = 'users'"
        class="px-3.5 py-2 rounded-t-xl text-xs font-semibold flex items-center gap-1.5 shrink-0 cursor-pointer border-b-2 transition-colors"
        :class="
          activeTab === 'users'
            ? 'border-[var(--lm-accent)] text-[var(--lm-accent)] bg-[var(--lm-surface)]'
            : 'border-transparent text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)]'
        "
      >
        <Users class="w-3.5 h-3.5" /> 成员与邀请码
      </button>
      <button
        @click="activeTab = 'system'"
        class="px-3.5 py-2 rounded-t-xl text-xs font-semibold flex items-center gap-1.5 shrink-0 cursor-pointer border-b-2 transition-colors"
        :class="
          activeTab === 'system'
            ? 'border-[var(--lm-accent)] text-[var(--lm-accent)] bg-[var(--lm-surface)]'
            : 'border-transparent text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)]'
        "
      >
        <Settings2 class="w-3.5 h-3.5" /> 系统配置
      </button>
    </div>

    <!-- ==================== TAB 1: MODEL PROVIDERS ==================== -->
    <div v-if="activeTab === 'providers'" class="space-y-4">
      <!-- Quick Presets Bar -->
      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div class="text-sm font-bold text-[var(--lm-text)]">快速添加模型提供商</div>
            <div class="text-xs text-[var(--lm-text-secondary)]">
              支持所有 OpenAI `/chat/completions` 兼容接口，API Key 在服务端经 AES-256-GCM 加密后存储，永不回传明文
            </div>
          </div>
          <button
            @click="openCreateProvider('custom')"
            class="px-3.5 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
          >
            <Plus class="w-3.5 h-3.5" /> 自定义提供商
          </button>
        </div>

        <div class="flex flex-wrap gap-2">
          <button
            v-for="preset in PROVIDER_PRESETS"
            :key="preset.id"
            @click="openCreateProvider(preset.id)"
            class="px-3 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs text-[var(--lm-text)] flex items-center gap-1.5 cursor-pointer transition-colors"
            :title="preset.hint"
          >
            <Plus class="w-3 h-3 text-[var(--lm-accent)]" />
            <span>{{ preset.label }}</span>
          </button>
        </div>
      </div>

      <!-- Create / Edit Provider Form -->
      <div
        v-if="showProviderForm"
        class="p-4 md:p-5 rounded-2xl bg-[var(--lm-surface)] border-2 border-[var(--lm-accent)]/60 space-y-4 shadow-sm"
      >
        <div class="flex items-center justify-between">
          <div class="text-sm font-bold text-[var(--lm-text)]">
            {{ editingProviderId ? "编辑模型提供商" : "新增模型提供商" }}
          </div>
          <button
            @click="showProviderForm = false"
            class="p-1 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <div class="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">预设类型</span>
            <select
              :value="providerForm.preset"
              @change="applyPresetToForm(($event.target as HTMLSelectElement).value)"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            >
              <option v-for="p in PROVIDER_PRESETS" :key="p.id" :value="p.id">
                {{ p.label }} — {{ p.hint }}
              </option>
            </select>
          </label>

          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">显示名称</span>
            <input
              v-model="providerForm.name"
              type="text"
              placeholder="例如：DeepSeek"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
          </label>

          <label class="space-y-1 md:col-span-2">
            <span class="text-[var(--lm-text-secondary)]">Base URL（自动补全 /v1/chat/completions）</span>
            <input
              v-model="providerForm.base_url"
              type="text"
              placeholder="https://api.deepseek.com"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none focus:border-[var(--lm-accent)]"
            />
          </label>

          <div class="space-y-1 md:col-span-2">
            <div class="flex items-center justify-between">
              <span class="text-[var(--lm-text-secondary)]">
                API Key
                <span v-if="editingKeySource === 'env'" class="text-sky-500 font-medium">
                  （当前由环境变量提供，优先生效）
                </span>
                <span v-else-if="editingHasKey" class="text-emerald-500 font-medium">
                  （已加密保存，留空表示不修改）
                </span>
              </span>
              <label
                v-if="editingHasKey && editingKeySource === 'db'"
                class="flex items-center gap-1 text-[11px] text-rose-500 cursor-pointer"
              >
                <input type="checkbox" v-model="providerForm.clear_api_key" class="accent-rose-500" />
                清除已存密钥
              </label>
            </div>
            <div class="relative flex items-center">
              <input
                v-model="providerForm.api_key"
                type="text"
                :disabled="providerForm.clear_api_key"
                :placeholder="
                  editingHasKey
                    ? '留空保持原有密钥不变；输入新密钥将覆盖更新'
                    : providerForm.preset === 'ollama'
                      ? '本地 Ollama 可留空'
                      : '输入 sk-... 密钥'
                "
                autocomplete="off"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                data-lpignore="true"
                data-1p-ignore="true"
                @copy="(e) => { if (!showApiKeyText) e.preventDefault(); }"
                @cut="(e) => { if (!showApiKeyText) e.preventDefault(); }"
                class="w-full pr-10 px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none focus:border-[var(--lm-accent)] disabled:opacity-50"
                :class="{ 'lm-secret-mask': !showApiKeyText }"
              />
              <button
                type="button"
                @click="showApiKeyText = !showApiKeyText"
                class="absolute right-2.5 p-1 text-[var(--lm-text-muted)] hover:text-[var(--lm-text)] cursor-pointer"
              >
                <EyeOff v-if="showApiKeyText" class="w-4 h-4" />
                <Eye v-else class="w-4 h-4" />
              </button>
            </div>
          </div>

          <div class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">默认模型</span>
            <input
              v-model="providerForm.default_model"
              type="text"
              placeholder="deepseek-chat"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none focus:border-[var(--lm-accent)]"
            />
            <div v-if="currentPresetModels.length" class="flex flex-wrap gap-1 pt-1">
              <button
                v-for="m in currentPresetModels"
                :key="m"
                type="button"
                @click="providerForm.default_model = m"
                class="px-2 py-0.5 rounded-md text-[10px] font-mono border cursor-pointer"
                :class="
                  providerForm.default_model === m
                    ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]'
                    : 'border-[var(--lm-border)] text-[var(--lm-text-secondary)] hover:border-[var(--lm-accent)]'
                "
              >
                {{ m }}
              </button>
            </div>
          </div>

          <div class="grid grid-cols-2 gap-2.5">
            <label class="space-y-1">
              <span class="text-[var(--lm-text-secondary)]">超时（秒）</span>
              <input
                v-model.number="providerForm.timeout_secs"
                type="number"
                min="3"
                max="120"
                class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
              />
            </label>
            <label class="space-y-1">
              <span class="text-[var(--lm-text-secondary)]">环境变量兜底（可选）</span>
              <input
                v-model="providerForm.env_var_name"
                type="text"
                placeholder="LEMUSIC_DEEPSEEK_KEY"
                class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
              />
            </label>
          </div>
        </div>

        <label class="flex items-center gap-2 text-xs text-[var(--lm-text)] cursor-pointer w-fit">
          <input type="checkbox" v-model="providerForm.enabled" class="accent-[var(--lm-accent)]" />
          启用该提供商
        </label>

        <!-- Form inline test feedback -->
        <div
          v-if="formTestResult"
          class="p-3 rounded-xl text-xs border flex items-start gap-2"
          :class="
            formTestResult.ok
              ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-600 dark:text-emerald-400'
              : 'bg-rose-500/10 border-rose-500/30 text-rose-500'
          "
        >
          <CheckCircle2 v-if="formTestResult.ok" class="w-4 h-4 shrink-0 mt-0.5" />
          <AlertTriangle v-else class="w-4 h-4 shrink-0 mt-0.5" />
          <div class="min-w-0">
            <div class="font-semibold">
              {{
                formTestResult.ok
                  ? `连接成功 · ${formTestResult.latency_ms}ms · 模型 ${formTestResult.model}`
                  : `连接失败（${formTestResult.latency_ms}ms）`
              }}
            </div>
            <div class="opacity-85 break-all mt-0.5">
              {{ formTestResult.ok ? `回复预览：${formTestResult.reply_preview}` : formTestResult.error }}
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-end gap-2 pt-1">
          <button
            type="button"
            @click="testFormProvider"
            :disabled="formTestBusy"
            class="px-3.5 py-2 rounded-xl border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs font-medium flex items-center gap-1.5 cursor-pointer text-[var(--lm-text)] disabled:opacity-60"
          >
            <Zap class="w-3.5 h-3.5 text-amber-500" />
            {{ formTestBusy ? "正在测试..." : "测试连接" }}
          </button>
          <button
            type="button"
            @click="showProviderForm = false"
            class="px-3.5 py-2 rounded-xl text-xs text-[var(--lm-text-secondary)] hover:bg-[var(--lm-surface-hover)] cursor-pointer"
          >
            取消
          </button>
          <button
            type="button"
            @click="saveProvider"
            :disabled="savingProvider"
            class="px-4 py-2 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer disabled:opacity-60"
          >
            {{ savingProvider ? "保存中..." : "保存提供商" }}
          </button>
        </div>
      </div>

      <!-- Saved Providers List -->
      <div class="space-y-3">
        <div
          v-for="p in overview?.providers ?? []"
          :key="p.id"
          class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-2.5"
          :class="{ 'opacity-65': !p.enabled }"
        >
          <div class="flex flex-wrap items-start justify-between gap-3">
            <div class="space-y-1 min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-sm font-bold text-[var(--lm-text)]">{{ p.name }}</span>
                <span class="px-2 py-0.5 rounded-md bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[10px] font-mono text-[var(--lm-text-secondary)]">
                  {{ p.default_model }}
                </span>
                <span
                  v-if="!p.enabled"
                  class="px-2 py-0.5 rounded-full bg-rose-500/15 text-rose-500 text-[10px] font-medium"
                >
                  已停用
                </span>
                <span
                  v-if="p.api_key_source === 'env'"
                  class="px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-500 text-[10px] font-medium"
                >
                  由环境变量 {{ p.env_var_name }} 提供 ({{ p.api_key_masked }})
                </span>
                <span
                  v-else-if="p.api_key_source === 'db'"
                  class="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-500 text-[10px] font-medium"
                >
                  已加密保存 · {{ p.api_key_masked }}
                </span>
                <span
                  v-else-if="p.preset === 'ollama'"
                  class="px-2 py-0.5 rounded-full bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] text-[10px] font-medium"
                >
                  本地免密钥
                </span>
                <span
                  v-else
                  class="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-500 text-[10px] font-medium"
                >
                  尚未配置 API Key
                </span>
              </div>
              <div class="text-xs font-mono text-[var(--lm-text-muted)] truncate">
                {{ p.base_url }} · 超时 {{ p.timeout_secs }}s
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-1.5 shrink-0">
              <button
                @click="testSavedProvider(p)"
                :disabled="testingId === p.id"
                class="px-3 py-1.5 rounded-xl border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs flex items-center gap-1 cursor-pointer text-[var(--lm-text)] disabled:opacity-60"
              >
                <Zap class="w-3.5 h-3.5 text-amber-500" />
                {{ testingId === p.id ? "测试中..." : "测试连接" }}
              </button>
              <button
                @click="openEditProvider(p)"
                class="px-3 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs flex items-center gap-1 cursor-pointer text-[var(--lm-text)]"
              >
                <Pencil class="w-3 h-3" /> 编辑
              </button>
              <button
                @click="deleteProvider(p)"
                class="px-2.5 py-1.5 rounded-xl text-xs text-rose-500 hover:bg-rose-500/10 flex items-center gap-1 cursor-pointer"
              >
                <Trash2 class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <div
            v-if="testResults[p.id]"
            class="px-3 py-2 rounded-xl text-xs flex items-center gap-2"
            :class="
              testResults[p.id].ok
                ? 'bg-emerald-500/10 text-emerald-600 dark:text-emerald-400'
                : 'bg-rose-500/10 text-rose-500'
            "
          >
            <CheckCircle2 v-if="testResults[p.id].ok" class="w-3.5 h-3.5 shrink-0" />
            <AlertTriangle v-else class="w-3.5 h-3.5 shrink-0" />
            <span class="truncate">
              {{
                testResults[p.id].ok
                  ? `连接成功（${testResults[p.id].latency_ms}ms · ${testResults[p.id].model}）：${testResults[p.id].reply_preview}`
                  : `测试失败：${testResults[p.id].error}`
              }}
            </span>
          </div>
        </div>
      </div>
    </div>

    <!-- ==================== TAB 2: TASK ROUTING & PLAYGROUND ==================== -->
    <div v-else-if="activeTab === 'routes'" class="space-y-4">
      <div class="text-xs text-[var(--lm-text-secondary)]">
        所有任务均遵循<strong>「规则优先，AI 兜底」</strong>策略：只有规则置信度低于阈值、或 Top1/Top2 分差过小时才触发 AI；超时或格式异常自动无感回退至规则结果。
      </div>

      <div class="space-y-3">
        <div
          v-for="r in overview?.routes ?? []"
          :key="r.task"
          class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3"
        >
          <template v-if="routeDrafts[r.task]">
            <div class="flex flex-wrap items-start justify-between gap-2">
              <div>
                <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
                  <span>{{ TASK_META[r.task].title }}</span>
                  <code class="text-[11px] font-mono px-1.5 py-0.5 rounded bg-[var(--lm-main-bg)] text-[var(--lm-text-muted)]">
                    {{ r.task }}
                  </code>
                </div>
                <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
                  {{ TASK_META[r.task].desc }}
                </div>
              </div>
              <label class="flex items-center gap-2 text-xs font-medium text-[var(--lm-text)] cursor-pointer shrink-0">
                <input
                  type="checkbox"
                  v-model="routeDrafts[r.task].enabled"
                  class="accent-[var(--lm-accent)]"
                />
                启用该任务
              </label>
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-5 gap-2.5 text-xs">
              <label class="space-y-1">
                <span class="text-[var(--lm-text-secondary)]">绑定提供商</span>
                <select
                  v-model="routeDrafts[r.task].provider_id"
                  class="w-full px-2.5 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
                >
                  <option :value="null">自动选择可用提供商</option>
                  <option v-for="p in overview?.providers ?? []" :key="p.id" :value="p.id">
                    {{ p.name }} ({{ p.default_model }})
                  </option>
                </select>
              </label>

              <label class="space-y-1">
                <span class="text-[var(--lm-text-secondary)]">模型覆盖（留空用默认）</span>
                <input
                  v-model="routeDrafts[r.task].model_override"
                  type="text"
                  placeholder="默认模型"
                  class="w-full px-2.5 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
                />
              </label>

              <label class="space-y-1">
                <span class="text-[var(--lm-text-secondary)]">温度 (0~1)</span>
                <input
                  v-model.number="routeDrafts[r.task].temperature"
                  type="number"
                  step="0.05"
                  min="0"
                  max="1.5"
                  class="w-full px-2.5 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
                />
              </label>

              <label class="space-y-1">
                <span class="text-[var(--lm-text-secondary)]">触发置信度阈值</span>
                <input
                  v-model.number="routeDrafts[r.task].confidence_threshold"
                  type="number"
                  step="0.05"
                  min="0"
                  max="1"
                  class="w-full px-2.5 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
                />
              </label>

              <label v-if="TASK_META[r.task].showGap" class="space-y-1">
                <span class="text-[var(--lm-text-secondary)]">Top1/Top2 分差阈值</span>
                <input
                  v-model.number="routeDrafts[r.task].score_gap_threshold"
                  type="number"
                  step="1"
                  min="0"
                  max="50"
                  class="w-full px-2.5 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
                />
              </label>
              <label v-else class="space-y-1">
                <span class="text-[var(--lm-text-secondary)]">超时覆盖（秒）</span>
                <input
                  v-model.number="routeDrafts[r.task].timeout_secs"
                  type="number"
                  min="3"
                  max="120"
                  placeholder="沿用提供商"
                  class="w-full px-2.5 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
                />
              </label>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
              <button
                type="button"
                @click="expandedPrompts[r.task] = !expandedPrompts[r.task]"
                class="text-xs text-[var(--lm-text-secondary)] hover:text-[var(--lm-accent)] flex items-center gap-1 cursor-pointer"
              >
                <ChevronUp v-if="expandedPrompts[r.task]" class="w-3.5 h-3.5" />
                <ChevronDown v-else class="w-3.5 h-3.5" />
                {{
                  routeDrafts[r.task].custom_prompt
                    ? "编辑自定义 Prompt（已覆盖）"
                    : "查看 / 自定义 System Prompt"
                }}
              </button>

              <button
                @click="saveTaskRoute(r.task)"
                :disabled="savingRouteTask === r.task"
                class="px-3.5 py-1.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer disabled:opacity-60"
              >
                {{ savingRouteTask === r.task ? "保存中..." : "保存配置" }}
              </button>
            </div>

            <div v-if="expandedPrompts[r.task]" class="space-y-2 pt-2 border-t border-[var(--lm-border)] text-xs">
              <div class="flex items-center justify-between">
                <span class="text-[var(--lm-text-secondary)]">自定义 System Prompt（留空则使用内置默认提示词）</span>
                <button
                  type="button"
                  @click="resetTaskPrompt(r.task)"
                  class="text-[var(--lm-accent)] hover:underline cursor-pointer"
                >
                  恢复默认 Prompt
                </button>
              </div>
              <textarea
                v-model="routeDrafts[r.task].custom_prompt"
                rows="4"
                :placeholder="routeDrafts[r.task].default_prompt"
                class="w-full p-2.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono text-[11px] outline-none focus:border-[var(--lm-accent)]"
              />
            </div>
          </template>
        </div>
      </div>

      <!-- Online Playground -->
      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-1.5">
            <Play class="w-4 h-4 text-[var(--lm-accent)]" />
            在线任务试运行（Playground）
          </div>
          <div class="flex flex-wrap gap-1">
            <button
              v-for="r in overview?.routes ?? []"
              :key="r.task"
              @click="loadPlaygroundSample(r.task)"
              class="px-2.5 py-1 rounded-lg text-[11px] cursor-pointer border"
              :class="
                pgTask === r.task
                  ? 'border-[var(--lm-accent)] bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] font-semibold'
                  : 'border-[var(--lm-border)] text-[var(--lm-text-secondary)] hover:border-[var(--lm-accent)]'
              "
            >
              {{ TASK_META[r.task].title }}
            </button>
          </div>
        </div>

        <div class="grid grid-cols-1 md:grid-cols-3 gap-2.5 text-xs">
          <label class="space-y-1 md:col-span-2">
            <span class="text-[var(--lm-text-secondary)]">主要输入（标题 / 歌名 / 搜索词）</span>
            <input
              v-model="pgInput"
              type="text"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
          </label>
          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">UP 主 / 歌手（可选）</span>
            <input
              v-model="pgUploader"
              type="text"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
          </label>
          <label class="space-y-1 md:col-span-3">
            <span class="text-[var(--lm-text-secondary)]">附加信息（简介 / 每行一个候选标题 / 歌词片段，可选）</span>
            <textarea
              v-model="pgExtra"
              rows="2"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
          </label>
        </div>

        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] text-[var(--lm-text-muted)]">
            即使总开关关闭也可以在此试跑，方便上线前验证模型与 Prompt 效果
          </span>
          <button
            @click="runPlayground"
            :disabled="pgBusy"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-60"
          >
            <Sparkles class="w-3.5 h-3.5" />
            {{ pgBusy ? "调用模型中..." : "立即试运行" }}
          </button>
        </div>

        <div
          v-if="pgResult"
          class="p-3 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-xs space-y-1.5"
        >
          <div class="flex items-center justify-between">
            <span :class="pgResult.ok ? 'text-emerald-500 font-semibold' : 'text-rose-500 font-semibold'">
              {{ pgResult.ok ? `调用成功 · ${pgResult.latency_ms}ms` : `调用失败：${pgResult.error}` }}
            </span>
          </div>
          <pre
            v-if="pgResult.ok"
            class="overflow-x-auto text-[11px] font-mono text-[var(--lm-text)] whitespace-pre-wrap"
          >{{ JSON.stringify(pgResult.result_json, null, 2) }}</pre>
        </div>
      </div>
    </div>

    <!-- ==================== TAB 3: USAGE, LIMITS & LOGS ==================== -->
    <div v-else-if="activeTab === 'usage'" class="space-y-4">
      <!-- KPI Cards -->
      <div v-if="overview" class="grid grid-cols-2 lg:grid-cols-4 gap-3">
        <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-2">
          <div class="text-xs text-[var(--lm-text-secondary)]">今日非缓存调用</div>
          <div class="text-lg font-extrabold font-mono text-[var(--lm-text)]">
            {{ overview.stats.today_calls }}
            <span class="text-xs font-normal text-[var(--lm-text-muted)]">/ {{ overview.stats.daily_limit }}</span>
          </div>
          <div class="h-1.5 rounded-full bg-[var(--lm-main-bg)] overflow-hidden">
            <div
              class="h-full rounded-full transition-all"
              :class="quotaRatio >= 90 ? 'bg-rose-500' : 'bg-[var(--lm-accent)]'"
              :style="{ width: `${quotaRatio}%` }"
            />
          </div>
          <div class="text-[11px] text-[var(--lm-text-muted)]">
            成功 {{ overview.stats.today_success }} · 失败 {{ overview.stats.today_failed }}
          </div>
        </div>

        <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-1.5">
          <div class="text-xs text-[var(--lm-text-secondary)]">缓存命中率</div>
          <div class="text-lg font-extrabold font-mono text-sky-500">
            {{ Math.round(overview.stats.cache_hit_rate * 100) }}%
          </div>
          <div class="text-[11px] text-[var(--lm-text-muted)]">
            今日命中 {{ overview.stats.today_cache_hits }} 次 · 共 {{ overview.stats.total_cache_entries }} 条缓存
          </div>
          <button
            @click="clearAiCache(null)"
            :disabled="clearingCache"
            class="mt-1 px-2.5 py-1 rounded-lg border border-[var(--lm-border)] hover:border-rose-500 hover:text-rose-500 text-[11px] cursor-pointer"
          >
            {{ clearingCache ? "清理中..." : "清空 AI 缓存" }}
          </button>
        </div>

        <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-1.5">
          <div class="text-xs text-[var(--lm-text-secondary)]">今日 Token 消耗</div>
          <div class="text-lg font-extrabold font-mono text-[var(--lm-text)]">
            {{ (overview.stats.today_prompt_tokens + overview.stats.today_completion_tokens).toLocaleString() }}
          </div>
          <div class="text-[11px] text-[var(--lm-text-muted)]">
            输入 {{ overview.stats.today_prompt_tokens.toLocaleString() }} · 输出
            {{ overview.stats.today_completion_tokens.toLocaleString() }}
          </div>
        </div>

        <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-1.5">
          <div class="text-xs text-[var(--lm-text-secondary)]">熔断保护状态</div>
          <div
            class="text-base font-extrabold flex items-center gap-1.5"
            :class="overview.stats.circuit_open ? 'text-rose-500' : 'text-emerald-500'"
          >
            <AlertTriangle v-if="overview.stats.circuit_open" class="w-4 h-4" />
            <CheckCircle2 v-else class="w-4 h-4" />
            {{ overview.stats.circuit_open ? "已熔断冷却中" : "运行正常" }}
          </div>
          <div class="text-[11px] text-[var(--lm-text-muted)]">
            连续失败：{{ overview.stats.consecutive_failures }} 次
          </div>
          <button
            v-if="overview.stats.circuit_open || overview.stats.consecutive_failures > 0"
            @click="resetCircuitBreaker"
            class="mt-1 px-2.5 py-1 rounded-lg border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-[11px] flex items-center gap-1 cursor-pointer"
          >
            <RotateCcw class="w-3 h-3" /> 重置熔断
          </button>
        </div>
      </div>

      <!-- Governance & Rate Limit Settings -->
      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-sm font-bold text-[var(--lm-text)]">安全限额与治理策略</div>
          <button
            @click="saveGlobalConfig"
            :disabled="savingGlobal"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer disabled:opacity-60"
          >
            {{ savingGlobal ? "保存中..." : "保存策略" }}
          </button>
        </div>

        <div class="flex flex-wrap gap-5 text-xs">
          <label class="flex items-center gap-2 font-semibold text-[var(--lm-text)] cursor-pointer">
            <input type="checkbox" v-model="globalForm.enabled" class="accent-[var(--lm-accent)]" />
            启用 AI 辅助总开关（默认关闭）
          </label>
          <label
            v-if="store.isMultiUserMode"
            class="flex items-center gap-2 text-[var(--lm-text)] cursor-pointer"
          >
            <input
              type="checkbox"
              v-model="globalForm.allow_member_ai_assist"
              class="accent-[var(--lm-accent)]"
            />
            允许普通成员触发服务端 AI 辅助
          </label>
        </div>

        <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-5 gap-3 text-xs">
          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">每日调用上限</span>
            <input
              v-model.number="globalForm.daily_limit"
              type="number"
              min="1"
              max="100000"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
            />
          </label>
          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">最大并发请求</span>
            <input
              v-model.number="globalForm.max_concurrency"
              type="number"
              min="1"
              max="32"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
            />
          </label>
          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">熔断失败阈值</span>
            <input
              v-model.number="globalForm.circuit_breaker_threshold"
              type="number"
              min="1"
              max="50"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
            />
          </label>
          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">熔断冷却（秒）</span>
            <input
              v-model.number="globalForm.circuit_breaker_cooldown_secs"
              type="number"
              min="10"
              max="86400"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
            />
          </label>
          <label class="space-y-1">
            <span class="text-[var(--lm-text-secondary)]">缓存有效期（小时）</span>
            <input
              v-model.number="globalForm.cache_ttl_hours"
              type="number"
              min="1"
              max="8760"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] font-mono outline-none"
            />
          </label>
        </div>
      </div>

      <!-- Recent Call Logs -->
      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-sm font-bold text-[var(--lm-text)]">近期调用日志（点击行展开输入/输出，方便调 Prompt）</div>
          <div class="flex items-center gap-2 text-xs">
            <select
              v-model="logTaskFilter"
              @change="refreshLogs"
              class="px-2.5 py-1.5 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
            >
              <option value="all">全部任务</option>
              <option v-for="r in overview?.routes ?? []" :key="r.task" :value="r.task">
                {{ TASK_META[r.task].title }}
              </option>
            </select>
            <button
              @click="refreshLogs"
              :disabled="loadingLogs"
              class="px-3 py-1.5 rounded-xl border border-[var(--lm-border)] hover:border-[var(--lm-accent)] flex items-center gap-1 cursor-pointer"
            >
              <RefreshCw class="w-3.5 h-3.5" :class="{ 'animate-spin': loadingLogs }" /> 刷新日志
            </button>
          </div>
        </div>

        <div v-if="logs.length === 0" class="py-6 text-center text-xs text-[var(--lm-text-muted)]">
          暂无 AI 调用记录
        </div>

        <div v-else class="space-y-1.5">
          <div
            v-for="entry in logs"
            :key="entry.id"
            class="rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] overflow-hidden text-xs"
          >
            <button
              type="button"
              @click="expandedLogId = expandedLogId === entry.id ? null : entry.id"
              class="w-full px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-left hover:bg-[var(--lm-surface-hover)] cursor-pointer"
            >
              <div class="flex flex-wrap items-center gap-2 min-w-0">
                <span class="px-2 py-0.5 rounded-md text-[10px] font-semibold" :class="statusBadgeClass(entry.status)">
                  {{ statusLabel(entry.status) }}
                </span>
                <span class="font-semibold text-[var(--lm-text)]">{{ TASK_META[entry.task]?.title ?? entry.task }}</span>
                <span class="font-mono text-[11px] text-[var(--lm-text-muted)]">
                  {{ entry.provider_name }} / {{ entry.model }}
                </span>
              </div>
              <div class="flex items-center gap-3 text-[11px] text-[var(--lm-text-muted)] font-mono shrink-0">
                <span>{{ entry.latency_ms }}ms</span>
                <span v-if="entry.prompt_tokens + entry.completion_tokens > 0">
                  {{ entry.prompt_tokens + entry.completion_tokens }} tok
                </span>
                <span>{{ formatDate(entry.created_at) }}</span>
              </div>
            </button>

            <div
              v-if="expandedLogId === entry.id"
              class="px-3 py-2.5 border-t border-[var(--lm-border)] space-y-2 text-[11px] font-mono bg-[var(--lm-surface)]/40"
            >
              <div v-if="entry.error_message" class="text-rose-500">
                错误：{{ entry.error_message }}
              </div>
              <div>
                <div class="text-[var(--lm-text-muted)] mb-0.5">输入预览：</div>
                <pre class="whitespace-pre-wrap break-all text-[var(--lm-text)]">{{ entry.input_preview || "-" }}</pre>
              </div>
              <div>
                <div class="text-[var(--lm-text-muted)] mb-0.5">输出预览：</div>
                <pre class="whitespace-pre-wrap break-all text-[var(--lm-text)]">{{ entry.output_preview || "-" }}</pre>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- ==================== TAB 4: USERS & INVITES ==================== -->
    <div v-else-if="activeTab === 'users' && store.isMultiUserMode && store.isServerAdmin" class="space-y-5">
      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
            <KeyRound class="w-4 h-4 text-[var(--lm-accent)]" />
            邀请码管理
          </div>
          <span class="text-xs text-[var(--lm-text-muted)]">
            当前注册策略：{{
              sysForm.registration_mode === "open"
                ? "开放自助注册"
                : sysForm.registration_mode === "closed"
                  ? "关闭注册"
                  : "仅邀请码注册"
            }}
          </span>
        </div>

        <div class="flex flex-wrap items-center gap-2 text-xs">
          <input
            v-model="inviteNote"
            type="text"
            placeholder="备注（如：给家人 / 朋友）"
            class="flex-1 min-w-[140px] px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          />
          <select
            v-model.number="inviteMaxUses"
            class="px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          >
            <option :value="1">限用 1 次</option>
            <option :value="5">限用 5 次</option>
            <option :value="0">不限次数</option>
          </select>
          <select
            v-model.number="inviteExpireHours"
            class="px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          >
            <option :value="24">24 小时有效</option>
            <option :value="168">7 天有效</option>
            <option :value="0">长期有效</option>
          </select>
          <button
            @click="createInvite"
            class="px-4 py-2 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white font-semibold cursor-pointer"
          >
            生成邀请码
          </button>
        </div>

        <div v-if="adminInvites.length > 0" class="space-y-1.5">
          <div
            v-for="inv in adminInvites"
            :key="inv.code"
            class="px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] flex flex-wrap items-center justify-between gap-2 text-xs"
            :class="{ 'opacity-50': inv.revoked || isInviteExpired(inv) || (inv.max_uses > 0 && inv.used_count >= inv.max_uses) }"
          >
            <div class="flex flex-wrap items-center gap-2 min-w-0">
              <code class="font-mono font-bold text-[var(--lm-text)]">{{ inv.code }}</code>
              <span v-if="inv.note" class="text-[var(--lm-text-secondary)] truncate max-w-[180px]">{{ inv.note }}</span>
              <span class="text-[11px] text-[var(--lm-text-muted)]">
                已用 {{ inv.used_count }}/{{ inv.max_uses === 0 ? "∞" : inv.max_uses }}
              </span>
              <span v-if="inv.revoked" class="text-[10px] text-rose-500">已撤销</span>
              <span v-else-if="isInviteExpired(inv)" class="text-[10px] text-amber-500">已过期</span>
            </div>
            <div class="flex items-center gap-1.5">
              <button
                v-if="!inv.revoked"
                @click="copyInvite(inv.code)"
                class="px-2.5 py-1 rounded-lg border border-[var(--lm-border)] hover:border-[var(--lm-accent)] flex items-center gap-1 cursor-pointer"
              >
                <Check v-if="copiedCode === inv.code" class="w-3 h-3 text-[var(--lm-accent)]" />
                <Copy v-else class="w-3 h-3" />
                {{ copiedCode === inv.code ? "已复制" : "复制" }}
              </button>
              <button
                v-if="!inv.revoked"
                @click="revokeInvite(inv.code)"
                class="px-2.5 py-1 rounded-lg text-rose-500 hover:bg-rose-500/10 cursor-pointer"
              >
                撤销
              </button>
            </div>
          </div>
        </div>
      </div>

      <!-- Member List -->
      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
            <Users class="w-4 h-4 text-[var(--lm-accent)]" />
            成员账号管理（{{ adminUsers.length }}）
          </div>
          <button
            @click="showNewUserForm = !showNewUserForm"
            class="px-3.5 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
          >
            <Plus class="w-3.5 h-3.5" /> 新建成员
          </button>
        </div>

        <form
          v-if="showNewUserForm"
          @submit.prevent="createAdminUser"
          autocomplete="off"
          class="p-3 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-5 gap-2.5 text-xs"
        >
          <input
            v-model="newUserName"
            type="text"
            autocomplete="off"
            placeholder="用户名（英文/数字）"
            class="px-3 py-2 rounded-lg bg-[var(--lm-surface)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          />
          <input
            v-model="newUserDisplay"
            type="text"
            autocomplete="off"
            placeholder="昵称（可选）"
            class="px-3 py-2 rounded-lg bg-[var(--lm-surface)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          />
          <input
            v-model="newUserPass"
            type="text"
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            data-lpignore="true"
            data-1p-ignore="true"
            placeholder="初始密码（>=6位）"
            @copy.prevent
            @cut.prevent
            class="lm-secret-mask px-3 py-2 rounded-lg bg-[var(--lm-surface)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          />
          <select
            v-model="newUserRole"
            class="px-3 py-2 rounded-lg bg-[var(--lm-surface)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
          >
            <option value="member">普通成员</option>
            <option value="admin">管理员</option>
          </select>
          <button
            type="submit"
            class="px-3 py-2 rounded-lg bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white font-semibold cursor-pointer"
          >
            确认创建
          </button>
        </form>

        <div v-if="loadingUsers && adminUsers.length === 0" class="text-xs text-[var(--lm-text-muted)] py-3">
          正在加载成员列表...
        </div>
        <div v-else class="space-y-2">
          <div
            v-for="u in adminUsers"
            :key="u.id"
            class="p-3 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] space-y-2 text-xs"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2.5 min-w-0">
                <div class="w-8 h-8 rounded-full bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center font-bold shrink-0">
                  <ShieldCheck v-if="u.role === 'admin'" class="w-4 h-4" />
                  <UserIcon v-else class="w-4 h-4" />
                </div>
                <div class="min-w-0">
                  <div class="font-semibold text-[var(--lm-text)] flex flex-wrap items-center gap-1.5">
                    <span>{{ u.display_name }}</span>
                    <span class="font-normal text-[var(--lm-text-muted)]">@{{ u.username }}</span>
                    <span v-if="u.disabled" class="px-1.5 py-0.5 rounded bg-rose-500/15 text-rose-500 text-[10px]">
                      已禁用
                    </span>
                    <span
                      v-else-if="u.id === store.currentUser?.id"
                      class="px-1.5 py-0.5 rounded bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] text-[10px]"
                    >
                      当前账号
                    </span>
                  </div>
                  <div class="text-[11px] text-[var(--lm-text-muted)]">
                    {{ u.role === "admin" ? "管理员" : "成员" }} · 最近登录：{{ formatDate(u.last_login_at) }}
                  </div>
                </div>
              </div>

              <div class="flex flex-wrap items-center gap-1.5">
                <button
                  @click="resetTargetId = resetTargetId === u.id ? null : u.id; resetPasswordVal = ''"
                  class="px-2.5 py-1 rounded-lg border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer"
                >
                  重置密码
                </button>
                <button
                  v-if="u.id !== store.currentUser?.id"
                  @click="toggleUserRole(u)"
                  class="px-2.5 py-1 rounded-lg border border-[var(--lm-border)] hover:border-[var(--lm-accent)] cursor-pointer"
                >
                  {{ u.role === "admin" ? "降为成员" : "设为管理员" }}
                </button>
                <button
                  v-if="u.id !== store.currentUser?.id"
                  @click="toggleDisableUser(u)"
                  class="px-2.5 py-1 rounded-lg border border-[var(--lm-border)] flex items-center gap-1 cursor-pointer"
                  :class="u.disabled ? 'text-[var(--lm-accent)] hover:border-[var(--lm-accent)]' : 'text-amber-500 hover:border-amber-500'"
                >
                  <CheckCircle2 v-if="u.disabled" class="w-3 h-3" />
                  <Ban v-else class="w-3 h-3" />
                  {{ u.disabled ? "启用" : "禁用" }}
                </button>
                <button
                  v-if="u.id !== store.currentUser?.id"
                  @click="deleteUser(u)"
                  class="px-2.5 py-1 rounded-lg text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                >
                  删除
                </button>
              </div>
            </div>

            <form
              v-if="resetTargetId === u.id"
              @submit.prevent="submitResetUserPassword(u)"
              autocomplete="off"
              class="pt-2 border-t border-[var(--lm-border)] flex items-center gap-2"
            >
              <input
                v-model="resetPasswordVal"
                type="text"
                autocomplete="off"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                data-lpignore="true"
                data-1p-ignore="true"
                placeholder="输入新的登录密码（至少 6 位）"
                @copy.prevent
                @cut.prevent
                class="lm-secret-mask flex-1 px-3 py-1.5 rounded-lg bg-[var(--lm-surface)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none"
              />
              <button
                type="submit"
                class="px-3 py-1.5 rounded-lg bg-[var(--lm-accent)] text-white font-semibold cursor-pointer"
              >
                确认重置
              </button>
            </form>
          </div>
        </div>
      </div>
    </div>

    <!-- ==================== TAB 5: SYSTEM SETTINGS ==================== -->
    <div v-else-if="activeTab === 'system'" class="space-y-4">
      <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-4">
        <div class="flex items-center justify-between">
          <div class="text-sm font-bold text-[var(--lm-text)]">站点与功能开关</div>
          <button
            @click="saveSystemConfig"
            :disabled="savingSys"
            class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer disabled:opacity-60"
          >
            {{ savingSys ? "保存中..." : "保存系统配置" }}
          </button>
        </div>

        <div class="grid grid-cols-1 md:grid-cols-2 gap-4 text-xs">
          <label v-if="store.isMultiUserMode" class="space-y-1.5">
            <span class="font-semibold text-[var(--lm-text)]">新用户注册策略（即时生效）</span>
            <select
              v-model="sysForm.registration_mode"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            >
              <option value="invite_only">仅邀请码注册（推荐，防陌生人注册）</option>
              <option value="open">开放自助注册</option>
              <option value="closed">关闭自助注册（仅管理员手动建号）</option>
            </select>
          </label>

          <div class="space-y-2">
            <div class="font-semibold text-[var(--lm-text)]">AI 能力开关</div>
            <label class="flex items-center gap-2 text-[var(--lm-text)] cursor-pointer">
              <input type="checkbox" v-model="sysForm.ai_enabled" class="accent-[var(--lm-accent)]" />
              启用全局 AI 辅助识别与搜索增强
            </label>
            <label
              v-if="store.isMultiUserMode"
              class="flex items-center gap-2 text-[var(--lm-text)] cursor-pointer"
            >
              <input
                type="checkbox"
                v-model="sysForm.allow_member_ai_assist"
                class="accent-[var(--lm-accent)]"
              />
              允许普通成员共享服务端 AI 辅助配额
            </label>
          </div>

          <label v-if="store.isMultiUserMode" class="space-y-1.5 md:col-span-2">
            <span class="font-semibold text-[var(--lm-text)]">站点公告（可选，非空时在页面顶部展示）</span>
            <input
              v-model="sysForm.site_notice"
              type="text"
              maxlength="500"
              placeholder="例如：欢迎使用家庭共享音乐站，已开启 DeepSeek 智能歌名清洗与自然语言找歌"
              class="w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
          </label>
        </div>
      </div>

      <!-- Shared Audio Cache & Runtime Diagnostics -->
      <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
        <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3 text-xs">
          <div class="flex items-center justify-between">
            <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-1.5">
              <HardDrive class="w-4 h-4 text-[var(--lm-accent)]" />
              {{ store.isMultiUserMode ? "共享音频磁盘缓存" : "本机音频磁盘缓存" }}
            </div>
            <button
              @click="clearSharedAudioCache"
              class="px-3 py-1 rounded-lg text-rose-500 border border-rose-500/30 hover:bg-rose-500/10 cursor-pointer"
            >
              清空音频缓存
            </button>
          </div>
          <div v-if="store.cacheStats" class="space-y-1 text-[var(--lm-text-secondary)]">
            <div>
              已缓存 <strong>{{ store.cacheStats.entry_count }}</strong> 个音轨 · 共
              <strong>{{ formatBytes(store.cacheStats.total_bytes) }}</strong>
            </div>
            <div class="font-mono text-[11px] text-[var(--lm-text-muted)] break-all">
              目录：{{ store.cacheStats.cache_dir }}
            </div>
          </div>
        </div>

        <div class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-2 text-xs">
          <div class="text-sm font-bold text-[var(--lm-text)]">服务运行信息</div>
          <div class="grid grid-cols-2 gap-y-1.5 text-[var(--lm-text-secondary)]">
            <span>核心版本</span>
            <span class="font-mono text-[var(--lm-text)]">v{{ sysConfig?.server_version || "0.1.2" }}</span>
            <span>认证模式</span>
            <span class="font-mono text-[var(--lm-text)]">{{ sysConfig?.auth_mode || "local" }}</span>
            <span>已注册账号数</span>
            <span class="font-mono text-[var(--lm-text)]">{{ sysConfig?.user_count ?? 1 }}</span>
            <span>密钥安全</span>
            <span class="text-emerald-500 font-medium">AES-256-GCM 加密存储</span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
