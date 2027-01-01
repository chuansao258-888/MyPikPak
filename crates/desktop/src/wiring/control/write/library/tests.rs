use super::super::common::{CollectingSink, test_call};
use super::*;
use mypikpak_domain::{
    control::ControlWrite,
    library::{EntityKind, EntityPageItem, LibraryWork, TagCount},
};
use std::sync::Mutex;

type TagEdit = (Vec<String>, Vec<String>, Vec<i64>);

#[derive(Default)]
struct StubLibrary {
    works: Vec<LibraryWork>,
    entities: Vec<EntityPageItem>,
    last_filter: Mutex<Option<FacetFilter>>,
    nfo_ops: Mutex<Vec<Vec<String>>>,
    tag_edits: Mutex<Vec<TagEdit>>,
}

impl LibraryContext for StubLibrary {
    fn resolve_for_read(
        &self,
        _: &str,
        _: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Err(ResolveError::InvalidAddress) })
    }
    fn resolve_for_write(
        &self,
        _: &str,
        _: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Err(ResolveError::InvalidAddress) })
    }
    fn get_entry(
        &self,
        _: &str,
        _: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
        Box::pin(async { Err(DomainError::DriveNotFound) })
    }
    fn roots(&self, _: &str) -> BoxFuture<'_, Result<Vec<LibraryRoot>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn import_roots(
        &self,
        _: &str,
        _: Vec<String>,
    ) -> BoxFuture<'_, Result<(usize, usize, usize), DomainError>> {
        Box::pin(async { Ok((0, 0, 0)) })
    }
    fn remove_root(&self, _: &str, _: &str) -> BoxFuture<'_, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
    fn works_page(
        &self,
        _: &str,
        filter: FacetFilter,
        _: WorkSort,
        _: Option<String>,
        _: u32,
    ) -> BoxFuture<'_, Result<WorksPage, DomainError>> {
        *self.last_filter.lock().unwrap() = Some(filter);
        let works = self.works.clone();
        Box::pin(async move { Ok((works, None, Some(0))) })
    }
    fn work_detail(
        &self,
        _: &str,
        folder_id: &str,
    ) -> BoxFuture<'_, Result<WorkDetail, DomainError>> {
        let folder_id = folder_id.to_owned();
        Box::pin(async move {
            Ok(WorkDetail {
                folder_id,
                code: Some("ABC-123".to_owned()),
                manual_code: None,
                title: Some("Sample".to_owned()),
                original_title: None,
                release_date: None,
                runtime_min: None,
                rating: None,
                plot: None,
                source: None,
                state: WorkState::Scraped,
                actors: Vec::new(),
                directors: Vec::new(),
                tags: Vec::new(),
                series: None,
                studio: None,
                label: None,
            })
        })
    }
    fn entities_page(
        &self,
        _: &str,
        _: String,
        _: String,
        _: Option<String>,
        _: Option<String>,
        _: u32,
    ) -> BoxFuture<'_, Result<EntityPage, DomainError>> {
        let items = self.entities.clone();
        Box::pin(async move {
            Ok(EntityPage {
                items,
                next_cursor: None,
                total: None,
                missing_photos: None,
            })
        })
    }
    fn tags_edit(
        &self,
        _: &str,
        _: &str,
        folder_ids: Vec<String>,
        add: Vec<String>,
        remove: Vec<i64>,
    ) -> BoxFuture<'_, Result<TagEditResult, DomainError>> {
        self.tag_edits
            .lock()
            .unwrap()
            .push((folder_ids, add, remove));
        Box::pin(async {
            Ok(TagEditResult {
                tags: vec![TagCount {
                    entity_id: 7,
                    name: "new-tag".to_owned(),
                    work_count: 1,
                }],
                op_ids: vec!["op-1".to_owned(), "op-2".to_owned()],
            })
        })
    }
    fn tag_rename(
        &self,
        _: &str,
        _: i64,
        _: String,
        _: bool,
    ) -> BoxFuture<'_, Result<TagRenameResult, DomainError>> {
        Box::pin(async {
            Ok(TagRenameResult::Renamed {
                affected_works: 1,
                op_ids: vec!["op-9".to_owned()],
            })
        })
    }
    fn set_manual_code(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        super::super::common::ok_unit_boxed()
    }
    fn request_sync(&self, _: &str) -> BoxFuture<'_, Result<(), DomainError>> {
        super::super::common::ok_unit_boxed()
    }
    fn schedule_nfo_writes(&self, _: &str, op_ids: Vec<String>) {
        self.nfo_ops.lock().unwrap().push(op_ids);
    }
}

fn sample_work(folder_id: &str, code: &str) -> LibraryWork {
    LibraryWork {
        folder_id: folder_id.to_owned(),
        root_id: "root-1".to_owned(),
        state: WorkState::Scraped,
        visible: true,
        code: Some(code.to_owned()),
        code_kind: None,
        manual_code: None,
        title: Some("Title".to_owned()),
        folder_name: None,
        release_date: None,
        discovered_at_ms: 0,
        last_parent_id: None,
        has_nfo: false,
        has_scraped_metadata: true,
        has_subtitle: false,
        subtitle_count: 0,
    }
}

#[tokio::test]
async fn cli_r18_works_are_filtered_by_name() {
    let ctx = StubLibrary {
        works: vec![sample_work("f-1", "ABC-123")],
        entities: vec![EntityPageItem {
            entity_id: 42,
            kind: EntityKind::Actor,
            name: "Alice".to_owned(),
            count: 1,
            avatar_entry_id: None,
            photo_at: None,
            recent_folder_ids: Vec::new(),
        }],
        ..Default::default()
    };
    let mut sink = CollectingSink::new();
    let (outcome, count) = run(
        &ctx,
        &test_call(),
        &ControlRequest::LibraryWorks {
            text: None,
            actor: Some("alice".to_owned()),
            tag: None,
            director: None,
            series: None,
            studio: None,
            label: None,
            state: None,
            subtitle: None,
            sort: None,
            limit: None,
        },
        &mut sink,
    )
    .await;
    assert!(matches!(outcome, ControlOutcome::Data(_)));
    assert_eq!(count, 1);
    assert_eq!(
        ctx.last_filter.lock().unwrap().as_ref().unwrap().actor_ids,
        vec![42]
    );
}

#[tokio::test]
async fn cli_r18_two_works_of_one_code_are_ambiguous() {
    let ctx = StubLibrary {
        works: vec![sample_work("f-1", "ABC-123"), sample_work("f-2", "abc-123")],
        ..Default::default()
    };
    let err = find_works(&ctx, &test_call(), &["ABC-123".to_owned()])
        .await
        .unwrap_err();
    assert_eq!(err.code, ControlErrorCode::AmbiguousPath);
    assert_eq!(err.details, vec!["f-1".to_owned(), "f-2".to_owned()]);
}

#[tokio::test]
async fn cli_r18_a_tag_edit_writes_the_nfo_files() {
    let ctx = StubLibrary::default();
    let mut sink = CollectingSink::new();
    let (outcome, _) = run(
        &ctx,
        &test_call(),
        &ControlRequest::LibraryTag {
            write: ControlWrite {
                request_id: "req-tag".to_owned(),
                dry_run: false,
            },
            works: vec!["id:f-1".to_owned()],
            add: vec!["new-tag".to_owned()],
            remove: Vec::new(),
        },
        &mut sink,
    )
    .await;
    assert!(matches!(outcome, ControlOutcome::Data(_)));
    assert_eq!(
        *ctx.nfo_ops.lock().unwrap(),
        vec![vec!["op-1".to_owned(), "op-2".to_owned()]]
    );
}
