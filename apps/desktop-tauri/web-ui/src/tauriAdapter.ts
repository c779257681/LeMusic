import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AppCommand,
  AppSettings,
  AudioDeviceInfo,
  AuthState,
  BiliFavFolder,
  CacheStats,
  CoreEvent,
  CoreTransport,
  ImportJob,
  ImportJobItem,
  LanServerStatus,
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
  ShellAdapter,
  ShellCapabilities,
  TasteProfileSummary,
  Track,
  UnlistenFn,
} from "@lemusic/core-sdk";

export class TauriTransport implements CoreTransport {
  readonly kind = "tauri" as const;

  dispatch(cmd: AppCommand) {
    return invoke<void>("dispatch_command", { cmd });
  }
  getSnapshot() {
    return invoke<PlayerSnapshot>("get_snapshot");
  }
  getAuthState() {
    return invoke<AuthState>("get_auth_state");
  }
  startQrLogin() {
    return invoke<QrLoginSession>("start_qr_login");
  }
  pollQrLogin(qrcodeKey: string) {
    return invoke<QrLoginPollResult>("poll_qr_login", { qrcodeKey });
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
  getDailyRecommendations(count: number, seedBvid?: string | null) {
    return invoke<RecommendationItem[]>("get_daily_recommendations", {
      count,
      seedBvid: seedBvid ?? null,
    });
  }
  nextFmTracks(count: number, seedBvid?: string | null, excludeIds: string[] = []) {
    return invoke<RecommendationItem[]>("next_fm_tracks", {
      count,
      seedBvid: seedBvid ?? null,
      excludeIds,
    });
  }
  getMusicRanking(rid: number) {
    return invoke<Track[]>("get_music_ranking", { rid });
  }
  getPlaylists() {
    return invoke<Playlist[]>("get_playlists");
  }
  getPlaylistDetail(playlistId: string) {
    return invoke<PlaylistDetail>("get_playlist_detail", { playlistId });
  }
  getTrack(trackId: string) {
    return invoke<Track | null>("get_track", { trackId });
  }
  getRecentTracks(limit: number) {
    return invoke<Track[]>("get_recent_tracks", { limit });
  }
  getTasteSummary() {
    return invoke<TasteProfileSummary>("get_taste_summary");
  }
  listRecommendationFeedback() {
    return invoke<RecommendationFeedbackEntry[]>("list_recommendation_feedback");
  }
  listImportJobs() {
    return invoke<ImportJob[]>("list_import_jobs");
  }
  listImportJobItems(jobId: string) {
    return invoke<ImportJobItem[]>("list_import_job_items", { jobId });
  }
  listAudioDevices() {
    return invoke<AudioDeviceInfo[]>("list_audio_devices");
  }
  getSettings() {
    return invoke<AppSettings>("get_settings");
  }
  getCacheStats() {
    return invoke<CacheStats>("get_cache_stats");
  }
  exportBackupJson() {
    return invoke<string>("export_backup_json");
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
  resolveCoverUrl(rawUrl: string): string {
    return rawUrl || "";
  }
  async subscribe(cb: (ev: CoreEvent) => void): Promise<UnlistenFn> {
    return listen<CoreEvent>("lemusic:core-event", (e) => cb(e.payload));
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
