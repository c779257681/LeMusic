use std::time::{Duration, Instant};

use lemusic_domain::{DomainError, DomainResult};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct ChatCompletionRequest<'a> {
    pub base_url: &'a str,
    pub api_key: &'a str,
    pub model: &'a str,
    pub system_prompt: &'a str,
    pub user_prompt: &'a str,
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout_secs: u64,
    pub expect_json: bool,
}

#[derive(Debug, Clone)]
pub struct ChatCompletionReply {
    pub content: String,
    pub model: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub latency_ms: u64,
}

#[derive(Debug, Deserialize)]
struct RawChatResponse {
    #[serde(default)]
    model: String,
    #[serde(default)]
    choices: Vec<RawChoice>,
    #[serde(default)]
    usage: Option<RawUsage>,
}

#[derive(Debug, Deserialize)]
struct RawChoice {
    #[serde(default)]
    message: Option<RawMessage>,
}

#[derive(Debug, Deserialize)]
struct RawMessage {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
}

/// Normalize an OpenAI-compatible base URL into its `/chat/completions` endpoint.
/// Supports DeepSeek (`https://api.deepseek.com`), OpenAI (`https://api.openai.com/v1`),
/// DashScope (`https://dashscope.aliyuncs.com/compatible-mode/v1`), Ollama (`http://127.0.0.1:11434/v1`), etc.
pub fn build_chat_completions_url(raw_base: &str) -> DomainResult<String> {
    let trimmed = raw_base.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(DomainError::InvalidInput("Base URL 不能为空".into()));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| DomainError::InvalidInput("Base URL 格式不合法，需包含 http:// 或 https://".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(DomainError::InvalidInput("Base URL 仅支持 http:// 或 https:// 协议".into()));
    }
    if trimmed.ends_with("/chat/completions") {
        return Ok(trimmed.to_string());
    }
    // If path already ends with a version segment like /v1, /v2, /v4, append /chat/completions directly
    let last_seg = trimmed.rsplit('/').next().unwrap_or("");
    let is_version_seg = last_seg.starts_with('v')
        && last_seg.len() >= 2
        && last_seg[1..].chars().all(|c| c.is_ascii_digit());
    if is_version_seg {
        Ok(format!("{trimmed}/chat/completions"))
    } else {
        Ok(format!("{trimmed}/v1/chat/completions"))
    }
}

/// Execute an OpenAI-compatible `/chat/completions` request.
/// Automatically falls back to omitting `response_format` if a local/custom endpoint rejects `json_object`.
pub async fn call_chat_completion(
    client: &Client,
    req: &ChatCompletionRequest<'_>,
) -> DomainResult<ChatCompletionReply> {
    let url = build_chat_completions_url(req.base_url)?;
    let started = Instant::now();
    let timeout = Duration::from_secs(req.timeout_secs.clamp(3, 120));

    match send_once(client, &url, req, req.expect_json, timeout).await {
        Ok(mut reply) => {
            reply.latency_ms = started.elapsed().as_millis() as u64;
            Ok(reply)
        }
        Err((status, msg)) if req.expect_json && status == Some(400) && is_json_mode_error(&msg) => {
            let mut reply = send_once(client, &url, req, false, timeout)
                .await
                .map_err(|(_, e)| DomainError::Network(e))?;
            reply.latency_ms = started.elapsed().as_millis() as u64;
            Ok(reply)
        }
        Err((_, msg)) => Err(DomainError::Network(msg)),
    }
}

fn is_json_mode_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("response_format") || lower.contains("json_object")
}

async fn send_once(
    client: &Client,
    url: &str,
    req: &ChatCompletionRequest<'_>,
    with_json_format: bool,
    timeout: Duration,
) -> Result<ChatCompletionReply, (Option<u16>, String)> {
    let mut payload = json!({
        "model": req.model,
        "messages": [
            { "role": "system", "content": req.system_prompt },
            { "role": "user", "content": req.user_prompt }
        ],
        "temperature": req.temperature.clamp(0.0, 2.0),
        "max_tokens": req.max_tokens,
        "stream": false
    });
    if with_json_format {
        payload["response_format"] = json!({ "type": "json_object" });
    }

    let mut builder = client
        .post(url)
        .timeout(timeout)
        .header("content-type", "application/json");
    if !req.api_key.trim().is_empty() {
        builder = builder.header("authorization", format!("Bearer {}", req.api_key.trim()));
    }

    let resp = builder.json(&payload).send().await.map_err(|e| {
        if e.is_timeout() {
            (None, format!("模型请求超时（>{}s）", timeout.as_secs()))
        } else {
            (None, format!("请求模型服务失败: {e}"))
        }
    })?;

    let status = resp.status();
    let body_bytes = resp
        .bytes()
        .await
        .map_err(|e| (Some(status.as_u16()), format!("读取模型响应失败: {e}")))?;

    if !status.is_success() {
        let preview = extract_provider_error(&body_bytes);
        return Err((
            Some(status.as_u16()),
            format!("HTTP {}: {}", status.as_u16(), preview),
        ));
    }

    let parsed: RawChatResponse = serde_json::from_slice(&body_bytes)
        .map_err(|e| (Some(status.as_u16()), format!("解析模型响应 JSON 失败: {e}")))?;

    let content = parsed
        .choices
        .into_iter()
        .next()
        .and_then(|c| c.message)
        .and_then(|m| m.content)
        .unwrap_or_default();

    let (prompt_tokens, completion_tokens) = parsed
        .usage
        .map(|u| (u.prompt_tokens, u.completion_tokens))
        .unwrap_or((0, 0));

    Ok(ChatCompletionReply {
        content,
        model: if parsed.model.is_empty() {
            req.model.to_string()
        } else {
            parsed.model
        },
        prompt_tokens,
        completion_tokens,
        latency_ms: 0,
    })
}

fn extract_provider_error(bytes: &[u8]) -> String {
    if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
        if let Some(msg) = v
            .pointer("/error/message")
            .or_else(|| v.get("message"))
            .and_then(Value::as_str)
        {
            return msg.chars().take(240).collect();
        }
    }
    String::from_utf8_lossy(bytes)
        .trim()
        .chars()
        .take(240)
        .collect()
}

/// Extract a valid JSON object string from LLM output, stripping `<think>...</think>` blocks
/// (e.g. DeepSeek-R1) and Markdown ```json ... ``` fences.
pub fn extract_json_object(raw: &str) -> DomainResult<Value> {
    let mut s = raw.trim().to_string();

    // Strip reasoning tags like <think>...</think>
    while let Some(start) = s.find("<think>") {
        if let Some(end_rel) = s[start..].find("</think>") {
            let end = start + end_rel + "</think>".len();
            s.replace_range(start..end, "");
        } else {
            break;
        }
    }
    let trimmed = s.trim();

    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if v.is_object() {
            return Ok(v);
        }
    }

    // Try stripping markdown fences
    let unfenced = if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim().strip_suffix("```").unwrap_or(rest).trim()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim().strip_suffix("```").unwrap_or(rest).trim()
    } else {
        trimmed
    };
    if let Ok(v) = serde_json::from_str::<Value>(unfenced) {
        if v.is_object() {
            return Ok(v);
        }
    }

    // Fallback: slice outermost `{ ... }`
    if let (Some(l), Some(r)) = (unfenced.find('{'), unfenced.rfind('}')) {
        if l < r {
            let slice = &unfenced[l..=r];
            if let Ok(v) = serde_json::from_str::<Value>(slice) {
                if v.is_object() {
                    return Ok(v);
                }
            }
        }
    }

    Err(DomainError::Parse("模型返回内容不是合法 JSON 对象".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_common_provider_urls() {
        assert_eq!(
            build_chat_completions_url("https://api.deepseek.com").unwrap(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            build_chat_completions_url("https://api.deepseek.com/v1/").unwrap(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            build_chat_completions_url("https://dashscope.aliyuncs.com/compatible-mode/v1").unwrap(),
            "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions"
        );
        assert_eq!(
            build_chat_completions_url("http://127.0.0.1:11434/v1/chat/completions").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert!(build_chat_completions_url("ftp://bad.host").is_err());
    }

    #[test]
    fn extracts_json_from_fenced_and_reasoner_output() {
        let raw = "<think>分析一下...</think>\n```json\n{\"title\":\"晴天\",\"artist\":\"周杰伦\"}\n```";
        let v = extract_json_object(raw).unwrap();
        assert_eq!(v["title"], "晴天");
        assert_eq!(v["artist"], "周杰伦");
    }
}
