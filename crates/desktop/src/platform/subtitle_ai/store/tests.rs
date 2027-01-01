use super::*;
use std::sync::atomic::AtomicBool;

struct StalledHttp(tokio::sync::mpsc::UnboundedSender<()>);
struct StalledBody {
    started: tokio::sync::mpsc::UnboundedSender<()>,
    sent: bool,
}

impl fetch::PartHttp for StalledHttp {
    fn get<'a>(
        &'a self,
        _: &'a str,
        _: u64,
    ) -> PinFuture<'a, Result<fetch::PartResponse, DomainError>> {
        Box::pin(async move {
            Ok(fetch::PartResponse {
                status: 200,
                location: None,
                content_range: None,
                body: Box::new(StalledBody {
                    started: self.0.clone(),
                    sent: false,
                }),
            })
        })
    }
}

impl fetch::PartBody for StalledBody {
    fn next(&mut self) -> PinFuture<'_, Result<Option<Vec<u8>>, DomainError>> {
        Box::pin(async move {
            if !self.sent {
                self.sent = true;
                return Ok(Some(vec![42]));
            }
            let _ = self.started.send(());
            std::future::pending().await
        })
    }
}

fn stalled_store(folder: &Path) -> (Store, tokio::sync::mpsc::UnboundedReceiver<()>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (
        Store::new(
            folder.to_path_buf(),
            Arc::new(ClosedGrants),
            Arc::new(StalledHttp(tx)),
        ),
        rx,
    )
}

#[tokio::test]
async fn sai_r4_only_one_download_runs_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut started) = stalled_store(dir.path());
    let mut first = store.download(None);
    tokio::select! {
        result = &mut first => panic!("download ended: {result:?}"),
        event = started.recv() => assert!(event.is_some()),
    }
    let mut second = store.download(None);
    std::future::poll_fn(|cx| {
        assert!(second.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    assert!(started.try_recv().is_err());
    drop(first);
    tokio::select! {
        result = &mut second => panic!("download ended: {result:?}"),
        event = started.recv() => assert!(event.is_some()),
    }
}

#[tokio::test]
async fn sai_r4_a_dropped_download_keeps_its_part_file() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut started) = stalled_store(dir.path());
    let mut download = store.download(None);
    tokio::select! {
        result = &mut download => panic!("download ended: {result:?}"),
        event = started.recv() => assert!(event.is_some()),
    }
    drop(download);
    let root = dir.path().join("MyPikPak-AI");
    assert!(PARTS.iter().any(|part| {
        std::fs::read(fetch::part_path(&root.join(part.file))).is_ok_and(|bytes| bytes == [42])
    }));
}

#[tokio::test]
async fn sai_r3_a_picked_file_that_fits_no_part_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("unknown");
    std::fs::write(&file, b"not a model").unwrap();
    assert_eq!(picked_part(file.clone()).await, None);
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    let store = Store::new(
        folder.path().to_path_buf(),
        Arc::new(super::FileGrant(file)),
        Arc::new(StalledHttp(tx)),
    );
    assert_eq!(
        store.use_picked(PartId::HyMt3, "file").await,
        Err(DomainError::InvalidInput)
    );
}

#[test]
fn sai_r3_the_second_search_hashes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("model");
    std::fs::write(&path, b"abc").unwrap();
    let cache = Mutex::new(HashMap::new());
    let cancelled = AtomicBool::new(false);
    let first = cached_hash(&path, &cache, &cancelled).unwrap();
    // A cache hit succeeds even with cancellation set; hashing would stop.
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(cached_hash(&path, &cache, &cancelled).unwrap(), first);
}

#[test]
fn sai_r3_after_a_restart_nothing_is_hashed_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("model");
    std::fs::write(&file, b"abc").unwrap();
    let (store, _) = stalled_store(dir.path());
    let cancelled = AtomicBool::new(false);
    let first = cached_hash(&file, &store.cache, &cancelled).unwrap();
    store.save_place().unwrap();
    let (restored, _) = stalled_store(dir.path());
    restored.load_place();
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        cached_hash(&file, &restored.cache, &cancelled).unwrap(),
        first
    );
}

#[test]
fn sai_r3_after_a_restart_the_folder_and_the_picked_file_are_known() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = stalled_store(dir.path());
    let folder = dir.path().join("chosen");
    let picked = dir.path().join("model");
    *store.folder.lock().unwrap() = folder.clone();
    store.picked.lock().unwrap().push(picked.clone());
    store.save_place().unwrap();
    let (restored, _) = stalled_store(dir.path());
    restored.load_place();
    assert_eq!(*restored.folder.lock().unwrap(), folder);
    assert_eq!(*restored.picked.lock().unwrap(), vec![picked]);
}

#[tokio::test]
async fn sai_r3_looking_writes_nothing_into_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = stalled_store(dir.path());
    store.detect().await.unwrap();
    assert!(!dir.path().join("MyPikPak-AI").exists());
}

#[tokio::test]
async fn sai_r4_a_look_during_a_download_returns_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut started) = stalled_store(dir.path());
    let mut download = store.download(None);
    tokio::select! {
        result = &mut download => panic!("download ended: {result:?}"),
        event = started.recv() => assert!(event.is_some()),
    }
    assert_eq!(store.detect().await, Ok(()));
    assert_eq!(
        store.delete_downloaded().await,
        Err(DomainError::RequestConflict)
    );
}

fn owned(name: &str) -> OwnedFile {
    OwnedFile {
        name: name.into(),
        size: 1,
        sha256: String::new(),
    }
}

#[test]
fn sai_r13_the_size_counts_only_own_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("MyPikPak-AI");
    std::fs::create_dir_all(&root).unwrap();
    let manifest = Manifest {
        written: vec![OwnedFile {
            name: "own.bin".into(),
            size: 40,
            sha256: String::new(),
        }],
        found: vec![dir.path().join("found.bin")],
        picked: vec![dir.path().join("picked.bin")],
        ..Manifest::default()
    };
    std::fs::write(
        root.join("parts.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(dir.path().join("found.bin"), vec![0; 90]).unwrap();
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    let store = Store::new(
        dir.path().to_path_buf(),
        Arc::new(super::FileGrant(dir.path().join("found.bin"))),
        Arc::new(StalledHttp(tx)),
    );
    assert_eq!(store.installed_bytes(), 40);
}

#[tokio::test]
async fn sai_r13_delete_leaves_found_and_picked_files() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["owned", "found", "picked"] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    let manifest = Manifest {
        written: vec![owned("owned"), owned("found"), owned("picked")],
        found: vec![dir.path().join("found")],
        picked: vec![dir.path().join("picked")],
        ..Manifest::default()
    };
    delete_owned(dir.path().into(), manifest).await.unwrap();
    assert!(!dir.path().join("owned").exists());
    assert!(dir.path().join("found").exists());
    assert!(dir.path().join("picked").exists());
}

#[tokio::test]
async fn sai_r13_delete_leaves_files_it_did_not_write() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("other"), b"x").unwrap();
    delete_owned(dir.path().into(), Manifest::default())
        .await
        .unwrap();
    assert!(dir.path().join("other").exists());
}

#[tokio::test]
async fn sai_r13_delete_leaves_a_folder_with_a_foreign_file() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("engine.files");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("owned"), b"x").unwrap();
    std::fs::write(sub.join("foreign"), b"x").unwrap();
    let manifest = Manifest {
        written: vec![owned("engine.files/owned")],
        ..Manifest::default()
    };
    delete_owned(dir.path().into(), manifest).await.unwrap();
    assert!(sub.join("foreign").exists());
    assert!(!sub.join("owned").exists());
}

#[tokio::test]
async fn sai_r13_a_name_outside_the_folder_is_never_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("MyPikPak-AI");
    std::fs::create_dir(&root).unwrap();
    let outside = dir.path().join("outside");
    std::fs::write(&outside, b"x").unwrap();
    let manifest = Manifest {
        written: vec![
            owned("../outside"),
            OwnedFile {
                name: outside.clone(),
                ..owned("outside")
            },
        ],
        ..Manifest::default()
    };
    delete_owned(root, manifest).await.unwrap();
    assert!(outside.exists());
}

#[test]
fn sai_r4_a_start_in_the_middle_of_unpacking_does_not_block_the_next_download() {
    let dir = tempfile::tempdir().unwrap();
    let part = *PARTS.iter().find(|p| p.kind == PartKind::Engine).unwrap();
    let target = dir.path().join(format!("{}.files", part.file));
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(unpack::temporary(&target)).unwrap();
    std::fs::write(fetch::part_path(&dir.path().join(part.file)), b"partial").unwrap();
    install::prepare(dir.path(), part, &AtomicBool::new(false)).unwrap();
    assert!(!target.exists());
    assert!(!unpack::temporary(&target).exists());
    assert!(fetch::part_path(&dir.path().join(part.file)).exists());
    assert!(
        read_manifest(dir.path())
            .unwrap()
            .installing
            .contains(&part.file.to_owned())
    );
}

#[tokio::test]
async fn sai_r4_a_whole_zip_left_over_is_not_loaded_again() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("engine.zip");
    unpack::tests::zip_of(&archive, &[("engine.exe", b"program")]);
    let size = std::fs::metadata(&archive).unwrap().len();
    let sha = hash::file_sha256_blocking(&archive, &AtomicBool::new(false)).unwrap();
    let part = mypikpak_core::playback::subtitle_ai::Part {
        file: "engine.zip",
        size_bytes: size,
        sha256: Box::leak(sha.into_boxed_str()),
        ..*PARTS.iter().find(|p| p.kind == PartKind::Engine).unwrap()
    };
    install::prepare(dir.path(), part, &AtomicBool::new(false)).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let http: Arc<dyn fetch::PartHttp> = Arc::new(StalledHttp(tx));
    fetch::fetch(
        &http,
        fetch::FetchRules::default(),
        &fetch::Wanted {
            addresses: part.addresses,
            size,
            sha256: part.sha256,
            destination: &archive,
        },
        Arc::new(|_| {}),
    )
    .await
    .unwrap();
    assert!(rx.try_recv().is_err());
    install::finish(dir.path(), &archive, part, &AtomicBool::new(false)).unwrap();
    let manifest = read_manifest(dir.path()).unwrap();
    assert!(manifest.installed.contains(&part.file.to_owned()));
    assert_eq!(manifest.written.len(), 1);
}

#[tokio::test]
async fn sai_r13_delete_takes_the_rest_of_a_broken_download_too() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut started) = stalled_store(dir.path());
    let mut download = store.download(None);
    tokio::select! {
        result = &mut download => panic!("download ended: {result:?}"),
        event = started.recv() => assert!(event.is_some()),
    }
    drop(download);
    let root = dir.path().join("MyPikPak-AI");
    assert!(
        PARTS
            .iter()
            .any(|p| fetch::part_path(&root.join(p.file)).exists())
    );
    store.delete_downloaded().await.unwrap();
    assert!(!root.exists());
}

#[tokio::test]
async fn sai_r4_a_cancelled_download_is_missing_again() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut started) = stalled_store(dir.path());
    let watch = store.watch();
    let mut download = store.download(None);
    tokio::select! {
        result = &mut download => panic!("download ended: {result:?}"),
        event = started.recv() => assert!(event.is_some()),
    }
    assert!(
        watch
            .borrow()
            .iter()
            .any(|s| matches!(s.state, PartState::Downloading(_)))
    );
    drop(download);
    assert!(
        watch
            .borrow()
            .iter()
            .all(|s| !matches!(s.state, PartState::Downloading(_)))
    );
    assert!(
        watch
            .borrow()
            .iter()
            .any(|s| matches!(s.state, PartState::Missing))
    );
}

#[tokio::test]
async fn sai_r4_a_broken_list_of_parts_does_not_block() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("MyPikPak-AI");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("parts.json"), b"{not valid json").unwrap();

    // Unparseable parts.json counts as an empty manifest.
    let manifest = read_manifest(&root).unwrap();
    assert!(manifest.written.is_empty());
    assert!(manifest.installed.is_empty());
    assert!(manifest.installing.is_empty());

    // Looking succeeds instead of failing forever.
    let (store, _) = stalled_store(dir.path());
    store.detect().await.unwrap();

    // A complete model file with the right hash is kept and listed again.
    let content = b"model bytes";
    let model_path = root.join("model.bin");
    std::fs::write(&model_path, content).unwrap();
    let sha = hash::file_sha256_blocking(&model_path, &AtomicBool::new(false)).unwrap();
    let model_part = mypikpak_core::playback::subtitle_ai::Part {
        file: "model.bin",
        size_bytes: content.len() as u64,
        sha256: Box::leak(sha.into_boxed_str()),
        ..*PARTS.iter().find(|p| p.kind != PartKind::Engine).unwrap()
    };
    install::prepare(&root, model_part, &AtomicBool::new(false)).unwrap();
    assert!(model_path.exists());
    install::finish(&root, &model_path, model_part, &AtomicBool::new(false)).unwrap();
    let repaired = read_manifest(&root).unwrap();
    assert!(repaired.installed.contains(&"model.bin".to_owned()));
    assert!(repaired.written.iter().any(|f| f.name == *"model.bin"));

    // Corrupt it again: an unpacked engine is removed on the next download,
    // and delete_downloaded does not fail.
    std::fs::write(root.join("parts.json"), b"broken").unwrap();
    let engine = *PARTS.iter().find(|p| p.kind == PartKind::Engine).unwrap();
    let unpacked = root.join(format!("{}.files", engine.file));
    std::fs::create_dir_all(&unpacked).unwrap();
    install::prepare(&root, engine, &AtomicBool::new(false)).unwrap();
    assert!(!unpacked.exists());

    std::fs::write(root.join("parts.json"), b"broken again").unwrap();
    store.delete_downloaded().await.unwrap();
    assert!(!root.join("parts.json").exists());
}

#[test]
fn sai_r9_building_the_store_reads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = stalled_store(dir.path());
    let folder = dir.path().join("chosen");
    std::fs::create_dir_all(dir.path().join("subtitle_ai")).unwrap();
    std::fs::write(
        &store.place_path,
        serde_json::to_vec(&Place {
            folder: folder.clone(),
            ..Place::default()
        })
        .unwrap(),
    )
    .unwrap();
    assert!(store.place_loaded.get().is_none());
    store.load_place();
    assert_eq!(*store.folder.lock().unwrap(), folder);
}

#[tokio::test]
async fn sai_r4_the_remembered_folder_counts_at_the_first_use() {
    let dir = tempfile::tempdir().unwrap();
    let chosen = dir.path().join("chosen");
    std::fs::create_dir_all(dir.path().join("subtitle_ai")).unwrap();
    std::fs::write(
        dir.path().join("subtitle_ai/place.json"),
        serde_json::to_vec(&Place {
            folder: chosen.clone(),
            ..Place::default()
        })
        .unwrap(),
    )
    .unwrap();
    let (store, _) = stalled_store(dir.path());
    store.detect().await.unwrap();
    assert_eq!(*store.folder.lock().unwrap(), chosen);
}

#[tokio::test]
async fn sai_r4_concurrent_first_uses_keep_the_first_place() {
    let dir = tempfile::tempdir().unwrap();
    let chosen = dir.path().join("chosen");
    std::fs::create_dir_all(dir.path().join("subtitle_ai")).unwrap();
    let (store, _) = stalled_store(dir.path());
    std::fs::write(
        &store.place_path,
        serde_json::to_vec(&Place {
            folder: chosen.clone(),
            ..Place::default()
        })
        .unwrap(),
    )
    .unwrap();
    let (first, second) = tokio::join!(store.load_place_async(), store.load_place_async());
    first.unwrap();
    second.unwrap();
    std::fs::remove_file(&store.place_path).unwrap();
    store.load_place_async().await.unwrap();
    assert_eq!(*store.folder.lock().unwrap(), chosen);
}
