import type { HostKind, ShellAdapter, ShellCapabilities } from "./capabilities";
import { AuthRequiredError, type CoreTransport, type UnlistenFn } from "./transport";
import type {
  AdminSystemConfig,
  AdminSystemConfigPatch,
  AiAdminOverview,
  AiCallLogEntry,
  AiGlobalConfig,
  AiPlaygroundRequest,
  AiPlaygroundResponse,
  AiProviderConfig,
  AiProviderTestRequest,
  AiProviderUpsert,
  AiTaskKind,
  AiTaskRouteConfig,
  AiTaskRoutePatch,
  AiTestResult,
  AppCommand,
  AppSettings,
  AudioDeviceInfo,
  AuthState,
  BiliFavFolder,
  CacheStats,
  CoreEvent,
  ImportJob,
  ImportJobItem,
  InviteCodeInfo,
  PinSourceRequest,
  PlaybackReport,
  PlayerSnapshot,
  Playlist,
  PlaylistDetail,
  PreparedAudioTrack,
  QrLoginPollResult,
  QrLoginSession,
  QualityTier,
  RecommendationFeedbackEntry,
  RecommendationItem,
  ResolveSourceRequest,
  ResolveSourceResponse,
  SearchRequest,
  SearchResponse,
  SearchSuggestion,
  ServerHealth,
  TasteProfileSummary,
  Track,
  UserProfile,
  UserRole,
} from "./types";

const EMPTY_SNAPSHOT: PlayerSnapshot = {
  status: "stopped",
  current_track: null,
  queue: [],
  current_index: null,
  position_ms: 0,
  duration_ms: 0,
  volume: 0.85,
  speed: 1.0,
  repeat_mode: "list_loop",
  active_quality: null,
  available_qualities: [],
  loudness_norm_enabled: true,
  auto_trim_enabled: true,
  crossfade_ms: 600,
  eq: { enabled: false, preset_name: "默认平坦", gains_db: Array(10).fill(0) },
  waveform_peaks: [],
  current_lyric_line: null,
};

export class HttpWsTransport implements CoreTransport {
  readonly kind = "http" as const;
  private readonly baseUrl: string;

  constructor(baseUrl = "") {
    this.baseUrl = baseUrl.replace(/\/$/, "");
  }

  private async request<T>(
    path: string,
    init: RequestInit = {},
    rawText = false
  ): Promise<T> {
    const method = (init.method || "GET").toUpperCase();
    const headers = new Headers(init.headers);
    if (method !== "GET" && method !== "HEAD") {
      headers.set("x-lemusic", "1");
      if (init.body && !headers.has("content-type")) {
        headers.set("content-type", "application/json");
      }
    }
    const res = await fetch(`${this.baseUrl}${path}`, {
      ...init,
      method,
      headers,
      credentials: "same-origin",
    });

    if (!res.ok) {
      let msg = res.status === 401 ? "请先登录账号" : `请求失败 (HTTP ${res.status})`;
      try {
        const err = await res.json();
        if (err?.message) msg = err.message;
      } catch {
        // ignore parse failure
      }
      if (res.status === 401) {
        throw new AuthRequiredError(msg);
      }
      throw new Error(msg);
    }
    if (rawText) {
      return (await res.text()) as unknown as T;
    }
    return (await res.json()) as T;
  }

  getHealth(): Promise<ServerHealth> {
    return this.request<ServerHealth>("/api/v1/health");
  }

  async loginSession(password: string): Promise<void> {
    await this.request("/api/v1/session/login", {
      method: "POST",
      body: JSON.stringify({ password }),
    });
  }

  async logoutSession(): Promise<void> {
    await this.request("/api/v1/session/logout", { method: "POST" });
  }

  async setupAdminAccount(req: {
    username: string;
    display_name?: string;
    password: string;
    setup_password?: string;
  }): Promise<UserProfile> {
    const res = await this.request<{ authenticated: boolean; user: UserProfile }>(
      "/api/v1/accounts/setup",
      {
        method: "POST",
        body: JSON.stringify(req),
      }
    );
    return res.user;
  }

  async loginAccount(username: string, password: string): Promise<UserProfile> {
    const res = await this.request<{ authenticated: boolean; user: UserProfile }>(
      "/api/v1/accounts/login",
      {
        method: "POST",
        body: JSON.stringify({ username, password }),
      }
    );
    return res.user;
  }

  async registerAccount(req: {
    username: string;
    display_name?: string;
    password: string;
    invite_code?: string;
  }): Promise<UserProfile> {
    const res = await this.request<{ authenticated: boolean; user: UserProfile }>(
      "/api/v1/accounts/register",
      {
        method: "POST",
        body: JSON.stringify(req),
      }
    );
    return res.user;
  }

  async changeAccountPassword(currentPassword: string, newPassword: string): Promise<void> {
    await this.request("/api/v1/accounts/password", {
      method: "POST",
      body: JSON.stringify({
        current_password: currentPassword,
        new_password: newPassword,
      }),
    });
  }

  adminListUsers(): Promise<UserProfile[]> {
    return this.request<UserProfile[]>("/api/v1/admin/users");
  }

  adminCreateUser(req: {
    username: string;
    display_name?: string;
    password: string;
    role?: UserRole;
  }): Promise<UserProfile> {
    return this.request<UserProfile>("/api/v1/admin/users", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  adminUpdateUser(
    userId: string,
    patch: {
      display_name?: string;
      role?: UserRole;
      disabled?: boolean;
      new_password?: string;
    }
  ): Promise<UserProfile> {
    return this.request<UserProfile>(`/api/v1/admin/users/${encodeURIComponent(userId)}`, {
      method: "PATCH",
      body: JSON.stringify(patch),
    });
  }

  async adminDeleteUser(userId: string): Promise<void> {
    await this.request(`/api/v1/admin/users/${encodeURIComponent(userId)}`, {
      method: "DELETE",
    });
  }

  adminListInvites(): Promise<InviteCodeInfo[]> {
    return this.request<InviteCodeInfo[]>("/api/v1/admin/invites");
  }

  adminCreateInvite(req: {
    note?: string;
    max_uses?: number;
    expires_in_hours?: number | null;
  }): Promise<InviteCodeInfo> {
    return this.request<InviteCodeInfo>("/api/v1/admin/invites", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  async adminRevokeInvite(code: string): Promise<void> {
    await this.request(`/api/v1/admin/invites/${encodeURIComponent(code)}`, {
      method: "DELETE",
    });
  }

  adminAiGetOverview(): Promise<AiAdminOverview> {
    return this.request<AiAdminOverview>("/api/v1/admin/ai/overview");
  }

  adminAiUpdateConfig(config: AiGlobalConfig): Promise<AiGlobalConfig> {
    return this.request<AiGlobalConfig>("/api/v1/admin/ai/config", {
      method: "PUT",
      body: JSON.stringify(config),
    });
  }

  adminAiUpsertProvider(provider: AiProviderUpsert): Promise<AiProviderConfig> {
    if (provider.id) {
      return this.request<AiProviderConfig>(
        `/api/v1/admin/ai/providers/${encodeURIComponent(provider.id)}`,
        {
          method: "PUT",
          body: JSON.stringify(provider),
        }
      );
    }
    return this.request<AiProviderConfig>("/api/v1/admin/ai/providers", {
      method: "POST",
      body: JSON.stringify(provider),
    });
  }

  async adminAiDeleteProvider(id: string): Promise<void> {
    await this.request(`/api/v1/admin/ai/providers/${encodeURIComponent(id)}`, {
      method: "DELETE",
    });
  }

  adminAiTestProvider(req: AiProviderTestRequest): Promise<AiTestResult> {
    return this.request<AiTestResult>("/api/v1/admin/ai/providers/test", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  adminAiUpdateRoute(task: AiTaskKind, patch: AiTaskRoutePatch): Promise<AiTaskRouteConfig> {
    return this.request<AiTaskRouteConfig>(
      `/api/v1/admin/ai/routes/${encodeURIComponent(task)}`,
      {
        method: "PUT",
        body: JSON.stringify(patch),
      }
    );
  }

  adminAiListLogs(task?: AiTaskKind | null, limit = 50): Promise<AiCallLogEntry[]> {
    const qs = new URLSearchParams({ limit: String(limit) });
    if (task) qs.set("task", task);
    return this.request<AiCallLogEntry[]>(`/api/v1/admin/ai/logs?${qs.toString()}`);
  }

  adminAiClearCache(task?: AiTaskKind | null): Promise<{ cleared: number }> {
    return this.request<{ cleared: number }>("/api/v1/admin/ai/cache/clear", {
      method: "POST",
      body: JSON.stringify({ task: task ?? null }),
    });
  }

  async adminAiResetCircuitBreaker(): Promise<void> {
    await this.request("/api/v1/admin/ai/circuit-breaker/reset", {
      method: "POST",
    });
  }

  adminAiPlayground(req: AiPlaygroundRequest): Promise<AiPlaygroundResponse> {
    return this.request<AiPlaygroundResponse>("/api/v1/admin/ai/playground", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  adminGetSystemConfig(): Promise<AdminSystemConfig> {
    return this.request<AdminSystemConfig>("/api/v1/admin/system");
  }

  adminUpdateSystemConfig(patch: AdminSystemConfigPatch): Promise<AdminSystemConfig> {
    return this.request<AdminSystemConfig>("/api/v1/admin/system", {
      method: "PATCH",
      body: JSON.stringify(patch),
    });
  }

  async dispatch(cmd: AppCommand): Promise<void> {
    await this.request("/api/v1/commands", {
      method: "POST",
      body: JSON.stringify(cmd),
    });
  }

  async getSnapshot(): Promise<PlayerSnapshot> {
    return { ...EMPTY_SNAPSHOT };
  }

  getRemoteSnapshot(): Promise<PlayerSnapshot> {
    return this.request<PlayerSnapshot>("/api/v1/remote/snapshot");
  }

  async dispatchRemoteCommand(cmd: AppCommand): Promise<void> {
    await this.request("/api/v1/remote/command", {
      method: "POST",
      body: JSON.stringify(cmd),
    });
  }

  getAuthState(): Promise<AuthState> {
    return this.request<AuthState>("/api/v1/auth/state");
  }

  startQrLogin(): Promise<QrLoginSession> {
    return this.request<QrLoginSession>("/api/v1/auth/qr/start", { method: "POST" });
  }

  pollQrLogin(qrcodeKey: string): Promise<QrLoginPollResult> {
    return this.request<QrLoginPollResult>("/api/v1/auth/qr/poll", {
      method: "POST",
      body: JSON.stringify({ qrcode_key: qrcodeKey }),
    });
  }

  listBiliFavs(): Promise<BiliFavFolder[]> {
    return this.request<BiliFavFolder[]>("/api/v1/bili/favs");
  }

  searchOrParse(
    input: string,
    musicOnly: boolean,
    order: string,
    page: number
  ): Promise<Track[]> {
    const qs = new URLSearchParams({
      q: input,
      music_only: String(musicOnly),
      order,
      page: String(page),
      legacy: "1",
    });
    return this.request<Track[]>(`/api/v1/search?${qs.toString()}`);
  }

  searchMusic(req: SearchRequest, signal?: AbortSignal): Promise<SearchResponse> {
    const qs = new URLSearchParams({ q: req.query });
    if (req.mode) qs.set("mode", req.mode);
    if (req.scope) qs.set("scope", req.scope);
    if (req.tid != null) qs.set("tid", String(req.tid));
    if (req.sort) qs.set("sort", req.sort);
    if (req.version) qs.set("version", req.version);
    if (req.page != null) qs.set("page", String(req.page));
    if (req.page_size != null) qs.set("page_size", String(req.page_size));
    return this.request<SearchResponse>(`/api/v1/search?${qs.toString()}`, { signal });
  }

  searchSuggest(q: string, signal?: AbortSignal): Promise<SearchSuggestion[]> {
    const qs = new URLSearchParams({ q });
    return this.request<SearchSuggestion[]>(`/api/v1/search/suggest?${qs.toString()}`, { signal });
  }

  resolveSearchSource(req: ResolveSourceRequest): Promise<ResolveSourceResponse> {
    return this.request<ResolveSourceResponse>("/api/v1/search/resolve-source", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  pinSearchSource(req: PinSourceRequest): Promise<Track> {
    return this.request<Track>("/api/v1/search/pin-source", {
      method: "POST",
      body: JSON.stringify(req),
    });
  }

  expandVideoTracks(bvid: string): Promise<Track[]> {
    return this.request<Track[]>(`/api/v1/videos/${encodeURIComponent(bvid)}/tracks`);
  }

  getDailyRecommendations(
    count: number,
    seedBvid?: string | null
  ): Promise<RecommendationItem[]> {
    const qs = new URLSearchParams({ count: String(count) });
    if (seedBvid) qs.set("seed_bvid", seedBvid);
    return this.request<RecommendationItem[]>(`/api/v1/recommendations/daily?${qs.toString()}`);
  }

  nextFmTracks(
    count: number,
    seedBvid?: string | null,
    excludeIds: string[] = []
  ): Promise<RecommendationItem[]> {
    return this.request<RecommendationItem[]>("/api/v1/recommendations/fm-next", {
      method: "POST",
      body: JSON.stringify({
        count,
        seed_bvid: seedBvid ?? null,
        exclude_ids: excludeIds,
      }),
    });
  }

  getMusicRanking(rid: number): Promise<Track[]> {
    return this.request<Track[]>(`/api/v1/ranking?rid=${encodeURIComponent(String(rid))}`);
  }

  getPlaylists(): Promise<Playlist[]> {
    return this.request<Playlist[]>("/api/v1/playlists");
  }

  getPlaylistDetail(playlistId: string): Promise<PlaylistDetail> {
    return this.request<PlaylistDetail>(
      `/api/v1/playlists/${encodeURIComponent(playlistId)}`
    );
  }

  async getTrack(trackId: string): Promise<Track | null> {
    try {
      return await this.request<Track>(`/api/v1/tracks/${encodeURIComponent(trackId)}`);
    } catch {
      return null;
    }
  }

  getRecentTracks(limit: number): Promise<Track[]> {
    return this.request<Track[]>(`/api/v1/recent?limit=${encodeURIComponent(String(limit))}`);
  }

  getTasteSummary(): Promise<TasteProfileSummary> {
    return this.request<TasteProfileSummary>("/api/v1/taste");
  }

  listRecommendationFeedback(): Promise<RecommendationFeedbackEntry[]> {
    return this.request<RecommendationFeedbackEntry[]>("/api/v1/recommendations/feedback");
  }

  listImportJobs(): Promise<ImportJob[]> {
    return this.request<ImportJob[]>("/api/v1/imports");
  }

  listImportJobItems(jobId: string): Promise<ImportJobItem[]> {
    return this.request<ImportJobItem[]>(
      `/api/v1/imports/${encodeURIComponent(jobId)}/items`
    );
  }

  listAudioDevices(): Promise<AudioDeviceInfo[]> {
    return this.request<AudioDeviceInfo[]>("/api/v1/audio-devices");
  }

  getSettings(): Promise<AppSettings> {
    return this.request<AppSettings>("/api/v1/settings");
  }

  getCacheStats(): Promise<CacheStats> {
    return this.request<CacheStats>("/api/v1/cache/stats");
  }

  exportBackupJson(): Promise<string> {
    return this.request<string>("/api/v1/backup/export", {}, true);
  }

  prepareTrackAudio(
    track: Track,
    qualityOverride?: QualityTier | null,
    allowFlac = true
  ): Promise<PreparedAudioTrack> {
    return this.request<PreparedAudioTrack>("/api/v1/tracks/prepare", {
      method: "POST",
      body: JSON.stringify({
        track,
        quality_override: qualityOverride ?? null,
        allow_flac: allowFlac,
      }),
    });
  }

  async reportPlaybackEvent(report: PlaybackReport): Promise<void> {
    await this.request("/api/v1/events/playback", {
      method: "POST",
      body: JSON.stringify(report),
    });
  }

  resolveCoverUrl(rawUrl: string): string {
    if (!rawUrl) return "";
    if (rawUrl.startsWith("/api/")) return `${this.baseUrl}${rawUrl}`;
    if (rawUrl.startsWith("//")) return `https:${rawUrl}`;
    if (rawUrl.startsWith("http://")) return `https://${rawUrl.slice("http://".length)}`;
    return rawUrl;
  }

  resolveProxyCoverUrl(rawUrl: string): string {
    if (!rawUrl) return "";
    if (rawUrl.startsWith("/api/")) return `${this.baseUrl}${rawUrl}`;
    try {
      const u = new URL(rawUrl.startsWith("//") ? `https:${rawUrl}` : rawUrl);
      const host = u.hostname.toLowerCase();
      if (host.endsWith("hdslb.com") || host.endsWith("bilibili.com")) {
        return `${this.baseUrl}/api/v1/proxy/image?url=${encodeURIComponent(u.toString())}`;
      }
      return u.toString();
    } catch {
      return rawUrl;
    }
  }

  async subscribe(
    cb: (ev: CoreEvent) => void,
    options?: { remote?: boolean }
  ): Promise<UnlistenFn> {
    let closed = false;
    let ws: WebSocket | null = null;
    let retryTimer: number | null = null;
    let backoffMs = 1000;

    const buildWsUrl = () => {
      const origin = this.baseUrl || window.location.origin;
      const wsOrigin = origin.replace(/^http/i, "ws");
      const suffix = options?.remote ? "?remote=1" : "";
      return `${wsOrigin}/api/v1/ws${suffix}`;
    };

    const connect = () => {
      if (closed) return;
      try {
        ws = new WebSocket(buildWsUrl());
      } catch {
        scheduleReconnect();
        return;
      }
      ws.onopen = () => {
        backoffMs = 1000;
      };
      ws.onmessage = (msg) => {
        try {
          const ev = JSON.parse(String(msg.data)) as CoreEvent;
          cb(ev);
        } catch {
          // ignore malformed frames
        }
      };
      ws.onclose = () => {
        ws = null;
        scheduleReconnect();
      };
      ws.onerror = () => {
        ws?.close();
      };
    };

    const scheduleReconnect = () => {
      if (closed) return;
      retryTimer = window.setTimeout(() => {
        backoffMs = Math.min(10_000, backoffMs * 1.8);
        connect();
      }, backoffMs);
    };

    connect();

    return () => {
      closed = true;
      if (retryTimer !== null) {
        clearTimeout(retryTimer);
        retryTimer = null;
      }
      ws?.close();
      ws = null;
    };
  }
}

function detectWebHostKind(): HostKind {
  if (typeof window === "undefined") return "web-pc";
  const standalone =
    window.matchMedia?.("(display-mode: standalone)").matches ||
    (window.navigator as unknown as { standalone?: boolean }).standalone === true;
  if (standalone) return "web-pwa";
  return window.innerWidth < 768 ? "web-mobile" : "web-pc";
}

export class WebShellAdapter implements ShellAdapter {
  readonly capabilities: ShellCapabilities;
  private pipWindow: Window | null = null;
  private pipTimer: number | null = null;

  constructor() {
    const hasPip =
      typeof window !== "undefined" &&
      "documentPictureInPicture" in window;
    this.capabilities = {
      hostKind: detectWebHostKind(),
      hasCustomWindowControls: false,
      hasDesktopLyricWindow: false,
      hasDocumentPipLyric: hasPip,
      hasLocalWasapiDevices: false,
      supportsLanServerHost: false,
      supportsRemoteDesktopMode: false,
      supportsInstallPwa: typeof window !== "undefined" && "serviceWorker" in navigator,
    };
  }

  async openExternalUrl(url: string): Promise<void> {
    if (url.startsWith("https://") || url.startsWith("http://")) {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  }

  async togglePipLyric(
    getText: () => { title: string; artist: string; line: string }
  ): Promise<boolean> {
    if (this.pipWindow && !this.pipWindow.closed) {
      this.pipWindow.close();
      this.pipWindow = null;
      if (this.pipTimer !== null) {
        clearInterval(this.pipTimer);
        this.pipTimer = null;
      }
      return false;
    }

    const dpip = (
      window as unknown as {
        documentPictureInPicture?: {
          requestWindow(opts: { width: number; height: number }): Promise<Window>;
        };
      }
    ).documentPictureInPicture;
    if (!dpip) return false;

    const win = await dpip.requestWindow({ width: 560, height: 110 });
    this.pipWindow = win;
    win.document.title = "LeMusic 悬浮歌词";
    win.document.body.style.cssText =
      "margin:0;height:100vh;display:flex;flex-direction:column;align-items:center;justify-content:center;background:#141619;color:#1ECE9A;font-family:system-ui,-apple-system,sans-serif;padding:8px 16px;box-sizing:border-box;text-align:center;overflow:hidden;";

    const sub = win.document.createElement("div");
    sub.style.cssText =
      "font-size:12px;color:rgba(255,255,255,0.65);margin-bottom:6px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;max-width:100%;";
    const main = win.document.createElement("div");
    main.style.cssText =
      "font-size:22px;font-weight:700;line-height:1.25;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;max-width:100%;";
    win.document.body.append(sub, main);

    const sync = () => {
      const info = getText();
      sub.textContent = info.title ? `${info.title} - ${info.artist}` : "LeMusic";
      main.textContent = info.line || sub.textContent;
    };
    sync();
    this.pipTimer = window.setInterval(sync, 200);
    win.addEventListener("pagehide", () => {
      if (this.pipTimer !== null) {
        clearInterval(this.pipTimer);
        this.pipTimer = null;
      }
      this.pipWindow = null;
    });
    return true;
  }
}
