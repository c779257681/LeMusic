import type {
  AppCommand,
  AppSettings,
  AudioDeviceInfo,
  AuthState,
  BiliFavFolder,
  CacheStats,
  CoreEvent,
  ImportJob,
  ImportJobItem,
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
  ServerHealth,
  TasteProfileSummary,
  Track,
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
  getRemoteSnapshot?(): Promise<PlayerSnapshot>;
  dispatchRemoteCommand?(cmd: AppCommand): Promise<void>;
  subscribe(
    cb: (ev: CoreEvent) => void,
    options?: { remote?: boolean }
  ): Promise<UnlistenFn>;
}
