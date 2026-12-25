<script setup lang="ts">
import { onMounted, ref, watch } from "vue";
import {
  Sliders,
  HardDrive,
  Download,
  Trash2,
  LogOut,
  Shield,
  ShieldCheck,
  Wifi,
  MonitorSpeaker,
  Smartphone,
  Users,
  KeyRound,
  Copy,
  Check,
  Plus,
  Ban,
  CheckCircle2,
  User as UserIcon,
  Cloud,
  RefreshCw,
} from "lucide-vue-next";
import { getShell, getTransport, useAppStore } from "@lemusic/app-state";
import type { AppSettings, InviteCodeInfo, UserProfile, UserRole } from "@lemusic/core-sdk";
import { formatBytes } from "../utils/format";

const store = useAppStore();
const shell = getShell();
const localSettings = ref<AppSettings | null>(null);
const lanPort = ref(19730);
const lanPassword = ref("");
const lanBusy = ref(false);
const cloudSyncBusy = ref(false);

// Self-service password change
const showPwForm = ref(false);
const curPw = ref("");
const newPw = ref("");
const confirmPw = ref("");
const pwBusy = ref(false);

// Admin panel state
const adminUsers = ref<UserProfile[]>([]);
const adminInvites = ref<InviteCodeInfo[]>([]);
const loadingAdmin = ref(false);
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
  if (store.isMultiUserMode && store.isServerAdmin) {
    await refreshAdminData();
  }
});

watch(
  () => store.settings,
  (next) => {
    if (next) {
      localSettings.value = JSON.parse(JSON.stringify(next));
    }
  }
);

watch(
  () => [store.isMultiUserMode, store.isServerAdmin],
  ([multi, admin]) => {
    if (multi && admin) {
      void refreshAdminData();
    } else {
      adminUsers.value = [];
      adminInvites.value = [];
    }
  }
);

async function triggerCloudSync() {
  cloudSyncBusy.value = true;
  try {
    await store.syncCloudNow();
    if (store.isServerAdmin) {
      await refreshAdminData();
    }
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    cloudSyncBusy.value = false;
  }
}

async function refreshAdminData() {
  const t = getTransport();
  if (!t.adminListUsers || !t.adminListInvites) return;
  loadingAdmin.value = true;
  try {
    const [users, invites] = await Promise.all([t.adminListUsers(), t.adminListInvites()]);
    adminUsers.value = users;
    adminInvites.value = invites;
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    loadingAdmin.value = false;
  }
}

async function submitChangePassword() {
  if (!curPw.value || newPw.value.length < 6) {
    store.pushToast("warning", "请填写当前密码，且新密码不少于 6 位");
    return;
  }
  if (newPw.value !== confirmPw.value) {
    store.pushToast("warning", "两次输入的新密码不一致");
    return;
  }
  pwBusy.value = true;
  try {
    await store.changeAccountPassword(curPw.value, newPw.value);
    curPw.value = "";
    newPw.value = "";
    confirmPw.value = "";
    showPwForm.value = false;
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  } finally {
    pwBusy.value = false;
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
    await refreshAdminData();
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
    await refreshAdminData();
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
    await refreshAdminData();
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
    await refreshAdminData();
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
    await refreshAdminData();
    store.pushToast("info", `已删除账号 ${u.username}`);
  } catch (e) {
    store.pushToast("error", e instanceof Error ? e.message : String(e));
  }
}

function formatDate(ts: number | null): string {
  if (!ts) return "从未登录";
  const d = new Date(ts * 1000);
  return d.toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
}

function isInviteExpired(inv: InviteCodeInfo): boolean {
  if (!inv.expires_at) return false;
  return Date.now() / 1000 > inv.expires_at;
}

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
      store.pushToast("info", "已关闭局域网伴侣服务");
    } else if (shell.startLanServer) {
      store.lanServerStatus = await shell.startLanServer(
        lanPort.value,
        lanPassword.value.trim() || null
      );
      store.pushToast("success", "局域网伴侣服务已启动，手机浏览器可直接访问");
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
    <h2 class="text-lg md:text-xl font-bold text-[var(--lm-text)]">账号、音质与系统设置</h2>

    <!-- Admin Quick Entry Banner -> /admin Console -->
    <div
      v-if="store.canAccessAdmin"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-accent)]/40 flex flex-wrap items-center justify-between gap-4"
    >
      <div class="flex items-center gap-3 min-w-0">
        <div class="w-11 h-11 rounded-full bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center shrink-0">
          <ShieldCheck class="w-5 h-5" />
        </div>
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)]">
            {{ store.isMultiUserMode ? "管理员控制台（AI 模型、任务路由与系统配置）" : "AI 模型与智能辅助配置" }}
          </div>
          <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
            配置 DeepSeek / OpenAI / Ollama API Key（AES-256-GCM 加密存储）、5 大任务路由阈值、用量限额与调用日志
          </div>
        </div>
      </div>
      <button
        @click="store.activeView = 'admin'"
        class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer shrink-0"
      >
        进入管理控制台
      </button>
    </div>

    <!-- Desktop-Only: Connect to Cloud Account Banner (when currently in local offline mode) -->
    <div
      v-if="shell.capabilities.supportsCloudSync && !store.cloudStatus?.connected"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-dashed border-[var(--lm-accent)]/50 flex flex-wrap items-center justify-between gap-4"
    >
      <div class="flex items-center gap-3 min-w-0">
        <div class="w-11 h-11 rounded-full bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center shrink-0">
          <Cloud class="w-5 h-5" />
        </div>
        <div class="min-w-0">
          <div class="text-sm font-bold text-[var(--lm-text)]">连接云端账户（与手机/浏览器共用账户与设置）</div>
          <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
            登录后实时同步歌单、我喜欢、播放历史、EQ/主题设置与音源登录态；音频仍由本机直连播放，不消耗服务器流量
          </div>
        </div>
      </div>
      <button
        @click="store.showCloudModal = true"
        class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer shrink-0"
      >
        连接云端账号
      </button>
    </div>

    <!-- Multi-user Server Account Card (Web or Desktop connected to Cloud) -->
    <div
      v-if="store.isMultiUserMode && store.currentUser"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3"
    >
      <div class="flex flex-wrap items-center justify-between gap-4">
        <div class="flex items-center gap-3 min-w-0">
          <div class="w-11 h-11 rounded-full bg-gradient-to-br from-[#1ECE9A] to-[#0FB580] text-white flex items-center justify-center font-bold text-base shrink-0">
            {{ store.currentUser.display_name.slice(0, 1).toUpperCase() }}
          </div>
          <div class="min-w-0">
            <div class="text-sm font-bold text-[var(--lm-text)] flex flex-wrap items-center gap-2">
              <span>{{ store.currentUser.display_name }}</span>
              <span class="text-xs font-normal text-[var(--lm-text-muted)]">@{{ store.currentUser.username }}</span>
              <span
                class="px-2 py-0.5 rounded-full text-[10px] font-semibold"
                :class="
                  store.currentUser.role === 'admin'
                    ? 'bg-[var(--lm-accent-soft)] text-[var(--lm-accent)]'
                    : 'bg-[var(--lm-main-bg)] text-[var(--lm-text-secondary)] border border-[var(--lm-border)]'
                "
              >
                {{ store.currentUser.role === "admin" ? "管理员" : "成员" }}
              </span>
            </div>
            <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
              <template v-if="store.cloudStatus?.connected && store.cloudStatus.server_url">
                已同步至 <span class="font-mono">{{ store.cloudStatus.server_url }}</span> · 歌单、设置与音源状态实时互通（本机直连播放）
              </template>
              <template v-else>
                个人歌单、收藏、播放记录与推荐模型已独立隔离存储
              </template>
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <button
            v-if="store.cloudStatus?.connected"
            @click="triggerCloudSync"
            :disabled="cloudSyncBusy"
            class="px-3.5 py-1.5 rounded-full border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs flex items-center gap-1.5 cursor-pointer text-[var(--lm-text)] disabled:opacity-60"
          >
            <RefreshCw class="w-3.5 h-3.5" :class="{ 'animate-spin': cloudSyncBusy }" /> 立即同步
          </button>
          <button
            @click="showPwForm = !showPwForm"
            class="px-3.5 py-1.5 rounded-full border border-[var(--lm-border)] hover:border-[var(--lm-accent)] text-xs flex items-center gap-1.5 cursor-pointer text-[var(--lm-text)]"
          >
            <KeyRound class="w-3.5 h-3.5" /> 修改密码
          </button>
          <button
            @click="store.logoutAccount()"
            class="px-3.5 py-1.5 rounded-full border border-[var(--lm-border)] hover:border-rose-500 hover:text-rose-500 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <LogOut class="w-3.5 h-3.5" />
            {{ store.cloudStatus?.connected ? "断开云端" : "退出账号" }}
          </button>
        </div>
      </div>

      <form
        v-if="showPwForm"
        @submit.prevent="submitChangePassword"
        autocomplete="off"
        class="pt-3 border-t border-[var(--lm-border)] grid grid-cols-1 sm:grid-cols-3 gap-2.5 text-xs"
      >
        <input
          v-model="curPw"
          type="text"
          autocomplete="off"
          autocapitalize="off"
          autocorrect="off"
          spellcheck="false"
          data-lpignore="true"
          data-1p-ignore="true"
          placeholder="当前密码"
          @copy.prevent
          @cut.prevent
          class="lm-secret-mask px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
        />
        <input
          v-model="newPw"
          type="text"
          autocomplete="off"
          autocapitalize="off"
          autocorrect="off"
          spellcheck="false"
          data-lpignore="true"
          data-1p-ignore="true"
          placeholder="新密码（至少 6 位）"
          @copy.prevent
          @cut.prevent
          class="lm-secret-mask px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
        />
        <div class="flex gap-2">
          <input
            v-model="confirmPw"
            type="text"
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            data-lpignore="true"
            data-1p-ignore="true"
            placeholder="确认新密码"
            @copy.prevent
            @cut.prevent
            class="lm-secret-mask flex-1 min-w-0 px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          />
          <button
            type="submit"
            :disabled="pwBusy"
            class="px-3.5 py-2 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white font-semibold shrink-0 cursor-pointer disabled:opacity-60"
          >
            保存
          </button>
        </div>
      </form>
    </div>

    <!-- Audio Source Account Card (Per-user isolated binding with default anonymous fallback) -->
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
            <template v-else>音源未绑定（当前使用默认通道）</template>
          </div>
          <div class="text-xs text-[var(--lm-text-secondary)] mt-0.5">
            {{
              store.authState.status === "logged_in"
                ? shell.capabilities.hostKind === "desktop-tauri"
                  ? "凭据已加密保存于本机凭据管理器，已开启高音质与个人收藏夹同步"
                  : "凭据仅归当前账号所有，经 AES-256-GCM 加密保存在服务端，与其他成员完全隔离"
                : "未绑定时可直接使用默认通道播放；扫码绑定个人音源账号可同步收藏夹并解锁更高音质"
            }}
          </div>
        </div>
      </div>

      <button
        v-if="store.authState.status === 'logged_in'"
        @click="store.dispatch({ type: 'logout_bili' })"
        class="px-3.5 py-1.5 rounded-full border border-[var(--lm-border)] hover:border-rose-500 hover:text-rose-500 text-xs flex items-center gap-1 cursor-pointer"
      >
        <LogOut class="w-3.5 h-3.5" /> 解绑音源
      </button>
      <button
        v-else
        @click="store.showQrModal = true"
        class="px-4 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold cursor-pointer"
      >
        扫码绑定音源
      </button>
    </div>

    <!-- Admin-Only: Member & Invite Management -->
    <div
      v-if="store.isMultiUserMode && store.isServerAdmin"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-5"
    >
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
          <Users class="w-4 h-4 text-[var(--lm-accent)]" />
          成员与邀请码管理
        </div>
        <button
          @click="showNewUserForm = !showNewUserForm"
          class="px-3 py-1.5 rounded-full bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-xs font-semibold flex items-center gap-1 cursor-pointer"
        >
          <Plus class="w-3.5 h-3.5" /> 新建成员
        </button>
      </div>

      <!-- Direct create user form -->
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

      <!-- Invite Code Generator -->
      <div class="space-y-2.5">
        <div class="text-xs font-semibold text-[var(--lm-text-secondary)]">邀请码（防陌生人注册）</div>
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

        <div v-if="adminInvites.length > 0" class="space-y-1.5 pt-1">
          <div
            v-for="inv in adminInvites"
            :key="inv.code"
            class="px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] flex flex-wrap items-center justify-between gap-2 text-xs"
            :class="{ 'opacity-50': inv.revoked || isInviteExpired(inv) || (inv.max_uses > 0 && inv.used_count >= inv.max_uses) }"
          >
            <div class="flex flex-wrap items-center gap-2 min-w-0">
              <code class="font-mono font-bold text-[var(--lm-text)]">{{ inv.code }}</code>
              <span v-if="inv.note" class="text-[var(--lm-text-secondary)] truncate max-w-[160px]">{{ inv.note }}</span>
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
      <div class="space-y-2">
        <div class="text-xs font-semibold text-[var(--lm-text-secondary)]">
          已有成员（{{ adminUsers.length }}）
        </div>
        <div v-if="loadingAdmin && adminUsers.length === 0" class="text-xs text-[var(--lm-text-muted)] py-2">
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
                    <span
                      v-if="u.disabled"
                      class="px-1.5 py-0.5 rounded bg-rose-500/15 text-rose-500 text-[10px]"
                    >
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

    <!-- Desktop-Only: Embedded LAN Companion Host -->
    <div
      v-if="shell.capabilities.supportsLanServerHost"
      class="p-4 rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] space-y-3"
    >
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="text-sm font-bold text-[var(--lm-text)] flex items-center gap-2">
          <Wifi class="w-4 h-4 text-[var(--lm-accent)]" />
          局域网伴侣服务（手机 / 平板 / 副机浏览器直连）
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
          {{ store.lanServerStatus?.running ? "停止局域网服务" : "开启局域网服务" }}
        </button>
      </div>
      <p class="text-xs text-[var(--lm-text-secondary)]">
        开启后，同一 Wi-Fi 下的手机或电脑浏览器可直接打开 LeMusic，共享本机曲库与歌单，支持<strong>手机本机流式播放</strong>或<strong>无线遥控本机 WASAPI 音箱</strong>。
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
            type="text"
            v-model="lanPassword"
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            data-lpignore="true"
            data-1p-ignore="true"
            placeholder="建议在公共 Wi-Fi 下设置口令"
            @copy.prevent
            @cut.prevent
            class="lm-secret-mask w-full px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)]"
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

    <!-- Output Playback Mode Switcher -->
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
          {{
            shell.capabilities.hostKind !== "desktop-tauri" && store.isMultiUserMode
              ? "服务端共享音频缓存（所有成员自动复用）"
              : `本地音频磁盘缓存（${store.cacheStats.is_portable ? "便携/容器卷" : "标准模式"}）`
          }}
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
          <Download class="w-3.5 h-3.5" /> 导出我的备份
        </button>
        <button
          v-if="shell.capabilities.hostKind === 'desktop-tauri' || !store.isMultiUserMode || store.isServerAdmin"
          @click="clearCache"
          class="px-3.5 py-2 rounded-xl bg-rose-500/10 text-rose-500 hover:bg-rose-500/20 text-xs flex items-center gap-1.5 cursor-pointer"
        >
          <Trash2 class="w-3.5 h-3.5" /> 清空音频缓存
        </button>
      </div>
    </div>
  </div>
</template>
