//! Subscriber registration, loop wake-up and polling toggle.

use std::sync::Arc;

use mypikpak_domain::{cloud::TarTaskSnapshot, error::DomainError};
use tokio::sync::mpsc;

use crate::ledger::OperationKind;

use crate::cloud::runtime::{runtime_locked, send_snapshot};
use crate::cloud::service::CloudService;

use crate::cloud::tar::status::tar_state;

use crate::cloud::state::{POLL_INTERVAL_MS, SUBSCRIPTION_BUFFER};
use crate::cloud::views::{CLOUD_LIST_OPERATION, CloudEvent, TAR_STATUS_OPERATION};

impl CloudService {
    pub async fn subscribe(
        self: &Arc<Self>,
        expected: &str,
    ) -> Result<mpsc::Receiver<CloudEvent>, DomainError> {
        let epoch = self.require_cloud(expected, CLOUD_LIST_OPERATION)?;
        let account = self.account(expected, epoch)?;
        let recovered = if self
            .capability
            .require_enabled(TAR_STATUS_OPERATION)
            .is_ok()
        {
            if let Some(ledger) = self.ledger.clone() {
                Self::ledger_call(&ledger, move |store| {
                    store.list_unresolved(&account, OperationKind::Cloud)
                })
                .await?
                .into_iter()
                .filter(|row| row.key == "tar:pack")
                .map(|row| TarTaskSnapshot {
                    operation_id: row.operation_id,
                    state: tar_state(row.status),
                    file_name: None,
                    origin_label: None,
                    error_code: None,
                })
                .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let (sender, receiver) = mpsc::channel(SUBSCRIPTION_BUFFER);
        {
            let mut inner = crate::shared::sync::lock(&self.inner);
            let runtime = runtime_locked(&mut inner, expected, epoch);
            let has_recovered = !recovered.is_empty();
            if has_recovered {
                runtime.tar_tasks = recovered;
                runtime.revision += 1;
            }
            // Every new subscriber owns the current runtime snapshot before
            // registration and before any provider read, so subscribe callers
            // always receive a first frame even if refresh fails or changes session.
            let snapshot = runtime.snapshot();
            if sender.try_send(CloudEvent::Snapshot(snapshot)).is_err() {
                return Err(DomainError::OutcomeUnknown);
            }
            runtime.subscribers.push(sender);
        }
        if !crate::shared::sync::lock(&self.inner)
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.session_id == expected && !runtime.tar_tasks.is_empty())
        {
            let _ = self.refresh(expected).await;
        }
        self.maybe_start_loop(expected);
        Ok(receiver)
    }

    pub(in crate::cloud) fn has_subscribers(&self, expected: &str) -> bool {
        crate::shared::sync::lock(&self.inner)
            .runtime
            .as_ref()
            .is_some_and(|runtime| {
                runtime.session_id == expected && !runtime.subscribers.is_empty()
            })
    }

    pub(in crate::cloud) fn maybe_start_loop(self: &Arc<Self>, expected: &str) {
        let should_start = {
            let mut inner = crate::shared::sync::lock(&self.inner);
            let window_active = inner.window_active;
            let Some(runtime) = inner.runtime.as_mut().filter(|runtime| {
                window_active
                    && runtime.session_id == expected
                    && runtime.polling
                    && !runtime.subscribers.is_empty()
                    && runtime.has_non_terminal()
                    && !runtime.loop_running
            }) else {
                return;
            };
            runtime.loop_running = true;
            runtime.next_tick_ms = self.clock.now_ms().saturating_add(POLL_INTERVAL_MS);
            true
        };
        if should_start {
            self.spawn_loop(expected.to_owned());
        }
    }

    pub fn start_recovery(self: &Arc<Self>, expected: &str) {
        self.maybe_start_loop(expected);
    }

    pub async fn set_polling(
        self: &Arc<Self>,
        expected: &str,
        enabled: bool,
    ) -> Result<bool, DomainError> {
        let epoch = self.require_cloud(expected, CLOUD_LIST_OPERATION)?;
        {
            let mut inner = crate::shared::sync::lock(&self.inner);
            let runtime = runtime_locked(&mut inner, expected, epoch);
            runtime.polling = enabled;
            if enabled {
                runtime.next_tick_ms = self.clock.now_ms().saturating_add(POLL_INTERVAL_MS);
            }
            runtime.revision += 1;
            let snapshot = runtime.snapshot();
            send_snapshot(runtime, snapshot);
        }
        if enabled {
            self.maybe_start_loop(expected);
        }
        Ok(enabled)
    }

    /// PERF-F09: the window-visibility axis of polling. Cloud polling runs
    /// only while running tasks exist AND the workspace window is visible and
    /// focused; blur/minimize pauses the loop at its next wake point (a
    /// skipped tick never costs a request), focus resumes with one immediate
    /// fetch and then the normal cadence. Independent from the user's manual
    /// `polling` toggle: a paused window keeps reporting `polling: true` in
    /// snapshots so the UI never shows "watching stopped" for a mere blur.
    pub async fn set_window_active(self: &Arc<Self>, active: bool) {
        enum Resume {
            Idle,
            StartLoop(String),
            RefreshNow(String),
        }
        let resume = {
            let mut inner = crate::shared::sync::lock(&self.inner);
            if inner.window_active == active {
                return;
            }
            inner.window_active = active;
            let now_ms = self.clock.now_ms();
            match inner.runtime.as_mut() {
                Some(runtime)
                    if active
                        && runtime.polling
                        && !runtime.subscribers.is_empty()
                        && runtime.has_non_terminal() =>
                {
                    if runtime.loop_running {
                        Resume::RefreshNow(runtime.session_id.clone())
                    } else {
                        runtime.loop_running = true;
                        runtime.next_tick_ms = now_ms;
                        Resume::StartLoop(runtime.session_id.clone())
                    }
                }
                _ => Resume::Idle,
            }
        };
        match resume {
            Resume::StartLoop(session) => self.spawn_loop(session),
            // The sleeping loop still ticks at its old deadline; that extra
            // tick reuses the shared refresh lock and the same cadence, so a
            // focus costs at most one on-demand refresh.
            Resume::RefreshNow(session) => {
                let _ = self.refresh(&session).await;
            }
            Resume::Idle => {}
        }
    }

    /// One shared polling tick; also used by deterministic tests.
    pub async fn refresh(&self, expected: &str) -> Result<(), DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        let _single = self.refresh_lock.lock().await;
        let epoch = self
            .session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(epoch))?;
        let generation = {
            let mut inner = crate::shared::sync::lock(&self.inner);
            runtime_locked(&mut inner, expected, epoch).generation
        };
        let result = self.collect(expected, epoch).await;
        self.publish(expected, epoch, generation, result)
    }
}
