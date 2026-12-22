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
  CloudConnectionStatus,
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

export type UnlistenFn = () => void;

export class AuthRequiredError extends Error {
  constructor(message = "需要验证访问口令") {
    super(message);
    this.name = "AuthRequiredError";
  }
}

/**
 * Pure domain CoreTransport interface (zero window/OS chrome methods).
 * Implemented by TauriTransport (desktop) and HttpWsTransport (PC + Mobile Web).
 */
export interface CoreTransport {
  readonly kind: "tauri" | "http";
  dispatch(cmd: AppCommand): Promise<void>;
  getSnapshot(): Promise<PlayerSnapshot>;
  getAuthState(): Promise<AuthState>;
  startQrLogin(): Promise<QrLoginSession>;
  pollQrLogin(qrcodeKey: string): Promise<QrLoginPollResult>;
  listBiliFavs(): Promise<BiliFavFolder[]>;
  searchOrParse(
    input: string,
    musicOnly: boolean,
    order: string,
    page: number
  ): Promise<Track[]>;
  searchMusic(req: SearchRequest, signal?: AbortSignal): Promise<SearchResponse>;
  searchSuggest(q: string, signal?: AbortSignal): Promise<SearchSuggestion[]>;
  resolveSearchSource(req: ResolveSourceRequest): Promise<ResolveSourceResponse>;
  pinSearchSource(req: PinSourceRequest): Promise<Track>;
  expandVideoTracks(bvid: string): Promise<Track[]>;
  getDailyRecommendations(
    count: number,
    seedBvid?: string | null
  ): Promise<RecommendationItem[]>;
  nextFmTracks(
    count: number,
    seedBvid?: string | null,
    excludeIds?: string[]
  ): Promise<RecommendationItem[]>;
  getMusicRanking(rid: number): Promise<Track[]>;
  getPlaylists(): Promise<Playlist[]>;
  getPlaylistDetail(playlistId: string): Promise<PlaylistDetail>;
  getTrack(trackId: string): Promise<Track | null>;
  getRecentTracks(limit: number): Promise<Track[]>;
  getTasteSummary(): Promise<TasteProfileSummary>;
  listRecommendationFeedback(): Promise<RecommendationFeedbackEntry[]>;
  listImportJobs(): Promise<ImportJob[]>;
  listImportJobItems(jobId: string): Promise<ImportJobItem[]>;
  listAudioDevices(): Promise<AudioDeviceInfo[]>;
  getSettings(): Promise<AppSettings>;
  getCacheStats(): Promise<CacheStats>;
  exportBackupJson(): Promise<string>;
  prepareTrackAudio(
    track: Track,
    qualityOverride?: QualityTier | null,
    allowFlac?: boolean
  ): Promise<PreparedAudioTrack>;
  reportPlaybackEvent(report: PlaybackReport): Promise<void>;
  resolveCoverUrl(rawUrl: string): string;
  resolveProxyCoverUrl?(rawUrl: string): string;
  getHealth?(): Promise<ServerHealth>;
  loginSession?(password: string): Promise<void>;
  logoutSession?(): Promise<void>;
  setupAdminAccount?(req: {
    username: string;
    display_name?: string;
    password: string;
    setup_password?: string;
  }): Promise<UserProfile>;
  loginAccount?(username: string, password: string): Promise<UserProfile>;
  registerAccount?(req: {
    username: string;
    display_name?: string;
    password: string;
    invite_code?: string;
  }): Promise<UserProfile>;
  changeAccountPassword?(currentPassword: string, newPassword: string): Promise<void>;
  adminListUsers?(): Promise<UserProfile[]>;
  adminCreateUser?(req: {
    username: string;
    display_name?: string;
    password: string;
    role?: UserRole;
  }): Promise<UserProfile>;
  adminUpdateUser?(
    userId: string,
    patch: {
      display_name?: string;
      role?: UserRole;
      disabled?: boolean;
      new_password?: string;
    }
  ): Promise<UserProfile>;
  adminDeleteUser?(userId: string): Promise<void>;
  adminListInvites?(): Promise<InviteCodeInfo[]>;
  adminCreateInvite?(req: {
    note?: string;
    max_uses?: number;
    expires_in_hours?: number | null;
  }): Promise<InviteCodeInfo>;
  adminRevokeInvite?(code: string): Promise<void>;
  adminAiGetOverview?(): Promise<AiAdminOverview>;
  adminAiUpdateConfig?(config: AiGlobalConfig): Promise<AiGlobalConfig>;
  adminAiUpsertProvider?(provider: AiProviderUpsert): Promise<AiProviderConfig>;
  adminAiDeleteProvider?(id: string): Promise<void>;
  adminAiTestProvider?(req: AiProviderTestRequest): Promise<AiTestResult>;
  adminAiUpdateRoute?(task: AiTaskKind, patch: AiTaskRoutePatch): Promise<AiTaskRouteConfig>;
  adminAiListLogs?(task?: AiTaskKind | null, limit?: number): Promise<AiCallLogEntry[]>;
  adminAiClearCache?(task?: AiTaskKind | null): Promise<{ cleared: number }>;
  adminAiResetCircuitBreaker?(): Promise<void>;
  adminAiPlayground?(req: AiPlaygroundRequest): Promise<AiPlaygroundResponse>;
  adminGetSystemConfig?(): Promise<AdminSystemConfig>;
  adminUpdateSystemConfig?(patch: AdminSystemConfigPatch): Promise<AdminSystemConfig>;
  getCloudStatus?(): Promise<CloudConnectionStatus>;
  probeCloudServer?(serverUrl: string): Promise<{ normalizedUrl: string; health: ServerHealth }>;
  connectCloudLogin?(
    serverUrl: string,
    username: string,
    password: string
  ): Promise<CloudConnectionStatus>;
  connectCloudSetup?(req: {
    serverUrl: string;
    username: string;
    display_name?: string;
    password: string;
    setup_password?: string;
  }): Promise<CloudConnectionStatus>;
  connectCloudRegister?(req: {
    serverUrl: string;
    username: string;
    display_name?: string;
    password: string;
    invite_code?: string;
  }): Promise<CloudConnectionStatus>;
  disconnectCloud?(): Promise<CloudConnectionStatus>;
  syncCloudNow?(): Promise<void>;
  getRemoteSnapshot?(): Promise<PlayerSnapshot>;
  dispatchRemoteCommand?(cmd: AppCommand): Promise<void>;
  subscribe(
    cb: (ev: CoreEvent) => void,
    options?: { remote?: boolean }
  ): Promise<UnlistenFn>;
}
