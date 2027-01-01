//! Loopback `/v1/chat/completions` client for Hy-MT3 (SAI-R8, engines.md §4).

use crate::limits::{
    SAI_LLAMA_MAX_TOKENS_BASE, SAI_LLAMA_MAX_TOKENS_CAP, SAI_LLAMA_MAX_TOKENS_MIN,
    SAI_LLAMA_MAX_TOKENS_PER_CHAR, SAI_LLAMA_MAX_TOKENS_PER_LINE, SAI_LLAMA_REPEAT_PENALTY,
    SAI_LLAMA_TEMPERATURE, SAI_LLAMA_TOP_K, SAI_LLAMA_TOP_P,
};
use mypikpak_core::playback::{
    PinFuture,
    subtitle_ai::{TranslateBlock, translate_prompt},
};
use mypikpak_domain::{
    error::DomainError,
    http::{ErrorSignal, HttpClass, classify_http},
};
use serde_json::{Value, json};
use std::fmt;

/// Redacted bearer key for one local `llama-server` run (SAI-R8).
#[derive(Clone)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Result of a loopback `/health` GET check.
pub type HealthFuture<'a> = PinFuture<'a, Result<u16, DomainError>>;

/// Result of a loopback `/v1/chat/completions` POST request.
pub type ChatFuture<'a> = PinFuture<'a, Result<(u16, Value), DomainError>>;

/// Loopback HTTP seam implemented in `wiring::subtitle_ai::llama` over
/// `provider-pikpak`'s client factory (no proxy, no redirects; BE-R9, SAI-R8).
pub trait LlamaHttp: Send + Sync {
    fn health<'a>(&'a self, port: u16) -> HealthFuture<'a>;
    fn chat<'a>(&'a self, port: u16, key: &'a ApiKey, body: Value) -> ChatFuture<'a>;
}

/// Scales the answer token limit with the size of the block.
pub fn max_tokens(block: &TranslateBlock) -> u32 {
    let chars: usize = block.lines.iter().map(|line| line.chars().count()).sum();
    let from_lines = (block.lines.len() as u32).saturating_mul(SAI_LLAMA_MAX_TOKENS_PER_LINE);
    let from_chars = u32::try_from(chars)
        .unwrap_or(u32::MAX)
        .saturating_mul(SAI_LLAMA_MAX_TOKENS_PER_CHAR);
    SAI_LLAMA_MAX_TOKENS_BASE
        .saturating_add(from_lines)
        .saturating_add(from_chars)
        .clamp(SAI_LLAMA_MAX_TOKENS_MIN, SAI_LLAMA_MAX_TOKENS_CAP)
}

/// Builds the JSON payload: one user message from `translate::prompt(block)`,
/// no system message, and the sampling parameters from engines.md §4.
pub fn request_body(block: &TranslateBlock) -> Value {
    json!({
        "messages": [
            {
                "role": "user",
                "content": translate_prompt(block),
            }
        ],
        "temperature": SAI_LLAMA_TEMPERATURE,
        "top_p": SAI_LLAMA_TOP_P,
        "top_k": SAI_LLAMA_TOP_K,
        "repeat_penalty": SAI_LLAMA_REPEAT_PENALTY,
        "max_tokens": max_tokens(block),
        "stream": false,
    })
}

/// Extracts `choices[0].message.content`. SAI-R8: no body text in errors.
pub fn parse_answer(body: &Value) -> Result<String, DomainError> {
    body.get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(DomainError::DriveInvalidResponse)
}

/// Sends one block to `http://127.0.0.1:{port}/v1/chat/completions`.
/// SAI-R8: neither the block, the answer, nor the key enters any error or log.
// reuse-ignore: POSTs a chat completion block to loopback llama-server; unrelated to thumbnail_handles::fetch.
pub async fn send(
    http: &dyn LlamaHttp,
    port: u16,
    key: &ApiKey,
    block: &TranslateBlock,
) -> Result<String, DomainError> {
    let (status, body) = http.chat(port, key, request_body(block)).await?;
    let signal = ErrorSignal {
        status,
        ..ErrorSignal::default()
    };
    match classify_http(&signal, false) {
        HttpClass::Success => parse_answer(&body),
        _ => Err(DomainError::NetworkFailed),
    }
}
