mod upload_cleanup;

use std::sync::Arc;

use mypikpak_core::drive::DriveRemote;
use mypikpak_domain::{drive::DriveListQuery, session::AccountScope};

use crate::drive::{DriveScenario, FakeDrive};

#[tokio::test]
async fn fake_state_locks_recover_after_poison() {
    let tree = FakeDrive::new_shared_tree();
    let holder = Arc::clone(&tree);
    let panicked = std::thread::spawn(move || {
        let _guard = holder.lock().unwrap_or_else(|error| error.into_inner());
        panic!("poison the shared drive tree");
    })
    .join();
    assert!(panicked.is_err());
    assert!(tree.is_poisoned());

    let drive = FakeDrive::with_tree(tree, DriveScenario::Normal);
    let account: AccountScope = "synthetic-a".into();
    let page = drive
        .list_directory(&account, &DriveListQuery::default())
        .await
        .expect("poisoned fake state stays usable through the sync facade");
    assert!(!page.items.is_empty());
}
