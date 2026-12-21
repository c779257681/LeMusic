import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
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
  PlayerSnapshot,
  Playlist,
  PlaylistDetail,
  QrLoginPollResult,
  QrLoginSession,
  RecommendationFeedbackEntry,
  RecommendationItem,
  TasteProfileSummary,
  Track,
} from "../types/core";

/**
 * Decoupled CoreTransport interface:
 * Vue UI components never call Tauri APIs directly, allowing easy porting to WebSocket/Flutter/Mock.
 */
export interface CoreTransport {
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
  getDailyRecommendations(count: number, seedBvid?: string | null): Promise<RecommendationItem[]>;
  getMusicRanking(rid: number): Promise<Track[]>;
  getPlaylists(): Promise<Playlist[]>;
  getPlaylistDetail(playlistId: string): Promise<PlaylistDetail>;
  getRecentTracks(limit: number): Promise<Track[]>;
  getTasteSummary(): Promise<TasteProfileSummary>;
  listRecommendationFeedback(): Promise<RecommendationFeedbackEntry[]>;
  listImportJobs(): Promise<ImportJob[]>;
  listImportJobItems(jobId: string): Promise<ImportJobItem[]>;
  listAudioDevices(): Promise<AudioDeviceInfo[]>;
  getSettings(): Promise<AppSettings>;
  getCacheStats(): Promise<CacheStats>;
  exportBackupJson(): Promise<string>;
  toggleDesktopLyric(): Promise<boolean>;
  setLyricClickThrough(locked: boolean): Promise<void>;
  openExternalUrl(url: string): Promise<void>;
  minimizeWindow(): Promise<void>;
  toggleMaximizeWindow(): Promise<void>;
  closeWindow(): Promise<void>;
  subscribe(cb: (ev: CoreEvent) => void): Promise<UnlistenFn>;
}

export class TauriTransport implements CoreTransport {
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
  getDailyRecommendations(count: number, seedBvid?: string | null) {
    return invoke<RecommendationItem[]>("get_daily_recommendations", {
      count,
      seedBvid: seedBvid ?? null,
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
  toggleDesktopLyric() {
    return invoke<boolean>("toggle_desktop_lyric");
  }
  setLyricClickThrough(locked: boolean) {
    return invoke<void>("set_lyric_click_through", { locked });
  }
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
  subscribe(cb: (ev: CoreEvent) => void) {
    return listen<CoreEvent>("lemusic:core-event", (e) => cb(e.payload));
  }
}

export const transport: CoreTransport = new TauriTransport();
