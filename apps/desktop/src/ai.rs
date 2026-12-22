//! Opt-in local/remote AI plumbing for the desktop shell.
//!
//! Inference stays outside the vault: this module talks to an
//! OpenAI-compatible HTTP endpoint (Ollama, llama.cpp/llama-server, LM Studio,
//! vLLM or an explicitly configured remote provider). Only the user's question
//! and retrieved vault excerpts are sent, and a non-loopback endpoint refuses
//! to run until the user records remote consent. Nothing here writes files,
//! shells out or exposes network/shell tools to the model.

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SETTING_ENABLED: &str = "desktop_ai_enabled";
pub const SETTING_URL: &str = "desktop_ai_url";
pub const SETTING_MODEL: &str = "desktop_ai_model";
pub const SETTING_EMBEDDING_MODEL: &str = "desktop_ai_embedding_model";
pub const SETTING_REMOTE_CONSENT: &str = "desktop_ai_remote_consent";
pub const SETTING_API_KEY: &str = "desktop_ai_api_key";

pub const DEFAULT_URL: &str = "http://127.0.0.1:11434/v1";
pub const DEFAULT_MODEL: &str = "llama3.2";
pub const DEFAULT_EMBEDDING_MODEL: &str = "nomic-embed-text";
/// Per-page text sent for embedding; longer pages are truncated so one chunk
/// fits typical local embedding context limits.
pub const MAX_EMBED_CHARS: usize = 6000;
pub const MAX_CONTEXT_CHARS: usize = 6000;
pub const MAX_EXCERPT_CHARS: usize = 1200;
pub const MAX_CHUNKS: usize = 6;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct AiConfig {
    pub enabled: bool,
    pub provider_url: String,
    pub model: String,
    pub embedding_model: String,
    pub remote_consent: bool,
    pub api_key: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider_url: DEFAULT_URL.to_owned(),
            model: DEFAULT_MODEL.to_owned(),
            embedding_model: DEFAULT_EMBEDDING_MODEL.to_owned(),
            remote_consent: false,
            api_key: String::new(),
        }
    }
}

impl AiConfig {
    /// Build a config from the vault's settings lookup, applying defaults for
    /// missing or blank values.
    pub fn from_values(get: impl Fn(&str) -> Option<String>) -> Self {
        let flag = |key: &str| {
            get(key)
                .map(|value| value.eq_ignore_ascii_case("true"))
                .unwrap_or(false)
        };
        let text = |key: &str, fallback: &str| {
            get(key)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| fallback.to_owned())
        };
        Self {
            enabled: flag(SETTING_ENABLED),
            provider_url: text(SETTING_URL, DEFAULT_URL),
            model: text(SETTING_MODEL, DEFAULT_MODEL),
            embedding_model: text(SETTING_EMBEDDING_MODEL, DEFAULT_EMBEDDING_MODEL),
            remote_consent: flag(SETTING_REMOTE_CONSENT),
            api_key: get(SETTING_API_KEY).unwrap_or_default(),
        }
    }

    pub fn setting_pairs(&self) -> Vec<(&'static str, String)> {
        vec![
            (SETTING_ENABLED, self.enabled.to_string()),
            (SETTING_URL, self.provider_url.trim().to_owned()),
            (SETTING_MODEL, self.model.trim().to_owned()),
            (
                SETTING_EMBEDDING_MODEL,
                self.embedding_model.trim().to_owned(),
            ),
            (SETTING_REMOTE_CONSENT, self.remote_consent.to_string()),
            (SETTING_API_KEY, self.api_key.trim().to_owned()),
        ]
    }

    /// Refuse to talk to anything until the feature is explicitly enabled and
    /// a non-loopback host has recorded consent.
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Err("AI is off. Enable it in AI settings first.".to_owned());
        }
        validate_url(&self.provider_url)?;
        let host = url_host(&self.provider_url)
            .ok_or_else(|| "AI provider URL has no host.".to_owned())?;
        if !is_loopback_host(host) && !self.remote_consent {
            return Err(format!(
                "Remote AI provider “{host}” requires explicit consent in AI settings."
            ));
        }
        Ok(())
    }
}

pub fn validate_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() || url.len() > 2048 {
        return Err("AI provider URL is empty or too long.".to_owned());
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("AI provider URL must start with http:// or https://.".to_owned());
    }
    if url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err("AI provider URL contains whitespace or control characters.".to_owned());
    }
    if url_host(url).is_none() {
        return Err("AI provider URL has no host.".to_owned());
    }
    Ok(())
}

/// Host portion of an http(s) URL, without userinfo or port. IPv6 literals
/// keep their brackets.
pub fn url_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    if let Some(stripped) = host_port.strip_prefix('[') {
        let end = stripped.find(']')?;
        return Some(&host_port[..end + 2]);
    }
    host_port.split(':').next()
}

pub fn is_loopback_host(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1")
}

pub fn endpoint(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim().trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AiChunk {
    pub doc_id: String,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiCitation {
    pub doc_id: String,
    pub title: String,
    pub snippet: String,
}

pub fn clip_chars(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let short: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

/// Drop blank and duplicate chunks (same page and text), keeping order, up to
/// `max` entries.
pub fn dedupe_chunks(chunks: impl IntoIterator<Item = AiChunk>, max: usize) -> Vec<AiChunk> {
    let mut out: Vec<AiChunk> = Vec::new();
    for chunk in chunks {
        let text = chunk.text.trim();
        if text.is_empty() {
            continue;
        }
        if out
            .iter()
            .any(|existing| existing.doc_id == chunk.doc_id && existing.text.trim() == text)
        {
            continue;
        }
        if out.len() >= max {
            break;
        }
        out.push(AiChunk {
            doc_id: chunk.doc_id,
            title: chunk.title,
            text: text.to_owned(),
        });
    }
    out
}

/// Build the system/user messages and the citation list that matches the
/// excerpts actually included (within the character budget).
pub fn build_prompt(
    question: &str,
    chunks: &[AiChunk],
    page_titles: &[String],
) -> (Vec<ChatMessage>, Vec<AiCitation>) {
    let mut system = String::from(
        "You are Enclave's private assistant. Answer the user's question using only the vault excerpts provided below. Cite every excerpt you use with its number in brackets, like [1]. If the excerpts do not contain the answer, say so plainly instead of guessing. You may request a read-only vault tool by replying with exactly `TOOL: search(\"query\")` or `TOOL: list_pages()` and nothing else; never claim to have used other tools, files, the shell or the network.",
    );
    if !page_titles.is_empty() {
        system.push_str("\n\nPage titles in this vault: ");
        let titles: Vec<&str> = page_titles.iter().map(String::as_str).take(60).collect();
        system.push_str(&titles.join(" · "));
    }
    let mut context = String::new();
    let mut citations = Vec::new();
    for chunk in chunks {
        if citations.len() >= MAX_CHUNKS {
            break;
        }
        let text = chunk.text.trim();
        if text.is_empty() {
            continue;
        }
        let excerpt = clip_chars(text, MAX_EXCERPT_CHARS);
        let entry = format!("[{}] {}\n{}\n\n", citations.len() + 1, chunk.title, excerpt);
        if context.chars().count() + entry.chars().count() > MAX_CONTEXT_CHARS {
            break;
        }
        context.push_str(&entry);
        citations.push(AiCitation {
            doc_id: chunk.doc_id.clone(),
            title: chunk.title.clone(),
            snippet: clip_chars(text, 140),
        });
    }
    if context.is_empty() {
        system.push_str("\n\nNo matching vault excerpts were found for this question.");
    } else {
        system.push_str("\n\nVault excerpts:\n");
        system.push_str(context.trim_end());
    }
    (
        vec![
            ChatMessage {
                role: "system".to_owned(),
                content: system,
            },
            ChatMessage {
                role: "user".to_owned(),
                content: question.trim().to_owned(),
            },
        ],
        citations,
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolDirective {
    Search(String),
    ListPages,
}

/// Parse the only tool syntax the model may trigger. Anything that is not a
/// whole-reply `TOOL:` directive for an allowlisted read-only tool is ignored.
pub fn parse_tool_directive(reply: &str) -> Option<ToolDirective> {
    let trimmed = reply.trim().trim_matches('`').trim();
    let rest = trimmed.strip_prefix("TOOL:")?.trim();
    if rest == "list_pages()" {
        return Some(ToolDirective::ListPages);
    }
    let inside = rest.strip_prefix("search(")?.strip_suffix(')')?.trim();
    let quote = inside.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    if inside.len() < 2 || !inside.ends_with(quote) {
        return None;
    }
    let query = inside[1..inside.len() - 1].trim();
    if query.is_empty() || query.chars().count() > 200 {
        return None;
    }
    Some(ToolDirective::Search(query.to_owned()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum SseLine {
    Delta(String),
    Done,
    Error(String),
    Ignore,
}

pub fn parse_sse_line(line: &str) -> SseLine {
    let Some(rest) = line.trim().strip_prefix("data:") else {
        return SseLine::Ignore;
    };
    let data = rest.trim();
    if data == "[DONE]" {
        return SseLine::Done;
    }
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return SseLine::Ignore;
    };
    if let Some(message) = value.pointer("/error/message").and_then(Value::as_str) {
        return SseLine::Error(message.to_owned());
    }
    if let Some(text) = value
        .pointer("/choices/0/delta/content")
        .and_then(Value::as_str)
    {
        if !text.is_empty() {
            return SseLine::Delta(text.to_owned());
        }
        return SseLine::Ignore;
    }
    if let Some(text) = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
    {
        if !text.is_empty() {
            return SseLine::Delta(text.to_owned());
        }
    }
    SseLine::Ignore
}

pub fn parse_chat_body(body: &str) -> Result<String, String> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| "AI provider returned an invalid chat response.".to_owned())?;
    if let Some(message) = value.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("AI provider error: {message}"));
    }
    value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "AI provider returned no message content.".to_owned())
}

pub fn parse_embeddings(body: &str, expected: usize) -> Result<Vec<Vec<f64>>, String> {
    if expected == 0 {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_str(body)
        .map_err(|_| "AI provider returned an invalid embeddings response.".to_owned())?;
    if let Some(message) = value.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("AI provider error: {message}"));
    }
    let items = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "AI provider returned no embeddings data.".to_owned())?;
    let mut out: Vec<Option<Vec<f64>>> = vec![None; expected];
    for item in items {
        let index = item.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        if index >= expected {
            return Err("AI provider returned an out-of-range embedding index.".to_owned());
        }
        let vector: Vec<f64> = item
            .get("embedding")
            .and_then(Value::as_array)
            .ok_or_else(|| "AI provider returned a malformed embedding.".to_owned())?
            .iter()
            .map(|entry| entry.as_f64().filter(|number| number.is_finite()))
            .collect::<Option<Vec<f64>>>()
            .ok_or_else(|| "AI provider returned a non-numeric embedding value.".to_owned())?;
        if vector.is_empty() || vector.len() > 8192 {
            return Err("AI provider returned an embedding with an invalid size.".to_owned());
        }
        out[index] = Some(vector);
    }
    out.into_iter()
        .map(|vector| {
            vector.ok_or_else(|| "AI provider returned fewer embeddings than requested.".to_owned())
        })
        .collect()
}

/// Parse an OpenAI-compatible `/models` response into a sorted, deduplicated
/// list of model ids.
pub fn parse_models(body: &str) -> Result<Vec<String>, String> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| "AI provider returned an invalid models response.".to_owned())?;
    if let Some(message) = value.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("AI provider error: {message}"));
    }
    let items = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "AI provider returned no model list.".to_owned())?;
    let mut models: Vec<String> = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let id = id.trim();
        if id.is_empty() || id.chars().count() > 200 {
            continue;
        }
        if !models.iter().any(|existing| existing == id) {
            models.push(id.to_owned());
        }
        if models.len() >= 500 {
            break;
        }
    }
    if models.is_empty() {
        return Err("AI provider returned no models.".to_owned());
    }
    models.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    Ok(models)
}

/// Fetch the model ids advertised by the configured provider. Requires the
/// same opt-in/consent validation as every other provider request.
pub fn list_models(config: &AiConfig) -> Result<Vec<String>, String> {
    config.validate()?;
    let url = endpoint(&config.provider_url, "models");
    let mut request = ureq::get(&url)
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build();
    let api_key = config.api_key.trim();
    if !api_key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {api_key}"));
    }
    let mut response = request
        .call()
        .map_err(|error| format!("AI request failed: {error}"))?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("Could not read models response: {error}"))?;
    if !response.status().is_success() {
        return Err(http_error_message(status, &text));
    }
    parse_models(&text)
}

pub fn http_error_message(status: u16, body: &str) -> String {
    let detail: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let detail = clip_chars(&detail, 240);
    if detail.is_empty() {
        format!("AI provider returned HTTP {status}.")
    } else {
        format!("AI provider returned HTTP {status}: {detail}")
    }
}

fn post_json(
    url: &str,
    api_key: &str,
    body: &Value,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    let mut request = ureq::post(url)
        .config()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .header("Content-Type", "application/json");
    let api_key = api_key.trim();
    if !api_key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {api_key}"));
    }
    let payload = serde_json::to_string(body)
        .map_err(|error| format!("Could not encode the AI request: {error}"))?;
    request
        .send(payload)
        .map_err(|error| format!("AI request failed: {error}"))
}

pub fn embed_texts(
    config: &AiConfig,
    texts: &[String],
    cancel: &AtomicBool,
) -> Result<Vec<Vec<f64>>, String> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped.".to_owned());
    }
    if config.embedding_model.trim().is_empty() {
        return Err("Set an embedding model in AI settings to index the vault.".to_owned());
    }
    let url = endpoint(&config.provider_url, "embeddings");
    let body = json!({ "model": config.embedding_model.trim(), "input": texts });
    let mut response = post_json(&url, &config.api_key, &body)?;
    let status = response.status().as_u16();
    if !response.status().is_success() {
        let message = response
            .body_mut()
            .read_to_string()
            .unwrap_or_else(|_| "unreadable error body".to_owned());
        return Err(http_error_message(status, &message));
    }
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("Could not read embeddings response: {error}"))?;
    parse_embeddings(&text, texts.len())
}

pub fn chat_stream(
    config: &AiConfig,
    messages: &[ChatMessage],
    cancel: &AtomicBool,
    on_delta: &mut dyn FnMut(&str),
) -> Result<String, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped.".to_owned());
    }
    if config.model.trim().is_empty() {
        return Err("Set a chat model in AI settings first.".to_owned());
    }
    let url = endpoint(&config.provider_url, "chat/completions");
    let body = json!({
        "model": config.model.trim(),
        "messages": messages,
        "stream": true,
        "temperature": 0.2,
    });
    let mut response = post_json(&url, &config.api_key, &body)?;
    let status = response.status().as_u16();
    if !response.status().is_success() {
        let message = response
            .body_mut()
            .read_to_string()
            .unwrap_or_else(|_| "unreadable error body".to_owned());
        return Err(http_error_message(status, &message));
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if content_type.contains("text/event-stream") {
        let mut reader = BufReader::new(response.body_mut().as_reader());
        let mut full = String::new();
        let mut line = String::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Stopped.".to_owned());
            }
            line.clear();
            let read = reader
                .read_line(&mut line)
                .map_err(|error| format!("AI stream failed: {error}"))?;
            if read == 0 {
                break;
            }
            match parse_sse_line(&line) {
                SseLine::Delta(delta) => {
                    full.push_str(&delta);
                    on_delta(&delta);
                }
                SseLine::Done => break,
                SseLine::Error(error) => return Err(format!("AI provider error: {error}")),
                SseLine::Ignore => {}
            }
        }
        if full.trim().is_empty() {
            return Err("AI provider returned an empty answer.".to_owned());
        }
        Ok(full)
    } else {
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|error| format!("Could not read chat response: {error}"))?;
        let full = parse_chat_body(&text)?;
        if full.trim().is_empty() {
            return Err("AI provider returned an empty answer.".to_owned());
        }
        on_delta(&full);
        Ok(full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn config_defaults_are_off_and_local() {
        let config = AiConfig::from_values(|_| None);
        assert!(!config.enabled);
        assert_eq!(config.provider_url, DEFAULT_URL);
        assert_eq!(config.model, DEFAULT_MODEL);
        assert!(config.validate().is_err(), "off by default refuses to run");

        let config = AiConfig::from_values(|key| match key {
            SETTING_ENABLED => Some("true".to_owned()),
            SETTING_URL => Some("   ".to_owned()),
            _ => None,
        });
        assert!(config.enabled);
        assert_eq!(config.provider_url, DEFAULT_URL, "blank URL falls back");
        assert!(config.validate().is_ok());
    }

    #[test]
    fn host_parsing_and_remote_consent() {
        assert_eq!(url_host("http://127.0.0.1:11434/v1"), Some("127.0.0.1"));
        assert_eq!(
            url_host("https://user:pw@api.example.com/v1/"),
            Some("api.example.com")
        );
        assert_eq!(url_host("http://[::1]:8080/v1"), Some("[::1]"));
        assert_eq!(url_host("ftp://example.com"), None);
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("api.example.com"));

        let mut config = AiConfig {
            enabled: true,
            provider_url: "https://api.example.com/v1".to_owned(),
            ..AiConfig::default()
        };
        assert!(config.validate().is_err(), "remote needs consent");
        config.remote_consent = true;
        assert!(config.validate().is_ok());
        config.provider_url = "javascript:alert(1)".to_owned();
        assert!(config.validate().is_err());
        config.provider_url = "http://ok.example.com/a b".to_owned();
        assert!(config.validate().is_err());
    }

    #[test]
    fn endpoints_join_without_double_slashes() {
        assert_eq!(
            endpoint("http://127.0.0.1:11434/v1/", "/chat/completions"),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            endpoint("http://127.0.0.1:11434/v1", "embeddings"),
            "http://127.0.0.1:11434/v1/embeddings"
        );
    }

    #[test]
    fn sse_lines_parse_deltas_errors_and_done() {
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"content":"Hel"}}]}"#),
            SseLine::Delta("Hel".to_owned())
        );
        assert_eq!(parse_sse_line("data: [DONE]"), SseLine::Done);
        assert_eq!(
            parse_sse_line(r#"data: {"error":{"message":"model missing"}}"#),
            SseLine::Error("model missing".to_owned())
        );
        assert_eq!(parse_sse_line(": keep-alive"), SseLine::Ignore);
        assert_eq!(parse_sse_line("data: not json"), SseLine::Ignore);
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{}}]}"#),
            SseLine::Ignore
        );
    }

    #[test]
    fn chat_and_embedding_bodies_validate_strictly() {
        assert_eq!(
            parse_chat_body(r#"{"choices":[{"message":{"content":"hi"}}]}"#).unwrap(),
            "hi"
        );
        assert!(parse_chat_body(r#"{"choices":[]}"#).is_err());
        assert_eq!(
            parse_chat_body(r#"{"error":{"message":"nope"}}"#).unwrap_err(),
            "AI provider error: nope"
        );
        let embeddings = parse_embeddings(
            r#"{"data":[{"index":1,"embedding":[3.0,4.0]},{"index":0,"embedding":[1.0,2.0]}]}"#,
            2,
        )
        .unwrap();
        assert_eq!(embeddings, vec![vec![1.0, 2.0], vec![3.0, 4.0]]);
        assert!(parse_embeddings(r#"{"data":[{"index":0,"embedding":[1.0]}]}"#, 2).is_err());
        assert!(parse_embeddings(r#"{"data":[]}"#, 1).is_err());
        assert!(parse_embeddings(r#"{"data":[{"index":0,"embedding":["x"]}]}"#, 1).is_err());
        assert!(parse_embeddings(r#"{"data":[{"index":0,"embedding":[]}]}"#, 1).is_err());
        assert!(http_error_message(404, "model not found").contains("HTTP 404"));
    }

    #[test]
    fn models_parse_sorted_deduped_and_fetch_with_auth() {
        let parsed = parse_models(
            r#"{"data":[{"id":"zeta"},{"id":"Alpha"},{"id":"Alpha"},{"id":""},{"id":"beta"}]}"#,
        )
        .unwrap();
        assert_eq!(parsed, vec!["Alpha", "beta", "zeta"]);
        assert!(parse_models(r#"{"data":[]}"#).is_err());
        assert!(parse_models(r#"{"error":{"message":"bad key"}}"#)
            .unwrap_err()
            .contains("bad key"));
        assert!(parse_models("not json").is_err());

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock models server");
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let (headers, _) = read_http_request(&mut stream);
            let path = headers
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("")
                .to_owned();
            let body = r#"{"data":[{"id":"qwen"},{"id":"llama"}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            (path, headers)
        });
        let config = AiConfig {
            enabled: true,
            provider_url: format!("http://127.0.0.1:{port}/v1"),
            api_key: "list-token".to_owned(),
            ..AiConfig::default()
        };
        assert_eq!(list_models(&config).unwrap(), vec!["llama", "qwen"]);
        let (path, headers) = server.join().expect("mock server");
        assert!(path.ends_with("/v1/models"));
        assert!(headers
            .to_ascii_lowercase()
            .contains("authorization: bearer list-token"));

        let mut off = config.clone();
        off.enabled = false;
        assert!(list_models(&off).is_err());
    }

    #[test]
    fn prompts_include_citations_and_respect_the_budget() {
        let chunks = vec![
            AiChunk {
                doc_id: "d1".to_owned(),
                title: "Alpha".to_owned(),
                text: "alpha body".to_owned(),
            },
            AiChunk {
                doc_id: "d1".to_owned(),
                title: "Alpha".to_owned(),
                text: "alpha body".to_owned(),
            },
            AiChunk {
                doc_id: "d2".to_owned(),
                title: "Beta".to_owned(),
                text: "beta body".to_owned(),
            },
        ];
        let deduped = dedupe_chunks(chunks.clone(), 6);
        assert_eq!(deduped.len(), 2);
        let (messages, citations) = build_prompt(
            "What is alpha?",
            &deduped,
            &["Alpha".to_owned(), "Beta".to_owned()],
        );
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "system");
        assert!(messages[0].content.contains("[1] Alpha"));
        assert!(messages[0].content.contains("[2] Beta"));
        assert!(messages[0]
            .content
            .contains("Page titles in this vault: Alpha · Beta"));
        assert_eq!(citations.len(), 2);
        assert_eq!(citations[0].doc_id, "d1");
        assert_eq!(messages[1].content, "What is alpha?");

        let (messages, citations) = build_prompt("Anything?", &[], &[]);
        assert!(messages[0]
            .content
            .contains("No matching vault excerpts were found"));
        assert!(citations.is_empty());

        let many: Vec<AiChunk> = (0..10)
            .map(|index| AiChunk {
                doc_id: format!("d{index}"),
                title: format!("Page {index}"),
                text: "x".repeat(2000),
            })
            .collect();
        let (_, citations) = build_prompt("q", &many, &[]);
        assert!(citations.len() <= MAX_CHUNKS);
    }

    #[test]
    fn tool_directives_are_strictly_allowlisted() {
        assert_eq!(
            parse_tool_directive(r#"TOOL: search("alpha beta")"#),
            Some(ToolDirective::Search("alpha beta".to_owned()))
        );
        assert_eq!(
            parse_tool_directive("```\nTOOL: list_pages()\n```"),
            Some(ToolDirective::ListPages)
        );
        assert_eq!(
            parse_tool_directive("TOOL: search('alpha')"),
            Some(ToolDirective::Search("alpha".to_owned()))
        );
        assert_eq!(parse_tool_directive("TOOL: search()"), None);
        assert_eq!(parse_tool_directive("TOOL: shell(\"rm -rf /\")"), None);
        assert_eq!(
            parse_tool_directive("Here is `TOOL: search(\"x\")` inline"),
            None
        );
        assert_eq!(parse_tool_directive("TOOL: list_pages(1)"), None);
    }

    fn read_http_request(stream: &mut std::net::TcpStream) -> (String, String) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        let header_end;
        loop {
            let read = stream.read(&mut chunk).unwrap_or(0);
            if read == 0 {
                panic!("connection closed before headers");
            }
            buf.extend_from_slice(&chunk[..read]);
            if let Some(position) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = position + 4;
                break;
            }
        }
        let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
        let length = headers
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once(':')?;
                if key.eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        while buf.len() < header_end + length {
            let read = stream.read(&mut chunk).unwrap_or(0);
            if read == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..read]);
        }
        let body = String::from_utf8_lossy(&buf[header_end..header_end + length]).into_owned();
        (headers, body)
    }

    #[test]
    fn embed_and_stream_against_a_local_openai_compatible_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let (headers, body) = read_http_request(&mut stream);
                let path = headers
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_owned();
                seen.push((path.clone(), headers, body));
                if path.ends_with("/embeddings") {
                    let response = r#"{"data":[{"index":0,"embedding":[0.5,0.5]},{"index":1,"embedding":[1.0,0.0]}]}"#;
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        response.len(),
                        response
                    )
                    .unwrap();
                } else {
                    let body = concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
                        "data: [DONE]\n\n"
                    );
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
                let _ = stream.flush();
            }
            seen
        });

        let config = AiConfig {
            enabled: true,
            provider_url: format!("http://127.0.0.1:{port}/v1"),
            model: "mock-chat".to_owned(),
            embedding_model: "mock-embed".to_owned(),
            remote_consent: false,
            api_key: "secret-token".to_owned(),
        };
        assert!(
            config.validate().is_ok(),
            "loopback needs no remote consent"
        );

        let cancel = AtomicBool::new(false);
        let vectors = embed_texts(&config, &["first".to_owned(), "second".to_owned()], &cancel)
            .expect("embeddings");
        assert_eq!(vectors, vec![vec![0.5, 0.5], vec![1.0, 0.0]]);

        let (messages, _) = build_prompt(
            "Say hello",
            &[AiChunk {
                doc_id: "d1".to_owned(),
                title: "Greeting".to_owned(),
                text: "hello world".to_owned(),
            }],
            &[],
        );
        let mut deltas = Vec::new();
        let answer = chat_stream(&config, &messages, &cancel, &mut |delta| {
            deltas.push(delta.to_owned());
        })
        .expect("chat stream");
        assert_eq!(answer, "Hello");
        assert_eq!(deltas, vec!["Hel".to_owned(), "lo".to_owned()]);

        let seen = server.join().expect("mock server");
        assert!(seen[0].0.ends_with("/v1/embeddings"));
        assert!(seen[0]
            .1
            .to_ascii_lowercase()
            .contains("authorization: bearer secret-token"));
        assert!(seen[0].2.contains("\"mock-embed\""));
        assert!(seen[1].0.ends_with("/v1/chat/completions"));
        assert!(seen[1].2.contains("\"mock-chat\""));
        assert!(
            seen[1].2.contains("\"stream\":true"),
            "body: {:?}",
            seen[1].2
        );
    }
}
