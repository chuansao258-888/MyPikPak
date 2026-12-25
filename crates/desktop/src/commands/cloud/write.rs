use super::*;

#[tauri::command]
#[specta::specta]
pub async fn cloud_create_tar_pack<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TarCreateInputDto,
) -> Result<TarCreateResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        TAR_CREATE_OPERATION,
        |error| IpcError::cloud(error, TAR_CREATE_OPERATION),
        convert_tar(
            &state,
            &input.expected_session_id,
            TarCreateInput {
                request_id: input.request_id,
                request: TarPackRequest {
                    action: TarAction::Pack,
                    entry_ids: input.entry_ids,
                    origin_folder_id: input.origin_folder_id,
                    file_name: input.file_name,
                },
            },
        ),
    )
    .await
}

/// LC-56: the way back of a pack. The server names the folder.
// reuse-ignore: the IPC command of an unpack; it reaches CloudService::create_tar_pack through convert_tar
#[tauri::command]
#[specta::specta]
pub async fn cloud_unpack_tar<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TarUnpackInputDto,
) -> Result<TarCreateResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        TAR_UNPACK_OPERATION,
        |error| IpcError::cloud(error, TAR_UNPACK_OPERATION),
        convert_tar(
            &state,
            &input.expected_session_id,
            TarCreateInput {
                request_id: input.request_id,
                request: TarPackRequest {
                    action: TarAction::Unpack,
                    entry_ids: input.entry_ids,
                    origin_folder_id: input.origin_folder_id,
                    file_name: String::new(),
                },
            },
        ),
    )
    .await
}

// reuse-ignore: the shared body of both tar commands; it calls CloudService::create_tar_pack and refreshes the folder
async fn convert_tar(
    state: &AppState,
    session_id: &str,
    input: TarCreateInput,
) -> Result<TarCreateResultDto, DomainError> {
    require_session(state, session_id).await?;
    let origin = input.request.origin_folder_id.clone().map(EntryId);
    let entry_ids: Vec<_> = input
        .request
        .entry_ids
        .iter()
        .cloned()
        .map(EntryId)
        .collect();
    let result = state.cloud.create_tar_pack(session_id, input).await?;
    // LC-5: the entries are converted one by one, so a run that failed or got no
    // answer may have converted some. A replay sent nothing.
    if !result.replayed
        && let Some(observed) = &state.upload_observer
        && let Ok(account) = session_account(state, session_id).await
    {
        observed
            .entries_converted(&account, origin.as_ref(), &entry_ids)
            .await;
    }
    TarCreateResultDto::try_from(result)
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_create_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudCreateInput,
) -> Result<Vec<CloudAdmissionDto>, IpcError> {
    // CLD-POP-4: the independent popup submits its own popup-bound grants.
    require_scope(&window, WindowScope::WorkspaceOrClipPopup)?;
    timed_command(
        &state,
        CREATE_OPERATION,
        |error| IpcError::cloud(error, CREATE_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            if input.lines.len() > MAX_CLOUD_LINES {
                return Err(DomainError::InvalidInput);
            }
            let mut indexes = HashMap::with_capacity(input.lines.len());
            let mut lines = Vec::with_capacity(input.lines.len());
            for line in input.lines {
                let (kind, text, torrent_display_name) = match CloudTaskKind::from(line.kind) {
                    CloudTaskKind::Torrent => {
                        let grant = line.grant_id.ok_or(DomainError::InvalidInput)?;
                        if line.text.is_some() {
                            return Err(DomainError::InvalidInput);
                        }
                        let (_display_name, magnet) = state.resolve_torrent_grant(
                            &grant,
                            window.label(),
                            &input.expected_session_id,
                        )?;
                        // LC-36 (c)/(d): torrent grants convert at pick time and
                        // submit through the magnet path; `Torrent` never reaches
                        // the provider.
                        (CloudTaskKind::Magnet, Some(magnet), None)
                    }
                    kind @ (CloudTaskKind::Magnet | CloudTaskKind::Url) => {
                        let text = match (line.text, line.grant_id) {
                            (Some(text), None) => text,
                            (None, Some(grant)) => state.resolve_cloud_link_grant(
                                &grant,
                                window.label(),
                                &input.expected_session_id,
                                kind,
                            )?,
                            (text, grant) => {
                                crate::wiring::log_event(
                                    crate::wiring::DiagLogLevel::Warn,
                                    "cloud",
                                    &crate::wiring::DiagEvent {
                                        op: "legacy",
                                        code: "-",
                                        elapsed_ms: None,
                                        fields: &[(
                                            "msg",
                                            &format!(
                                                "create_rejected reason=line_shape text={} grant={}",
                                                text.is_some(),
                                                grant.is_some()
                                            ),
                                        )],
                                    },
                                );
                                return Err(DomainError::InvalidInput);
                            }
                        };
                        (kind, Some(text), None)
                    }
                };
                indexes.insert(line.operation_id.clone(), line.index);
                lines.push(CloudCreateLine {
                    index: line.index,
                    kind,
                    text,
                    torrent_display_name,
                    operation_id: OperationId(line.operation_id),
                });
            }
            // CLD-LINK-R2 diagnostics: shape only, never the link text.
            let shape = lines
                .iter()
                .map(|line| {
                    let text = line.text.as_deref().unwrap_or_default();
                    format!(
                        "[i={} kind={:?} len={} ctrl={} ws_edge={} op_len={}]",
                        line.index,
                        line.kind,
                        text.chars().count(),
                        text.chars().any(char::is_control),
                        text.trim() != text,
                        line.operation_id.0.len()
                    )
                })
                .collect::<String>();
            let request_shape = format!(
                "req_len={} target={}",
                input.request_id.len(),
                match input.target_folder_id.as_deref() {
                    None => "none",
                    Some("") => "empty",
                    Some(_) => "id",
                }
            );
            let admissions = state
                .cloud
                .create_tasks(
                    &input.expected_session_id,
                    CoreCloudCreateInput {
                        request_id: input.request_id,
                        target_folder_id: input.target_folder_id,
                        lines,
                    },
                )
                .await
                .inspect_err(|error| {
                    if matches!(error, DomainError::InvalidInput) {
                        crate::wiring::log_event(
                            crate::wiring::DiagLogLevel::Warn,
                            "cloud",
                            &crate::wiring::DiagEvent {
                                op: "legacy",
                                code: "-",
                                elapsed_ms: None,
                                fields: &[(
                                    "msg",
                                    &format!(
                                        "create_rejected reason=core_validate {request_shape} {shape}"
                                    ),
                                )],
                            },
                        );
                    }
                })?;
            let account = session_account(&state, &input.expected_session_id).await?;
            admissions
                .into_iter()
                .map(|admission| {
                    let index = indexes
                        .get(&admission.operation_id.0)
                        .copied()
                        .ok_or(DomainError::InvalidInput)?;
                    // CLIP-3b: the signed link is exchanged for this window's
                    // `mypikpak-thumb://` handle before anything crosses IPC.
                    let thumbnail_preview_url = match admission.preview.thumbnail_url.as_ref() {
                        Some(link) if !link.is_empty() => state
                            .thumbnail_handles
                            .insert_preview(
                                window.label(),
                                &input.expected_session_id,
                                account.clone(),
                                admission
                                    .task_id
                                    .as_ref()
                                    .map(|task| task.0.as_str())
                                    .unwrap_or_default(),
                                link.clone(),
                                ThumbnailCancelToken::default(),
                            )
                            .map(|handle| thumb_handle_url(&handle)),
                        _ => None,
                    };
                    Ok(CloudAdmissionDto::new(
                        index,
                        admission,
                        thumbnail_preview_url,
                    ))
                })
                .collect::<Result<Vec<_>, DomainError>>()
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_reconcile_submission<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudReconcileInput,
) -> Result<CloudReconcileResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        RECONCILE_OPERATION,
        |error| IpcError::cloud(error, RECONCILE_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let operation = OperationId(input.operation_id);
            let reconciled = state
                .cloud
                .reconcile_submission(&input.expected_session_id, &operation)
                .await?;
            let (outcome, task_id) = match reconciled.outcome {
                ReconcileOutcome::Confirmed(task) => {
                    (CloudReconcileOutcomeDto::Confirmed, Some(task.0))
                }
                ReconcileOutcome::Failed => (CloudReconcileOutcomeDto::Failed, None),
                ReconcileOutcome::Unknown => (CloudReconcileOutcomeDto::Unknown, None),
            };
            Ok(CloudReconcileResultDto {
                operation_id: reconciled.operation_id.0,
                outcome,
                task_id,
            })
        },
    )
    .await
}
