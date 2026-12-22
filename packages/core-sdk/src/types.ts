export type QualityTier =
  | "hi_res"
  | "dolby"
  | "high192k"
  | "medium132k"
  | "low64k"
  | "local";

export type QualityPreference =
  | "auto_highest"
  | "hi_res_first"
  | "balanced192k"
  | "data_saver";

export type AnalysisStatus = "pending" | "running" | "done" | "failed";
export type AnalysisMethod =
  | "chapter"
  | "description"
  | "comment"
  | "acoustic_ai"
  | "onnx_ai"
  | "manual";

export type RepeatMode = "list_loop" | "single_loop" | "shuffle" | "sequential";
export type PlaybackStatus = "stopped" | "loading" | "playing" | "paused";
export type AudioOutputMode = "shared" | "exclusive";
export type PlayEventType = "complete" | "skip" | "like" | "dislike" | "search_play" | "repeat";
export type PlayerMode = "native" | "web" | "remote";

export interface Track {
  id: string;
  source_id: string;
  bvid: string | null;
  cid: number | null;
  part_index: number;
  title: string;
  origin_title: string;
  artist: string;
  album: string | null;
  cover_url: string;
  total_dur_ms: number;
  trim_start_ms: number;
  trim_end_ms: number;
  loudness_lufs: number | null;
  chromaprint: string | null;
  audio_embedding: number[] | null;
  lyric_content: string | null;
  lyric_offset_ms: number;
  analysis_status: AnalysisStatus;
  analysis_method: AnalysisMethod | null;
  quality_tier: QualityTier | null;
  is_user_edited: boolean;
  is_liked: boolean;
  is_invalid: boolean;
  created_at: number;
}

export interface MusicSegment {
  start_ms: number;
  end_ms: number;
  confidence: number;
  suggested_title: string | null;
  method: AnalysisMethod;
}

export interface RecognitionResult {
  source_id: string;
  method: AnalysisMethod;
  segments: MusicSegment[];
  cleaned_title: string;
  cleaned_artist: string;
  album: string | null;
  chromaprint: string | null;
  audio_embedding: number[] | null;
  loudness_lufs: number | null;
  lyric_content: string | null;
  waveform_peaks: number[];
}

export interface Playlist {
  id: string;
  name: string;
  description: string;
  cover_url: string;
  origin_type: string;
  origin_ref: string | null;
  track_count: number;
  sort_order: number;
  updated_at: number;
}

export interface PlaylistDetail {
  playlist: Playlist;
  tracks: Track[];
}

export interface RecommendationItem {
  track: Track;
  score: number;
  reason: string;
  source_tag: string;
}

export interface RecommendationFeedbackEntry {
  track_id: string;
  action: string;
  title: string;
  artist: string;
  updated_at: number;
}

export interface TasteProfileSummary {
  total_plays: number;
  total_listen_minutes: number;
  top_artists: [string, number][];
  top_tags: [string, number][];
  peak_hour: number;
  liked_count: number;
}

export interface BiliUserInfo {
  mid: number;
  uname: string;
  face: string;
  vip_status: number;
  vip_label: string;
  level: number;
}

export type AuthState =
  | { status: "logged_out" }
  | { status: "logged_in"; user: BiliUserInfo };

export interface QrLoginSession {
  qrcode_key: string;
  url: string;
  qr_svg: string;
}

export type QrLoginPollResult =
  | { state: "waiting" }
  | { state: "scanned" }
  | { state: "expired" }
  | { state: "success"; user: BiliUserInfo }
  | { state: "error"; message: string };

export interface BiliFavFolder {
  id: number;
  title: string;
  media_count: number;
  cover_url: string;
  is_private: boolean;
}

export interface BiliSearchCandidate {
  bvid: string;
  cid: number | null;
  title: string;
  uploader: string;
  uploader_mid: number;
  cover_url: string;
  duration_ms: number;
  play_count: number;
  tid: number;
  match_score: number;
  score_reason: string;
}

export type ImportMatchStatus = "pending" | "auto_ok" | "review" | "failed" | "search_error";

export interface ImportPreference {
  allow_covers: boolean;
  prefer_official: boolean;
  auto_accept_score: number;
}

export interface ImportJob {
  id: string;
  platform: string;
  target_playlist_id: string;
  target_playlist_name: string;
  total_count: number;
  processed_count: number;
  auto_ok_count: number;
  review_count: number;
  failed_count: number;
  status: string;
  created_at: number;
}

export interface ImportJobItem {
  id: number;
  job_id: string;
  raw_title: string;
  raw_artist: string;
  raw_duration_ms: number | null;
  match_status: ImportMatchStatus;
  match_score: number;
  selected_bvid: string | null;
  candidates: BiliSearchCandidate[];
}

export interface EqSettings {
  enabled: boolean;
  preset_name: string;
  gains_db: number[];
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
}

export interface PlayerSnapshot {
  status: PlaybackStatus;
  current_track: Track | null;
  queue: Track[];
  current_index: number | null;
  position_ms: number;
  duration_ms: number;
  volume: number;
  speed: number;
  repeat_mode: RepeatMode;
  active_quality: QualityTier | null;
  available_qualities: QualityTier[];
  loudness_norm_enabled: boolean;
  auto_trim_enabled: boolean;
  crossfade_ms: number;
  eq: EqSettings;
  waveform_peaks: number[];
  current_lyric_line: string | null;
}

export type SearchMode = "music_catalog" | "bili_direct";
export type SearchScope = "all" | "music_zone" | "all_zones" | "local";
export type SearchSort = "smart" | "play_count" | "latest" | "favorites";
export type SearchVersionFilter = "all" | "original_only" | "live" | "cover" | "instrumental";
export type SearchIntent =
  | "keyword"
  | "bili_video"
  | "bili_fav"
  | "bili_space"
  | "external_playlist_hint"
  | "local_library";
export type QueryKind =
  | "artist_query"
  | "artist_and_song"
  | "song_or_general"
  | "ugc_explicit"
  | "direct_resource";
export type TitleConfidence = "catalog_verified" | "parsed_high" | "parsed_low" | "raw_fallback";
export type SourceBindStatus = "ready" | "lazy_pending";
export type VersionTag =
  | "official_mv"
  | "live"
  | "cover"
  | "ai_cover"
  | "instrumental"
  | "remix"
  | "compilation"
  | "multi_part";

export interface ArtistCard {
  name: string;
  aliases: string[];
  avatar_url: string | null;
  local_track_count: number;
  catalog_track_count: number | null;
}

export interface SearchRequest {
  query: string;
  mode?: SearchMode | null;
  scope?: SearchScope;
  tid?: number | null;
  sort?: SearchSort;
  version?: SearchVersionFilter;
  page?: number;
  page_size?: number;
}

export interface SearchResultItem {
  track: Track;
  work_key: string | null;
  source_status: SourceBindStatus;
  title_confidence: TitleConfidence;
  artist_reliable: boolean;
  uploader: string;
  uploader_mid: number;
  is_verified_label: boolean;
  play_count: number;
  tid: number;
  part_count: number | null;
  version_tags: VersionTag[];
  in_library: boolean;
  rank_score: number;
  badges: string[];
  alternatives: SearchResultItem[];
}

export interface SearchDegradeInfo {
  reason: string;
  message: string;
  retry_after_sec: number | null;
  fallback_to_local: boolean;
}

export interface SearchResponse {
  query: string;
  normalized_query: string;
  mode: SearchMode;
  intent: SearchIntent;
  query_kind: QueryKind;
  scope: SearchScope;
  sort: SearchSort;
  page: number;
  page_size: number;
  total_estimate: number | null;
  has_more: boolean;
  artist_card: ArtistCard | null;
  local_matches: SearchResultItem[];
  items: SearchResultItem[];
  highlight_part: number | null;
  collection_title: string | null;
  collection_ref: string | null;
  external_platform: string | null;
  suggest_expand_all_zones: boolean;
  degrade: SearchDegradeInfo | null;
  ai_rewrite?: AiQueryRewriteInfo | null;
}

export interface ResolveSourceRequest {
  work_key: string;
  title: string;
  artist: string;
  album?: string | null;
  reference_duration_ms?: number | null;
  allow_covers?: boolean;
  force_refresh?: boolean;
}

export interface ResolveSourceResponse {
  work_key: string;
  confidence: "high" | "medium" | "none" | string;
  selected: Track | null;
  candidates: SearchResultItem[];
}

export interface PinSourceRequest {
  work_key: string;
  title: string;
  artist: string;
  album?: string | null;
  track: Track;
}

export interface SearchSuggestion {
  kind: "artist" | "local_track" | "keyword" | "intent_link" | string;
  text: string;
  subtext: string | null;
  track: Track | null;
}

export interface AppSettings {
  quality_preference: QualityPreference;
  loudness_norm_enabled: boolean;
  auto_trim_enabled: boolean;
  auto_recognize_on_play: boolean;
  crossfade_ms: number;
  max_cache_mb: number;
  output_mode: AudioOutputMode;
  output_device: string | null;
  theme_mode: string;
  accent_color: string;
  eq: EqSettings;
  byok_audd_token: string | null;
  use_catalog_search?: boolean;
}

export interface CacheStats {
  entry_count: number;
  total_bytes: number;
  max_bytes: number;
  cache_dir: string;
  is_portable: boolean;
}

export interface PreparedAudioTrack {
  track: Track;
  cache_key: string;
  stream_url: string;
  mime_type: string;
  quality: QualityTier;
  available_qualities: QualityTier[];
  total_bytes: number;
  waveform_peaks: number[];
}

export interface PlaybackReport {
  track: Track;
  listen_ms: number;
  completion_rate: number;
  event_type: PlayEventType;
}

export type UserRole = "admin" | "member";

export interface UserProfile {
  id: string;
  username: string;
  display_name: string;
  role: UserRole;
  created_at: number;
  last_login_at: number | null;
  disabled: boolean;
}

export interface InviteCodeInfo {
  code: string;
  note: string;
  created_by: string;
  created_at: number;
  expires_at: number | null;
  max_uses: number;
  used_count: number;
  revoked: boolean;
}

export interface ServerHealth {
  ok: boolean;
  version: string;
  mode: "server" | "desktop-host" | string;
  remote_control_enabled: boolean;
  auth_required: boolean;
  authenticated: boolean;
  auth_mode?: "accounts" | "password" | "none" | string;
  needs_setup?: boolean;
  setup_requires_password?: boolean;
  registration_mode?: "invite_only" | "open" | "closed" | string;
  current_user?: UserProfile | null;
  ai_enabled?: boolean;
  site_notice?: string | null;
}

// ---- AI Assistance & Admin Console Models ----

export type AiTaskKind =
  | "title_parse"
  | "match_rerank"
  | "lyrics_verify"
  | "query_rewrite"
  | "tag_extract";

export interface AiProviderConfig {
  id: string;
  name: string;
  preset: string;
  base_url: string;
  default_model: string;
  timeout_secs: number;
  enabled: boolean;
  api_key_masked: string;
  has_api_key: boolean;
  api_key_source: "env" | "db" | "none" | string;
  env_var_name: string | null;
  created_at: number;
  updated_at: number;
}

export interface AiProviderUpsert {
  id?: string | null;
  name: string;
  preset?: string;
  base_url: string;
  api_key?: string | null;
  clear_api_key?: boolean;
  default_model: string;
  timeout_secs?: number;
  enabled?: boolean;
  env_var_name?: string | null;
}

export interface AiProviderTestRequest {
  provider_id?: string | null;
  base_url?: string | null;
  api_key?: string | null;
  model?: string | null;
  timeout_secs?: number | null;
  env_var_name?: string | null;
}

export interface AiTestResult {
  ok: boolean;
  latency_ms: number;
  model: string;
  reply_preview: string;
  error: string | null;
}

export interface AiTaskRouteConfig {
  task: AiTaskKind;
  enabled: boolean;
  provider_id: string | null;
  model_override: string | null;
  temperature: number;
  timeout_secs: number | null;
  confidence_threshold: number;
  score_gap_threshold: number;
  custom_prompt: string | null;
  default_prompt: string;
}

export interface AiTaskRoutePatch {
  enabled: boolean;
  provider_id: string | null;
  model_override: string | null;
  temperature: number;
  timeout_secs: number | null;
  confidence_threshold: number;
  score_gap_threshold: number;
  custom_prompt: string | null;
}

export interface AiGlobalConfig {
  enabled: boolean;
  daily_limit: number;
  max_concurrency: number;
  circuit_breaker_threshold: number;
  circuit_breaker_cooldown_secs: number;
  cache_ttl_hours: number;
  allow_member_ai_assist: boolean;
}

export interface AiUsageStats {
  today_calls: number;
  today_success: number;
  today_failed: number;
  today_cache_hits: number;
  today_prompt_tokens: number;
  today_completion_tokens: number;
  total_cache_entries: number;
  cache_hit_rate: number;
  circuit_open: boolean;
  circuit_open_until: number | null;
  consecutive_failures: number;
  daily_limit: number;
}

export interface AiCallLogEntry {
  id: number;
  task: AiTaskKind;
  provider_name: string;
  model: string;
  status: string;
  latency_ms: number;
  prompt_tokens: number;
  completion_tokens: number;
  input_preview: string;
  output_preview: string;
  error_message: string | null;
  created_at: number;
}

export interface AiAdminOverview {
  config: AiGlobalConfig;
  providers: AiProviderConfig[];
  routes: AiTaskRouteConfig[];
  stats: AiUsageStats;
}

export interface AiPlaygroundRequest {
  task: AiTaskKind;
  input: string;
  uploader?: string | null;
  extra?: string | null;
}

export interface AiPlaygroundResponse {
  ok: boolean;
  latency_ms: number;
  cached: boolean;
  result_json: unknown;
  error: string | null;
}

export interface AiQueryRewriteInfo {
  original_query: string;
  effective_query: string;
  artist_hint: string | null;
  song_hint: string | null;
  tags: string[];
  reason: string;
}

export interface AdminSystemConfig {
  registration_mode: "invite_only" | "open" | "closed" | string;
  site_notice: string;
  ai_enabled: boolean;
  allow_member_ai_assist: boolean;
  server_version: string;
  auth_mode: string;
  user_count: number;
}

export interface AdminSystemConfigPatch {
  registration_mode?: string;
  site_notice?: string;
  ai_enabled?: boolean;
  allow_member_ai_assist?: boolean;
}

export interface LanServerStatus {
  running: boolean;
  bind_addr: string;
  urls: string[];
  auth_required: boolean;
}

export interface CloudConnectionStatus {
  connected: boolean;
  server_url: string | null;
  user: UserProfile | null;
  health: ServerHealth | null;
}

export type AppCommand =
  | { type: "play_track"; payload: { track: Track; replace_queue: Track[] | null } }
  | { type: "play_queue_index"; payload: { index: number } }
  | { type: "toggle_play_pause" }
  | { type: "pause" }
  | { type: "resume" }
  | { type: "stop" }
  | { type: "next_track" }
  | { type: "prev_track" }
  | { type: "seek"; payload: { position_ms: number } }
  | { type: "set_volume"; payload: { volume: number } }
  | { type: "set_speed"; payload: { speed: number } }
  | { type: "set_repeat_mode"; payload: { mode: RepeatMode } }
  | { type: "set_quality_override"; payload: { quality: QualityTier } }
  | { type: "set_eq"; payload: { eq: EqSettings } }
  | { type: "enqueue_next"; payload: { track: Track } }
  | { type: "remove_from_queue"; payload: { index: number } }
  | { type: "clear_queue" }
  | { type: "trigger_recognition"; payload: { track_id: string; force: boolean } }
  | {
      type: "update_track_trim";
      payload: { track_id: string; trim_start_ms: number; trim_end_ms: number };
    }
  | {
      type: "update_track_metadata";
      payload: {
        track_id: string;
        title: string;
        artist: string;
        album: string | null;
        lyric_offset_ms: number;
      };
    }
  | {
      type: "split_track_into_playlist";
      payload: { source_track_id: string; playlist_name: string };
    }
  | { type: "toggle_like"; payload: { track: Track } }
  | { type: "create_playlist"; payload: { name: string; description: string } }
  | { type: "delete_playlist"; payload: { playlist_id: string } }
  | { type: "add_track_to_playlist"; payload: { playlist_id: string; track: Track } }
  | { type: "remove_track_from_playlist"; payload: { playlist_id: string; track_id: string } }
  | { type: "import_bili_fav"; payload: { media_id: number; title: string | null } }
  | { type: "play_search_result"; payload: { track: Track; replace_queue: Track[] } }
  | { type: "recommendation_feedback"; payload: { track_id: string; action: string } }
  | { type: "dislike_track"; payload: { track_id: string } }
  | { type: "start_private_fm" }
  | {
      type: "start_external_import";
      payload: {
        source_input: string;
        playlist_name: string | null;
        preference: ImportPreference;
      };
    }
  | { type: "pause_import_job"; payload: { job_id: string } }
  | { type: "retry_failed_imports"; payload: { job_id: string; preference: ImportPreference } }
  | { type: "resume_import_job"; payload: { job_id: string } }
  | { type: "select_import_candidate"; payload: { item_id: number; bvid: string } }
  | { type: "logout_bili" }
  | { type: "like_bili_video"; payload: { bvid: string } }
  | { type: "update_settings"; payload: { settings: AppSettings } }
  | { type: "clear_audio_cache" };

export type CoreEvent =
  | { event: "player_snapshot"; data: PlayerSnapshot }
  | { event: "playback_status_changed"; data: { status: PlaybackStatus } }
  | {
      event: "progress_tick";
      data: { position_ms: number; duration_ms: number; lyric_line: string | null };
    }
  | { event: "spectrum_frame"; data: { bins: number[] } }
  | { event: "recognition_completed"; data: { track_id: string; result: RecognitionResult } }
  | { event: "import_job_updated"; data: { job: ImportJob } }
  | { event: "auth_state_changed"; data: { auth: AuthState } }
  | { event: "settings_changed"; data: { settings: AppSettings } }
  | { event: "library_changed" }
  | { event: "toast"; data: { level: string; message: string } };
