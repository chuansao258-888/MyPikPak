//! Answers the requests of the command line with the services of `AppState`.
//! It builds no window (`cli_r4_the_control_wiring_names_no_window`).

mod answers;
pub mod areas;
mod errors;
mod gate;
mod gauge;
mod hello;
pub mod paths;
pub mod read;
mod session;
mod table;
pub mod write;

pub use answers::{AnswerSink, AnswerStore};
pub use areas::{Areas, Call};
pub use errors::{
    control_error_code_label, fixed_error, fixed_message, map_domain_error, to_control_error,
};
pub use gate::{ControlGate, control_allowed, set_allowed};
pub use gauge::{ControlGauge, ControlWorkGuard, busy_gauge};
pub use hello::{answer_hello, new_instance_id, require_instance_id};
pub use read::{BoxFuture, EventSink, NoopSink, ReadContext};
pub use session::{
    CONTROL_SESSION_WAIT, SessionCheck, SessionIdentity, SessionState, require_session,
};
pub use table::{IndexStatusSnapshot, command_op, dispatch, log_command, request_write};

#[cfg(windows)]
pub use hello::handshake;

use std::{future::Future, pin::Pin, sync::Arc};

use mypikpak_core::{
    account::AccountService,
    drive::{
        DriveService,
        resolve::{PathResolver, ResolveError, ResolvedPath},
    },
    search::SearchService,
    session::SessionService,
    tasks::{TaskRegistry, TaskScope},
};
use mypikpak_domain::{
    account::AccountQuota,
    control::{AppFrame, ClientFrame, ControlEvent, ControlReply, ControlRow},
    drive::{DriveEntryDetail, EntryId},
    error::DomainError,
    search::{SearchFilter, SearchIndexPhase, SearchPage},
    session::SessionPhase,
};
use tauri::{AppHandle, Manager, Runtime};

use super::AppState;
use crate::limits::CONTROL_FRAME_READ_TIMEOUT;

#[cfg(windows)]
use crate::platform::control_pipe::{Access, Connection, ControlHandler, pipe_name, user_sid};

struct AppSessionCheck {
    session: Option<Arc<SessionService>>,
}

fn session_state_of(projection: mypikpak_core::session::Projection) -> SessionState {
    if projection.phase == SessionPhase::Authenticated {
        let (account, account_scope, session_id) = match projection.session {
            Some(snap) => (
                Some(snap.account_label),
                Some(snap.account_scope),
                Some(snap.session_id),
            ),
            None => (None, None, None),
        };
        SessionState::Ready {
            account,
            account_scope,
            session_id,
        }
    } else if super::captcha_challenge::human_check_needs_window() {
        SessionState::CaptchaRequired
    } else {
        SessionState::SignedOut
    }
}

fn failed_session_state(error: DomainError) -> SessionState {
    if super::captcha_challenge::human_check_needs_window() {
        SessionState::CaptchaRequired
    } else {
        SessionState::Failed(error)
    }
}

impl SessionCheck for AppSessionCheck {
    // reuse-ignore: control-pipe session wait over SessionService; SessionService::wait_restored is the service method
    fn wait_restored(&self) -> Pin<Box<dyn Future<Output = SessionState> + Send + '_>> {
        let session = self.session.clone();
        Box::pin(async move {
            let Some(session) = session else {
                return SessionState::SignedOut;
            };
            if super::captcha_challenge::human_check_needs_window() {
                return SessionState::CaptchaRequired;
            }
            let projection = match session.restore_or_get_session().await {
                Ok(projection) => projection,
                Err(error) => return failed_session_state(error),
            };
            let projection = if projection.phase == SessionPhase::Restoring {
                match session.wait_restored().await {
                    Ok(()) | Err(DomainError::SessionChanged) => {}
                    Err(error) => return failed_session_state(error),
                }
                match session.restore_or_get_session().await {
                    Ok(projection) => projection,
                    Err(error) => return failed_session_state(error),
                }
            } else {
                projection
            };
            session_state_of(projection)
        })
    }

    // reuse-ignore: AppSessionCheck reads the single missing-window flag of captcha_challenge
    fn captcha_required(&self) -> bool {
        super::captcha_challenge::human_check_needs_window()
    }
}

/// Read-only adapter over `AppState` services (CLI-R16).
/// Never calls `SearchService::status`, which can trigger a rebuild.
struct AppReadContext {
    account: Option<Arc<AccountService>>,
    drive: Option<Arc<DriveService>>,
    search: Option<Arc<SearchService>>,
}

impl ReadContext for AppReadContext {
    // reuse-ignore: AppState adapter that reads SearchService::status_snapshot without starting a build
    fn index_status(
        &self,
        session_id: Option<&str>,
    ) -> BoxFuture<'_, Result<IndexStatusSnapshot, DomainError>> {
        let search = self.search.clone();
        let session_id = session_id.map(str::to_owned);
        Box::pin(async move {
            let (Some(search), Some(sid)) = (search, session_id) else {
                return Ok(IndexStatusSnapshot {
                    index: SearchIndexPhase::NotBuilt,
                    indexed_entries: 0,
                    index_updated_at: None,
                });
            };
            let (state, index_updated_at) = mypikpak_core::tasks::spawn_blocking(move || {
                search.status_snapshot_with_updated_at(&sid)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)??;
            Ok(IndexStatusSnapshot {
                index: state.phase,
                indexed_entries: state.indexed_entries,
                index_updated_at,
            })
        })
    }

    // reuse-ignore: AppState adapter over AccountService::get_security_summary quota
    fn quota(&self, session_id: &str) -> BoxFuture<'_, Result<AccountQuota, DomainError>> {
        let account = self.account.clone();
        let session_id = session_id.to_owned();
        Box::pin(async move {
            let Some(account) = account else {
                return Err(DomainError::UnsupportedCapability);
            };
            let summary = account.get_security_summary(&session_id).await?;
            Ok(summary.quota.unwrap_or_default())
        })
    }

    // reuse-ignore: AppState adapter over PathResolver::for_read
    fn resolve_for_read(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        let drive = self.drive.clone();
        let search = self.search.clone();
        let session_id = session_id.to_owned();
        let address = address.to_owned();
        Box::pin(async move {
            let (Some(drive), Some(search)) = (drive, search) else {
                return Err(ResolveError::Service(DomainError::UnsupportedCapability));
            };
            PathResolver {
                drive: drive.as_ref(),
                search: search.as_ref(),
            }
            .for_read(&session_id, &address)
            .await
        })
    }

    // reuse-ignore: ReadContext adapter over DriveService::list_folder_live
    fn list_folder_live(
        &self,
        session_id: &str,
        folder: Option<&EntryId>,
    ) -> BoxFuture<'_, Result<Vec<mypikpak_domain::drive::DriveEntry>, DomainError>> {
        let drive = self.drive.clone();
        let session_id = session_id.to_owned();
        let folder = folder.cloned();
        Box::pin(async move {
            let Some(drive) = drive else {
                return Err(DomainError::UnsupportedCapability);
            };
            drive.list_folder_live(&session_id, folder.as_ref()).await
        })
    }

    // reuse-ignore: ReadContext adapter over DriveService::get_entry
    fn get_entry(
        &self,
        session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
        let drive = self.drive.clone();
        let session_id = session_id.to_owned();
        let id = id.clone();
        Box::pin(async move {
            let Some(drive) = drive else {
                return Err(DomainError::UnsupportedCapability);
            };
            drive.get_entry(&session_id, &id).await
        })
    }

    // reuse-ignore: AppState adapter over SearchService::query
    fn search_query(
        &self,
        session_id: &str,
        keyword: &str,
        filter: Option<SearchFilter>,
        cursor: Option<&str>,
    ) -> BoxFuture<'_, Result<SearchPage, DomainError>> {
        let search = self.search.clone();
        let session_id = session_id.to_owned();
        let keyword = keyword.to_owned();
        let cursor = cursor.map(str::to_owned);
        Box::pin(async move {
            let Some(search) = search else {
                return Err(DomainError::UnsupportedCapability);
            };
            search
                .query(&session_id, &keyword, filter, cursor.as_deref())
                .await
        })
    }
}

#[cfg(windows)]
struct ConnectionEventSink<'a> {
    connection: &'a mut Connection,
}

#[cfg(windows)]
impl EventSink for ConnectionEventSink<'_> {
    // reuse-ignore: writes row events onto the pipe; NoopSink drops them
    fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            self.connection
                .write(&AppFrame::Event(ControlEvent::Rows(rows)))
                .await
                .is_ok()
        })
    }

    // reuse-ignore: writes one changed row event onto the pipe for --follow
    fn send_changed(&mut self, row: ControlRow) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            self.connection
                .write(&AppFrame::Event(ControlEvent::Changed(Box::new(row))))
                .await
                .is_ok()
        })
    }

    // reuse-ignore: ends when the client pipe closes or the server shuts down
    fn closed(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(self.connection.closed())
    }
}

#[cfg(windows)]
struct ControlConnectionHandler {
    app_version: String,
    instance: String,
    gauge: Arc<ControlGauge>,
    answers: Arc<AnswerStore>,
    registry: TaskRegistry,
    session: Arc<dyn SessionCheck>,
    read_ctx: Arc<dyn ReadContext>,
    areas: Option<Arc<Areas>>,
}

#[cfg(windows)]
impl ControlHandler for ControlConnectionHandler {
    // reuse-ignore: serves one control-pipe connection through handshake and dispatch; execute_write keeps request_id answers
    fn handle(&self, mut connection: Connection) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let app_version = self.app_version.clone();
        let instance = self.instance.clone();
        let gauge = Arc::clone(&self.gauge);
        let answers = Arc::clone(&self.answers);
        let registry = self.registry.clone();
        let session = Arc::clone(&self.session);
        let read_ctx = Arc::clone(&self.read_ctx);
        let areas = self.areas.clone();
        Box::pin(async move {
            let _conn_guard = gauge.enter_connection();
            if !handshake(
                &mut connection,
                &app_version,
                &instance,
                CONTROL_FRAME_READ_TIMEOUT,
            )
            .await
            {
                return;
            }
            let frame: ClientFrame = match connection.read(CONTROL_FRAME_READ_TIMEOUT).await {
                Ok(frame) => frame,
                Err(_) => return,
            };
            let ClientFrame::Request(request) = frame else {
                return;
            };
            let started = crate::wiring::monotonic_now();
            let identity =
                match require_session(&request, session.as_ref(), CONTROL_SESSION_WAIT).await {
                    Ok(identity) => identity,
                    Err(error) => {
                        let elapsed_ms =
                            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                        log_command(
                            command_op(&request),
                            control_error_code_label(error.code),
                            elapsed_ms,
                            0,
                        );
                        let reply = AppFrame::Reply(ControlReply {
                            account: None,
                            outcome: mypikpak_domain::control::ControlOutcome::Error(error),
                        });
                        let _ = connection.write(&reply).await;
                        return;
                    }
                };
            let reply = if let Some(write) = request_write(&request) {
                let request_id = write.request_id.clone();
                let request_for_task = request.clone();
                let account_for_task = identity.account.clone();
                let session_for_task = identity.session_id.clone();
                let scope_for_task = identity.account_scope.clone();
                let read_for_task = Arc::clone(&read_ctx);
                let areas_for_task = areas.clone();
                let write_scope = match identity.account_scope.as_deref() {
                    Some(account) => registry.account_scope(account),
                    None => TaskScope::Global,
                };
                let mut sink = ConnectionEventSink {
                    connection: &mut connection,
                };
                answers
                    .execute_write(
                        identity.account,
                        request_id,
                        request,
                        &registry,
                        write_scope,
                        &gauge,
                        &mut sink,
                        move |mut write_sink| async move {
                            let Some(areas_ref) = areas_for_task.as_deref() else {
                                return ControlReply {
                                    account: account_for_task,
                                    outcome: mypikpak_domain::control::ControlOutcome::Error(
                                        fixed_error(
                                            mypikpak_domain::control::ControlErrorCode::UnknownRequest,
                                        ),
                                    ),
                                };
                            };
                            dispatch(
                                &request_for_task,
                                account_for_task,
                                session_for_task.as_deref(),
                                scope_for_task.as_deref(),
                                read_for_task.as_ref(),
                                areas_ref,
                                &mut write_sink,
                            )
                            .await
                        },
                    )
                    .await
            } else {
                let _req_guard = gauge.enter_request();
                let mut sink = ConnectionEventSink {
                    connection: &mut connection,
                };
                if let Some(areas_ref) = areas.as_deref() {
                    dispatch(
                        &request,
                        identity.account,
                        identity.session_id.as_deref(),
                        identity.account_scope.as_deref(),
                        read_ctx.as_ref(),
                        areas_ref,
                        &mut sink,
                    )
                    .await
                } else {
                    table::dispatch_read_reply(
                        &request,
                        identity.account,
                        identity.session_id.as_deref(),
                        read_ctx.as_ref(),
                        &mut sink,
                    )
                    .await
                }
            };
            let _ = connection.write(&AppFrame::Reply(reply)).await;
        })
    }
}

#[cfg(windows)]
struct LibraryBusyGauge(Arc<mypikpak_core::library::LibraryService>);

#[cfg(windows)]
impl super::headless::BusyGauge for LibraryBusyGauge {
    // reuse-ignore: combines library sync, scrape preview and organize idle counts (B13, Ruling 1)
    fn work_under_way(&self) -> usize {
        let keep = mypikpak_core::library::LIBRARY_IDLE_KEEP_MS;
        usize::from(self.0.sync_is_busy())
            + self.0.preview_busy_count(keep)
            + self.0.organize_busy_count(keep)
    }
}

/// Opens the pipe when the command line is allowed (CLI-R2).
#[cfg(windows)]
// reuse-ignore: wires AppState into the control gate at process start; the R2 test only checks that nothing listens while off
pub(super) fn start<R: Runtime>(app: &AppHandle<R>) {
    let Some(instance) = require_instance_id(new_instance_id) else {
        return;
    };
    let Some(sid) = user_sid() else {
        return;
    };
    let Ok(access) = Access::new(&sid) else {
        return;
    };
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let session = Some(Arc::clone(&state.session));
    let account = Some(Arc::clone(&state.account));
    let drive = Some(Arc::clone(&state.drive));
    let search = Some(Arc::clone(&state.search));
    let registry = state.tasks.clone();
    let areas = Some(Arc::new(Areas::from_state(&state)));

    let gauge = busy_gauge();
    if let Some(idle) = app.try_state::<super::headless::IdleRuntime>() {
        let control_gauge: Arc<dyn super::headless::BusyGauge> = Arc::clone(&gauge) as _;
        idle.register_gauge(control_gauge);
        if let Some(library) = state.library.clone() {
            idle.register_gauge(Arc::new(LibraryBusyGauge(library)));
        }
    }

    let handler = Arc::new(ControlConnectionHandler {
        app_version: app.package_info().version.to_string(),
        instance,
        gauge,
        answers: Arc::new(AnswerStore::new()),
        registry: registry.clone(),
        session: Arc::new(AppSessionCheck { session }),
        read_ctx: Arc::new(AppReadContext {
            account,
            drive,
            search,
        }),
        areas,
    });

    // The gate, accept loop and connections belong to the process, not one account (CLI-R2).
    let gate = ControlGate::start(
        pipe_name(&sid),
        Arc::new(access),
        handler,
        registry,
        TaskScope::Global,
        control_allowed(),
    );
    gate::install_process_gate(gate);
}

#[cfg(not(windows))]
// reuse-ignore: no-op control start on platforms without a named pipe
pub(super) fn start<R: Runtime>(_app: &AppHandle<R>) {
    let gate = ControlGate::start(control_allowed());
    gate::install_process_gate(gate);
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use crate::limits::CONTROL_STATUS_ROUND_TRIP_BUDGET;
    use crate::platform::control_pipe::{ControlServer, read_frame, write_frame};
    use mypikpak_domain::control::{
        ClientHello, ControlData, ControlOutcome, ControlRequest, PROTOCOL_VERSION,
    };
    use tokio::net::windows::named_pipe::ClientOptions;

    struct SignedOutSession;

    impl SessionCheck for SignedOutSession {
        fn wait_restored(&self) -> Pin<Box<dyn Future<Output = SessionState> + Send + '_>> {
            Box::pin(async { SessionState::SignedOut })
        }

        fn captcha_required(&self) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn cli_perf_status_round_trip() {
        let sid = user_sid().unwrap();
        let access = Arc::new(Access::new(&sid).unwrap());
        let name = format!(
            r"\\.\pipe\mypikpak.cli.perf.{}",
            new_instance_id().expect("random instance id")
        );
        let registry = TaskRegistry::new();
        let scope = TaskScope::named("test.cli_perf_status");
        let handler = Arc::new(ControlConnectionHandler {
            app_version: "0.0.0".to_owned(),
            instance: "perf-inst".to_owned(),
            gauge: ControlGauge::new(),
            answers: Arc::new(AnswerStore::new()),
            registry: registry.clone(),
            session: Arc::new(SignedOutSession),
            read_ctx: Arc::new(AppReadContext {
                account: None,
                drive: None,
                search: None,
            }),
            areas: None,
        });
        let server = ControlServer::open(name.clone(), access, handler, registry, scope).unwrap();

        let started = crate::wiring::monotonic_now();
        let mut client = ClientOptions::new().open(&name).unwrap();
        let timeout = crate::limits::CONTROL_FRAME_READ_TIMEOUT;
        write_frame(
            &mut client,
            &ClientFrame::Hello(ClientHello {
                protocol: PROTOCOL_VERSION,
                client_version: "0.0.0".to_owned(),
            }),
        )
        .await
        .unwrap();
        let hello: AppFrame = read_frame(&mut client, timeout).await.unwrap();
        assert!(matches!(hello, AppFrame::Hello(_)));
        write_frame(
            &mut client,
            &ClientFrame::Request(ControlRequest::AppStatus),
        )
        .await
        .unwrap();
        let reply: AppFrame = read_frame(&mut client, timeout).await.unwrap();
        let elapsed = started.elapsed();

        assert!(matches!(
            reply,
            AppFrame::Reply(ControlReply {
                account: None,
                outcome: ControlOutcome::Data(ControlData::AppStatus {
                    index: SearchIndexPhase::NotBuilt,
                    indexed_entries: 0,
                    index_updated_at: None,
                }),
            })
        ));
        assert!(
            elapsed <= CONTROL_STATUS_ROUND_TRIP_BUDGET,
            "status round-trip took {elapsed:?} (budget 20 ms)"
        );
        drop(client);
        server.close().await;
    }

    #[tokio::test]
    async fn cli_r2_the_pipe_outlives_a_change_of_the_account() {
        let sid = user_sid().unwrap();
        let access = Arc::new(Access::new(&sid).unwrap());
        let name = format!(
            r"\\.\pipe\mypikpak.cli.r2.{}",
            new_instance_id().expect("random instance id")
        );
        let registry = TaskRegistry::new();
        registry.open_account("acct-a");

        let handler = Arc::new(ControlConnectionHandler {
            app_version: "0.0.0".to_owned(),
            instance: "acct-inst".to_owned(),
            gauge: ControlGauge::new(),
            answers: Arc::new(AnswerStore::new()),
            registry: registry.clone(),
            session: Arc::new(SignedOutSession),
            read_ctx: Arc::new(AppReadContext {
                account: None,
                drive: None,
                search: None,
            }),
            areas: None,
        });
        let gate = ControlGate::start(
            name.clone(),
            access,
            handler,
            registry.clone(),
            TaskScope::Global,
            true,
        );
        tokio::time::timeout(std::time::Duration::from_secs(3), gate.wait_running(true))
            .await
            .unwrap();

        // A writing command running in the old account's scope ends on switch.
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel();
        struct DropSignal(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for DropSignal {
            fn drop(&mut self) {
                if let Some(tx) = self.0.take() {
                    let _ = tx.send(());
                }
            }
        }
        let _write_task = registry.spawn(
            "control.write",
            registry.account_scope("acct-a"),
            async move {
                let _signal = DropSignal(Some(dropped_tx));
                let _ = started_tx.send(());
                std::future::pending::<()>().await;
            },
        );
        started_rx.await.unwrap();

        registry
            .transition_account(Some("acct-a"), Some("acct-b"))
            .cancel_previous()
            .await;
        tokio::time::timeout(std::time::Duration::from_secs(2), dropped_rx)
            .await
            .expect("write task must be cancelled on account switch")
            .ok();

        // Sign out as well; the process-scoped gate and pipe must stay open.
        registry
            .transition_account(Some("acct-b"), None)
            .cancel_previous()
            .await;
        assert!(gate.is_running());

        let mut client = ClientOptions::new().open(&name).expect("pipe stays open");
        let timeout = crate::limits::CONTROL_FRAME_READ_TIMEOUT;
        write_frame(
            &mut client,
            &ClientFrame::Hello(ClientHello {
                protocol: PROTOCOL_VERSION,
                client_version: "0.0.0".to_owned(),
            }),
        )
        .await
        .unwrap();
        let hello: AppFrame = read_frame(&mut client, timeout).await.unwrap();
        assert!(matches!(hello, AppFrame::Hello(_)));
        write_frame(
            &mut client,
            &ClientFrame::Request(ControlRequest::AppStatus),
        )
        .await
        .unwrap();
        let reply: AppFrame = read_frame(&mut client, timeout).await.unwrap();
        assert!(matches!(
            reply,
            AppFrame::Reply(ControlReply {
                account: None,
                outcome: ControlOutcome::Data(ControlData::AppStatus { .. }),
            })
        ));

        drop(client);
        gate.set_allowed(false);
        tokio::time::timeout(std::time::Duration::from_secs(3), gate.wait_running(false))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn cli_r6_a_command_during_the_restore_waits_for_it() {
        use mypikpak_core::{
            capability::{AdapterKind, CapabilityService},
            session::{
                SessionService, StoredCredential,
                test_support::{StubAuth, StubCredentialStore},
            },
        };
        use std::sync::Mutex;
        use tokio::sync::oneshot;

        let cred = StoredCredential {
            account_scope: "acct-restore".into(),
            account_label: "Restored account".into(),
            access_token: "tok-a".into(),
            refresh_token: "tok-r".into(),
        };
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        let entered = Arc::new(Mutex::new(Some(entered_tx)));
        let release = Arc::new(tokio::sync::Mutex::new(Some(release_rx)));
        let load_cred = cred.clone();
        let store = Arc::new(StubCredentialStore::default().with_load(move || {
            let entered = Arc::clone(&entered);
            let release = Arc::clone(&release);
            let cred = load_cred.clone();
            Box::pin(async move {
                if let Some(tx) = entered.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                let rx = release.lock().await.take();
                if let Some(rx) = rx {
                    let _ = rx.await;
                }
                Ok(Some(cred))
            })
        }));
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../../specs/providers/pikpak/catalog.json"),
                &[
                    ("auth.session.login", AdapterKind::Fake),
                    ("auth.session.restore", AdapterKind::Fake),
                    ("auth.session.refresh", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        let session = Arc::new(SessionService::new(
            "cli-r6-restore".into(),
            capability,
            Some(Arc::new(StubAuth::new(cred.clone()))),
            store,
        ));
        let check = Arc::new(AppSessionCheck {
            session: Some(Arc::clone(&session)),
        });

        let restore_task = {
            let session = Arc::clone(&session);
            tokio::spawn(async move { session.restore_or_get_session().await })
        };
        entered_rx.await.unwrap();

        let status_check = Arc::clone(&check);
        let status_task = tokio::spawn(async move {
            require_session(
                &ControlRequest::AppStatus,
                status_check.as_ref(),
                std::time::Duration::from_secs(5),
            )
            .await
        });
        let quota_check = Arc::clone(&check);
        let quota_task = tokio::spawn(async move {
            require_session(
                &ControlRequest::Quota,
                quota_check.as_ref(),
                std::time::Duration::from_secs(5),
            )
            .await
        });

        tokio::task::yield_now().await;
        assert!(!status_task.is_finished(), "status must wait for restore");
        assert!(!quota_task.is_finished(), "quota must wait for restore");

        release_tx.send(()).unwrap();
        let restored = restore_task.await.unwrap().expect("restore succeeds");
        assert_eq!(restored.phase, SessionPhase::Authenticated);

        let status_id = status_task.await.unwrap().expect("status succeeds");
        assert_eq!(status_id.account.as_deref(), Some("Restored account"));
        assert_eq!(status_id.account_scope.as_deref(), Some("acct-restore"));
        assert!(status_id.session_id.is_some());

        let quota_id = quota_task.await.unwrap().expect("quota let through");
        assert_eq!(quota_id.account_scope.as_deref(), Some("acct-restore"));
        assert!(quota_id.session_id.is_some());
    }
}
