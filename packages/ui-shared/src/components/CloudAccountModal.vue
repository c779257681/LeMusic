<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { Cloud, Eye, EyeOff, KeyRound, ShieldCheck, UserPlus, X, RefreshCw } from "lucide-vue-next";
import { useAppStore } from "@lemusic/app-state";
import type { ServerHealth } from "@lemusic/core-sdk";

const LAST_URL_KEY = "lemusic_last_cloud_url_v1";
const ALLOW_AUTOFILL_KEY = "lemusic_allow_browser_autofill_v1";

function loadAllowAutofill(): boolean {
  if (typeof localStorage === "undefined") return false;
  return localStorage.getItem(ALLOW_AUTOFILL_KEY) === "1";
}

const store = useAppStore();

const serverUrl = ref("");
const probedUrl = ref("");
const probedHealth = ref<ServerHealth | null>(null);
const activeTab = ref<"login" | "register">("login");
const allowBrowserAutofill = ref<boolean>(loadAllowAutofill());
const showPassword = ref(false);

const username = ref("");
const displayName = ref("");
const password = ref("");
const confirmPassword = ref("");
const inviteCode = ref("");
const setupPassword = ref("");

const probing = ref(false);
const submitting = ref(false);
const errorMsg = ref("");

const needsSetup = computed(() => Boolean(probedHealth.value?.needs_setup));
const setupRequiresPassword = computed(() => Boolean(probedHealth.value?.setup_requires_password));
const registrationMode = computed(() => probedHealth.value?.registration_mode ?? "invite_only");
const canRegister = computed(() => registrationMode.value !== "closed");

const secretInputType = computed(() =>
  showPassword.value ? "text" : allowBrowserAutofill.value ? "password" : "text"
);
const useSecretMask = computed(() => !showPassword.value && !allowBrowserAutofill.value);

function blockMaskedCopy(e: ClipboardEvent) {
  if (!showPassword.value) {
    e.preventDefault();
  }
}

watch(allowBrowserAutofill, (val) => {
  if (typeof localStorage !== "undefined") {
    localStorage.setItem(ALLOW_AUTOFILL_KEY, val ? "1" : "0");
  }
});

watch(
  () => store.showCloudModal,
  (open) => {
    if (!open) return;
    errorMsg.value = "";
    showPassword.value = false;
    allowBrowserAutofill.value = loadAllowAutofill();
    const saved =
      store.cloudStatus?.server_url ||
      (typeof localStorage !== "undefined" ? localStorage.getItem(LAST_URL_KEY) : "") ||
      "";
    if (!serverUrl.value && saved) {
      serverUrl.value = saved;
    }
  }
);

watch(activeTab, () => {
  errorMsg.value = "";
  showPassword.value = false;
});

async function probe() {
  errorMsg.value = "";
  const raw = serverUrl.value.trim();
  if (!raw) {
    errorMsg.value = "请输入服务器地址（例如 http://118.190.132.242）";
    return;
  }
  probing.value = true;
  try {
    const res = await store.probeCloudServer(raw);
    if (res.health.auth_mode !== "accounts") {
      errorMsg.value = "该服务器未开启多账户模式，请升级服务端并保持 LEMUSIC_AUTH_MODE=accounts";
      probedHealth.value = null;
      return;
    }
    probedUrl.value = res.normalizedUrl;
    serverUrl.value = res.normalizedUrl;
    probedHealth.value = res.health;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(LAST_URL_KEY, res.normalizedUrl);
    }
  } catch (e) {
    probedHealth.value = null;
    errorMsg.value = e instanceof Error ? e.message : String(e);
  } finally {
    probing.value = false;
  }
}

async function submitLogin() {
  errorMsg.value = "";
  if (!username.value.trim() || !password.value) {
    errorMsg.value = "请输入用户名和密码";
    return;
  }
  submitting.value = true;
  try {
    await store.connectCloudLogin(probedUrl.value, username.value.trim(), password.value);
    password.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : String(e);
  } finally {
    submitting.value = false;
  }
}

async function submitSetup() {
  errorMsg.value = "";
  if (!username.value.trim()) {
    errorMsg.value = "请输入管理员用户名";
    return;
  }
  if (password.value.length < 6) {
    errorMsg.value = "密码长度至少需要 6 位";
    return;
  }
  if (password.value !== confirmPassword.value) {
    errorMsg.value = "两次输入的密码不一致";
    return;
  }
  if (setupRequiresPassword.value && !setupPassword.value.trim()) {
    errorMsg.value = "请输入服务器部署口令";
    return;
  }
  submitting.value = true;
  try {
    await store.connectCloudSetup({
      serverUrl: probedUrl.value,
      username: username.value.trim(),
      display_name: displayName.value.trim() || undefined,
      password: password.value,
      setup_password: setupRequiresPassword.value ? setupPassword.value : undefined,
    });
    password.value = "";
    confirmPassword.value = "";
    setupPassword.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : String(e);
  } finally {
    submitting.value = false;
  }
}

async function submitRegister() {
  errorMsg.value = "";
  if (!username.value.trim()) {
    errorMsg.value = "请输入用户名";
    return;
  }
  if (password.value.length < 6) {
    errorMsg.value = "密码长度至少需要 6 位";
    return;
  }
  if (password.value !== confirmPassword.value) {
    errorMsg.value = "两次输入的密码不一致";
    return;
  }
  if (registrationMode.value === "invite_only" && !inviteCode.value.trim()) {
    errorMsg.value = "请输入管理员提供的邀请码";
    return;
  }
  submitting.value = true;
  try {
    await store.connectCloudRegister({
      serverUrl: probedUrl.value,
      username: username.value.trim(),
      display_name: displayName.value.trim() || undefined,
      password: password.value,
      invite_code: inviteCode.value.trim() || undefined,
    });
    password.value = "";
    confirmPassword.value = "";
    inviteCode.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : String(e);
  } finally {
    submitting.value = false;
  }
}

function resetProbe() {
  probedHealth.value = null;
  errorMsg.value = "";
}
</script>

<template>
  <div
    v-if="store.showCloudModal"
    class="fixed inset-0 z-50 bg-black/50 backdrop-blur-sm flex items-center justify-center p-4 overflow-y-auto"
    @click.self="store.showCloudModal = false"
  >
    <div class="w-full max-w-md rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] p-6 space-y-4 shadow-2xl">
      <div class="flex items-start justify-between gap-3">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center shrink-0">
            <Cloud class="w-5 h-5" />
          </div>
          <div>
            <h2 class="text-base font-bold text-[var(--lm-text)]">连接云端账户</h2>
            <p class="text-xs text-[var(--lm-text-secondary)]">
              与手机及浏览器共用歌单、设置、推荐与音源登录态
            </p>
          </div>
        </div>
        <button
          @click="store.showCloudModal = false"
          class="p-1.5 rounded-lg hover:bg-[var(--lm-surface-hover)] text-[var(--lm-text-secondary)] cursor-pointer"
          title="关闭"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <!-- Step 1: Server URL -->
      <form v-if="!probedHealth" @submit.prevent="probe" autocomplete="off" class="space-y-3">
        <label class="block space-y-1.5">
          <span class="text-xs font-medium text-[var(--lm-text-secondary)]">LeMusic 服务器地址</span>
          <input
            v-model="serverUrl"
            type="text"
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            placeholder="例如：http://118.190.132.242 或 https://music.example.com"
            class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          />
        </label>

        <p class="text-[11px] text-[var(--lm-text-muted)] leading-relaxed">
          连接后，歌单、播放记录、主题与均衡器等设置实时同步；音频仍由桌面端本地直连拉流并通过本机声卡播放，不消耗服务器流量。
        </p>

        <p v-if="errorMsg" class="text-xs text-rose-500">{{ errorMsg }}</p>

        <button
          type="submit"
          :disabled="probing"
          class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60 flex items-center justify-center gap-2"
        >
          <RefreshCw v-if="probing" class="w-4 h-4 animate-spin" />
          <span>{{ probing ? "正在连接服务器..." : "下一步：检测并连接" }}</span>
        </button>
      </form>

      <!-- Step 2: Account Auth -->
      <div v-else class="space-y-4">
        <div class="px-3 py-2 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] flex items-center justify-between gap-2 text-xs">
          <span class="font-mono text-[var(--lm-text)] truncate">{{ probedUrl }}</span>
          <button
            type="button"
            @click="resetProbe"
            class="text-[var(--lm-accent)] hover:underline shrink-0 cursor-pointer"
          >
            更换地址
          </button>
        </div>

        <!-- Step 2A: First-time Admin setup -->
        <form
          v-if="needsSetup"
          @submit.prevent="submitSetup"
          :autocomplete="allowBrowserAutofill ? 'on' : 'off'"
          class="space-y-3"
        >
          <div class="flex items-center gap-2 text-xs font-semibold text-[var(--lm-accent)]">
            <ShieldCheck class="w-4 h-4" />
            该服务器尚未初始化，将创建首个管理员账号
          </div>

          <input
            v-model="username"
            type="text"
            :autocomplete="allowBrowserAutofill ? 'username' : 'off'"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            data-lpignore="true"
            data-1p-ignore="true"
            placeholder="管理员用户名（英文/数字）"
            class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          />
          <input
            v-model="displayName"
            type="text"
            autocomplete="off"
            placeholder="昵称（可选）"
            class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          />
          <div class="grid grid-cols-2 gap-2.5">
            <input
              v-model="password"
              :type="secretInputType"
              :autocomplete="allowBrowserAutofill ? 'new-password' : 'off'"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              data-lpignore="true"
              data-1p-ignore="true"
              placeholder="设置密码（>=6位）"
              @copy="blockMaskedCopy"
              @cut="blockMaskedCopy"
              class="px-3 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
              :class="{ 'lm-secret-mask': useSecretMask }"
            />
            <input
              v-model="confirmPassword"
              :type="secretInputType"
              :autocomplete="allowBrowserAutofill ? 'new-password' : 'off'"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              data-lpignore="true"
              data-1p-ignore="true"
              placeholder="确认密码"
              @copy="blockMaskedCopy"
              @cut="blockMaskedCopy"
              class="px-3 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
              :class="{ 'lm-secret-mask': useSecretMask }"
            />
          </div>
          <input
            v-if="setupRequiresPassword"
            v-model="setupPassword"
            :type="secretInputType"
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            data-lpignore="true"
            data-1p-ignore="true"
            placeholder="服务器部署口令（.env 中的 LEMUSIC_ACCESS_PASSWORD）"
            @copy="blockMaskedCopy"
            @cut="blockMaskedCopy"
            class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            :class="{ 'lm-secret-mask': useSecretMask }"
          />

          <p v-if="errorMsg" class="text-xs text-rose-500">{{ errorMsg }}</p>

          <button
            type="submit"
            :disabled="submitting"
            class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
          >
            {{ submitting ? "正在初始化..." : "创建管理员并连接" }}
          </button>
        </form>

        <!-- Step 2B: Login / Register -->
        <div v-else class="space-y-3">
          <div
            v-if="canRegister"
            class="grid grid-cols-2 p-1 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-xs font-medium"
          >
            <button
              type="button"
              @click="activeTab = 'login'"
              class="py-1.5 rounded-lg flex items-center justify-center gap-1.5 cursor-pointer"
              :class="
                activeTab === 'login'
                  ? 'bg-[var(--lm-surface)] text-[var(--lm-text)] shadow-sm font-semibold'
                  : 'text-[var(--lm-text-secondary)]'
              "
            >
              <KeyRound class="w-3.5 h-3.5" /> 登录已有账号
            </button>
            <button
              type="button"
              @click="activeTab = 'register'"
              class="py-1.5 rounded-lg flex items-center justify-center gap-1.5 cursor-pointer"
              :class="
                activeTab === 'register'
                  ? 'bg-[var(--lm-surface)] text-[var(--lm-text)] shadow-sm font-semibold'
                  : 'text-[var(--lm-text-secondary)]'
              "
            >
              <UserPlus class="w-3.5 h-3.5" />
              {{ registrationMode === "invite_only" ? "邀请码注册" : "注册新账号" }}
            </button>
          </div>

          <form
            v-if="activeTab === 'login' || !canRegister"
            @submit.prevent="submitLogin"
            :autocomplete="allowBrowserAutofill ? 'on' : 'off'"
            class="space-y-3"
          >
            <input
              v-model="username"
              type="text"
              :autocomplete="allowBrowserAutofill ? 'username' : 'off'"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              data-lpignore="true"
              data-1p-ignore="true"
              placeholder="用户名"
              class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
            <div class="relative flex items-center">
              <input
                v-model="password"
                :type="secretInputType"
                :autocomplete="allowBrowserAutofill ? 'current-password' : 'off'"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                data-lpignore="true"
                data-1p-ignore="true"
                placeholder="密码"
                @copy="blockMaskedCopy"
                @cut="blockMaskedCopy"
                class="w-full pr-10 px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
                :class="{ 'lm-secret-mask': useSecretMask }"
              />
              <button
                type="button"
                @click="showPassword = !showPassword"
                class="absolute right-2.5 p-1 text-[var(--lm-text-muted)] hover:text-[var(--lm-text)] cursor-pointer"
                :title="showPassword ? '隐藏密码' : '显示密码'"
              >
                <EyeOff v-if="showPassword" class="w-4 h-4" />
                <Eye v-else class="w-4 h-4" />
              </button>
            </div>
            <label class="flex items-center gap-2 text-[11px] text-[var(--lm-text-muted)] cursor-pointer select-none">
              <input type="checkbox" v-model="allowBrowserAutofill" class="accent-[var(--lm-accent)]" />
              <span>允许浏览器自动填充密码（关闭可避免唤起 Windows Hello 弹窗）</span>
            </label>
            <p v-if="errorMsg" class="text-xs text-rose-500">{{ errorMsg }}</p>
            <button
              type="submit"
              :disabled="submitting"
              class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
            >
              {{ submitting ? "正在登录并同步..." : "登录并同步账户" }}
            </button>
          </form>

          <form
            v-else
            @submit.prevent="submitRegister"
            :autocomplete="allowBrowserAutofill ? 'on' : 'off'"
            class="space-y-3"
          >
            <input
              v-model="username"
              type="text"
              :autocomplete="allowBrowserAutofill ? 'username' : 'off'"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              data-lpignore="true"
              data-1p-ignore="true"
              placeholder="用户名（2～32 位英文/数字）"
              class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
            <input
              v-model="displayName"
              type="text"
              autocomplete="off"
              placeholder="昵称（可选）"
              class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
            <div class="grid grid-cols-2 gap-2.5">
              <input
                v-model="password"
                :type="secretInputType"
                :autocomplete="allowBrowserAutofill ? 'new-password' : 'off'"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                data-lpignore="true"
                data-1p-ignore="true"
                placeholder="设置密码（>=6位）"
                @copy="blockMaskedCopy"
                @cut="blockMaskedCopy"
                class="px-3 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
                :class="{ 'lm-secret-mask': useSecretMask }"
              />
              <input
                v-model="confirmPassword"
                :type="secretInputType"
                :autocomplete="allowBrowserAutofill ? 'new-password' : 'off'"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                data-lpignore="true"
                data-1p-ignore="true"
                placeholder="确认密码"
                @copy="blockMaskedCopy"
                @cut="blockMaskedCopy"
                class="px-3 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
                :class="{ 'lm-secret-mask': useSecretMask }"
              />
            </div>
            <input
              v-if="registrationMode === 'invite_only'"
              v-model="inviteCode"
              type="text"
              autocomplete="off"
              placeholder="邀请码（例如：LM-XXXX-XXXX）"
              class="w-full px-3.5 py-2.5 rounded-xl text-sm font-mono uppercase bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            />
            <p v-if="errorMsg" class="text-xs text-rose-500">{{ errorMsg }}</p>
            <button
              type="submit"
              :disabled="submitting"
              class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
            >
              {{ submitting ? "正在注册并连接..." : "注册并连接" }}
            </button>
          </form>
        </div>
      </div>
    </div>
  </div>
</template>
