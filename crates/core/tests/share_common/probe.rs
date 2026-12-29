use super::*;

#[derive(Default)]
pub struct Probe {
    pub writes: AtomicUsize,
    pub moves: AtomicUsize,
    pub listed_parents: Mutex<Vec<Option<EntryId>>>,
    pub no_map: AtomicBool,
    pub move_fail: AtomicBool,
    pub fail_move_call: AtomicUsize,
    pub move_batch_sizes: Mutex<Vec<usize>>,
    pub same_name: AtomicBool,
    pub fail_get: AtomicBool,
    pub lists: AtomicUsize,
    pub gets: AtomicUsize,
    pub drive_gets: AtomicUsize,
    pub new_parent: Mutex<Option<String>>,
    pub unknown: AtomicBool,
    pub ambiguous: AtomicBool,
    pub blank_name: AtomicBool,
    pub repeat_cursor: AtomicBool,
    pub late: AtomicBool,
    pub entered: tokio::sync::Notify,
    pub release: tokio::sync::Notify,
    pub shares: Mutex<Vec<ShareDetail>>,
    pub saved: Mutex<Vec<DriveEntry>>,
}

impl DriveRemote for Probe {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            self.listed_parents
                .lock()
                .unwrap()
                .push(query.parent_id.clone());
            let items = if query.parent_id.is_none() {
                let mut folder = drive_item("landing", "Pack From Shared");
                folder.kind = EntryKind::Folder;
                vec![folder]
            } else if query.parent_id == Some(EntryId("landing".into())) {
                self.saved.lock().unwrap().clone()
            } else {
                vec![]
            };
            Ok(DrivePage {
                items,
                next_cursor: None,
            })
        })
    }
    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async {
            self.drive_gets.fetch_add(1, SeqCst);
            if self.fail_get.load(SeqCst) {
                return Err(MutationUnknown);
            }
            Ok(DriveEntryDetail {
                entry: {
                    let mut entry = drive_item(&id.0, "照片");
                    entry.kind = EntryKind::Folder;
                    entry
                },
                location_path: if id.0.starts_with("new-") {
                    self.new_parent
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|id| {
                            vec![mypikpak_domain::drive::DriveAncestor {
                                id: Some(EntryId(id.clone())),
                                name: "Pack From Shared".into(),
                            }]
                        })
                        .unwrap_or_default()
                } else {
                    vec![]
                },
                created_at: None,
                folder_stats: None,
                add_source: None,
                source_link: None,
            })
        })
    }
    fn move_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            let call = self.moves.fetch_add(1, SeqCst) + 1;
            self.move_batch_sizes.lock().unwrap().push(ids.len());
            if self.move_fail.load(SeqCst)
                || (self.fail_move_call.load(SeqCst) != 0
                    && call == self.fail_move_call.load(SeqCst))
            {
                return Err(MutationUnknown);
            }
            Ok(ids
                .iter()
                .map(|id| result(&id.0, "", MutationOutcome::Succeeded))
                .collect())
        })
    }
}

impl ShareRemote for Probe {
    fn create<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        expiration: &'a ShareExpiration,
        password: bool,
    ) -> ShareFuture<'a, CreatedShare> {
        Box::pin(async move {
            let number = self.writes.fetch_add(1, SeqCst);
            let mut detail = CreatedShare {
                record: record(&format!("share-{number}"), expiration),
                share_url: "https://example.invalid/DEMO-test".into(),
                passcode: password.then(|| "TEST-code".into()),
            };
            if self.blank_name.load(SeqCst) {
                detail.record.name.clear();
            }
            {
                let mut list = self.shares.lock().unwrap();
                list.push(detail.clone());
                if self.ambiguous.load(SeqCst) {
                    let mut other = detail.clone();
                    other.record.id = ShareId("another".into());
                    list.push(other);
                }
            }
            if self.late.load(SeqCst) {
                self.entered.notify_one();
                self.release.notified().await;
            }
            if self.unknown.load(SeqCst) {
                Err(MutationUnknown)
            } else {
                Ok(detail)
            }
        })
    }
    fn list<'a>(
        &'a self,
        _: &'a AccountScope,
        query: &'a ShareListQuery,
    ) -> ShareFuture<'a, ShareListPage> {
        Box::pin(async move {
            self.lists.fetch_add(1, SeqCst);
            let shares = self.shares.lock().unwrap();
            let links = shares
                .iter()
                .filter(|item| !item.share_url.is_empty())
                .map(|item| {
                    (
                        item.record.id.clone(),
                        mypikpak_domain::share::ShareListLink {
                            share_url: item.share_url.clone(),
                            pass_code: item.passcode.clone(),
                        },
                    )
                })
                .collect();
            Ok(ShareListPage {
                items: shares.iter().map(|item| item.record.clone()).collect(),
                next_cursor: (self.repeat_cursor.load(SeqCst)
                    || query.filter == ShareStatusFilter::Active)
                    .then(|| "upstream-fixture".into()),
                counts: None,
                links,
            })
        })
    }
    fn get<'a>(&'a self, _: &'a AccountScope, id: &'a ShareId) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move {
            self.gets.fetch_add(1, SeqCst);
            self.shares
                .lock()
                .unwrap()
                .iter()
                .find(|item| item.record.id == *id)
                .cloned()
                .ok_or(ShareNotFound)
        })
    }
    fn update<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a ShareId,
        expiration: &'a ShareExpiration,
    ) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move {
            self.writes.fetch_add(1, SeqCst);
            let mut shares = self.shares.lock().unwrap();
            let detail = shares
                .iter_mut()
                .find(|item| item.record.id == *id && item.record.status == ShareStatus::Active)
                .ok_or(ShareNotFound)?;
            detail.record.expiration_display_label = Some(expiration.display_label());
            if self.unknown.load(SeqCst) {
                Err(MutationUnknown)
            } else {
                Ok(detail.clone())
            }
        })
    }
    fn revoke<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [ShareId],
    ) -> ShareFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.writes.fetch_add(1, SeqCst);
            let mut shares = self.shares.lock().unwrap();
            if ids
                .iter()
                .any(|id| !shares.iter().any(|item| item.record.id == *id))
            {
                return Err(ShareNotFound);
            }
            let results = ids
                .iter()
                .map(|id| {
                    shares
                        .iter_mut()
                        .find(|item| item.record.id == *id)
                        .unwrap()
                        .record
                        .status = ShareStatus::Revoked;
                    result(&id.0, "照片", MutationOutcome::Succeeded)
                })
                .collect();
            if self.unknown.load(SeqCst) {
                Err(MutationUnknown)
            } else {
                Ok(results)
            }
        })
    }
    fn resolve<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
        _: Option<&'a str>,
    ) -> ShareFuture<'a, ResolveOutcome> {
        Box::pin(async {
            Ok(ResolveOutcome::Ok(ExternalShareSnapshot {
                handle: Some("probe-handle".into()),
                title_label: Some("隐私标题".into()),
                items: ["first", "second"]
                    .into_iter()
                    .map(|item| SharedFileItem {
                        id: item.into(),
                        name: item.into(),
                        kind: "file".into(),
                        size_bytes: None,
                    })
                    .collect(),
            }))
        })
    }
    fn save<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
        _: Option<&'a str>,
        ids: &'a [String],
    ) -> ShareFuture<'a, SharedSave> {
        Box::pin(async move {
            self.writes.fetch_add(1, SeqCst);
            let unknown = self.unknown.load(SeqCst);
            let mut saved = self.saved.lock().unwrap();
            for (index, id) in ids.iter().enumerate() {
                if !unknown || index == 0 {
                    saved.push(drive_item(&format!("new-{id}"), id));
                    if self.ambiguous.load(SeqCst) {
                        saved.push(drive_item(&format!("other-{id}"), id));
                    }
                }
            }
            if unknown {
                return Err(MutationUnknown);
            }
            let blank = self.blank_name.load(SeqCst);
            let same_name = self.same_name.load(SeqCst);
            Ok(SharedSave {
                results: ids
                    .iter()
                    .map(|id| {
                        let name = if blank {
                            ""
                        } else if same_name {
                            "same"
                        } else {
                            id.as_str()
                        };
                        result(id, name, MutationOutcome::Succeeded)
                    })
                    .collect(),
                created: if self.no_map.load(SeqCst) {
                    vec![]
                } else {
                    ids.iter()
                        .map(|id| (id.clone(), EntryId(format!("new-{id}"))))
                        .collect()
                },
            })
        })
    }
    fn browse<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
        _: Option<&'a EntryId>,
        _: Option<&'a str>,
    ) -> ShareFuture<'a, mypikpak_domain::drive::DrivePage> {
        Box::pin(async {
            Ok(mypikpak_domain::drive::DrivePage {
                items: vec![],
                next_cursor: None,
            })
        })
    }
}
