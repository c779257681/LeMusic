import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  AuthRequiredError,
  type AdminSystemConfig,
  type AdminSystemConfigPatch,
  type AiAdminOverview,
  type AiCallLogEntry,
  type AiGlobalConfig,
  type AiPlaygroundRequest,
  type AiPlaygroundResponse,
  type AiProviderConfig,
  type AiProviderTestRequest,
  type AiProviderUpsert,
  type AiTaskKind,
  type AiTaskRouteConfig,
  type AiTaskRoutePatch,
  type AiTestResult,
  type AppCommand,
  type AppSettings,
  type AudioDeviceInfo,
  type AuthState,
  type BiliFavFolder,
  type CacheStats,
  type CloudConnectionStatus,
  type CoreEvent,
  type CoreTransport,
  type ImportJob,
  type ImportJobItem,
  type InviteCodeInfo,
  type LanServerStatus,
  type PinSourceRequest,
  type PlaybackReport,
  type PlayerSnapshot,
  type Playlist,
  type PlaylistDetail,
  type PreparedAudioTrack,
  type QrLoginPollResult,
  type QrLoginSession,
  type QualityTier,
  type RecommendationFeedbackEntry,
  type RecommendationItem,
  type ResolveSourceRequest,
  type ResolveSourceResponse,
  type SearchRequest,
  type SearchResponse,
  type SearchSuggestion,
  type ServerHealth,
  type ShellAdapter,
  type ShellCapabilities,
  type TasteProfileSummary,
  type Track,
  type UnlistenFn,
  type UserProfile,
  type UserRole,
} from "@lemusic/core-sdk";

interface CloudHttpResponse {
  status: number;
  body: string;
}

const LOCAL_ONLY_COMMANDS = new Set<AppCommand["type"]>([
  "play_track",
  "play_queue_index",
  "toggle_play_pause",
  "pause",
  "resume",
  "stop",
  "next_track",
  "prev_track",
  "seek",
  "set_volume",
  "set_speed",
  "set_repeat_mode",
  "set_quality_override",
  "enqueue_next",
  "remove_from_queue",
  "clear_queue",
  "play_search_result",
  "start_private_fm",
  "clear_audio_cache",
  "like_bili_video",
  "trigger_recognition",
]);

/**
 * Hybrid Desktop Transport:
 * - Audio playback, local direct Bilibili fetch, WASAPI devices & desktop lyrics ALWAYS stay local.
 * - When connected to a shared LeMusic Server account, playlists, likes, play history, settings,
 *   recommendations, imports, admin controls, and Bilibili credentials sync seamlessly in real time.
 */
export class TauriTransport implements CoreTransport {
  readonly kind = "tauri" as const;

  private cloudStatus: CloudConnectionStatus = {
    connected: false,
    server_url: null,
    user: null,
    health: null,
  };

  private get isCloudConnected(): boolean {
    return this.cloudStatus.connected;
  }

  private async cloudRequest<T>(
    method: string,
    path: string,
    body?: unknown,
    rawText = false
  ): Promise<T> {
    const resp = await invoke<CloudHttpResponse>("cloud_request", {
      method,
      path,
      body: body !== undefined ? JSON.stringify(body) : null,
    });
    if (resp.status >= 400) {
      let msg = resp.status === 401 ? "云端账号会话已失效，请重新登录" : `云端请求失败 (HTTP ${resp.status})`;
      try {
        const parsed = JSON.parse(resp.body);
        if (parsed?.message) msg = parsed.message;
      } catch {
        // ignore parse failure
      }
      if (resp.status === 401) {
        this.cloudStatus = {
          connected: false,
          server_url: this.cloudStatus.server_url,
          user: null,
          health: null,
        };
        throw new AuthRequiredError(msg);
      }
      throw new Error(msg);
    }
    if (rawText) {
      return resp.body as unknown as T;
    }
    return JSON.parse(resp.body) as T;
  }

  // ---- Cloud Connection Lifecycle ----

  async getCloudStatus(): Promise<CloudConnectionStatus> {
    const status = await invoke<CloudConnectionStatus>("cloud_get_status");
    this.cloudStatus = status;
    return status;
  }

  async probeCloudServer(
    serverUrl: string
  ): Promise<{ normalizedUrl: string; health: ServerHealth }> {
    const [normalizedUrl, health] = await invoke<[string, ServerHealth]>("cloud_probe_server", {
      serverUrl,
    });
    return { normalizedUrl, health };
  }

  async connectCloudLogin(
    serverUrl: string,
    username: string,
    password: string
  ): Promise<CloudConnectionStatus> {
    const status = await invoke<CloudConnectionStatus>("cloud_login", {
      serverUrl,
      username,
      password,
    });
    this.cloudStatus = status;
    return status;
  }

  async connectCloudSetup(req: {
    serverUrl: string;
    username: string;
    display_name?: string;
    password: string;
    setup_password?: string;
  }): Promise<CloudConnectionStatus> {
    const status = await invoke<CloudConnectionStatus>("cloud_setup_admin", {
      serverUrl: req.serverUrl,
      username: req.username,
      displayName: req.display_name ?? null,
      password: req.password,
      setupPassword: req.setup_password ?? null,
    });
    this.cloudStatus = status;
    return status;
  }

  async connectCloudRegister(req: {
    serverUrl: string;
    username: string;
    display_name?: string;
    password: string;
    invite_code?: string;
  }): Promise<CloudConnectionStatus> {
    const status = await invoke<CloudConnectionStatus>("cloud_register", {
      serverUrl: req.serverUrl,
      username: req.username,
      displayName: req.display_name ?? null,
      password: req.password,
      inviteCode: req.invite_code ?? null,
    });
    this.cloudStatus = status;
    return status;
  }

  async disconnectCloud(): Promise<CloudConnectionStatus> {
    const status = await invoke<CloudConnectionStatus>("cloud_disconnect");
    this.cloudStatus = status;
    return status;
  }

  async syncCloudNow(): Promise<void> {
    if (!this.isCloudConnected) return;
    await this.getSettings();
    await invoke<AuthState>("cloud_sync_bili_credentials");
  }

  async getHealth(): Promise<ServerHealth> {
    if (this.isCloudConnected) {
      return this.cloudRequest<ServerHealth>("GET", "/api/v1/health");
    }
    return {
      ok: true,
      version: "0.1.1",
      mode: "desktop-local",
      remote_control_enabled: false,
      auth_required: false,
      authenticated: false,
      auth_mode: "none",
      needs_setup: false,
      setup_requires_password: false,
      registration_mode: "closed",
      current_user: null,
    };
  }

  // ---- Domain Command Dispatch (Playback Local / Account & Library Cloud-Synced) ----

  async dispatch(cmd: AppCommand): Promise<void> {
    if (!this.isCloudConnected) {
      return invoke<void>("dispatch_command", { cmd });
    }

    if (cmd.type === "update_settings") {
      // Apply locally (keeping Windows WASAPI output device/mode) AND sync to cloud
      await invoke<void>("dispatch_command", { cmd });
      await this.cloudRequest("POST", "/api/v1/commands", cmd);
      return;
    }

    if (cmd.type === "set_eq") {
      await invoke<void>("dispatch_command", { cmd });
      try {
        const cur = await this.getSettings();
        await this.cloudRequest("POST", "/api/v1/commands", {
          type: "update_settings",
          payload: { settings: { ...cur, eq: cmd.payload.eq } },
        });
      } catch {
        // best-effort sync on live slider tweak
      }
      return;
    }

    if (cmd.type === "logout_bili") {
      await invoke<void>("dispatch_command", { cmd });
      try {
        await invoke<AuthState>("cloud_push_bili_credentials");
      } catch {
        // ignore transient sync failure
      }
      return;
    }

    if (LOCAL_ONLY_COMMANDS.has(cmd.type)) {
      return invoke<void>("dispatch_command", { cmd });
    }

    // Account-level library, playlist, feedback, import & track edit commands go to cloud
    await this.cloudRequest("POST", "/api/v1/commands", cmd);
  }

  // ---- Local Playback, Hardware & Search ----

  getSnapshot() {
    return invoke<PlayerSnapshot>("get_snapshot");
  }

  getAuthState() {
    return invoke<AuthState>("get_auth_state");
  }

  startQrLogin() {
    return invoke<QrLoginSession>("start_qr_login");
  }

  async pollQrLogin(qrcodeKey: string): Promise<QrLoginPollResult> {
    const res = await invoke<QrLoginPollResult>("poll_qr_login", { qrcodeKey });
    if (res.state === "success" && this.isCloudConnected) {
      // Automatically sync newly scanned Bilibili credentials up to the user's cloud account!
      try {
        await invoke<AuthState>("cloud_push_bili_credentials");
      } catch {
        // non-fatal
      }
    }
    return res;
  }

  listBiliFavs() {
    return invoke<BiliFavFolder[]>("list_bili_favs");
  }

  searchOrParse(input: string, musicOnly: boolean, order: string, page: number) {
    return invoke<Track[]>("search_or_parse", { input, musicOnly, order, page });
  }

  searchMusic(req: SearchRequest) {
    return invoke<SearchResponse>("search_music", { req });
  }

  searchSuggest(q: string) {
    return invoke<SearchSuggestion[]>("search_suggest", { q });
  }

  resolveSearchSource(req: ResolveSourceRequest) {
    return invoke<ResolveSourceResponse>("resolve_search_source", { req });
  }

  pinSearchSource(req: PinSourceRequest) {
    return invoke<Track>("pin_search_source", { req });
  }

  expandVideoTracks(bvid: string) {
    return invoke<Track[]>("expand_video_tracks", { bvid });
  }

  getMusicRanking(rid: number) {
    return invoke<Track[]>("get_music_ranking", { rid });
  }

  listAudioDevices() {
    return invoke<AudioDeviceInfo[]>("list_audio_devices");
  }

  getCacheStats() {
    return invoke<CacheStats>("get_cache_stats");
  }

  prepareTrackAudio(
    track: Track,
    qualityOverride?: QualityTier | null,
    allowFlac = true
  ) {
    return invoke<PreparedAudioTrack>("prepare_track_audio", {
      track,
      qualityOverride: qualityOverride ?? null,
      allowFlac,
    });
  }

  reportPlaybackEvent(report: PlaybackReport) {
    return invoke<void>("report_playback_event", { report });
  }

  // ---- Shared Cloud-Synced Account Data (falls back to Local when disconnected) ----

  getDailyRecommendations(count: number, seedBvid?: string | null) {
    if (this.isCloudConnected) {
      const qs = new URLSearchParams({ count: String(count) });
      if (seedBvid) qs.set("seed_bvid", seedBvid);
      return this.cloudRequest<RecommendationItem[]>(
        "GET",
        `/api/v1/recommendations/daily?${qs.toString()}`
      );
    }
    return invoke<RecommendationItem[]>("get_daily_recommendations", {
      count,
      seedBvid: seedBvid ?? null,
    });
  }

  nextFmTracks(count: number, seedBvid?: string | null, excludeIds: string[] = []) {
    if (this.isCloudConnected) {
      return this.cloudRequest<RecommendationItem[]>("POST", "/api/v1/recommendations/fm-next", {
        count,
        seed_bvid: seedBvid ?? null,
        exclude_ids: excludeIds,
      });
    }
    return invoke<RecommendationItem[]>("next_fm_tracks", {
      count,
      seedBvid: seedBvid ?? null,
      excludeIds,
    });
  }

  getPlaylists() {
    if (this.isCloudConnected) {
      return this.cloudRequest<Playlist[]>("GET", "/api/v1/playlists");
    }
    return invoke<Playlist[]>("get_playlists");
  }

  getPlaylistDetail(playlistId: string) {
    if (this.isCloudConnected) {
      return this.cloudRequest<PlaylistDetail>(
        "GET",
        `/api/v1/playlists/${encodeURIComponent(playlistId)}`
      );
    }
    return invoke<PlaylistDetail>("get_playlist_detail", { playlistId });
  }

  async getTrack(trackId: string): Promise<Track | null> {
    if (this.isCloudConnected) {
      try {
        return await this.cloudRequest<Track>("GET", `/api/v1/tracks/${encodeURIComponent(trackId)}`);
      } catch {
        return null;
      }
    }
    return invoke<Track | null>("get_track", { trackId });
  }

  getRecentTracks(limit: number) {
    if (this.isCloudConnected) {
      return this.cloudRequest<Track[]>(
        "GET",
        `/api/v1/recent?limit=${encodeURIComponent(String(limit))}`
      );
    }
    return invoke<Track[]>("get_recent_tracks", { limit });
  }

  getTasteSummary() {
    if (this.isCloudConnected) {
      return this.cloudRequest<TasteProfileSummary>("GET", "/api/v1/taste");
    }
    return invoke<TasteProfileSummary>("get_taste_summary");
  }

  listRecommendationFeedback() {
    if (this.isCloudConnected) {
      return this.cloudRequest<RecommendationFeedbackEntry[]>(
        "GET",
        "/api/v1/recommendations/feedback"
      );
    }
    return invoke<RecommendationFeedbackEntry[]>("list_recommendation_feedback");
  }

  listImportJobs() {
    if (this.isCloudConnected) {
      return this.cloudRequest<ImportJob[]>("GET", "/api/v1/imports");
    }
    return invoke<ImportJob[]>("list_import_jobs");
  }

  listImportJobItems(jobId: string) {
    if (this.isCloudConnected) {
      return this.cloudRequest<ImportJobItem[]>(
        "GET",
        `/api/v1/imports/${encodeURIComponent(jobId)}/items`
      );
    }
    return invoke<ImportJobItem[]>("list_import_job_items", { jobId });
  }

  async getSettings(): Promise<AppSettings> {
    if (this.isCloudConnected) {
      const cloudSettings = await this.cloudRequest<AppSettings>("GET", "/api/v1/settings");
      // Sync shared settings to local audio engine while preserving desktop WASAPI device selection
      return invoke<AppSettings>("apply_synced_settings_local", { settings: cloudSettings });
    }
    return invoke<AppSettings>("get_settings");
  }

  exportBackupJson() {
    if (this.isCloudConnected) {
      return this.cloudRequest<string>("GET", "/api/v1/backup/export", undefined, true);
    }
    return invoke<string>("export_backup_json");
  }

  // ---- Shared Account Self-Service & Admin Controls (via Cloud) ----

  async changeAccountPassword(currentPassword: string, newPassword: string): Promise<void> {
    await this.cloudRequest("POST", "/api/v1/accounts/password", {
      current_password: currentPassword,
      new_password: newPassword,
    });
  }

  adminListUsers(): Promise<UserProfile[]> {
    return this.cloudRequest<UserProfile[]>("GET", "/api/v1/admin/users");
  }

  adminCreateUser(req: {
    username: string;
    display_name?: string;
    password: string;
    role?: UserRole;
  }): Promise<UserProfile> {
    return this.cloudRequest<UserProfile>("POST", "/api/v1/admin/users", req);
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
    return this.cloudRequest<UserProfile>(
      "PATCH",
      `/api/v1/admin/users/${encodeURIComponent(userId)}`,
      patch
    );
  }

  async adminDeleteUser(userId: string): Promise<void> {
    await this.cloudRequest("DELETE", `/api/v1/admin/users/${encodeURIComponent(userId)}`);
  }

  adminListInvites(): Promise<InviteCodeInfo[]> {
    return this.cloudRequest<InviteCodeInfo[]>("GET", "/api/v1/admin/invites");
  }

  adminCreateInvite(req: {
    note?: string;
    max_uses?: number;
    expires_in_hours?: number | null;
  }): Promise<InviteCodeInfo> {
    return this.cloudRequest<InviteCodeInfo>("POST", "/api/v1/admin/invites", req);
  }

  async adminRevokeInvite(code: string): Promise<void> {
    await this.cloudRequest("DELETE", `/api/v1/admin/invites/${encodeURIComponent(code)}`);
  }

  // ---- AI & System Admin Controls (Cloud Server when connected, Local Desktop Core when offline) ----

  adminAiGetOverview(): Promise<AiAdminOverview> {
    if (this.isCloudConnected) {
      return this.cloudRequest<AiAdminOverview>("GET", "/api/v1/admin/ai/overview");
    }
    return invoke<AiAdminOverview>("admin_ai_overview");
  }

  adminAiUpdateConfig(config: AiGlobalConfig): Promise<AiGlobalConfig> {
    if (this.isCloudConnected) {
      return this.cloudRequest<AiGlobalConfig>("PUT", "/api/v1/admin/ai/config", config);
    }
    return invoke<AiGlobalConfig>("admin_ai_update_config", { config });
  }

  adminAiUpsertProvider(provider: AiProviderUpsert): Promise<AiProviderConfig> {
    if (this.isCloudConnected) {
      if (provider.id) {
        return this.cloudRequest<AiProviderConfig>(
          "PUT",
          `/api/v1/admin/ai/providers/${encodeURIComponent(provider.id)}`,
          provider
        );
      }
      return this.cloudRequest<AiProviderConfig>("POST", "/api/v1/admin/ai/providers", provider);
    }
    return invoke<AiProviderConfig>("admin_ai_upsert_provider", { provider });
  }

  async adminAiDeleteProvider(id: string): Promise<void> {
    if (this.isCloudConnected) {
      await this.cloudRequest("DELETE", `/api/v1/admin/ai/providers/${encodeURIComponent(id)}`);
      return;
    }
    await invoke<void>("admin_ai_delete_provider", { id });
  }

  adminAiTestProvider(req: AiProviderTestRequest): Promise<AiTestResult> {
    if (this.isCloudConnected) {
      return this.cloudRequest<AiTestResult>("POST", "/api/v1/admin/ai/providers/test", req);
    }
    return invoke<AiTestResult>("admin_ai_test_provider", { req });
  }

  adminAiUpdateRoute(task: AiTaskKind, patch: AiTaskRoutePatch): Promise<AiTaskRouteConfig> {
    if (this.isCloudConnected) {
      return this.cloudRequest<AiTaskRouteConfig>(
        "PUT",
        `/api/v1/admin/ai/routes/${encodeURIComponent(task)}`,
        patch
      );
    }
    return invoke<AiTaskRouteConfig>("admin_ai_update_route", { task, patch });
  }

  adminAiListLogs(task?: AiTaskKind | null, limit = 50): Promise<AiCallLogEntry[]> {
    if (this.isCloudConnected) {
      const qs = new URLSearchParams({ limit: String(limit) });
      if (task) qs.set("task", task);
      return this.cloudRequest<AiCallLogEntry[]>("GET", `/api/v1/admin/ai/logs?${qs.toString()}`);
    }
    return invoke<AiCallLogEntry[]>("admin_ai_list_logs", { task: task ?? null, limit });
  }

  async adminAiClearCache(task?: AiTaskKind | null): Promise<{ cleared: number }> {
    if (this.isCloudConnected) {
      return this.cloudRequest<{ cleared: number }>("POST", "/api/v1/admin/ai/cache/clear", {
        task: task ?? null,
      });
    }
    const cleared = await invoke<number>("admin_ai_clear_cache", { task: task ?? null });
    return { cleared };
  }

  async adminAiResetCircuitBreaker(): Promise<void> {
    if (this.isCloudConnected) {
      await this.cloudRequest("POST", "/api/v1/admin/ai/circuit-breaker/reset");
      return;
    }
    await invoke<void>("admin_ai_reset_circuit_breaker");
  }

  adminAiPlayground(req: AiPlaygroundRequest): Promise<AiPlaygroundResponse> {
    if (this.isCloudConnected) {
      return this.cloudRequest<AiPlaygroundResponse>("POST", "/api/v1/admin/ai/playground", req);
    }
    return invoke<AiPlaygroundResponse>("admin_ai_playground", { req });
  }

  adminGetSystemConfig(): Promise<AdminSystemConfig> {
    if (this.isCloudConnected) {
      return this.cloudRequest<AdminSystemConfig>("GET", "/api/v1/admin/system");
    }
    return invoke<AdminSystemConfig>("admin_get_system_config");
  }

  adminUpdateSystemConfig(patch: AdminSystemConfigPatch): Promise<AdminSystemConfig> {
    if (this.isCloudConnected) {
      return this.cloudRequest<AdminSystemConfig>("PATCH", "/api/v1/admin/system", patch);
    }
    return invoke<AdminSystemConfig>("admin_update_system_config", { patch });
  }

  resolveCoverUrl(rawUrl: string): string {
    return rawUrl || "";
  }

  async subscribe(cb: (ev: CoreEvent) => void): Promise<UnlistenFn> {
    const unlistenLocal = await listen<CoreEvent>("lemusic:core-event", (e) => cb(e.payload));

    let closed = false;
    let ws: WebSocket | null = null;
    let retryTimer: number | null = null;
    let backoffMs = 1200;

    const connectCloudWs = async () => {
      if (closed || !this.isCloudConnected) return;
      const wsUrl = await invoke<string | null>("cloud_get_ws_url").catch(() => null);
      if (closed || !wsUrl) return;
      try {
        ws = new WebSocket(wsUrl);
      } catch {
        scheduleReconnect();
        return;
      }
      ws.onopen = () => {
        backoffMs = 1200;
      };
      ws.onmessage = (msg) => {
        try {
          const ev = JSON.parse(String(msg.data)) as CoreEvent;
          if (ev.event === "settings_changed") {
            invoke<AppSettings>("apply_synced_settings_local", { settings: ev.data.settings })
              .then((merged) => cb({ event: "settings_changed", data: { settings: merged } }))
              .catch(() => cb(ev));
            return;
          }
          if (ev.event === "auth_state_changed") {
            // Pull updated Bilibili credentials from cloud onto desktop local provider
            invoke<AuthState>("cloud_pull_bili_credentials")
              .then((auth) => cb({ event: "auth_state_changed", data: { auth } }))
              .catch(() => cb(ev));
            return;
          }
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
      if (closed || !this.isCloudConnected) return;
      retryTimer = window.setTimeout(() => {
        backoffMs = Math.min(15_000, backoffMs * 1.8);
        void connectCloudWs();
      }, backoffMs);
    };

    if (this.isCloudConnected) {
      void connectCloudWs();
    }

    return () => {
      closed = true;
      unlistenLocal();
      if (retryTimer !== null) {
        clearTimeout(retryTimer);
        retryTimer = null;
      }
      ws?.close();
      ws = null;
    };
  }
}

export class TauriShellAdapter implements ShellAdapter {
  readonly capabilities: ShellCapabilities = {
    hostKind: "desktop-tauri",
    hasCustomWindowControls: true,
    hasDesktopLyricWindow: true,
    hasDocumentPipLyric: false,
    hasLocalWasapiDevices: true,
    supportsLanServerHost: true,
    supportsCloudSync: true,
    supportsRemoteDesktopMode: false,
    supportsInstallPwa: false,
  };

  openExternalUrl(url: string) {
    return invoke<void>("open_external_url", { url });
  }
  async minimizeWindow() {
    await getCurrentWindow().minimize();
  }
  async toggleMaximizeWindow() {
    await getCurrentWindow().toggleMaximize();
  }
  async closeWindow() {
    await getCurrentWindow().close();
  }
  toggleDesktopLyric() {
    return invoke<boolean>("toggle_desktop_lyric");
  }
  setLyricClickThrough(locked: boolean) {
    return invoke<void>("set_lyric_click_through", { locked });
  }
  getLanServerStatus() {
    return invoke<LanServerStatus>("get_lan_server_status");
  }
  startLanServer(port = 19730, password: string | null = null) {
    return invoke<LanServerStatus>("start_lan_server", { port, password });
  }
  stopLanServer() {
    return invoke<LanServerStatus>("stop_lan_server");
  }
}
