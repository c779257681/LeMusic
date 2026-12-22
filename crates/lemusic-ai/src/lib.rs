pub mod client;
pub mod crypto;
pub mod prompts;
pub mod store;

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use chrono::Utc;
use lemusic_domain::{
    AiAdminOverview, AiCallLogEntry, AiGlobalConfig, AiPlaygroundRequest, AiPlaygroundResponse,
    AiProviderConfig, AiProviderTestRequest, AiProviderUpsert, AiTaskKind, AiTaskRouteConfig,
    AiTaskRoutePatch, AiTestResult, AiUsageStats, DomainError, DomainResult,
};
use parking_lot::Mutex;
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::client::{call_chat_completion, extract_json_object, ChatCompletionRequest};
use crate::crypto::{load_or_create_master_key, sha256_hex};
use crate::prompts::{
    default_system_prompt, LyricsVerifyInput, LyricsVerifyOutput, MatchRerankInput,
    MatchRerankOutput, QueryRewriteInput, QueryRewriteOutput, TagExtractInput, TagExtractOutput,
    TitleParseInput, TitleParseOutput,
};
use crate::store::{AiStore, ResolvedProvider};

pub use prompts::{
    AiTagWeight, LyricsVerifyCandidate, LyricsVerifyInput as AiLyricsVerifyInput,
    LyricsVerifyOutput as AiLyricsVerifyOutput, MatchRerankCandidate,
    MatchRerankInput as AiMatchRerankInput, MatchRerankOutput as AiMatchRerankOutput,
    QueryRewriteInput as AiQueryRewriteInput, QueryRewriteOutput as AiQueryRewriteOutput,
    TagExtractInput as AiTagExtractInput, TagExtractOutput as AiTagExtractOutput,
    TitleParseInput as AiTitleParseInput, TitleParseOutput as AiTitleParseOutput,
};

#[derive(Debug, Default)]
struct CircuitBreakerState {
    consecutive_failures: u32,
    open_until: Option<i64>,
}

struct InFlightGuard<'a> {
    counter: &'a AtomicUsize,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Shared AI orchestration service:
/// - OpenAI-compatible HTTP client (DeepSeek, OpenAI, DashScope, Moonshot, Ollama, vLLM, etc.)
/// - AES-256-GCM encrypted SQLite key storage + environment variable override
/// - SQLite response cache keyed by `sha256(task + prompt_hash + normalized_input)`
/// - Daily call budget, dynamic concurrency limiter, circuit breaker & audit call log
/// - Strict JSON validation with silent fallback to deterministic rule engines
pub struct AiService {
    store: AiStore,
    client: Client,
    breaker: Mutex<CircuitBreakerState>,
    in_flight: AtomicUsize,
}

impl AiService {
    pub fn open(db_path: &Path, master_key: [u8; 32]) -> DomainResult<Arc<Self>> {
        let store = AiStore::open(db_path, master_key)?;
        let client = Client::builder()
            .user_agent("LeMusic-AI/0.1")
            .build()
            .map_err(|e| DomainError::Network(e.to_string()))?;
        Ok(Arc::new(Self {
            store,
            client,
            breaker: Mutex::new(CircuitBreakerState::default()),
            in_flight: AtomicUsize::new(0),
        }))
    }

    pub fn open_in_dir(data_dir: &Path, master_key_override: Option<&str>) -> DomainResult<Arc<Self>> {
        let master_key = load_or_create_master_key(data_dir, master_key_override)?;
        Self::open(&data_dir.join("ai.db"), master_key)
    }

    // ---- Fast status helpers ----

    pub fn is_enabled(&self) -> bool {
        self.store
            .load_global_config()
            .map(|c| c.enabled)
            .unwrap_or(false)
    }

    pub fn get_global_config(&self) -> DomainResult<AiGlobalConfig> {
        self.store.load_global_config()
    }

    pub fn update_global_config(&self, cfg: AiGlobalConfig) -> DomainResult<AiGlobalConfig> {
        self.store.save_global_config(cfg)
    }

    pub fn list_providers(&self) -> DomainResult<Vec<AiProviderConfig>> {
        self.store.list_providers()
    }

    pub fn upsert_provider(&self, req: AiProviderUpsert) -> DomainResult<AiProviderConfig> {
        self.store.upsert_provider(req)
    }

    pub fn delete_provider(&self, id: &str) -> DomainResult<()> {
        self.store.delete_provider(id)
    }

    pub fn list_task_routes(&self) -> DomainResult<Vec<AiTaskRouteConfig>> {
        self.store.list_task_routes()
    }

    pub fn get_task_route(&self, task: AiTaskKind) -> DomainResult<AiTaskRouteConfig> {
        self.store.get_task_route(task)
    }

    pub fn update_task_route(
        &self,
        task: AiTaskKind,
        patch: AiTaskRoutePatch,
    ) -> DomainResult<AiTaskRouteConfig> {
        self.store.update_task_route(task, patch)
    }

    pub fn clear_cache(&self, task: Option<AiTaskKind>) -> DomainResult<u64> {
        self.store.clear_cache(task)
    }

    pub fn list_call_logs(
        &self,
        task_filter: Option<AiTaskKind>,
        limit: usize,
    ) -> DomainResult<Vec<AiCallLogEntry>> {
        self.store.list_call_logs(task_filter, limit)
    }

    pub fn reset_circuit_breaker(&self) {
        let mut cb = self.breaker.lock();
        cb.consecutive_failures = 0;
        cb.open_until = None;
    }

    pub fn get_usage_stats(&self) -> DomainResult<AiUsageStats> {
        let cfg = self.store.load_global_config()?;
        let (today_calls, today_success, today_failed, today_cache_hits, pt, ct) =
            self.store.today_usage_summary();
        let total_cache_entries = self.store.count_valid_cache_entries();
        let total_reqs = today_calls + today_cache_hits;
        let cache_hit_rate = if total_reqs > 0 {
            today_cache_hits as f32 / total_reqs as f32
        } else {
            0.0
        };
        let now = Utc::now().timestamp();
        let cb = self.breaker.lock();
        let circuit_open = cb.open_until.map(|until| until > now).unwrap_or(false);
        Ok(AiUsageStats {
            today_calls,
            today_success,
            today_failed,
            today_cache_hits,
            today_prompt_tokens: pt,
            today_completion_tokens: ct,
            total_cache_entries,
            cache_hit_rate,
            circuit_open,
            circuit_open_until: if circuit_open { cb.open_until } else { None },
            consecutive_failures: cb.consecutive_failures,
            daily_limit: cfg.daily_limit,
        })
    }

    pub fn get_overview(&self) -> DomainResult<AiAdminOverview> {
        Ok(AiAdminOverview {
            config: self.get_global_config()?,
            providers: self.list_providers()?,
            routes: self.list_task_routes()?,
            stats: self.get_usage_stats()?,
        })
    }

    // ---- Admin Connection Test ----

    pub async fn test_provider(&self, req: AiProviderTestRequest) -> AiTestResult {
        let started = Instant::now();
        let resolved_saved = req
            .provider_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .and_then(|id| self.store.get_resolved_provider(id).ok().flatten());

        let base_url = req
            .base_url
            .filter(|s| !s.trim().is_empty())
            .or_else(|| resolved_saved.as_ref().map(|p| p.config.base_url.clone()))
            .unwrap_or_default();

        let model = req
            .model
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                resolved_saved
                    .as_ref()
                    .map(|p| p.config.default_model.clone())
            })
            .unwrap_or_default();

        let timeout_secs = req
            .timeout_secs
            .or_else(|| resolved_saved.as_ref().map(|p| p.config.timeout_secs))
            .unwrap_or(20);

        // Priority: explicit env var override -> unsaved input api_key -> saved decrypted key
        let env_override = req
            .env_var_name
            .as_deref()
            .or_else(|| {
                resolved_saved
                    .as_ref()
                    .and_then(|p| p.config.env_var_name.as_deref())
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|v| std::env::var(v).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let api_key = env_override
            .or_else(|| req.api_key.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
            .or_else(|| resolved_saved.as_ref().map(|p| p.api_key_plain.clone()))
            .unwrap_or_default();

        if base_url.trim().is_empty() || model.trim().is_empty() {
            return AiTestResult {
                ok: false,
                latency_ms: 0,
                model,
                reply_preview: String::new(),
                error: Some("请先填写 Base URL 和模型名称".into()),
            };
        }

        let chat_req = ChatCompletionRequest {
            base_url: &base_url,
            api_key: &api_key,
            model: &model,
            system_prompt: "You are a health check responder. Reply with JSON: {\"status\":\"ok\"}",
            user_prompt: "ping",
            temperature: 0.0,
            max_tokens: 24,
            timeout_secs,
            expect_json: false,
        };

        match call_chat_completion(&self.client, &chat_req).await {
            Ok(reply) => AiTestResult {
                ok: true,
                latency_ms: reply.latency_ms.max(started.elapsed().as_millis() as u64),
                model: reply.model,
                reply_preview: reply.content.trim().chars().take(120).collect(),
                error: None,
            },
            Err(e) => AiTestResult {
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                model,
                reply_preview: String::new(),
                error: Some(e.to_string()),
            },
        }
    }

    // ---- Core Guarded Execution Engine ----

    fn resolve_execution_target(
        &self,
        task: AiTaskKind,
        ignore_master_switch: bool,
    ) -> Option<(AiGlobalConfig, AiTaskRouteConfig, ResolvedProvider, String, String)> {
        let cfg = self.store.load_global_config().ok()?;
        if !ignore_master_switch && !cfg.enabled {
            return None;
        }
        let route = self.store.get_task_route(task).ok()?;
        if !ignore_master_switch && !route.enabled {
            return None;
        }

        let provider = route
            .provider_id
            .as_deref()
            .and_then(|id| self.store.get_resolved_provider(id).ok().flatten())
            .or_else(|| {
                // Fallback to first enabled provider that has a key (or is ollama/local)
                self.store
                    .list_providers()
                    .ok()?
                    .into_iter()
                    .find(|p| p.enabled && (p.has_api_key || p.preset == "ollama"))
                    .and_then(|p| self.store.get_resolved_provider(&p.id).ok().flatten())
            })?;

        if !provider.config.enabled {
            return None;
        }
        if !provider.config.has_api_key && provider.config.preset != "ollama" && provider.config.preset != "custom" {
            return None;
        }

        let model = route
            .model_override
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| provider.config.default_model.clone());
        let sys_prompt = route
            .custom_prompt
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_system_prompt(task).to_string());

        Some((cfg, route, provider, model, sys_prompt))
    }

    fn try_acquire_slot(&self, max_concurrency: u32) -> Option<InFlightGuard<'_>> {
        let max = max_concurrency.max(1) as usize;
        let mut cur = self.in_flight.load(Ordering::SeqCst);
        loop {
            if cur >= max {
                return None;
            }
            match self.in_flight.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => {
                    return Some(InFlightGuard {
                        counter: &self.in_flight,
                    });
                }
                Err(actual) => cur = actual,
            }
        }
    }

    async fn execute_json_task<I, O>(
        &self,
        task: AiTaskKind,
        input: &I,
        normalized_cache_input: &str,
        max_tokens: u32,
        ignore_master_switch: bool,
        bypass_cache: bool,
    ) -> Result<(O, bool, u64), String>
    where
        I: Serialize,
        O: DeserializeOwned + Serialize,
    {
        let Some((cfg, route, provider, model, sys_prompt)) =
            self.resolve_execution_target(task, ignore_master_switch)
        else {
            return Err("AI 任务未开启或尚未配置可用的模型提供商/API Key".into());
        };

        let prompt_hash = &sha256_hex(&sys_prompt)[..12];
        let cache_key = sha256_hex(&format!(
            "{}|{}|{}|{}",
            task.as_str(),
            model,
            prompt_hash,
            normalized_cache_input
        ));

        let input_json =
            serde_json::to_string(input).map_err(|e| format!("序列化输入失败: {e}"))?;

        // 1. SQLite Cache Lookup (zero quota cost!)
        if !bypass_cache {
            if let Some(cached_str) = self.store.cache_get(&cache_key) {
                if let Ok(parsed) = serde_json::from_str::<O>(&cached_str) {
                    self.store.record_call_log(
                        task,
                        &provider.config.name,
                        &model,
                        "cache_hit",
                        0,
                        0,
                        0,
                        &input_json,
                        &cached_str,
                        None,
                    );
                    return Ok((parsed, true, 0));
                }
            }
        }

        // 2. Circuit Breaker Check
        let now = Utc::now().timestamp();
        {
            let cb = self.breaker.lock();
            if let Some(until) = cb.open_until {
                if until > now {
                    let msg = format!("熔断器冷却中（剩余 {} 秒）", until - now);
                    self.store.record_call_log(
                        task,
                        &provider.config.name,
                        &model,
                        "circuit_open",
                        0,
                        0,
                        0,
                        &input_json,
                        "",
                        Some(&msg),
                    );
                    return Err(msg);
                }
            }
        }

        // 3. Daily Quota Check
        let (today_calls, _, _, _, _, _) = self.store.today_usage_summary();
        if today_calls >= cfg.daily_limit {
            let msg = format!("已达今日调用上限 ({}/{})", today_calls, cfg.daily_limit);
            self.store.record_call_log(
                task,
                &provider.config.name,
                &model,
                "rate_limited",
                0,
                0,
                0,
                &input_json,
                "",
                Some(&msg),
            );
            return Err(msg);
        }

        // 4. Concurrency Guard
        let Some(_slot) = self.try_acquire_slot(cfg.max_concurrency) else {
            let msg = format!("AI 并发请求已满（上限 {}），已回退到规则引擎", cfg.max_concurrency);
            self.store.record_call_log(
                task,
                &provider.config.name,
                &model,
                "rate_limited",
                0,
                0,
                0,
                &input_json,
                "",
                Some(&msg),
            );
            return Err(msg);
        };

        // 5. Execute OpenAI-compatible HTTP request
        let timeout_secs = route.timeout_secs.unwrap_or(provider.config.timeout_secs);
        let req = ChatCompletionRequest {
            base_url: &provider.config.base_url,
            api_key: &provider.api_key_plain,
            model: &model,
            system_prompt: &sys_prompt,
            user_prompt: &input_json,
            temperature: route.temperature,
            max_tokens,
            timeout_secs,
            expect_json: true,
        };

        let reply = match call_chat_completion(&self.client, &req).await {
            Ok(r) => r,
            Err(e) => {
                let err_msg = e.to_string();
                self.record_failure(&cfg);
                self.store.record_call_log(
                    task,
                    &provider.config.name,
                    &model,
                    "error",
                    0,
                    0,
                    0,
                    &input_json,
                    "",
                    Some(&err_msg),
                );
                return Err(err_msg);
            }
        };

        // 6. Strict JSON Extraction & Serde Schema Validation
        let json_val = match extract_json_object(&reply.content) {
            Ok(v) => v,
            Err(e) => {
                let err_msg = e.to_string();
                self.record_failure(&cfg);
                self.store.record_call_log(
                    task,
                    &provider.config.name,
                    &reply.model,
                    "fallback",
                    reply.latency_ms,
                    reply.prompt_tokens,
                    reply.completion_tokens,
                    &input_json,
                    &reply.content,
                    Some(&err_msg),
                );
                return Err(err_msg);
            }
        };

        let parsed: O = match serde_json::from_value(json_val) {
            Ok(v) => v,
            Err(e) => {
                let err_msg = format!("JSON 字段校验失败: {e}");
                self.record_failure(&cfg);
                self.store.record_call_log(
                    task,
                    &provider.config.name,
                    &reply.model,
                    "fallback",
                    reply.latency_ms,
                    reply.prompt_tokens,
                    reply.completion_tokens,
                    &input_json,
                    &reply.content,
                    Some(&err_msg),
                );
                return Err(err_msg);
            }
        };

        // Success => reset consecutive failure counter & populate SQLite cache
        self.record_success();
        let canonical_json = serde_json::to_string(&parsed).unwrap_or_else(|_| reply.content.clone());
        self.store
            .cache_put(&cache_key, task, &canonical_json, cfg.cache_ttl_hours);
        self.store.record_call_log(
            task,
            &provider.config.name,
            &reply.model,
            "ok",
            reply.latency_ms,
            reply.prompt_tokens,
            reply.completion_tokens,
            &input_json,
            &canonical_json,
            None,
        );

        Ok((parsed, false, reply.latency_ms))
    }

    fn record_success(&self) {
        let mut cb = self.breaker.lock();
        cb.consecutive_failures = 0;
        cb.open_until = None;
    }

    fn record_failure(&self, cfg: &AiGlobalConfig) {
        let mut cb = self.breaker.lock();
        cb.consecutive_failures = cb.consecutive_failures.saturating_add(1);
        if cb.consecutive_failures >= cfg.circuit_breaker_threshold {
            let until = Utc::now().timestamp() + cfg.circuit_breaker_cooldown_secs as i64;
            cb.open_until = Some(until);
            tracing::warn!(
                "AI 连续失败 {} 次，触发熔断冷却 {} 秒",
                cb.consecutive_failures,
                cfg.circuit_breaker_cooldown_secs
            );
        }
    }

    // =========================================================================
    // High-level Business Task APIs ("Rules First, AI Fallback")
    // =========================================================================

    /// Zero-latency SQLite cache lookup for `title_parse` (safe for hot search result lists).
    pub fn parse_title_cached_only(
        &self,
        origin_title: &str,
        uploader: &str,
    ) -> Option<TitleParseOutput> {
        let (_, _, _, model, sys_prompt) =
            self.resolve_execution_target(AiTaskKind::TitleParse, false)?;
        let prompt_hash = &sha256_hex(&sys_prompt)[..12];
        let norm_input = normalize_cache_input(&format!("{origin_title}|{uploader}"));
        let cache_key = sha256_hex(&format!(
            "{}|{}|{}|{}",
            AiTaskKind::TitleParse.as_str(),
            model,
            prompt_hash,
            norm_input
        ));
        let cached = self.store.cache_get(&cache_key)?;
        serde_json::from_str::<TitleParseOutput>(&cached).ok()
    }

    /// Task 1: Parse ambiguous Bilibili title into `{ title, artist, album, version_tags }`.
    /// Only triggers AI if `rule_confidence < route.confidence_threshold` (unless `force=true`).
    pub async fn parse_title(
        &self,
        origin_title: &str,
        uploader: &str,
        description_snippet: &str,
        rule_confidence: f32,
        force: bool,
    ) -> Option<TitleParseOutput> {
        let route = self.store.get_task_route(AiTaskKind::TitleParse).ok()?;
        if !force && rule_confidence >= route.confidence_threshold {
            return None;
        }
        let input = TitleParseInput {
            origin_title: origin_title.trim().chars().take(200).collect(),
            uploader: uploader.trim().chars().take(80).collect(),
            description_snippet: description_snippet.trim().chars().take(240).collect(),
        };
        let norm_key = normalize_cache_input(&format!("{}|{}", input.origin_title, input.uploader));
        let (mut out, _, _) = self
            .execute_json_task::<_, TitleParseOutput>(
                AiTaskKind::TitleParse,
                &input,
                &norm_key,
                220,
                false,
                false,
            )
            .await
            .ok()?;

        out.title = out.title.trim().to_string();
        out.artist = out.artist.trim().to_string();
        out.album = out
            .album
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.confidence = out.confidence.clamp(0.0, 1.0);
        if out.title.is_empty() || out.confidence < 0.45 {
            return None;
        }
        Some(out)
    }

    /// Task 2: Rerank Top-5 Bilibili candidates when rule scores are low or Top1/Top2 are close.
    pub async fn rerank_match(
        &self,
        input: &MatchRerankInput,
        best_rule_score: f32,
        score_gap: f32,
        force: bool,
    ) -> Option<MatchRerankOutput> {
        if input.candidates.is_empty() {
            return None;
        }
        let route = self.store.get_task_route(AiTaskKind::MatchRerank).ok()?;
        let best_conf = (best_rule_score / 100.0).clamp(0.0, 1.0);
        let close_gap = input.candidates.len() >= 2 && score_gap < route.score_gap_threshold;
        if !force && best_conf >= route.confidence_threshold && !close_gap {
            return None;
        }

        let bvid_sig: Vec<&str> = input.candidates.iter().map(|c| c.bvid.as_str()).collect();
        let norm_key = normalize_cache_input(&format!(
            "{}|{}|{}|{}|{}",
            input.target_title,
            input.target_artist,
            input.allow_covers,
            input.prefer_official,
            bvid_sig.join(",")
        ));

        let (mut out, _, _) = self
            .execute_json_task::<_, MatchRerankOutput>(
                AiTaskKind::MatchRerank,
                input,
                &norm_key,
                260,
                false,
                false,
            )
            .await
            .ok()?;

        // Strict anti-hallucination validation: only keep bvids that actually exist in input candidates!
        let valid_set: HashSet<&str> = input.candidates.iter().map(|c| c.bvid.as_str()).collect();
        out.best_bvid = out
            .best_bvid
            .filter(|b| valid_set.contains(b.as_str()));
        out.ordered_bvids
            .retain(|b| valid_set.contains(b.as_str()));
        if let Some(ref best) = out.best_bvid {
            if !out.ordered_bvids.first().is_some_and(|x| x == best) {
                out.ordered_bvids.retain(|x| x != best);
                out.ordered_bvids.insert(0, best.clone());
            }
        } else if let Some(first) = out.ordered_bvids.first().cloned() {
            out.best_bvid = Some(first);
        }
        out.confidence = out.confidence.clamp(0.0, 1.0);
        out.reason = out.reason.trim().chars().take(80).collect();

        if out.ordered_bvids.is_empty() && out.is_confident_match {
            return None;
        }
        Some(out)
    }

    /// Task 3: Verify candidate lyrics and choose the best matching index (or None to reject wrong lyrics).
    pub async fn verify_lyrics(
        &self,
        input: &LyricsVerifyInput,
        best_rule_score: u8,
        score_gap: u8,
        force: bool,
    ) -> Option<LyricsVerifyOutput> {
        if input.candidates.is_empty() {
            return None;
        }
        let route = self.store.get_task_route(AiTaskKind::LyricsVerify).ok()?;
        let rule_conf = (best_rule_score as f32 / 100.0).clamp(0.0, 1.0);
        let close_gap =
            input.candidates.len() >= 2 && (score_gap as f32) < route.score_gap_threshold;
        if !force && rule_conf >= route.confidence_threshold && !close_gap {
            return None;
        }

        let cand_sig: Vec<String> = input
            .candidates
            .iter()
            .map(|c| format!("{}:{}:{}:{}", c.source, c.title, c.artist, c.duration_sec))
            .collect();
        let norm_key = normalize_cache_input(&format!(
            "{}|{}|{}|{}|{}",
            input.title,
            input.artist,
            input.origin_title,
            input.duration_sec,
            cand_sig.join(";")
        ));

        let (mut out, _, _) = self
            .execute_json_task::<_, LyricsVerifyOutput>(
                AiTaskKind::LyricsVerify,
                input,
                &norm_key,
                180,
                false,
                false,
            )
            .await
            .ok()?;

        // Bounds check selected_index
        if let Some(idx) = out.selected_index {
            if idx >= input.candidates.len() {
                return None;
            }
        }
        out.confidence = out.confidence.clamp(0.0, 1.0);
        out.reason = out.reason.trim().chars().take(80).collect();
        Some(out)
    }

    /// Task 4: Interpret natural-language search queries into keywords, artist/song hints & tags.
    pub async fn rewrite_query(&self, raw_query: &str, force: bool) -> Option<QueryRewriteOutput> {
        let trimmed = raw_query.trim();
        if trimmed.is_empty() {
            return None;
        }
        if !force && !looks_like_natural_language_query(trimmed) {
            return None;
        }

        let input = QueryRewriteInput {
            query: trimmed.chars().take(160).collect(),
        };
        let norm_key = normalize_cache_input(&input.query);
        let (mut out, _, _) = self
            .execute_json_task::<_, QueryRewriteOutput>(
                AiTaskKind::QueryRewrite,
                &input,
                &norm_key,
                260,
                false,
                false,
            )
            .await
            .ok()?;

        out.rewritten_queries = out
            .rewritten_queries
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(3)
            .collect();
        out.artist_hint = out
            .artist_hint
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.song_hint = out
            .song_hint
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.tags = out
            .tags
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(6)
            .collect();
        out.reason = out.reason.trim().chars().take(100).collect();

        if !out.is_natural_language
            && out.rewritten_queries.is_empty()
            && out.song_hint.is_none()
            && out.artist_hint.is_none()
        {
            return None;
        }
        Some(out)
    }

    /// Task 5: Extract canonical mood / genre / scene tags from song metadata & snippets.
    pub async fn extract_tags(
        &self,
        input: &TagExtractInput,
        existing_tag_count: usize,
        force: bool,
    ) -> Option<TagExtractOutput> {
        let route = self.store.get_task_route(AiTaskKind::TagExtract).ok()?;
        let existing_conf = (existing_tag_count as f32 / 3.0).clamp(0.0, 1.0);
        if !force && existing_conf >= route.confidence_threshold {
            return None;
        }

        let norm_key = normalize_cache_input(&format!(
            "{}|{}|{}",
            input.title, input.artist, input.origin_title
        ));
        let (mut out, _, _) = self
            .execute_json_task::<_, TagExtractOutput>(
                AiTaskKind::TagExtract,
                input,
                &norm_key,
                220,
                false,
                false,
            )
            .await
            .ok()?;

        let allowed: HashSet<&str> = input.allowed_tags.iter().map(String::as_str).collect();
        out.tags.retain(|tw| allowed.contains(tw.tag.as_str()));
        for tw in &mut out.tags {
            tw.weight = tw.weight.clamp(0.25, 0.95);
        }
        out.tags.truncate(5);
        if out.tags.is_empty() {
            return None;
        }
        Some(out)
    }

    // ---- Admin Playground Dry-Run (ignores master switch so admin can test before enabling!) ----

    pub async fn playground_run(&self, req: AiPlaygroundRequest) -> AiPlaygroundResponse {
        let text = req.input.trim().to_string();
        if text.is_empty() {
            return AiPlaygroundResponse {
                ok: false,
                latency_ms: 0,
                cached: false,
                result_json: serde_json::Value::Null,
                error: Some("请输入测试内容".into()),
            };
        }

        let uploader = req.uploader.unwrap_or_default();
        let extra = req.extra.unwrap_or_default();

        match req.task {
            AiTaskKind::TitleParse => {
                let input = TitleParseInput {
                    origin_title: text,
                    uploader,
                    description_snippet: extra,
                };
                let norm = normalize_cache_input(&format!("{}|{}", input.origin_title, input.uploader));
                match self
                    .execute_json_task::<_, TitleParseOutput>(
                        AiTaskKind::TitleParse,
                        &input,
                        &norm,
                        220,
                        true,
                        true,
                    )
                    .await
                {
                    Ok((out, cached, latency_ms)) => AiPlaygroundResponse {
                        ok: true,
                        latency_ms,
                        cached,
                        result_json: serde_json::to_value(out).unwrap_or_default(),
                        error: None,
                    },
                    Err(e) => AiPlaygroundResponse {
                        ok: false,
                        latency_ms: 0,
                        cached: false,
                        result_json: serde_json::Value::Null,
                        error: Some(e),
                    },
                }
            }
            AiTaskKind::QueryRewrite => {
                let input = QueryRewriteInput { query: text };
                let norm = normalize_cache_input(&input.query);
                match self
                    .execute_json_task::<_, QueryRewriteOutput>(
                        AiTaskKind::QueryRewrite,
                        &input,
                        &norm,
                        260,
                        true,
                        true,
                    )
                    .await
                {
                    Ok((out, cached, latency_ms)) => AiPlaygroundResponse {
                        ok: true,
                        latency_ms,
                        cached,
                        result_json: serde_json::to_value(out).unwrap_or_default(),
                        error: None,
                    },
                    Err(e) => AiPlaygroundResponse {
                        ok: false,
                        latency_ms: 0,
                        cached: false,
                        result_json: serde_json::Value::Null,
                        error: Some(e),
                    },
                }
            }
            AiTaskKind::TagExtract => {
                let sample_tags = vec![
                    "国语", "粤语", "英语", "日语", "韩语", "华语流行", "流行", "摇滚", "民谣",
                    "节奏布鲁斯", "说唱", "电子", "爵士", "古风", "古典", "独立音乐", "低保真",
                    "伤感", "治愈", "浪漫", "忧郁", "欢快", "热血", "孤独", "温柔", "轻松",
                    "安静", "甜蜜", "抒情", "励志", "深夜", "通勤", "学习", "运动", "睡前",
                    "开车", "跑步", "雨天", "咖啡馆", "怀旧", "青春", "爱情", "影视原声", "动画",
                ]
                .into_iter()
                .map(String::from)
                .collect();
                let input = TagExtractInput {
                    title: text.clone(),
                    artist: uploader,
                    origin_title: text,
                    description_snippet: extra,
                    lyric_snippet: String::new(),
                    allowed_tags: sample_tags,
                };
                let norm = normalize_cache_input(&format!("{}|{}", input.title, input.artist));
                match self
                    .execute_json_task::<_, TagExtractOutput>(
                        AiTaskKind::TagExtract,
                        &input,
                        &norm,
                        220,
                        true,
                        true,
                    )
                    .await
                {
                    Ok((out, cached, latency_ms)) => AiPlaygroundResponse {
                        ok: true,
                        latency_ms,
                        cached,
                        result_json: serde_json::to_value(out).unwrap_or_default(),
                        error: None,
                    },
                    Err(e) => AiPlaygroundResponse {
                        ok: false,
                        latency_ms: 0,
                        cached: false,
                        result_json: serde_json::Value::Null,
                        error: Some(e),
                    },
                }
            }
            AiTaskKind::MatchRerank => {
                // Allow admin to pass a target song and newline-separated candidate titles in `extra`
                let cands: Vec<MatchRerankCandidate> = extra
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .enumerate()
                    .map(|(i, line)| MatchRerankCandidate {
                        bvid: format!("BV1TEST00000{}", i + 1),
                        title: line.to_string(),
                        uploader: "测试UP主".into(),
                        duration_ms: 240_000,
                        play_count: 100_000,
                        rule_score: 65.0 - i as f32 * 2.0,
                        is_music_zone: true,
                    })
                    .collect();
                let input = MatchRerankInput {
                    target_title: text,
                    target_artist: uploader,
                    target_album: None,
                    target_duration_ms: Some(240_000),
                    allow_covers: false,
                    prefer_official: true,
                    candidates: if cands.is_empty() {
                        vec![
                            MatchRerankCandidate {
                                bvid: "BV1TEST000001".into(),
                                title: "官方原版无损音频".into(),
                                uploader: "官方音乐".into(),
                                duration_ms: 241_000,
                                play_count: 500_000,
                                rule_score: 68.0,
                                is_music_zone: true,
                            },
                            MatchRerankCandidate {
                                bvid: "BV1TEST000002".into(),
                                title: "吉他弹唱翻唱版".into(),
                                uploader: "翻唱UP".into(),
                                duration_ms: 235_000,
                                play_count: 120_000,
                                rule_score: 64.0,
                                is_music_zone: true,
                            },
                        ]
                    } else {
                        cands
                    },
                };
                match self
                    .execute_json_task::<_, MatchRerankOutput>(
                        AiTaskKind::MatchRerank,
                        &input,
                        "playground",
                        260,
                        true,
                        true,
                    )
                    .await
                {
                    Ok((out, cached, latency_ms)) => AiPlaygroundResponse {
                        ok: true,
                        latency_ms,
                        cached,
                        result_json: serde_json::to_value(out).unwrap_or_default(),
                        error: None,
                    },
                    Err(e) => AiPlaygroundResponse {
                        ok: false,
                        latency_ms: 0,
                        cached: false,
                        result_json: serde_json::Value::Null,
                        error: Some(e),
                    },
                }
            }
            AiTaskKind::LyricsVerify => {
                let input = LyricsVerifyInput {
                    title: text.clone(),
                    artist: uploader,
                    origin_title: text,
                    duration_sec: 240,
                    candidates: vec![
                        LyricsVerifyCandidate {
                            index: 0,
                            source: "NetEase".into(),
                            title: extra.lines().next().unwrap_or("候选歌词A").to_string(),
                            artist: "原唱".into(),
                            duration_sec: 240,
                            rule_score: 82,
                            is_synced: true,
                            preview: extra.chars().take(120).collect(),
                        },
                        LyricsVerifyCandidate {
                            index: 1,
                            source: "LrcLib".into(),
                            title: "Live 现场版".into(),
                            artist: "原唱".into(),
                            duration_sec: 280,
                            rule_score: 76,
                            is_synced: false,
                            preview: "现场互动开场白...".into(),
                        },
                    ],
                };
                match self
                    .execute_json_task::<_, LyricsVerifyOutput>(
                        AiTaskKind::LyricsVerify,
                        &input,
                        "playground",
                        180,
                        true,
                        true,
                    )
                    .await
                {
                    Ok((out, cached, latency_ms)) => AiPlaygroundResponse {
                        ok: true,
                        latency_ms,
                        cached,
                        result_json: serde_json::to_value(out).unwrap_or_default(),
                        error: None,
                    },
                    Err(e) => AiPlaygroundResponse {
                        ok: false,
                        latency_ms: 0,
                        cached: false,
                        result_json: serde_json::Value::Null,
                        error: Some(e),
                    },
                }
            }
        }
    }
}

/// Heuristic detector deciding whether a search string looks like natural language
/// (mood, scene, recommendation request, or vague memory) rather than a normal song/artist keyword.
pub fn looks_like_natural_language_query(raw: &str) -> bool {
    let q = raw.trim();
    let char_len = q.chars().count();
    if char_len < 4 {
        return false;
    }
    let lower = q.to_lowercase();
    const NL_CLUES: &[&str] = &[
        "适合",
        "推荐",
        "找一首",
        "有一首",
        "什么歌",
        "叫什么",
        "哪首歌",
        "好听的",
        "听的歌",
        "听的音乐",
        "的歌",
        "的音乐",
        "类似",
        "风格",
        "心情",
        "感觉",
        "下雨",
        "雨天",
        "深夜",
        "睡前",
        "助眠",
        "开车",
        "跑步",
        "运动",
        "健身",
        "学习",
        "自习",
        "写代码",
        "工作",
        "咖啡",
        "治愈",
        "伤感",
        "开心",
        "放松",
        "温柔",
        "孤独",
        "失恋",
        "怀旧",
        "bgm",
        "playlist",
        "music for",
        "songs for",
        "songs like",
    ];
    if NL_CLUES.iter().any(|k| lower.contains(k)) {
        return true;
    }
    // Long conversational sentence (e.g. "那首开头是钢琴声音很温柔的日文歌" or >12 CJK chars without dash)
    let cjk_count = q
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count();
    let has_question = q.contains('？') || q.contains('?');
    has_question || (cjk_count >= 10 && !q.contains('-') && !q.contains('《'))
}

fn normalize_cache_input(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use http::{Request, Response, StatusCode};
    use http_body_util::{BodyExt, Full};
    use hyper::body::Incoming;
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use serde_json::{json, Value};
    use std::sync::atomic::AtomicUsize;
    use tokio::net::TcpListener;
    use tokio::sync::oneshot;

    struct MockLlmServer {
        base_url: String,
        call_count: Arc<AtomicUsize>,
        shutdown_tx: Option<oneshot::Sender<()>>,
    }

    impl Drop for MockLlmServer {
        fn drop(&mut self) {
            if let Some(tx) = self.shutdown_tx.take() {
                let _ = tx.send(());
            }
        }
    }

    async fn spawn_mock_llm<F>(handler: F) -> MockLlmServer
    where
        F: Fn(Value, usize) -> (StatusCode, Value) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let count_srv = Arc::clone(&count);
        let handler = Arc::new(handler);
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    Ok((stream, _)) = listener.accept() => {
                        let io = TokioIo::new(stream);
                        let h = Arc::clone(&handler);
                        let c = Arc::clone(&count_srv);
                        tokio::spawn(async move {
                            let svc = service_fn(move |req: Request<Incoming>| {
                                let h = Arc::clone(&h);
                                let c = Arc::clone(&c);
                                async move {
                                    let body = req.into_body().collect().await.unwrap().to_bytes();
                                    let req_json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                                    let n = c.fetch_add(1, Ordering::SeqCst) + 1;
                                    let (status, resp_json) = h(req_json, n);
                                    let resp = Response::builder()
                                        .status(status)
                                        .header("content-type", "application/json")
                                        .body(Full::new(Bytes::from(serde_json::to_vec(&resp_json).unwrap())))
                                        .unwrap();
                                    Ok::<_, std::convert::Infallible>(resp)
                                }
                            });
                            let _ = http1::Builder::new().serve_connection(io, svc).await;
                        });
                    }
                }
            }
        });

        MockLlmServer {
            base_url: format!("http://{addr}"),
            call_count: count,
            shutdown_tx: Some(shutdown_tx),
        }
    }

    fn temp_service() -> (std::path::PathBuf, Arc<AiService>) {
        let dir = std::env::temp_dir().join(format!("lemusic-ai-test-{}", uuid::Uuid::new_v4().simple()));
        let svc = AiService::open_in_dir(&dir, Some("unit-test-master-key")).unwrap();
        (dir, svc)
    }

    #[tokio::test]
    async fn provider_crud_encryption_masking_and_preserve_on_blank_update() {
        let (dir, svc) = temp_service();
        let overview = svc.get_overview().unwrap();
        // Disabled by default, seeded with deepseek + 5 task routes
        assert!(!overview.config.enabled);
        assert_eq!(overview.providers.len(), 1);
        assert_eq!(overview.providers[0].id, "deepseek");
        assert_eq!(overview.routes.len(), 5);

        // Save key on deepseek
        let updated = svc
            .upsert_provider(AiProviderUpsert {
                id: Some("deepseek".into()),
                name: "DeepSeek".into(),
                preset: "deepseek".into(),
                base_url: "https://api.deepseek.com".into(),
                api_key: Some("sk-secret-key-9876543210abcd".into()),
                clear_api_key: false,
                default_model: "deepseek-chat".into(),
                timeout_secs: 20,
                enabled: true,
                env_var_name: None,
            })
            .unwrap();
        assert!(updated.has_api_key);
        assert_eq!(updated.api_key_source, "db");
        assert_eq!(updated.api_key_masked, "sk-****abcd");

        // Update model with blank api_key preserves existing encrypted key
        let updated2 = svc
            .upsert_provider(AiProviderUpsert {
                id: Some("deepseek".into()),
                name: "DeepSeek Pro".into(),
                preset: "deepseek".into(),
                base_url: "https://api.deepseek.com".into(),
                api_key: None,
                clear_api_key: false,
                default_model: "deepseek-reasoner".into(),
                timeout_secs: 30,
                enabled: true,
                env_var_name: None,
            })
            .unwrap();
        assert!(updated2.has_api_key);
        assert_eq!(updated2.api_key_masked, "sk-****abcd");
        assert_eq!(updated2.default_model, "deepseek-reasoner");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn all_five_tasks_cache_quota_and_circuit_breaker_with_mock_llm() {
        let mock = spawn_mock_llm(|req_json, _n| {
            let sys = req_json["messages"][0]["content"].as_str().unwrap_or("");
            let user = req_json["messages"][1]["content"].as_str().unwrap_or("");
            let reply_content = if user == "ping" {
                "{\"status\":\"ok\"}".to_string()
            } else if sys.contains("元数据清洗") {
                json!({
                    "title": "夜に駆ける",
                    "artist": "YOASOBI",
                    "album": "THE BOOK",
                    "version_tags": ["official_mv"],
                    "confidence": 0.94
                })
                .to_string()
            } else if sys.contains("音源匹配评审") {
                json!({
                    "best_bvid": "BV1good222222",
                    "ordered_bvids": ["BV1good222222", "BV1fake111111", "BV1HALLUCINATED"],
                    "is_confident_match": true,
                    "confidence": 0.91,
                    "reason": "原唱官方音频，时长完全吻合"
                })
                .to_string()
            } else if sys.contains("歌词匹配核验") {
                json!({
                    "selected_index": 1,
                    "confidence": 0.89,
                    "reason": "带时间轴且版本吻合"
                })
                .to_string()
            } else if sys.contains("自然语言搜索") {
                json!({
                    "is_natural_language": true,
                    "rewritten_queries": ["雨天 温柔 民谣", "赵雷 民谣"],
                    "artist_hint": null,
                    "song_hint": null,
                    "tags": ["雨天", "民谣", "温柔"],
                    "version_hint": null,
                    "reason": "雨天放松民谣场景"
                })
                .to_string()
            } else {
                json!({
                    "tags": [
                        { "tag": "民谣", "weight": 0.88 },
                        { "tag": "治愈", "weight": 0.76 },
                        { "tag": "不在词表里的标签", "weight": 0.99 }
                    ]
                })
                .to_string()
            };
            (
                StatusCode::OK,
                json!({
                    "model": "deepseek-chat",
                    "choices": [{ "message": { "content": reply_content } }],
                    "usage": { "prompt_tokens": 50, "completion_tokens": 30 }
                }),
            )
        })
        .await;

        let (dir, svc) = temp_service();
        svc.upsert_provider(AiProviderUpsert {
            id: Some("deepseek".into()),
            name: "DeepSeek Mock".into(),
            preset: "deepseek".into(),
            base_url: mock.base_url.clone(),
            api_key: Some("sk-mock-key-12345678".into()),
            clear_api_key: false,
            default_model: "deepseek-chat".into(),
            timeout_secs: 10,
            enabled: true,
            env_var_name: None,
        })
        .unwrap();

        // Test connection works even when master switch is off
        let test_res = svc
            .test_provider(AiProviderTestRequest {
                provider_id: Some("deepseek".into()),
                base_url: None,
                api_key: None,
                model: None,
                timeout_secs: None,
                env_var_name: None,
            })
            .await;
        assert!(test_res.ok, "expected test ok, got {:?}", test_res.error);

        // Master switch off => parse_title returns None
        assert!(svc
            .parse_title("杂乱标题", "搬运号", "", 0.3, false)
            .await
            .is_none());

        // Turn master switch on
        let mut cfg = svc.get_global_config().unwrap();
        cfg.enabled = true;
        cfg.daily_limit = 20;
        svc.update_global_config(cfg).unwrap();

        // 1. TitleParse: high rule confidence skips AI
        assert!(svc
            .parse_title("周杰伦《晴天》", "杰威尔音乐", "", 0.95, false)
            .await
            .is_none());

        // Low rule confidence calls AI and caches result
        let before = mock.call_count.load(Ordering::SeqCst);
        let parsed = svc
            .parse_title("【4K】奔向夜晚 某搬运", "搬运号", "", 0.35, false)
            .await
            .unwrap();
        assert_eq!(parsed.title, "夜に駆ける");
        assert_eq!(parsed.artist, "YOASOBI");
        assert_eq!(mock.call_count.load(Ordering::SeqCst), before + 1);

        // Second identical call hits SQLite cache (zero extra HTTP calls!)
        let parsed2 = svc
            .parse_title("【4K】奔向夜晚 某搬运", "搬运号", "", 0.35, false)
            .await
            .unwrap();
        assert_eq!(parsed2.title, "夜に駆ける");
        assert_eq!(mock.call_count.load(Ordering::SeqCst), before + 1);

        // Zero-latency cached-only lookup works too
        assert!(svc
            .parse_title_cached_only("【4K】奔向夜晚 某搬运", "搬运号")
            .is_some());

        // 2. MatchRerank filters out hallucinated BV id
        let reranked = svc
            .rerank_match(
                &MatchRerankInput {
                    target_title: "夜に駆ける".into(),
                    target_artist: "YOASOBI".into(),
                    target_album: None,
                    target_duration_ms: Some(261_000),
                    allow_covers: false,
                    prefer_official: true,
                    candidates: vec![
                        MatchRerankCandidate {
                            bvid: "BV1fake111111".into(),
                            title: "钢琴翻弹".into(),
                            uploader: "UP1".into(),
                            duration_ms: 260_000,
                            play_count: 1000,
                            rule_score: 68.0,
                            is_music_zone: true,
                        },
                        MatchRerankCandidate {
                            bvid: "BV1good222222".into(),
                            title: "YOASOBI - 夜に駆ける Official".into(),
                            uploader: "官方".into(),
                            duration_ms: 261_000,
                            play_count: 500_000,
                            rule_score: 65.0,
                            is_music_zone: true,
                        },
                    ],
                },
                68.0,
                3.0,
                false,
            )
            .await
            .unwrap();
        assert_eq!(reranked.best_bvid.as_deref(), Some("BV1good222222"));
        assert_eq!(reranked.ordered_bvids, vec!["BV1good222222", "BV1fake111111"]);

        // 3. LyricsVerify
        let lv = svc
            .verify_lyrics(
                &LyricsVerifyInput {
                    title: "晴天".into(),
                    artist: "周杰伦".into(),
                    origin_title: "周杰伦 晴天".into(),
                    duration_sec: 269,
                    candidates: vec![
                        LyricsVerifyCandidate {
                            index: 0,
                            source: "QQ".into(),
                            title: "晴天(Live)".into(),
                            artist: "周杰伦".into(),
                            duration_sec: 290,
                            rule_score: 75,
                            is_synced: false,
                            preview: "现场...".into(),
                        },
                        LyricsVerifyCandidate {
                            index: 1,
                            source: "NetEase".into(),
                            title: "晴天".into(),
                            artist: "周杰伦".into(),
                            duration_sec: 269,
                            rule_score: 78,
                            is_synced: true,
                            preview: "[00:28]故事的小黄花...".into(),
                        },
                    ],
                },
                78,
                3,
                false,
            )
            .await
            .unwrap();
        assert_eq!(lv.selected_index, Some(1));

        // 4. QueryRewrite
        assert!(looks_like_natural_language_query("适合下雨天听的民谣"));
        assert!(!looks_like_natural_language_query("晴天"));
        let rw = svc.rewrite_query("适合下雨天听的民谣", false).await.unwrap();
        assert!(rw.is_natural_language);
        assert!(rw.tags.contains(&"民谣".to_string()));

        // 5. TagExtract filters strictly to allowed_tags
        let te = svc
            .extract_tags(
                &TagExtractInput {
                    title: "成都".into(),
                    artist: "赵雷".into(),
                    origin_title: "赵雷 成都".into(),
                    description_snippet: String::new(),
                    lyric_snippet: String::new(),
                    allowed_tags: vec!["民谣".into(), "治愈".into(), "华语流行".into()],
                },
                0,
                false,
            )
            .await
            .unwrap();
        assert_eq!(te.tags.len(), 2);
        assert!(te.tags.iter().all(|t| t.tag == "民谣" || t.tag == "治愈"));

        // Verify stats and call logs
        let stats = svc.get_usage_stats().unwrap();
        assert!(stats.today_calls >= 5);
        assert!(stats.today_cache_hits >= 1);
        assert!(stats.total_cache_entries >= 5);
        assert!(stats.cache_hit_rate > 0.0);

        let cleared = svc.clear_cache(None).unwrap();
        assert!(cleared >= 5);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn circuit_breaker_opens_on_consecutive_failures_and_resets() {
        let mock = spawn_mock_llm(|_, _| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({ "error": { "message": "upstream overloaded" } }),
            )
        })
        .await;

        let (dir, svc) = temp_service();
        svc.upsert_provider(AiProviderUpsert {
            id: Some("deepseek".into()),
            name: "Failing Mock".into(),
            preset: "deepseek".into(),
            base_url: mock.base_url.clone(),
            api_key: Some("sk-fail-key-123456".into()),
            clear_api_key: false,
            default_model: "deepseek-chat".into(),
            timeout_secs: 5,
            enabled: true,
            env_var_name: None,
        })
        .unwrap();

        let mut cfg = svc.get_global_config().unwrap();
        cfg.enabled = true;
        cfg.circuit_breaker_threshold = 2;
        cfg.circuit_breaker_cooldown_secs = 120;
        svc.update_global_config(cfg).unwrap();

        // Two failures open the breaker
        assert!(svc.parse_title("t1", "u1", "", 0.2, false).await.is_none());
        assert!(svc.parse_title("t2", "u2", "", 0.2, false).await.is_none());
        let stats = svc.get_usage_stats().unwrap();
        assert!(stats.circuit_open);
        assert_eq!(mock.call_count.load(Ordering::SeqCst), 2);

        // Third call is short-circuited without hitting HTTP server
        assert!(svc.parse_title("t3", "u3", "", 0.2, false).await.is_none());
        assert_eq!(mock.call_count.load(Ordering::SeqCst), 2);

        // Manual reset closes breaker
        svc.reset_circuit_breaker();
        assert!(!svc.get_usage_stats().unwrap().circuit_open);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
