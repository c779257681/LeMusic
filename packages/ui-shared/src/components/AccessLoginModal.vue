<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { Eye, EyeOff, KeyRound, Lock, ShieldCheck, UserPlus } from "lucide-vue-next";
import { useAppStore } from "@lemusic/app-state";

const ALLOW_AUTOFILL_KEY = "lemusic_allow_browser_autofill_v1";

function loadAllowAutofill(): boolean {
  if (typeof localStorage === "undefined") return false;
  return localStorage.getItem(ALLOW_AUTOFILL_KEY) === "1";
}

const store = useAppStore();

const mode = computed(() => store.serverHealth?.auth_mode ?? "password");
const needsSetup = computed(() => Boolean(store.serverHealth?.needs_setup));
const setupRequiresPassword = computed(() => Boolean(store.serverHealth?.setup_requires_password));
const registrationMode = computed(() => store.serverHealth?.registration_mode ?? "invite_only");
const canRegister = computed(() => registrationMode.value !== "closed");

const activeTab = ref<"login" | "register">("login");
const allowBrowserAutofill = ref<boolean>(loadAllowAutofill());
const showPassword = ref(false);

// Legacy single-password field
const legacyPassword = ref("");

// Account auth fields
const username = ref("");
const displayName = ref("");
const password = ref("");
const confirmPassword = ref("");
const inviteCode = ref("");
const setupPassword = ref("");

const errorMsg = ref("");
const loading = ref(false);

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
  () => [activeTab.value, store.needsAccessLogin],
  () => {
    errorMsg.value = "";
    showPassword.value = false;
  }
);

async function submitLegacy() {
  if (!legacyPassword.value.trim()) return;
  loading.value = true;
  errorMsg.value = "";
  try {
    await store.loginWithPassword(legacyPassword.value);
    legacyPassword.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : "访问口令验证失败";
  } finally {
    loading.value = false;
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
    errorMsg.value = "请输入服务器部署口令以确认管理员身份";
    return;
  }
  loading.value = true;
  try {
    await store.setupAdminAccount({
      username: username.value.trim(),
      display_name: displayName.value.trim() || undefined,
      password: password.value,
      setup_password: setupRequiresPassword.value ? setupPassword.value : undefined,
    });
    password.value = "";
    confirmPassword.value = "";
    setupPassword.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : "初始化管理员账号失败";
  } finally {
    loading.value = false;
  }
}

async function submitLogin() {
  errorMsg.value = "";
  if (!username.value.trim() || !password.value) {
    errorMsg.value = "请输入用户名和密码";
    return;
  }
  loading.value = true;
  try {
    await store.loginAccount(username.value.trim(), password.value);
    password.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : "登录失败，请检查用户名和密码";
  } finally {
    loading.value = false;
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
  loading.value = true;
  try {
    await store.registerAccount({
      username: username.value.trim(),
      display_name: displayName.value.trim() || undefined,
      password: password.value,
      invite_code: inviteCode.value.trim() || undefined,
    });
    password.value = "";
    confirmPassword.value = "";
    inviteCode.value = "";
  } catch (e) {
    errorMsg.value = e instanceof Error ? e.message : "注册失败";
  } finally {
    loading.value = false;
  }
}
</script>

<template>
  <div
    v-if="store.needsAccessLogin"
    class="fixed inset-0 z-50 bg-[var(--lm-main-bg)]/95 backdrop-blur-md flex items-center justify-center p-4 overflow-y-auto"
  >
    <!-- Mode 1: Legacy / Desktop LAN Companion single access password -->
    <form
      v-if="mode !== 'accounts'"
      @submit.prevent="submitLegacy"
      :autocomplete="allowBrowserAutofill ? 'on' : 'off'"
      class="w-full max-w-sm rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] p-6 space-y-4 shadow-2xl"
    >
      <div class="flex items-center gap-3">
        <div class="w-10 h-10 rounded-xl bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center shrink-0">
          <Lock class="w-5 h-5" />
        </div>
        <div>
          <h2 class="text-base font-bold text-[var(--lm-text)]">访问 LeMusic 私人服务</h2>
          <p class="text-xs text-[var(--lm-text-secondary)]">请输入部署时配置的访问口令</p>
        </div>
      </div>

      <div class="relative flex items-center">
        <input
          v-model="legacyPassword"
          :type="secretInputType"
          :autocomplete="allowBrowserAutofill ? 'current-password' : 'off'"
          autocapitalize="off"
          autocorrect="off"
          spellcheck="false"
          data-lpignore="true"
          data-1p-ignore="true"
          placeholder="输入访问口令..."
          @copy="blockMaskedCopy"
          @cut="blockMaskedCopy"
          class="w-full pr-10 px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          :class="{ 'lm-secret-mask': useSecretMask }"
        />
        <button
          type="button"
          @click="showPassword = !showPassword"
          class="absolute right-2.5 p-1 text-[var(--lm-text-muted)] hover:text-[var(--lm-text)] cursor-pointer"
          :title="showPassword ? '隐藏口令' : '显示口令'"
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
        :disabled="loading"
        class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
      >
        {{ loading ? "正在验证..." : "进入播放器" }}
      </button>
    </form>

    <!-- Mode 2A: Multi-user first-time Admin setup -->
    <form
      v-else-if="needsSetup"
      @submit.prevent="submitSetup"
      :autocomplete="allowBrowserAutofill ? 'on' : 'off'"
      class="w-full max-w-md rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] p-6 space-y-4 shadow-2xl"
    >
      <div class="flex items-center gap-3">
        <div class="w-10 h-10 rounded-xl bg-[var(--lm-accent-soft)] text-[var(--lm-accent)] flex items-center justify-center shrink-0">
          <ShieldCheck class="w-5 h-5" />
        </div>
        <div>
          <h2 class="text-base font-bold text-[var(--lm-text)]">初始化 LeMusic 管理员账号</h2>
          <p class="text-xs text-[var(--lm-text-secondary)]">
            首个账号为管理员；原有歌单数据将自动迁移至该账号
          </p>
        </div>
      </div>

      <div class="space-y-3">
        <label class="block space-y-1">
          <span class="text-xs text-[var(--lm-text-secondary)]">管理员用户名（英文/数字，用于登录）</span>
          <input
            v-model="username"
            type="text"
            :autocomplete="allowBrowserAutofill ? 'username' : 'off'"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            data-lpignore="true"
            data-1p-ignore="true"
            placeholder="例如：admin 或 lee"
            class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          />
        </label>

        <label class="block space-y-1">
          <span class="text-xs text-[var(--lm-text-secondary)]">昵称（可选）</span>
          <input
            v-model="displayName"
            type="text"
            autocomplete="off"
            placeholder="界面显示名称，留空默认同用户名"
            class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          />
        </label>

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label class="block space-y-1">
            <span class="text-xs text-[var(--lm-text-secondary)]">设置密码（至少 6 位）</span>
            <input
              v-model="password"
              :type="secretInputType"
              :autocomplete="allowBrowserAutofill ? 'new-password' : 'off'"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              data-lpignore="true"
              data-1p-ignore="true"
              placeholder="输入登录密码"
              @copy="blockMaskedCopy"
              @cut="blockMaskedCopy"
              class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
              :class="{ 'lm-secret-mask': useSecretMask }"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-[var(--lm-text-secondary)]">确认密码</span>
            <input
              v-model="confirmPassword"
              :type="secretInputType"
              :autocomplete="allowBrowserAutofill ? 'new-password' : 'off'"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              data-lpignore="true"
              data-1p-ignore="true"
              placeholder="再次输入密码"
              @copy="blockMaskedCopy"
              @cut="blockMaskedCopy"
              class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
              :class="{ 'lm-secret-mask': useSecretMask }"
            />
          </label>
        </div>

        <label v-if="setupRequiresPassword" class="block space-y-1">
          <span class="text-xs text-[var(--lm-text-secondary)]">
            服务器部署口令（验证 .env 中的 <code class="font-mono">LEMUSIC_ACCESS_PASSWORD</code>）
          </span>
          <input
            v-model="setupPassword"
            :type="secretInputType"
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            data-lpignore="true"
            data-1p-ignore="true"
            placeholder="输入部署时设置的口令以确认管理员身份"
            @copy="blockMaskedCopy"
            @cut="blockMaskedCopy"
            class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
            :class="{ 'lm-secret-mask': useSecretMask }"
          />
        </label>
      </div>

      <p v-if="errorMsg" class="text-xs text-rose-500">{{ errorMsg }}</p>

      <button
        type="submit"
        :disabled="loading"
        class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
      >
        {{ loading ? "正在创建..." : "创建管理员并进入" }}
      </button>
    </form>

    <!-- Mode 2B: Multi-user Login & Invite Registration -->
    <div
      v-else
      class="w-full max-w-sm rounded-2xl bg-[var(--lm-surface)] border border-[var(--lm-border)] p-6 space-y-4 shadow-2xl"
    >
      <div class="flex items-center gap-3">
        <div class="w-10 h-10 rounded-xl bg-gradient-to-br from-[#1ECE9A] to-[#0FB580] text-white flex items-center justify-center font-black text-lg shrink-0 shadow-sm">
          ♪
        </div>
        <div>
          <h2 class="text-base font-bold text-[var(--lm-text)]">LeMusic 账户登录</h2>
          <p class="text-xs text-[var(--lm-text-secondary)]">
            独立歌单、播放历史与个性化推荐
          </p>
        </div>
      </div>

      <div
        v-if="canRegister"
        class="grid grid-cols-2 p-1 rounded-xl bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-xs font-medium"
      >
        <button
          type="button"
          @click="activeTab = 'login'"
          class="py-1.5 rounded-lg transition-colors flex items-center justify-center gap-1.5 cursor-pointer"
          :class="
            activeTab === 'login'
              ? 'bg-[var(--lm-surface)] text-[var(--lm-text)] shadow-sm font-semibold'
              : 'text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)]'
          "
        >
          <KeyRound class="w-3.5 h-3.5" /> 登录
        </button>
        <button
          type="button"
          @click="activeTab = 'register'"
          class="py-1.5 rounded-lg transition-colors flex items-center justify-center gap-1.5 cursor-pointer"
          :class="
            activeTab === 'register'
              ? 'bg-[var(--lm-surface)] text-[var(--lm-text)] shadow-sm font-semibold'
              : 'text-[var(--lm-text-secondary)] hover:text-[var(--lm-text)]'
          "
        >
          <UserPlus class="w-3.5 h-3.5" />
          {{ registrationMode === "invite_only" ? "邀请码注册" : "注册新账号" }}
        </button>
      </div>

      <!-- Login Form -->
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
          :disabled="loading"
          class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
        >
          {{ loading ? "正在登录..." : "登录" }}
        </button>
      </form>

      <!-- Register Form -->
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
        <input
          v-model="password"
          :type="secretInputType"
          :autocomplete="allowBrowserAutofill ? 'new-password' : 'off'"
          autocapitalize="off"
          autocorrect="off"
          spellcheck="false"
          data-lpignore="true"
          data-1p-ignore="true"
          placeholder="设置密码（至少 6 位）"
          @copy="blockMaskedCopy"
          @cut="blockMaskedCopy"
          class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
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
          class="w-full px-3.5 py-2.5 rounded-xl text-sm bg-[var(--lm-main-bg)] border border-[var(--lm-border)] text-[var(--lm-text)] outline-none focus:border-[var(--lm-accent)]"
          :class="{ 'lm-secret-mask': useSecretMask }"
        />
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
          :disabled="loading"
          class="w-full py-2.5 rounded-xl bg-[var(--lm-accent)] hover:bg-[var(--lm-accent-hover)] text-white text-sm font-semibold cursor-pointer disabled:opacity-60"
        >
          {{ loading ? "正在注册..." : "注册并登录" }}
        </button>
      </form>
    </div>
  </div>
</template>
