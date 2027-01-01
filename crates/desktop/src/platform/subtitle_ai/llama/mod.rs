//! `LlamaEngine`: implements `TranslateEngine` over a local loopback
//! `llama-server` process started via `engine_process` (SAI-R8, SAI-R9).

pub mod chat;
pub mod server;

use crate::platform::{
    clock,
    subtitle_ai::{log_step, store::EnginePaths},
};
use chat::{ApiKey, LlamaHttp};
use mypikpak_core::{
    playback::{
        PinFuture,
        subtitle_ai::{TranslateBlock, ports::TranslateEngine},
    },
    retry::RetryPolicy,
};
use mypikpak_domain::error::DomainError;
use server::{ServerHandle, StartsServers};
use std::{fmt, sync::Arc, time::Duration};
use tokio::sync::Mutex;

/// Keeps one loopback `llama-server` alive across blocks until `release` or drop.
pub struct LlamaEngine {
    paths: Arc<dyn EnginePaths>,
    starter: Arc<dyn StartsServers>,
    http: Arc<dyn LlamaHttp>,
    start_timeout: Duration,
    health_retry: RetryPolicy,
    server: Mutex<Option<ServerHandle>>,
}

impl fmt::Debug for LlamaEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlamaEngine").finish_non_exhaustive()
    }
}

impl LlamaEngine {
    // reuse-ignore: dependency-injected constructor for wiring and tests; distinct from server::start_and_wait.
    pub fn with_deps(
        paths: Arc<dyn EnginePaths>,
        starter: Arc<dyn StartsServers>,
        http: Arc<dyn LlamaHttp>,
        start_timeout: Duration,
        health_retry: RetryPolicy,
    ) -> Self {
        Self {
            paths,
            starter,
            http,
            start_timeout,
            health_retry,
            server: Mutex::new(None),
        }
    }

    // reuse-ignore: mutex-guarded lazy start and reuse wrapper that delegates to server::start_and_wait.
    async fn ensure_started(&self) -> Result<(u16, ApiKey), DomainError> {
        let mut slot = self.server.lock().await;
        if let Some(handle) = slot.as_ref() {
            if handle.is_running() {
                return Ok((handle.port(), handle.key().clone()));
            }
            if let Some(dead) = slot.take() {
                dead.end().await;
            }
        }
        let handle = server::start_and_wait(
            self.paths.as_ref(),
            self.starter.as_ref(),
            self.http.as_ref(),
            self.start_timeout,
            &self.health_retry,
        )
        .await?;
        let target = (handle.port(), handle.key().clone());
        *slot = Some(handle);
        Ok(target)
    }

    // reuse-ignore: mutex-guarded single-restart wrapper calling server::start_and_wait when the previous server exited.
    async fn restart_if_dead(
        &self,
        failed_port: u16,
    ) -> Result<Option<(u16, ApiKey)>, DomainError> {
        let mut slot = self.server.lock().await;
        if let Some(handle) = slot.as_ref() {
            if handle.is_running() {
                if handle.port() != failed_port {
                    return Ok(Some((handle.port(), handle.key().clone())));
                }
                return Ok(None);
            }
            if let Some(dead) = slot.take() {
                dead.end().await;
            }
        }
        let handle = server::start_and_wait(
            self.paths.as_ref(),
            self.starter.as_ref(),
            self.http.as_ref(),
            self.start_timeout,
            &self.health_retry,
        )
        .await?;
        let target = (handle.port(), handle.key().clone());
        *slot = Some(handle);
        Ok(Some(target))
    }
}

impl TranslateEngine for LlamaEngine {
    fn translate<'a>(
        &'a self,
        block: &'a TranslateBlock,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        Box::pin(async move {
            let started = clock::monotonic_now();
            let count = block.lines.len() as u64;
            let (port, key) = match self.ensure_started().await {
                Ok(target) => target,
                Err(error) => {
                    log_step(
                        "llama_translate",
                        "start_failed",
                        Some(elapsed_ms(started)),
                        Some(count),
                        None,
                    );
                    return Err(error);
                }
            };
            let answer = match chat::send(self.http.as_ref(), port, &key, block).await {
                Ok(text) => Ok(text),
                Err(first_error) => match self.restart_if_dead(port).await {
                    Ok(Some((new_port, new_key))) => {
                        chat::send(self.http.as_ref(), new_port, &new_key, block).await
                    }
                    Ok(None) => Err(first_error),
                    Err(restart_error) => Err(restart_error),
                },
            };
            let code = if answer.is_ok() { "ok" } else { "failed" };
            log_step(
                "llama_translate",
                code,
                Some(elapsed_ms(started)),
                Some(count),
                None,
            );
            answer
        })
    }

    fn release(&self) -> PinFuture<'_, ()> {
        Box::pin(async move {
            let started = clock::monotonic_now();
            let mut slot = self.server.lock().await;
            if let Some(handle) = slot.take() {
                handle.end().await;
                log_step("llama_release", "ok", Some(elapsed_ms(started)), None, None);
            }
        })
    }
}

fn elapsed_ms(started: std::time::Instant) -> u64 {
    clock::monotonic_now()
        .saturating_duration_since(started)
        .as_millis() as u64
}

#[cfg(test)]
mod tests;
