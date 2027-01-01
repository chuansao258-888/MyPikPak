use super::super::common::{CollectingSink, test_call};
use super::*;
use mypikpak_domain::control::ControlWrite;
use std::sync::Mutex;

#[derive(Default)]
struct StubCollections {
    removed: Mutex<Vec<(String, Vec<String>)>>,
}

impl CollectionsContext for StubCollections {
    fn list_tree(&self, _: &str) -> BoxFuture<'_, Result<Vec<CollectionNode>, DomainError>> {
        Box::pin(async {
            Ok(vec![CollectionNode {
                collection_id: "c-1".to_owned(),
                parent_id: None,
                name: "Favorites".to_owned(),
                item_count: 1,
                direct_item_count: 1,
                created_at_ms: 0,
                updated_at_ms: 0,
            }])
        })
    }
    fn list_items(
        &self,
        _: &str,
        _: &str,
        _: bool,
    ) -> BoxFuture<'_, Result<Vec<CollectionItem>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn create(
        &self,
        _: &str,
        _: Option<String>,
        name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>> {
        Box::pin(async move {
            Ok(CollectionNode {
                collection_id: "c-2".to_owned(),
                parent_id: None,
                name,
                item_count: 0,
                direct_item_count: 0,
                created_at_ms: 0,
                updated_at_ms: 0,
            })
        })
    }
    fn rename(
        &self,
        _: &str,
        id: &str,
        name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>> {
        let id = id.to_owned();
        Box::pin(async move {
            Ok(CollectionNode {
                collection_id: id,
                parent_id: None,
                name,
                item_count: 0,
                direct_item_count: 0,
                created_at_ms: 0,
                updated_at_ms: 0,
            })
        })
    }
    fn move_collection(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        super::super::common::ok_unit_boxed()
    }
    fn add_members(
        &self,
        _: &str,
        _: &str,
        _: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        super::super::common::ok_unit_boxed()
    }
    fn remove_members(
        &self,
        _: &str,
        collection_id: &str,
        entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        self.removed
            .lock()
            .unwrap()
            .push((collection_id.to_owned(), entry_ids));
        Box::pin(async { Ok(()) })
    }
    fn resolve_for_write(
        &self,
        _: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        super::super::common::stub_resolve_entry(address, "movie.mkv", 10)
    }
}

#[tokio::test]
async fn cli_r18_collections_remove_keeps_the_files() {
    let ctx = StubCollections::default();
    let mut sink = CollectingSink::new();
    let (outcome, _) = run(
        &ctx,
        &test_call(),
        &ControlRequest::CollectionRemove {
            write: ControlWrite {
                request_id: "req-rem".to_owned(),
                dry_run: false,
            },
            collection: "favorites".to_owned(),
            items: vec!["id:file-42".to_owned()],
        },
        &mut sink,
    )
    .await;
    assert!(matches!(outcome, ControlOutcome::Data(_)));
    // Only remove_members is called on the collection service; no drive delete exists.
    assert_eq!(
        *ctx.removed.lock().unwrap(),
        vec![("c-1".to_owned(), vec!["file-42".to_owned()])]
    );
}
