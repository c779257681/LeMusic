use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use chrono::Utc;
use lemusic_ai::{AiMatchRerankInput, MatchRerankCandidate};
use lemusic_domain::{
    AiQueryRewriteInfo, AnalysisStatus, ArtistCard, BiliSearchCandidate, CoreEvent, DomainError,
    DomainResult, PinSourceRequest, QueryKind, ResolveSourceRequest, ResolveSourceResponse,
    SearchDegradeInfo, SearchIntent, SearchMode, SearchRequest, SearchResponse, SearchResultItem,
    SearchScope, SearchSort, SearchSuggestion, SearchVersionFilter, SourceBindStatus,
    TitleConfidence, Track, VersionTag, WorkSourceMapping,
};
use lemusic_provider::{search_public_catalog, BiliPagedSearch, CatalogSearchResult};
use lemusic_search::{
    artist_aliases, canonical_work_key, classify_query, dedup_and_fold_results, is_music_tid,
    matches_version_filter, normalize_key, parse_bili_title, parse_input_intent, primary_artist,
    resolve_canonical_artist, score_bili_candidate, score_source_match_for_work, tokenize,
    ParsedInputIntent, QueryAnalysis, RerankContext, TitleParseContext,
};
use parking_lot::Mutex;

use crate::LeMusicCore;

const SEARCH_CACHE_TTL: Duration = Duration::from_secs(300);
const CATALOG_CACHE_TTL: Duration = Duration::from_secs(600);
const SUGGEST_CACHE_TTL: Duration = Duration::from_secs(600);
const VIDEO_CACHE_TTL: Duration = Duration::from_secs(900);
const WORK_BINDING_TTL_SECS: i64 = 7 * 86_400;

struct TtlCache<V> {
    ttl: Duration,
    max_entries: usize,
    entries: Mutex<HashMap<String, (Instant, V)>>,
}

impl<V: Clone> TtlCache<V> {
    fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            ttl,
            max_entries,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn get(&self, key: &str) -> Option<V> {
        let mut map = self.entries.lock();
        if let Some((ts, val)) = map.get(key) {
            if ts.elapsed() < self.ttl {
                return Some(val.clone());
            }
            map.remove(key);
        }
        None
    }

    fn put(&self, key: String, val: V) {
        let mut map = self.entries.lock();
        if map.len() >= self.max_entries {
            // Evict expired first, then oldest
            let ttl = self.ttl;
            map.retain(|_, (ts, _)| ts.elapsed() < ttl);
            if map.len() >= self.max_entries {
                if let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, (ts, _))| *ts)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest_key);
                }
            }
        }
        map.insert(key, (Instant::now(), val));
    }
}

pub(crate) struct SearchCaches {
    bili_search: TtlCache<BiliPagedSearch>,
    catalog_search: TtlCache<CatalogSearchResult>,
    suggest: TtlCache<Vec<String>>,
    video_tracks: TtlCache<(String, Vec<Track>)>,
}

impl Default for SearchCaches {
    fn default() -> Self {
        Self {
            bili_search: TtlCache::new(SEARCH_CACHE_TTL, 100),
            catalog_search: TtlCache::new(CATALOG_CACHE_TTL, 150),
            suggest: TtlCache::new(SUGGEST_CACHE_TTL, 200),
            video_tracks: TtlCache::new(VIDEO_CACHE_TTL, 120),
        }
    }
}

impl LeMusicCore {
    /// Unified dual-track search entry point used by Desktop Tauri, PC/Mobile Web, and CLI.
    pub async fn search(&self, req: SearchRequest) -> DomainResult<SearchResponse> {
        let raw_q = req.query.trim();
        let page = req.page.clamp(1, 50);
        let page_size = req.page_size.clamp(1, 50);
        if raw_q.is_empty() {
            return Ok(empty_response(
                "",
                req.mode.unwrap_or(SearchMode::MusicCatalog),
                SearchIntent::Keyword,
                QueryKind::SongOrGeneral,
                req.scope,
                req.sort,
                page,
                page_size,
            ));
        }

        // Step 1: Smart Intent Router (resolves shortlinks hop-by-hop safely first)
        let mut intent = parse_input_intent(raw_q);
        if let ParsedInputIntent::BiliShortLink { url } = intent {
            let final_url = self.provider.resolve_short_link_url(&url).await?;
            intent = parse_input_intent(&final_url);
            if matches!(intent, ParsedInputIntent::BiliShortLink { .. }) {
                return Err(DomainError::InvalidInput(
                    "短链未指向受支持的 B 站视频或收藏夹".into(),
                ));
            }
        }

        match intent {
            ParsedInputIntent::BiliVideo {
                bvid,
                highlight_part,
            } => {
                let (title, tracks) = self.expand_video_tracks_cached(&bvid).await?;
                let items = self.tracks_to_direct_items(tracks, TitleConfidence::ParsedHigh);
                let total = items.len() as u64;
                Ok(SearchResponse {
                    query: raw_q.to_string(),
                    normalized_query: bvid.clone(),
                    mode: SearchMode::BiliDirect,
                    intent: SearchIntent::BiliVideo,
                    query_kind: QueryKind::DirectResource,
                    scope: req.scope,
                    sort: req.sort,
                    page: 1,
                    page_size: items.len().max(1) as u32,
                    total_estimate: Some(total),
                    has_more: false,
                    artist_card: None,
                    local_matches: vec![],
                    items,
                    highlight_part,
                    collection_title: Some(title),
                    collection_ref: Some(bvid),
                    external_platform: None,
                    suggest_expand_all_zones: false,
                    degrade: None,
                    ai_rewrite: None,
                })
            }
            ParsedInputIntent::BiliAid {
                aid,
                highlight_part,
            } => {
                let info = self.provider.get_video_info_by_aid(aid).await?;
                let bvid = info.bvid.clone();
                let (title, tracks) = self.build_tracks_from_video_info(&info);
                let tracks = self.hydrate_track_list(tracks);
                self.search_caches
                    .video_tracks
                    .put(bvid.clone(), (title.clone(), tracks.clone()));
                let items = self.tracks_to_direct_items(tracks, TitleConfidence::ParsedHigh);
                let total = items.len() as u64;
                Ok(SearchResponse {
                    query: raw_q.to_string(),
                    normalized_query: bvid.clone(),
                    mode: SearchMode::BiliDirect,
                    intent: SearchIntent::BiliVideo,
                    query_kind: QueryKind::DirectResource,
                    scope: req.scope,
                    sort: req.sort,
                    page: 1,
                    page_size: items.len().max(1) as u32,
                    total_estimate: Some(total),
                    has_more: false,
                    artist_card: None,
                    local_matches: vec![],
                    items,
                    highlight_part,
                    collection_title: Some(title),
                    collection_ref: Some(bvid),
                    external_platform: None,
                    suggest_expand_all_zones: false,
                    degrade: None,
                    ai_rewrite: None,
                })
            }
            ParsedInputIntent::BiliFav { media_id } => {
                let (folder_title, total, has_more, medias) =
                    self.provider.get_fav_folder_page(media_id, page).await?;
                let known_artists = self.storage.list_known_artists().unwrap_or_default();
                let verified_mids = self.storage.list_verified_label_mids().unwrap_or_default();
                let mut items = self.candidates_to_items(
                    medias,
                    &TitleParseContext {
                        target_artist: None,
                        target_song: None,
                        known_artists: Some(&known_artists),
                    },
                    &verified_mids,
                    None,
                );
                self.hydrate_search_items(&mut items);
                Ok(SearchResponse {
                    query: raw_q.to_string(),
                    normalized_query: format!("ml{media_id}"),
                    mode: SearchMode::BiliDirect,
                    intent: SearchIntent::BiliFav,
                    query_kind: QueryKind::DirectResource,
                    scope: req.scope,
                    sort: req.sort,
                    page,
                    page_size: 20,
                    total_estimate: Some(total),
                    has_more,
                    artist_card: None,
                    local_matches: vec![],
                    items,
                    highlight_part: None,
                    collection_title: Some(folder_title),
                    collection_ref: Some(media_id.to_string()),
                    external_platform: None,
                    suggest_expand_all_zones: false,
                    degrade: None,
                    ai_rewrite: None,
                })
            }
            ParsedInputIntent::BiliSpace { mid } => {
                let music_only = req.scope != SearchScope::AllZones;
                let (up_name, total, has_more, cands) = self
                    .provider
                    .get_space_videos_page(mid, page, music_only)
                    .await?;
                let known_artists = self.storage.list_known_artists().unwrap_or_default();
                let verified_mids = self.storage.list_verified_label_mids().unwrap_or_default();
                let mut items = self.candidates_to_items(
                    cands,
                    &TitleParseContext {
                        target_artist: None,
                        target_song: None,
                        known_artists: Some(&known_artists),
                    },
                    &verified_mids,
                    None,
                );
                self.hydrate_search_items(&mut items);
                Ok(SearchResponse {
                    query: raw_q.to_string(),
                    normalized_query: format!("mid:{mid}"),
                    mode: SearchMode::BiliDirect,
                    intent: SearchIntent::BiliSpace,
                    query_kind: QueryKind::DirectResource,
                    scope: req.scope,
                    sort: req.sort,
                    page,
                    page_size: 20,
                    total_estimate: Some(total),
                    has_more,
                    artist_card: None,
                    local_matches: vec![],
                    items,
                    highlight_part: None,
                    collection_title: Some(up_name),
                    collection_ref: Some(mid.to_string()),
                    external_platform: None,
                    suggest_expand_all_zones: false,
                    degrade: None,
                    ai_rewrite: None,
                })
            }
            ParsedInputIntent::ExternalPlaylistHint { platform, raw_url } => Ok(SearchResponse {
                query: raw_q.to_string(),
                normalized_query: raw_url.clone(),
                mode: SearchMode::MusicCatalog,
                intent: SearchIntent::ExternalPlaylistHint,
                query_kind: QueryKind::DirectResource,
                scope: req.scope,
                sort: req.sort,
                page: 1,
                page_size,
                total_estimate: Some(0),
                has_more: false,
                artist_card: None,
                local_matches: vec![],
                items: vec![],
                highlight_part: None,
                collection_title: Some(format!("{platform}歌单链接")),
                collection_ref: Some(raw_url),
                external_platform: Some(platform),
                suggest_expand_all_zones: false,
                degrade: None,
                ai_rewrite: None,
            }),
            ParsedInputIntent::LocalOnly { query } => {
                self.search_local_only(&query, req.version, page, page_size)
            }
            ParsedInputIntent::Keyword { query } => {
                if req.scope == SearchScope::Local {
                    return self.search_local_only(&query, req.version, page, page_size);
                }
                self.search_keyword_dual_track(query, req, page, page_size)
                    .await
            }
            ParsedInputIntent::BiliShortLink { .. } => unreachable!(),
        }
    }

    async fn search_keyword_dual_track(
        &self,
        query: String,
        mut req: SearchRequest,
        page: u32,
        page_size: u32,
    ) -> DomainResult<SearchResponse> {
        let known_artists = self.storage.list_known_artists().unwrap_or_default();
        let verified_mids = self.storage.list_verified_label_mids().unwrap_or_default();
        let mut analysis = classify_query(&query, &known_artists);
        let original_query = query.clone();
        let mut effective_query = query.clone();
        let mut ai_rewrite_info: Option<AiQueryRewriteInfo> = None;

        // AI Task 4 (query_rewrite): Rewrite natural-language / mood / scene / vague-memory queries
        if page == 1
            && analysis.kind == QueryKind::SongOrGeneral
            && analysis.target_artist.is_none()
            && analysis.target_song.is_none()
        {
            if let Some(ai) = self.active_ai() {
                if let Some(rw) = ai.rewrite_query(&query, false).await {
                    let candidate_q = match (&rw.artist_hint, &rw.song_hint) {
                        (Some(a), Some(s)) => format!("{a} {s}"),
                        (None, Some(s)) => s.clone(),
                        (Some(a), None) => a.clone(),
                        (None, None) => rw
                            .rewritten_queries
                            .first()
                            .cloned()
                            .unwrap_or_else(|| query.clone()),
                    };
                    if !candidate_q.trim().is_empty() {
                        effective_query = candidate_q;
                        analysis = classify_query(&effective_query, &known_artists);
                    }
                    if req.version == SearchVersionFilter::All {
                        if let Some(vh) = rw.version_hint.as_deref() {
                            req.version = match vh {
                                "original_only" => SearchVersionFilter::OriginalOnly,
                                "live" => SearchVersionFilter::Live,
                                "cover" => SearchVersionFilter::Cover,
                                "instrumental" => SearchVersionFilter::Instrumental,
                                _ => SearchVersionFilter::All,
                            };
                        }
                    }
                    ai_rewrite_info = Some(AiQueryRewriteInfo {
                        original_query: original_query.clone(),
                        effective_query: effective_query.clone(),
                        artist_hint: rw.artist_hint,
                        song_hint: rw.song_hint,
                        tags: rw.tags,
                        reason: rw.reason,
                    });
                }
            }
        }

        let use_catalog = self.settings.read().use_catalog_search;

        let effective_mode = match req.mode {
            Some(m) => m,
            None => {
                if !use_catalog
                    || analysis.kind == QueryKind::UgcExplicit
                    || matches!(req.scope, SearchScope::MusicZone | SearchScope::AllZones)
                    || req.tid.is_some()
                    || req.sort != SearchSort::Smart
                {
                    SearchMode::BiliDirect
                } else {
                    SearchMode::MusicCatalog
                }
            }
        };

        let mut resp = if effective_mode == SearchMode::MusicCatalog {
            match self
                .search_track_a_catalog(
                    &effective_query,
                    &analysis,
                    req.scope,
                    req.sort,
                    req.version,
                    page,
                    page_size,
                    &verified_mids,
                )
                .await
            {
                Ok(resp) if !resp.items.is_empty() || page > 1 => resp,
                Ok(_) | Err(_) => {
                    // Transparently degrade to Track B (Bilibili Enhanced Direct Search)
                    let mut fallback = self
                        .search_track_b_bili(
                            &effective_query,
                            &analysis,
                            req.scope,
                            req.tid,
                            req.sort,
                            req.version,
                            page,
                            page_size,
                            &known_artists,
                            &verified_mids,
                        )
                        .await?;
                    if fallback.degrade.is_none() && use_catalog {
                        fallback.degrade = Some(SearchDegradeInfo {
                            reason: "catalog_unavailable".into(),
                            message: "公开曲目目录未命中，已自动切换至 B 站增强直搜".into(),
                            retry_after_sec: None,
                            fallback_to_local: false,
                        });
                    }
                    fallback
                }
            }
        } else {
            self.search_track_b_bili(
                &effective_query,
                &analysis,
                req.scope,
                req.tid,
                req.sort,
                req.version,
                page,
                page_size,
                &known_artists,
                &verified_mids,
            )
            .await?
        };

        // Attach AI rewrite metadata & merge tag-recalled local catalog songs when tags were inferred
        if let Some(info) = ai_rewrite_info {
            if !info.tags.is_empty() && page == 1 {
                let tag_hits =
                    lemusic_recommender::recall_songs_by_tags(&self.storage, &info.tags, 6);
                let mut existing_ids: HashSet<String> = resp
                    .local_matches
                    .iter()
                    .map(|i| i.track.id.clone())
                    .collect();
                for (t, sc) in tag_hits {
                    if !existing_ids.insert(t.id.clone()) {
                        continue;
                    }
                    let wk = canonical_work_key(&t.artist, &t.title);
                    resp.local_matches.push(SearchResultItem {
                        artist_reliable: !t.artist.is_empty() && t.artist != "未知歌手",
                        uploader: t.album.clone().unwrap_or_default(),
                        uploader_mid: 0,
                        is_verified_label: false,
                        play_count: 0,
                        tid: 3,
                        part_count: None,
                        version_tags: vec![],
                        in_library: t.is_liked,
                        rank_score: sc,
                        badges: vec!["AI场景匹配".into()],
                        work_key: Some(wk),
                        source_status: SourceBindStatus::Ready,
                        title_confidence: TitleConfidence::ParsedHigh,
                        track: t,
                        alternatives: vec![],
                    });
                }
            }
            resp.query = original_query;
            resp.ai_rewrite = Some(info);
        }

        Ok(resp)
    }

    #[allow(clippy::too_many_arguments)]
    async fn search_track_a_catalog(
        &self,
        query: &str,
        analysis: &QueryAnalysis,
        scope: SearchScope,
        sort: SearchSort,
        version: SearchVersionFilter,
        page: u32,
        page_size: u32,
        verified_mids: &HashSet<u64>,
    ) -> DomainResult<SearchResponse> {
        let local_all = self.recall_local_and_label_items(query, analysis, verified_mids);

        // Index local & verified-label items by canonical work key for instant pre-binding
        let mut ready_by_work: HashMap<String, SearchResultItem> = HashMap::new();
        for item in &local_all {
            if let Some(ref wk) = item.work_key {
                ready_by_work
                    .entry(wk.clone())
                    .and_modify(|cur| {
                        if !cur.in_library && item.in_library {
                            *cur = item.clone();
                        } else if !cur.is_verified_label && item.is_verified_label {
                            *cur = item.clone();
                        }
                    })
                    .or_insert_with(|| item.clone());
            }
        }

        let cache_key = format!(
            "{}:{:?}:{}:{}",
            analysis.normalized_query, analysis.kind, page, page_size
        );
        let cat_res = if let Some(cached) = self.search_caches.catalog_search.get(&cache_key) {
            Ok(cached)
        } else {
            let res = search_public_catalog(
                self.provider.public_client(),
                query,
                analysis.kind,
                analysis.target_artist.as_deref(),
                analysis.target_song.as_deref(),
                page,
                page_size,
            )
            .await;
            if let Ok(ref ok) = res {
                self.search_caches.catalog_search.put(cache_key, ok.clone());
            }
            res
        };

        let cat = match cat_res {
            Ok(c) => c,
            Err(e) => {
                // If local / verified-label pool has strong results (e.g. offline), still serve them!
                if !local_all.is_empty() {
                    let mut items = local_all;
                    items.retain(|it| matches_version_filter(it, version));
                    self.hydrate_search_items(&mut items);
                    let total = items.len() as u64;
                    let card = build_artist_card_from_items(analysis, &items);
                    return Ok(SearchResponse {
                        query: query.to_string(),
                        normalized_query: analysis.normalized_query.clone(),
                        mode: SearchMode::MusicCatalog,
                        intent: SearchIntent::Keyword,
                        query_kind: analysis.kind,
                        scope,
                        sort,
                        page: 1,
                        page_size,
                        total_estimate: Some(total),
                        has_more: false,
                        artist_card: card,
                        local_matches: vec![],
                        items,
                        highlight_part: None,
                        collection_title: None,
                        collection_ref: None,
                        external_platform: None,
                        suggest_expand_all_zones: false,
                        degrade: Some(SearchDegradeInfo {
                            reason: "catalog_unavailable".into(),
                            message: "公开曲目目录暂不可用，已优先展示本地及已同步官方曲库".into(),
                            retry_after_sec: None,
                            fallback_to_local: true,
                        }),
                        ai_rewrite: None,
                    });
                }
                return Err(e);
            }
        };

        // Batch-query work_source_map for all catalog work keys
        let keys: Vec<String> = cat.songs.iter().map(|s| s.work_key.clone()).collect();
        let mappings = self
            .storage
            .get_work_sources_batch(&keys)
            .unwrap_or_default();

        let now = Utc::now().timestamp();
        let mut items: Vec<SearchResultItem> = Vec::with_capacity(cat.songs.len() + 6);
        let mut seen_work: HashSet<String> = HashSet::new();

        for song in cat.songs {
            if !seen_work.insert(song.work_key.clone()) {
                continue;
            }
            let mut badges: Vec<String> = song
                .version_tags
                .iter()
                .map(|t| t.label().to_string())
                .collect();

            // Check instant pre-binding priority: 1) Local/Verified-label ready item -> 2) work_source_map -> 3) LazyPending
            if let Some(ready) = ready_by_work.get(&song.work_key) {
                let mut bound = ready.clone();
                // Keep crisp canonical catalog title/artist/album/cover while preserving bound bvid/cid/is_liked
                bound.track.title = song.title.clone();
                bound.track.artist = song.artist.clone();
                if song.album.is_some() {
                    bound.track.album = song.album.clone();
                }
                if bound.track.cover_url.is_empty() && !song.cover_url.is_empty() {
                    bound.track.cover_url = song.cover_url.clone();
                }
                bound.title_confidence = TitleConfidence::CatalogVerified;
                bound.artist_reliable = true;
                bound.source_status = SourceBindStatus::Ready;
                bound.rank_score = song.score.max(bound.rank_score);
                if bound.is_verified_label && !bound.badges.iter().any(|b| b == "官方厂牌") {
                    bound.badges.insert(0, "官方厂牌".into());
                } else if bound.in_library && !bound.badges.iter().any(|b| b == "在曲库中") {
                    bound.badges.insert(0, "在曲库中".into());
                }
                items.push(bound);
            } else if let Some(mapped) = mappings
                .get(&song.work_key)
                .filter(|m| m.user_pinned || (now - m.updated_at) <= WORK_BINDING_TTL_SECS)
            {
                let track_id = format!("bili:{}:p{}", mapped.bvid, mapped.part_index);
                if mapped.user_pinned {
                    badges.push("已指定音源".into());
                } else {
                    badges.push("已就绪".into());
                }
                let track = Track {
                    id: track_id,
                    source_id: format!("bili:{}", mapped.bvid),
                    bvid: Some(mapped.bvid.clone()),
                    cid: mapped.cid,
                    part_index: mapped.part_index,
                    title: song.title,
                    origin_title: mapped.title.clone(),
                    artist: song.artist,
                    album: song.album,
                    cover_url: song.cover_url,
                    total_dur_ms: song.duration_ms,
                    trim_start_ms: 0,
                    trim_end_ms: song.duration_ms,
                    loudness_lufs: None,
                    chromaprint: None,
                    audio_embedding: None,
                    lyric_content: None,
                    lyric_offset_ms: 0,
                    analysis_status: AnalysisStatus::Pending,
                    analysis_method: None,
                    quality_tier: None,
                    is_user_edited: true,
                    is_liked: false,
                    is_invalid: false,
                    created_at: now,
                };
                items.push(SearchResultItem {
                    track,
                    work_key: Some(song.work_key),
                    source_status: SourceBindStatus::Ready,
                    title_confidence: TitleConfidence::CatalogVerified,
                    artist_reliable: true,
                    uploader: String::new(),
                    uploader_mid: 0,
                    is_verified_label: false,
                    play_count: 0,
                    tid: 3,
                    part_count: None,
                    version_tags: song.version_tags,
                    in_library: false,
                    rank_score: song.score,
                    badges,
                    alternatives: vec![],
                });
            } else {
                let work_id = format!("work:{}", song.work_key);
                let track = Track {
                    id: work_id.clone(),
                    source_id: work_id,
                    bvid: None,
                    cid: None,
                    part_index: 1,
                    title: song.title,
                    origin_title: String::new(),
                    artist: song.artist,
                    album: song.album,
                    cover_url: song.cover_url,
                    total_dur_ms: song.duration_ms,
                    trim_start_ms: 0,
                    trim_end_ms: song.duration_ms,
                    loudness_lufs: None,
                    chromaprint: None,
                    audio_embedding: None,
                    lyric_content: None,
                    lyric_offset_ms: 0,
                    analysis_status: AnalysisStatus::Pending,
                    analysis_method: None,
                    quality_tier: None,
                    is_user_edited: true,
                    is_liked: false,
                    is_invalid: false,
                    created_at: now,
                };
                items.push(SearchResultItem {
                    track,
                    work_key: Some(song.work_key),
                    source_status: SourceBindStatus::LazyPending,
                    title_confidence: TitleConfidence::CatalogVerified,
                    artist_reliable: true,
                    uploader: String::new(),
                    uploader_mid: 0,
                    is_verified_label: false,
                    play_count: 0,
                    tid: 3,
                    part_count: None,
                    version_tags: song.version_tags,
                    in_library: false,
                    rank_score: song.score,
                    badges,
                    alternatives: vec![],
                });
            }
        }

        // On page 1, include any extra local library / verified-label tracks not already returned by external catalog
        let mut local_matches = Vec::new();
        if page == 1 {
            for item in local_all {
                if item.in_library && local_matches.len() < 5 {
                    local_matches.push(item.clone());
                }
                if let Some(ref wk) = item.work_key {
                    if !seen_work.contains(wk) && items.len() < page_size as usize {
                        seen_work.insert(wk.clone());
                        items.push(item);
                    }
                }
            }
        }

        items.retain(|it| matches_version_filter(it, version));
        self.hydrate_search_items(&mut items);
        self.hydrate_search_items(&mut local_matches);

        let mut artist_card = cat.artist_card;
        if let Some(ref mut card) = artist_card {
            card.local_track_count = local_matches
                .iter()
                .filter(|it| {
                    normalize_key(resolve_canonical_artist(&it.track.artist).unwrap_or(&it.track.artist))
                        == normalize_key(&card.name)
                })
                .count();
        } else if analysis.kind == QueryKind::ArtistQuery {
            artist_card = build_artist_card_from_items(analysis, &items);
        }

        Ok(SearchResponse {
            query: query.to_string(),
            normalized_query: analysis.normalized_query.clone(),
            mode: SearchMode::MusicCatalog,
            intent: SearchIntent::Keyword,
            query_kind: analysis.kind,
            scope,
            sort,
            page,
            page_size,
            total_estimate: Some(cat.total_estimate.max(items.len() as u64)),
            has_more: cat.has_more,
            artist_card,
            local_matches,
            items,
            highlight_part: None,
            collection_title: None,
            collection_ref: None,
            external_platform: None,
            suggest_expand_all_zones: false,
            degrade: None,
            ai_rewrite: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn search_track_b_bili(
        &self,
        query: &str,
        analysis: &QueryAnalysis,
        scope: SearchScope,
        explicit_tid: Option<u32>,
        sort: SearchSort,
        version: SearchVersionFilter,
        page: u32,
        page_size: u32,
        known_artists: &HashSet<String>,
        verified_mids: &HashSet<u64>,
    ) -> DomainResult<SearchResponse> {
        let mut local_matches = if page == 1 {
            let mut m = self.recall_local_and_label_items(query, analysis, verified_mids);
            m.truncate(5);
            m
        } else {
            vec![]
        };

        let bili_order = match sort {
            SearchSort::Smart => "totalrank",
            SearchSort::PlayCount => "click",
            SearchSort::Latest => "pubdate",
            SearchSort::Favorites => "stow",
        };
        let effective_tid = explicit_tid.or(match scope {
            SearchScope::All | SearchScope::MusicZone => Some(3),
            SearchScope::AllZones | SearchScope::Local => None,
        });

        let logged_in = self.provider.get_credentials().is_some();
        let cache_key = format!(
            "{}:{:?}:{}:{}:{}",
            analysis.normalized_query, effective_tid, bili_order, page, logged_in
        );

        let paged_res = if let Some(cached) = self.search_caches.bili_search.get(&cache_key) {
            Ok(cached)
        } else {
            let res = self
                .provider
                .search_videos_paged(query, effective_tid, bili_order, page)
                .await;
            if let Ok(ref ok) = res {
                self.search_caches.bili_search.put(cache_key, ok.clone());
            }
            res
        };

        let mut paged = match paged_res {
            Ok(p) => p,
            Err(DomainError::RateLimited { message, .. }) => {
                // Graceful degradation: serve local/offline-label matches instead of dead screen!
                let mut fallback_items =
                    self.recall_local_and_label_items(query, analysis, verified_mids);
                fallback_items.retain(|it| matches_version_filter(it, version));
                self.hydrate_search_items(&mut fallback_items);
                return Ok(SearchResponse {
                    query: query.to_string(),
                    normalized_query: analysis.normalized_query.clone(),
                    mode: SearchMode::BiliDirect,
                    intent: SearchIntent::Keyword,
                    query_kind: analysis.kind,
                    scope,
                    sort,
                    page,
                    page_size,
                    total_estimate: Some(fallback_items.len() as u64),
                    has_more: false,
                    artist_card: build_artist_card_from_items(analysis, &fallback_items),
                    local_matches: vec![],
                    items: fallback_items,
                    highlight_part: None,
                    collection_title: None,
                    collection_ref: None,
                    external_platform: None,
                    suggest_expand_all_zones: false,
                    degrade: Some(SearchDegradeInfo {
                        reason: "rate_limited".into(),
                        message,
                        retry_after_sec: self.provider.interactive_cooldown_remaining_sec().or(Some(30)),
                        fallback_to_local: true,
                    }),
                    ai_rewrite: None,
                });
            }
            Err(e) => return Err(e),
        };

        // Artist-query enhancement on page 1: supplement with MV partition (tid=193) if regular results are noisy
        if analysis.kind == QueryKind::ArtistQuery
            && page == 1
            && sort == SearchSort::Smart
            && effective_tid == Some(3)
            && self.provider.interactive_cooldown_remaining_sec().is_none()
        {
            let mv_query = format!("{} MV", analysis.target_artist.as_deref().unwrap_or(query));
            let mv_key = format!("mv:{}:{logged_in}", normalize_key(&mv_query));
            let extra = if let Some(c) = self.search_caches.bili_search.get(&mv_key) {
                Some(c)
            } else if let Ok(r) = self
                .provider
                .search_videos_paged(&mv_query, Some(193), "totalrank", 1)
                .await
            {
                self.search_caches.bili_search.put(mv_key, r.clone());
                Some(r)
            } else {
                None
            };
            if let Some(mv_paged) = extra {
                let mut seen: HashSet<String> =
                    paged.candidates.iter().map(|c| c.bvid.clone()).collect();
                for c in mv_paged.candidates {
                    if seen.insert(c.bvid.clone()) {
                        paged.candidates.push(c);
                    }
                }
            }
        }

        let parse_ctx = TitleParseContext {
            target_artist: analysis.target_artist.as_deref(),
            target_song: analysis.target_song.as_deref(),
            known_artists: Some(known_artists),
        };
        let disliked: HashSet<String> = self
            .storage
            .disliked_tracks()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let (_, _, library_bvids) = self
            .storage
            .hydrate_tracks_snapshot(&[])
            .unwrap_or_default();
        let rerank_ctx = RerankContext {
            query: analysis,
            verified_mids,
            library_bvids: &library_bvids,
            disliked_ids: &disliked,
        };

        let mut items = self.candidates_to_items(
            paged.candidates,
            &parse_ctx,
            verified_mids,
            Some(&rerank_ctx),
        );

        if sort == SearchSort::Smart {
            items.sort_by(|a, b| {
                b.rank_score
                    .total_cmp(&a.rank_score)
                    .then_with(|| b.is_verified_label.cmp(&a.is_verified_label))
                    .then_with(|| is_music_tid(b.tid).cmp(&is_music_tid(a.tid)))
                    .then_with(|| b.play_count.cmp(&a.play_count))
                    .then_with(|| a.track.bvid.cmp(&b.track.bvid))
            });
        }

        items.retain(|it| matches_version_filter(it, version));

        let fold_same = sort == SearchSort::Smart
            && matches!(analysis.kind, QueryKind::ArtistQuery | QueryKind::SongOrGeneral);
        let mut items = dedup_and_fold_results(items, fold_same);

        self.hydrate_search_items(&mut items);
        self.hydrate_search_items(&mut local_matches);

        let suggest_expand_all_zones =
            effective_tid.is_some() && page == 1 && items.len() < 4;
        let has_more = paged.total_pages > page
            || (paged.total_results > (page as u64) * (page_size as u64));

        Ok(SearchResponse {
            query: query.to_string(),
            normalized_query: analysis.normalized_query.clone(),
            mode: SearchMode::BiliDirect,
            intent: SearchIntent::Keyword,
            query_kind: analysis.kind,
            scope,
            sort,
            page,
            page_size,
            total_estimate: if paged.total_results > 0 {
                Some(paged.total_results)
            } else {
                Some(items.len() as u64)
            },
            has_more,
            artist_card: if analysis.kind == QueryKind::ArtistQuery {
                build_artist_card_from_items(analysis, &items)
            } else {
                None
            },
            local_matches,
            items,
            highlight_part: None,
            collection_title: None,
            collection_ref: None,
            external_platform: None,
            suggest_expand_all_zones,
            degrade: None,
            ai_rewrite: None,
        })
    }

    fn search_local_only(
        &self,
        query: &str,
        version: SearchVersionFilter,
        page: u32,
        page_size: u32,
    ) -> DomainResult<SearchResponse> {
        let known_artists = self.storage.list_known_artists().unwrap_or_default();
        let verified_mids = self.storage.list_verified_label_mids().unwrap_or_default();
        let analysis = classify_query(query, &known_artists);
        let mut all = self.recall_local_and_label_items(query, &analysis, &verified_mids);
        all.retain(|it| matches_version_filter(it, version));
        self.hydrate_search_items(&mut all);

        let total = all.len() as u64;
        let start = ((page.saturating_sub(1)) * page_size) as usize;
        let end = (start + page_size as usize).min(all.len());
        let has_more = end < all.len();
        let items = if start < all.len() {
            all[start..end].to_vec()
        } else {
            vec![]
        };

        Ok(SearchResponse {
            query: query.to_string(),
            normalized_query: analysis.normalized_query.clone(),
            mode: SearchMode::MusicCatalog,
            intent: SearchIntent::LocalLibrary,
            query_kind: analysis.kind,
            scope: SearchScope::Local,
            sort: SearchSort::Smart,
            page,
            page_size,
            total_estimate: Some(total),
            has_more,
            artist_card: if analysis.kind == QueryKind::ArtistQuery {
                build_artist_card_from_items(&analysis, &items)
            } else {
                None
            },
            local_matches: vec![],
            items,
            highlight_part: None,
            collection_title: Some("本地曲库与已同步官方曲库".into()),
            collection_ref: None,
            external_platform: None,
            suggest_expand_all_zones: false,
            degrade: None,
            ai_rewrite: None,
        })
    }

    /// Recall matching tracks from user's local SQLite library + offline verified-label songs.
    fn recall_local_and_label_items(
        &self,
        query: &str,
        analysis: &QueryAnalysis,
        verified_mids: &HashSet<u64>,
    ) -> Vec<SearchResultItem> {
        let q_norm = &analysis.normalized_query;
        if q_norm.is_empty() {
            return vec![];
        }
        let tokens = tokenize(query);
        let target_artist_norm = analysis
            .target_artist
            .as_deref()
            .map(|a| normalize_key(resolve_canonical_artist(a).unwrap_or(a)))
            .unwrap_or_default();

        let (_, playlist_ids, _) = self.storage.hydrate_tracks_snapshot(&[]).unwrap_or_default();
        let mut results: Vec<SearchResultItem> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();

        let score_track = |t: &Track, in_lib: bool, verified: bool| -> f32 {
            let tn = normalize_key(&t.title);
            let an = normalize_key(resolve_canonical_artist(&t.artist).unwrap_or(&t.artist));
            let on = normalize_key(&t.origin_title);
            let mut sc: f32;
            if analysis.kind == QueryKind::ArtistQuery && !target_artist_norm.is_empty() {
                if an == target_artist_norm {
                    sc = 88.0;
                } else if an.contains(&target_artist_norm) {
                    sc = 60.0;
                } else {
                    return 0.0;
                }
            } else if tn == *q_norm {
                sc = 92.0;
            } else if an == *q_norm {
                sc = 86.0;
            } else if tn.contains(q_norm) || on.contains(q_norm) {
                sc = 74.0;
            } else if an.contains(q_norm) {
                sc = 66.0;
            } else if !tokens.is_empty() {
                let hay = format!("{tn} {an} {on}");
                let hit = tokens
                    .iter()
                    .filter(|tok| hay.contains(&normalize_key(tok)))
                    .count();
                if hit == tokens.len() {
                    sc = 70.0;
                } else if hit * 2 >= tokens.len() && tokens.len() >= 2 {
                    sc = 45.0;
                } else {
                    return 0.0;
                }
            } else {
                return 0.0;
            }
            if in_lib {
                sc += 6.0;
            }
            if t.is_liked {
                sc += 4.0;
            }
            if verified {
                sc += 5.0;
            }
            sc.clamp(0.0, 100.0)
        };

        // 1. User's local tracks (playlists, liked, recent)
        for t in self.storage.list_all_tracks(1500).unwrap_or_default() {
            if t.bvid.is_none() && !t.source_id.starts_with("local") {
                continue;
            }
            let in_lib = t.is_liked || playlist_ids.contains(&t.id);
            let sc = score_track(&t, in_lib, false);
            if sc <= 0.0 || !seen_ids.insert(t.id.clone()) {
                continue;
            }
            let wk = canonical_work_key(&t.artist, &t.title);
            let mut badges = Vec::new();
            if in_lib {
                badges.push("在曲库中".into());
            }
            results.push(SearchResultItem {
                artist_reliable: !t.artist.is_empty() && t.artist != "未知歌手",
                uploader: t.album.clone().unwrap_or_default(),
                uploader_mid: 0,
                is_verified_label: false,
                play_count: 0,
                tid: 3,
                part_count: None,
                version_tags: vec![],
                in_library: in_lib,
                rank_score: sc,
                badges,
                work_key: Some(wk),
                source_status: SourceBindStatus::Ready,
                title_confidence: if t.is_user_edited {
                    TitleConfidence::CatalogVerified
                } else {
                    TitleConfidence::ParsedHigh
                },
                track: t,
                alternatives: vec![],
            });
        }

        // 2. Offline verified-label catalog songs
        for (t, mid, plays) in self.storage.list_offline_label_tracks().unwrap_or_default() {
            if !seen_ids.insert(t.id.clone()) {
                continue;
            }
            let is_ver = mid != 0
                && (lemusic_domain::verified_label_by_mid(mid).is_some()
                    || verified_mids.contains(&mid));
            let sc = score_track(&t, false, is_ver);
            if sc <= 0.0 {
                continue;
            }
            let wk = canonical_work_key(&t.artist, &t.title);
            let mut badges = Vec::new();
            if is_ver {
                badges.push("官方厂牌".into());
            }
            results.push(SearchResultItem {
                artist_reliable: !t.artist.is_empty() && t.artist != "未知歌手",
                uploader: lemusic_domain::verified_label_by_mid(mid)
                    .unwrap_or("官方曲库")
                    .to_string(),
                uploader_mid: mid,
                is_verified_label: is_ver,
                play_count: plays,
                tid: 3,
                part_count: None,
                version_tags: vec![],
                in_library: false,
                rank_score: sc,
                badges,
                work_key: Some(wk),
                source_status: SourceBindStatus::Ready,
                title_confidence: TitleConfidence::ParsedHigh,
                track: t,
                alternatives: vec![],
            });
        }

        results.sort_by(|a, b| {
            b.rank_score
                .total_cmp(&a.rank_score)
                .then_with(|| b.in_library.cmp(&a.in_library))
                .then_with(|| b.play_count.cmp(&a.play_count))
        });
        results
    }

    /// Real-time grouped search suggestions (link intent + artists + local instant-play tracks + zero-cookie keywords).
    pub async fn search_suggest(&self, raw_q: &str) -> DomainResult<Vec<SearchSuggestion>> {
        let q = raw_q.trim();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut out: Vec<SearchSuggestion> = Vec::new();
        let mut seen_texts: HashSet<String> = HashSet::new();

        // 1. Direct link / ID recognition shortcut
        match parse_input_intent(q) {
            ParsedInputIntent::BiliVideo { bvid, .. } => {
                out.push(SearchSuggestion {
                    kind: "intent_link".into(),
                    text: bvid.clone(),
                    subtext: Some("解析 B 站视频并展开全部分 P".into()),
                    track: None,
                });
                return Ok(out);
            }
            ParsedInputIntent::BiliAid { aid, .. } => {
                out.push(SearchSuggestion {
                    kind: "intent_link".into(),
                    text: format!("av{aid}"),
                    subtext: Some("解析 B 站视频并展开全部分 P".into()),
                    track: None,
                });
                return Ok(out);
            }
            ParsedInputIntent::BiliShortLink { url } => {
                out.push(SearchSuggestion {
                    kind: "intent_link".into(),
                    text: url,
                    subtext: Some("安全解析 b23.tv 分享短链".into()),
                    track: None,
                });
                return Ok(out);
            }
            ParsedInputIntent::BiliFav { media_id } => {
                out.push(SearchSuggestion {
                    kind: "intent_link".into(),
                    text: format!("ml{media_id}"),
                    subtext: Some("解析 B 站收藏夹曲目".into()),
                    track: None,
                });
                return Ok(out);
            }
            ParsedInputIntent::ExternalPlaylistHint { platform, raw_url } => {
                out.push(SearchSuggestion {
                    kind: "intent_link".into(),
                    text: raw_url,
                    subtext: Some(format!("识别到{platform}歌单链接 · 前往跨平台导入")),
                    track: None,
                });
                return Ok(out);
            }
            _ => {}
        }

        let q_norm = normalize_key(q);

        // 2. Matching artists (built-in canonical artists + local library artists, up to 2)
        let mut artist_hits = 0usize;
        if let Some(canon) = resolve_canonical_artist(q) {
            if seen_texts.insert(normalize_key(canon)) {
                out.push(SearchSuggestion {
                    kind: "artist".into(),
                    text: canon.to_string(),
                    subtext: Some("歌手 · 查看代表单曲".into()),
                    track: None,
                });
                artist_hits += 1;
            }
        }
        if artist_hits < 2 && !q_norm.is_empty() {
            for &(canon, aliases) in lemusic_search::normalize::ARTIST_ALIASES {
                if artist_hits >= 2 {
                    break;
                }
                let ck = normalize_key(canon);
                let matched = ck.starts_with(&q_norm)
                    || aliases.iter().any(|a| normalize_key(a).starts_with(&q_norm));
                if matched && seen_texts.insert(ck) {
                    out.push(SearchSuggestion {
                        kind: "artist".into(),
                        text: canon.to_string(),
                        subtext: Some("歌手 · 查看代表单曲".into()),
                        track: None,
                    });
                    artist_hits += 1;
                }
            }
        }

        // 3. Instant local library tracks (up to 3, click-to-play!)
        let known_artists = self.storage.list_known_artists().unwrap_or_default();
        let verified_mids = self.storage.list_verified_label_mids().unwrap_or_default();
        let analysis = classify_query(q, &known_artists);
        let local_items = self.recall_local_and_label_items(q, &analysis, &verified_mids);
        for item in local_items.into_iter().take(3) {
            out.push(SearchSuggestion {
                kind: "local_track".into(),
                text: item.track.title.clone(),
                subtext: Some(format!(
                    "{}{}",
                    item.track.artist,
                    if item.in_library { " · 本地曲库" } else { " · 官方曲库" }
                )),
                track: Some(item.track),
            });
        }

        // 4. Online keyword completions (zero-cookie, cached 10 min, swallows errors)
        let kws = if let Some(cached) = self.search_caches.suggest.get(&q_norm) {
            cached
        } else {
            let fetched = self.provider.fetch_bili_suggest(q).await;
            if !fetched.is_empty() {
                self.search_caches.suggest.put(q_norm.clone(), fetched.clone());
            }
            fetched
        };
        let mut kw_added = 0usize;
        for kw in kws {
            if kw_added >= 5 {
                break;
            }
            let kn = normalize_key(&kw);
            if kn.is_empty() || !seen_texts.insert(kn) {
                continue;
            }
            out.push(SearchSuggestion {
                kind: "keyword".into(),
                text: kw,
                subtext: None,
                track: None,
            });
            kw_added += 1;
        }

        Ok(out)
    }

    /// Lazy precision source binder for a canonical catalog song (`POST /api/v1/search/resolve-source`).
    /// Also powers the "切换音源 (Top 5)" picker when `force_refresh == true`.
    pub async fn resolve_search_source(
        &self,
        req: ResolveSourceRequest,
    ) -> DomainResult<ResolveSourceResponse> {
        let now = Utc::now().timestamp();
        let work_key = if req.work_key.trim().is_empty() {
            canonical_work_key(&req.artist, &req.title)
        } else {
            req.work_key.clone()
        };
        let verified_mids = self.storage.list_verified_label_mids().unwrap_or_default();

        // 1. Fast path (when not explicitly refreshing for Top-5 picker): check work_source_map & offline verified label catalog
        if !req.force_refresh {
            if let Ok(Some(mapped)) = self.storage.get_work_source(&work_key) {
                if mapped.user_pinned || (now - mapped.updated_at) <= WORK_BINDING_TTL_SECS {
                    let mut track = build_bound_catalog_track(
                        &req.title,
                        &req.artist,
                        req.album.clone(),
                        &mapped.bvid,
                        mapped.cid,
                        mapped.part_index,
                        mapped.title.clone(),
                        String::new(),
                        req.reference_duration_ms.unwrap_or(0),
                        now,
                    );
                    if let Ok(Some(saved)) = self.storage.get_track(&track.id) {
                        track.is_liked = saved.is_liked;
                        track.cover_url = if !saved.cover_url.is_empty() {
                            saved.cover_url
                        } else {
                            track.cover_url
                        };
                        track.trim_start_ms = saved.trim_start_ms;
                        track.trim_end_ms = saved.trim_end_ms;
                        track.lyric_content = saved.lyric_content;
                        track.lyric_offset_ms = saved.lyric_offset_ms;
                        track.quality_tier = saved.quality_tier;
                    }
                    return Ok(ResolveSourceResponse {
                        work_key,
                        confidence: "high".into(),
                        selected: Some(track),
                        candidates: vec![],
                    });
                }
            }

            // Check offline verified-label catalog for instant official source
            for (t, mid, _) in self.storage.list_offline_label_tracks().unwrap_or_default() {
                if canonical_work_key(&t.artist, &t.title) == work_key {
                    let dur_ok = match req.reference_duration_ms.filter(|&d| d > 15_000) {
                        Some(ref_d) if t.total_dur_ms > 0 => t.total_dur_ms.abs_diff(ref_d) <= 25_000,
                        _ => true,
                    };
                    if dur_ok {
                        if let Some(ref bvid) = t.bvid {
                            let mut bound = build_bound_catalog_track(
                                &req.title,
                                &req.artist,
                                req.album.clone(),
                                bvid,
                                t.cid,
                                t.part_index,
                                t.origin_title.clone(),
                                t.cover_url.clone(),
                                if t.total_dur_ms > 0 {
                                    t.total_dur_ms
                                } else {
                                    req.reference_duration_ms.unwrap_or(0)
                                },
                                now,
                            );
                            if let Ok(Some(saved)) = self.storage.get_track(&bound.id) {
                                bound.is_liked = saved.is_liked;
                            }
                            let _ = self.storage.put_work_source(&WorkSourceMapping {
                                work_key: work_key.clone(),
                                bvid: bvid.clone(),
                                cid: bound.cid,
                                part_index: bound.part_index,
                                title: bound.origin_title.clone(),
                                artist: req.artist.clone(),
                                score: if mid != 0 { 95.0 } else { 85.0 },
                                user_pinned: false,
                                updated_at: now,
                            });
                            return Ok(ResolveSourceResponse {
                                work_key,
                                confidence: "high".into(),
                                selected: Some(bound),
                                candidates: vec![],
                            });
                        }
                    }
                }
            }
        }

        // 2. Online precision matching on Bilibili (with reference duration & TitleParser v2!)
        let p_artist = primary_artist(&req.artist);
        let query = if p_artist.is_empty() {
            req.title.clone()
        } else {
            format!("{} {}", req.title, p_artist)
        };

        let mut raw_cands = self
            .provider
            .search_videos_paged(&query, Some(3), "totalrank", 1)
            .await?
            .candidates;

        let parse_ctx = TitleParseContext {
            target_artist: (!p_artist.is_empty()).then_some(p_artist.as_str()),
            target_song: Some(req.title.as_str()),
            known_artists: None,
        };

        let score_all = |cands: &[BiliSearchCandidate]| -> Vec<(f32, SearchResultItem)> {
            let mut scored = Vec::with_capacity(cands.len());
            for c in cands {
                let parsed = parse_bili_title(&c.title, &c.uploader, &parse_ctx);
                let sc = score_source_match_for_work(
                    c,
                    &parsed,
                    &req.title,
                    &p_artist,
                    req.reference_duration_ms,
                    req.allow_covers,
                    &verified_mids,
                );
                let item = build_result_item_from_candidate(c, parsed, sc, vec![], &verified_mids, now);
                scored.push((sc, item));
            }
            scored.sort_by(|a, b| {
                b.0.total_cmp(&a.0)
                    .then_with(|| b.1.is_verified_label.cmp(&a.1.is_verified_label))
                    .then_with(|| b.1.play_count.cmp(&a.1.play_count))
            });
            scored
        };

        let mut scored = score_all(&raw_cands);
        // If music-zone search did not find a high-confidence hit, expand to all zones once
        if scored.first().map(|(s, _)| *s).unwrap_or(0.0) < 72.0 {
            if let Ok(all_z) = self
                .provider
                .search_videos_paged(&query, None, "totalrank", 1)
                .await
            {
                let mut seen: HashSet<String> =
                    raw_cands.iter().map(|c| c.bvid.clone()).collect();
                for c in all_z.candidates {
                    if seen.insert(c.bvid.clone()) {
                        raw_cands.push(c);
                    }
                }
                scored = score_all(&raw_cands);
            }
        }

        let mut top5: Vec<SearchResultItem> = scored.into_iter().take(5).map(|(_, it)| it).collect();
        self.hydrate_search_items(&mut top5);

        // AI Task 2 (match_rerank): Disambiguate Top-5 source candidates when rule score is low or close
        if top5.len() >= 2 {
            if let Some(ai) = self.active_ai() {
                let best_rule = top5[0].rank_score;
                let score_gap = (top5[0].rank_score - top5[1].rank_score).max(0.0);
                let rerank_in = AiMatchRerankInput {
                    target_title: req.title.clone(),
                    target_artist: req.artist.clone(),
                    target_album: req.album.clone(),
                    target_duration_ms: req.reference_duration_ms,
                    allow_covers: req.allow_covers,
                    prefer_official: true,
                    candidates: top5
                        .iter()
                        .filter_map(|it| {
                            Some(MatchRerankCandidate {
                                bvid: it.track.bvid.clone()?,
                                title: it.track.origin_title.clone(),
                                uploader: it.uploader.clone(),
                                duration_ms: it.track.total_dur_ms,
                                play_count: it.play_count,
                                rule_score: it.rank_score,
                                is_music_zone: is_music_tid(it.tid),
                            })
                        })
                        .collect(),
                };
                if let Some(rr) = ai
                    .rerank_match(&rerank_in, best_rule, score_gap, false)
                    .await
                {
                    if !rr.ordered_bvids.is_empty() {
                        let mut reordered = Vec::with_capacity(top5.len());
                        for bv in &rr.ordered_bvids {
                            if let Some(pos) = top5
                                .iter()
                                .position(|it| it.track.bvid.as_deref() == Some(bv.as_str()))
                            {
                                reordered.push(top5.remove(pos));
                            }
                        }
                        reordered.extend(top5);
                        top5 = reordered;
                    }
                    if let Some(first) = top5.first_mut() {
                        if !first.badges.iter().any(|b| b == "AI优选") {
                            first.badges.push("AI优选".into());
                        }
                        if rr.is_confident_match && rr.confidence >= 0.82 {
                            first.rank_score = first.rank_score.max(82.0);
                        }
                    }
                }
            }
        }

        let best_score = top5.first().map(|i| i.rank_score).unwrap_or(0.0);
        let confidence = if best_score >= 75.0 {
            "high"
        } else if best_score >= 48.0 {
            "medium"
        } else {
            "none"
        };

        let selected = if confidence != "none" {
            top5.first().and_then(|best| {
                let bvid = best.track.bvid.as_ref()?;
                let mut track = build_bound_catalog_track(
                    &req.title,
                    &req.artist,
                    req.album.clone(),
                    bvid,
                    best.track.cid,
                    best.track.part_index,
                    best.track.origin_title.clone(),
                    best.track.cover_url.clone(),
                    if best.track.total_dur_ms > 0 {
                        best.track.total_dur_ms
                    } else {
                        req.reference_duration_ms.unwrap_or(0)
                    },
                    now,
                );
                track.is_liked = best.track.is_liked;
                if confidence == "high" && !req.force_refresh {
                    let _ = self.storage.put_work_source(&WorkSourceMapping {
                        work_key: work_key.clone(),
                        bvid: bvid.clone(),
                        cid: track.cid,
                        part_index: track.part_index,
                        title: track.origin_title.clone(),
                        artist: req.artist.clone(),
                        score: best.rank_score,
                        user_pinned: false,
                        updated_at: now,
                    });
                }
                Some(track)
            })
        } else {
            None
        };

        Ok(ResolveSourceResponse {
            work_key,
            confidence: confidence.to_string(),
            selected,
            candidates: top5,
        })
    }

    /// Pin a user-chosen Bilibili source for a standard work (`POST /api/v1/search/pin-source`).
    pub fn pin_search_source(&self, req: PinSourceRequest) -> DomainResult<Track> {
        let now = Utc::now().timestamp();
        let bvid = req
            .track
            .bvid
            .clone()
            .ok_or_else(|| DomainError::InvalidInput("所选音源缺少 BV 号".into()))?;
        let work_key = if req.work_key.trim().is_empty() {
            canonical_work_key(&req.artist, &req.title)
        } else {
            req.work_key
        };

        let mut bound = build_bound_catalog_track(
            &req.title,
            &req.artist,
            req.album.or(req.track.album.clone()),
            &bvid,
            req.track.cid,
            req.track.part_index,
            req.track.origin_title.clone(),
            req.track.cover_url.clone(),
            req.track.total_dur_ms,
            now,
        );
        self.storage.put_work_source(&WorkSourceMapping {
            work_key,
            bvid,
            cid: bound.cid,
            part_index: bound.part_index,
            title: bound.origin_title.clone(),
            artist: req.artist,
            score: 100.0,
            user_pinned: true,
            updated_at: now,
        })?;
        let _ = self.storage.upsert_track(&bound);
        if let Ok(Some(saved)) = self.storage.get_track(&bound.id) {
            bound = saved;
        }
        self.toast("success", format!("已固定《{}》的音源版本", bound.title));
        self.emit(CoreEvent::LibraryChanged);
        Ok(bound)
    }

    /// Expand a Bilibili video's parts (with 15-min cache + SQLite hydration).
    pub async fn expand_bili_video_tracks_hydrated(&self, bvid: &str) -> DomainResult<Vec<Track>> {
        let (_, tracks) = self.expand_video_tracks_cached(bvid).await?;
        Ok(tracks)
    }

    async fn expand_video_tracks_cached(&self, bvid: &str) -> DomainResult<(String, Vec<Track>)> {
        if let Some((title, cached)) = self.search_caches.video_tracks.get(bvid) {
            return Ok((title, self.hydrate_track_list(cached)));
        }
        let info = self.provider.get_video_info(bvid).await?;
        let (title, raw_tracks) = self.build_tracks_from_video_info(&info);
        self.search_caches
            .video_tracks
            .put(bvid.to_string(), (title.clone(), raw_tracks.clone()));
        Ok((title, self.hydrate_track_list(raw_tracks)))
    }

    fn build_tracks_from_video_info(
        &self,
        info: &lemusic_domain::BiliVideoInfo,
    ) -> (String, Vec<Track>) {
        let now = Utc::now().timestamp();
        let mut tracks = Vec::new();
        let multi_p = info.pages.len() > 1;
        let known_artists = self.storage.list_known_artists().unwrap_or_default();
        let ctx = TitleParseContext {
            target_artist: None,
            target_song: None,
            known_artists: Some(&known_artists),
        };

        if info.pages.is_empty() {
            let parsed = parse_bili_title(&info.title, &info.uploader, &ctx);
            let artist = if !parsed.artist.is_empty() {
                parsed.artist
            } else if !info.uploader.trim().is_empty() {
                info.uploader.clone()
            } else {
                "未知歌手".into()
            };
            tracks.push(Track {
                id: format!("bili:{}:p1", info.bvid),
                source_id: format!("bili:{}", info.bvid),
                bvid: Some(info.bvid.clone()),
                cid: None,
                part_index: 1,
                title: parsed.title,
                origin_title: info.title.clone(),
                artist,
                album: parsed.album_hint.or_else(|| Some(info.uploader.clone())),
                cover_url: info.cover_url.clone(),
                total_dur_ms: info.duration_ms,
                trim_start_ms: 0,
                trim_end_ms: info.duration_ms,
                loudness_lufs: None,
                chromaprint: None,
                audio_embedding: None,
                lyric_content: None,
                lyric_offset_ms: 0,
                analysis_status: AnalysisStatus::Pending,
                analysis_method: None,
                quality_tier: None,
                is_user_edited: false,
                is_liked: false,
                is_invalid: false,
                created_at: now,
            });
        } else {
            for p in &info.pages {
                let raw_t = if multi_p && !p.part_title.is_empty() {
                    p.part_title.as_str()
                } else {
                    info.title.as_str()
                };
                let parsed = parse_bili_title(raw_t, &info.uploader, &ctx);
                let artist = if !parsed.artist.is_empty() {
                    parsed.artist
                } else if !info.uploader.trim().is_empty() {
                    info.uploader.clone()
                } else {
                    "未知歌手".into()
                };
                tracks.push(Track {
                    id: format!("bili:{}:p{}", info.bvid, p.page),
                    source_id: format!("bili:{}:{}", info.bvid, p.cid),
                    bvid: Some(info.bvid.clone()),
                    cid: Some(p.cid),
                    part_index: p.page,
                    title: parsed.title,
                    origin_title: raw_t.to_string(),
                    artist,
                    album: Some(if multi_p {
                        info.title.clone()
                    } else {
                        parsed.album_hint.unwrap_or_else(|| info.uploader.clone())
                    }),
                    cover_url: info.cover_url.clone(),
                    total_dur_ms: p.duration_ms,
                    trim_start_ms: 0,
                    trim_end_ms: p.duration_ms,
                    loudness_lufs: None,
                    chromaprint: None,
                    audio_embedding: None,
                    lyric_content: None,
                    lyric_offset_ms: 0,
                    analysis_status: AnalysisStatus::Pending,
                    analysis_method: None,
                    quality_tier: None,
                    is_user_edited: false,
                    is_liked: false,
                    is_invalid: false,
                    created_at: now,
                });
            }
        }
        (info.title.clone(), tracks)
    }

    fn candidates_to_items(
        &self,
        cands: Vec<BiliSearchCandidate>,
        parse_ctx: &TitleParseContext<'_>,
        verified_mids: &HashSet<u64>,
        rerank_ctx: Option<&RerankContext<'_>>,
    ) -> Vec<SearchResultItem> {
        let now = Utc::now().timestamp();
        let active_ai = self.active_ai();
        cands
            .into_iter()
            .map(|c| {
                let mut parsed = parse_bili_title(&c.title, &c.uploader, parse_ctx);
                // Zero-latency SQLite AI cache hit for previously cleaned ambiguous titles
                if matches!(
                    parsed.confidence,
                    TitleConfidence::ParsedLow | TitleConfidence::RawFallback
                ) {
                    if let Some(ref ai) = active_ai {
                        if let Some(cached) = ai.parse_title_cached_only(&c.title, &c.uploader) {
                            if !cached.title.is_empty() {
                                parsed.title = cached.title;
                            }
                            if !cached.artist.is_empty() {
                                parsed.artist = cached.artist;
                                parsed.artist_reliable = true;
                            }
                            if parsed.album_hint.is_none() && cached.album.is_some() {
                                parsed.album_hint = cached.album;
                            }
                            parsed.confidence = TitleConfidence::ParsedHigh;
                        }
                    }
                }
                let (score, badges) = if let Some(rc) = rerank_ctx {
                    score_bili_candidate(&c, &parsed, rc)
                } else {
                    let mut b: Vec<String> = parsed
                        .version_tags
                        .iter()
                        .map(|t| t.label().to_string())
                        .collect();
                    if lemusic_search::rerank::is_strictly_verified_label(c.uploader_mid, verified_mids) {
                        b.insert(0, "官方厂牌".into());
                    }
                    (c.match_score, b)
                };
                build_result_item_from_candidate(&c, parsed, score, badges, verified_mids, now)
            })
            .collect()
    }

    fn tracks_to_direct_items(
        &self,
        tracks: Vec<Track>,
        confidence: TitleConfidence,
    ) -> Vec<SearchResultItem> {
        let part_count = (tracks.len() > 1).then_some(tracks.len() as u32);
        let mut items: Vec<SearchResultItem> = tracks
            .into_iter()
            .map(|t| {
                let wk = canonical_work_key(&t.artist, &t.title);
                let uploader = t.album.clone().unwrap_or_default();
                let mut badges = Vec::new();
                if part_count.is_some() {
                    badges.push(format!("P{}", t.part_index));
                }
                SearchResultItem {
                    artist_reliable: !t.artist.is_empty() && t.artist != "未知歌手",
                    uploader,
                    uploader_mid: 0,
                    is_verified_label: false,
                    play_count: 0,
                    tid: 3,
                    part_count,
                    version_tags: if part_count.is_some() {
                        vec![VersionTag::MultiPart]
                    } else {
                        vec![]
                    },
                    in_library: t.is_liked,
                    rank_score: 100.0,
                    badges,
                    work_key: Some(wk),
                    source_status: SourceBindStatus::Ready,
                    title_confidence: confidence,
                    track: t,
                    alternatives: vec![],
                }
            })
            .collect();
        self.hydrate_search_items(&mut items);
        items
    }

    fn hydrate_track_list(&self, mut tracks: Vec<Track>) -> Vec<Track> {
        let ids: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
        if let Ok((saved_map, _, _)) = self.storage.hydrate_tracks_snapshot(&ids) {
            for t in &mut tracks {
                if let Some(saved) = saved_map.get(&t.id) {
                    merge_hydrated_track(t, saved, false);
                }
            }
        }
        tracks
    }

    fn hydrate_search_items(&self, items: &mut [SearchResultItem]) {
        let mut ids: Vec<String> = Vec::with_capacity(items.len());
        for it in items.iter() {
            ids.push(it.track.id.clone());
            for alt in &it.alternatives {
                ids.push(alt.track.id.clone());
            }
        }
        let Ok((saved_map, playlist_ids, library_bvids)) = self.storage.hydrate_tracks_snapshot(&ids)
        else {
            return;
        };

        for it in items.iter_mut() {
            hydrate_single_item(it, &saved_map, &playlist_ids, &library_bvids);
            for alt in &mut it.alternatives {
                hydrate_single_item(alt, &saved_map, &playlist_ids, &library_bvids);
            }
        }
    }
}

fn hydrate_single_item(
    item: &mut SearchResultItem,
    saved_map: &HashMap<String, Track>,
    playlist_ids: &HashSet<String>,
    library_bvids: &HashSet<String>,
) {
    let keep_catalog_meta = item.title_confidence == TitleConfidence::CatalogVerified;
    if let Some(saved) = saved_map.get(&item.track.id) {
        merge_hydrated_track(&mut item.track, saved, keep_catalog_meta);
        if saved.is_user_edited && !keep_catalog_meta {
            item.title_confidence = TitleConfidence::CatalogVerified;
            item.artist_reliable = !saved.artist.is_empty() && saved.artist != "未知歌手";
        }
    }
    let in_lib = item.track.is_liked
        || playlist_ids.contains(&item.track.id)
        || item
            .track
            .bvid
            .as_ref()
            .is_some_and(|b| library_bvids.contains(b));
    item.in_library = in_lib;
    if in_lib && !item.badges.iter().any(|b| b == "在曲库中") {
        item.badges.push("在曲库中".into());
    }
}

fn merge_hydrated_track(dst: &mut Track, saved: &Track, preserve_catalog_title: bool) {
    dst.is_liked = saved.is_liked;
    if dst.cid.is_none() {
        dst.cid = saved.cid;
    }
    if saved.quality_tier.is_some() {
        dst.quality_tier = saved.quality_tier;
    }
    if saved.analysis_status == AnalysisStatus::Done {
        dst.analysis_status = saved.analysis_status;
        dst.analysis_method = saved.analysis_method;
        dst.trim_start_ms = saved.trim_start_ms;
        dst.trim_end_ms = saved.trim_end_ms;
        dst.loudness_lufs = saved.loudness_lufs;
    }
    if saved.lyric_content.is_some() {
        dst.lyric_content = saved.lyric_content.clone();
        dst.lyric_offset_ms = saved.lyric_offset_ms;
    }
    if saved.is_user_edited && !preserve_catalog_title {
        dst.title = saved.title.clone();
        dst.artist = saved.artist.clone();
        if saved.album.is_some() {
            dst.album = saved.album.clone();
        }
        dst.is_user_edited = true;
    }
}

fn build_result_item_from_candidate(
    c: &BiliSearchCandidate,
    parsed: lemusic_search::ParsedTitle,
    score: f32,
    mut badges: Vec<String>,
    verified_mids: &HashSet<u64>,
    now: i64,
) -> SearchResultItem {
    let is_ver = lemusic_search::rerank::is_strictly_verified_label(c.uploader_mid, verified_mids);
    if is_ver && !badges.iter().any(|b| b == "官方厂牌") {
        badges.insert(0, "官方厂牌".into());
    }
    for t in &parsed.version_tags {
        let lbl = t.label();
        if !badges.iter().any(|b| b == lbl) {
            badges.push(lbl.to_string());
        }
    }

    let artist_display = if parsed.artist_reliable && !parsed.artist.is_empty() {
        parsed.artist.clone()
    } else if !c.uploader.trim().is_empty() {
        format!("UP: {}", c.uploader.trim())
    } else {
        "未知歌手".into()
    };

    let wk = if parsed.artist_reliable && !parsed.artist.is_empty() {
        Some(canonical_work_key(&parsed.artist, &parsed.title))
    } else {
        None
    };

    let track = Track {
        id: format!("bili:{}:p1", c.bvid),
        source_id: format!("bili:{}", c.bvid),
        bvid: Some(c.bvid.clone()),
        cid: c.cid,
        part_index: 1,
        title: parsed.title,
        origin_title: c.title.clone(),
        artist: artist_display,
        album: parsed.album_hint,
        cover_url: c.cover_url.clone(),
        total_dur_ms: c.duration_ms,
        trim_start_ms: 0,
        trim_end_ms: c.duration_ms,
        loudness_lufs: None,
        chromaprint: None,
        audio_embedding: None,
        lyric_content: None,
        lyric_offset_ms: 0,
        analysis_status: AnalysisStatus::Pending,
        analysis_method: None,
        quality_tier: None,
        is_user_edited: false,
        is_liked: false,
        is_invalid: false,
        created_at: now,
    };

    SearchResultItem {
        track,
        work_key: wk,
        source_status: SourceBindStatus::Ready,
        title_confidence: parsed.confidence,
        artist_reliable: parsed.artist_reliable,
        uploader: c.uploader.clone(),
        uploader_mid: c.uploader_mid,
        is_verified_label: is_ver,
        play_count: c.play_count,
        tid: c.tid,
        part_count: None,
        version_tags: parsed.version_tags,
        in_library: false,
        rank_score: score,
        badges,
        alternatives: vec![],
    }
}

#[allow(clippy::too_many_arguments)]
fn build_bound_catalog_track(
    title: &str,
    artist: &str,
    album: Option<String>,
    bvid: &str,
    cid: Option<u64>,
    part_index: u32,
    origin_title: String,
    cover_url: String,
    duration_ms: u64,
    now: i64,
) -> Track {
    let p_idx = part_index.max(1);
    Track {
        id: format!("bili:{bvid}:p{p_idx}"),
        source_id: if let Some(c) = cid {
            format!("bili:{bvid}:{c}")
        } else {
            format!("bili:{bvid}")
        },
        bvid: Some(bvid.to_string()),
        cid,
        part_index: p_idx,
        title: title.to_string(),
        origin_title: if origin_title.is_empty() {
            format!("{artist} - {title}")
        } else {
            origin_title
        },
        artist: artist.to_string(),
        album,
        cover_url,
        total_dur_ms: duration_ms,
        trim_start_ms: 0,
        trim_end_ms: duration_ms,
        loudness_lufs: None,
        chromaprint: None,
        audio_embedding: None,
        lyric_content: None,
        lyric_offset_ms: 0,
        analysis_status: AnalysisStatus::Pending,
        analysis_method: None,
        quality_tier: None,
        is_user_edited: true, // Protects canonical catalog title/artist from noisy regex overwrite!
        is_liked: false,
        is_invalid: false,
        created_at: now,
    }
}

fn build_artist_card_from_items(
    analysis: &QueryAnalysis,
    items: &[SearchResultItem],
) -> Option<ArtistCard> {
    let name = analysis.target_artist.as_deref()?;
    let avatar = items
        .iter()
        .find(|i| !i.track.cover_url.is_empty())
        .map(|i| i.track.cover_url.clone());
    let local_cnt = items.iter().filter(|i| i.in_library).count();
    Some(ArtistCard {
        name: name.to_string(),
        aliases: artist_aliases(name),
        avatar_url: avatar,
        local_track_count: local_cnt,
        catalog_track_count: Some(items.len()),
    })
}

#[allow(clippy::too_many_arguments)]
fn empty_response(
    query: &str,
    mode: SearchMode,
    intent: SearchIntent,
    query_kind: QueryKind,
    scope: SearchScope,
    sort: SearchSort,
    page: u32,
    page_size: u32,
) -> SearchResponse {
    SearchResponse {
        query: query.to_string(),
        normalized_query: String::new(),
        mode,
        intent,
        query_kind,
        scope,
        sort,
        page,
        page_size,
        total_estimate: Some(0),
        has_more: false,
        artist_card: None,
        local_matches: vec![],
        items: vec![],
        highlight_part: None,
        collection_title: None,
        collection_ref: None,
        external_platform: None,
        suggest_expand_all_zones: false,
        degrade: None,
        ai_rewrite: None,
    }
}
