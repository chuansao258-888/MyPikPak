#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod settings_common;

use mypikpak_core::{
    session::LogoutInput,
    settings::{PickedWallpaper, WallpaperImage},
};
use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, PreferenceValue, SettingsApplyStatus, WallpaperSelection},
};
use settings_common::{ReadGate, SettingsFixture, with_timeout};

#[tokio::test]
async fn wallpaper_pick_apply_discard_and_missing_token_recovery() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // Cancel pick returns Ok(None) with zero changes.
    *f.wallpaper.next_pick.lock().unwrap() = Some(Ok(None));
    assert_eq!(
        with_timeout(f.service.pick_wallpaper(&sid)).await.unwrap(),
        None
    );

    // Pick custom wallpaper and apply it.
    *f.wallpaper.next_pick.lock().unwrap() = Some(Ok(Some(PickedWallpaper {
        token: "wp-tok-1".to_owned(),
        display_name: "Mountain".to_owned(),
    })));
    let picked = with_timeout(f.service.pick_wallpaper(&sid))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceWallpaper,
            PreferenceValue::Wallpaper(WallpaperSelection::Custom {
                token: picked.token.clone(),
                display_name: picked.display_name.clone(),
            }),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );

    // Replace with Default -> old custom token is discarded.
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceWallpaper,
            PreferenceValue::Wallpaper(WallpaperSelection::Default),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert_eq!(
        f.wallpaper.discarded.lock().unwrap().as_slice(),
        ["wp-tok-1"]
    );

    // Invalid traversal token rejected.
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceWallpaper,
            PreferenceValue::Wallpaper(WallpaperSelection::Custom {
                token: "../escape".to_owned(),
                display_name: "Bad".to_owned(),
            }),
        ))
        .await,
        Err(DomainError::InvalidInput)
    );

    // Missing custom token on get() falls back to Default and reports recovered_keys.
    f.wallpaper
        .tokens
        .lock()
        .unwrap()
        .insert("wp-tok-2".to_owned(), "Temp".to_owned());
    with_timeout(f.service.update(
        &sid,
        PreferenceKey::AppearanceWallpaper,
        PreferenceValue::Wallpaper(WallpaperSelection::Custom {
            token: "wp-tok-2".to_owned(),
            display_name: "Temp".to_owned(),
        }),
    ))
    .await
    .unwrap();
    f.wallpaper.tokens.lock().unwrap().remove("wp-tok-2");

    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    assert!(
        snap.recovered_keys
            .contains(&PreferenceKey::AppearanceWallpaper)
    );
    let wp = snap
        .entries
        .iter()
        .find(|e| e.key == PreferenceKey::AppearanceWallpaper)
        .unwrap();
    assert_eq!(
        wp.value,
        PreferenceValue::Wallpaper(WallpaperSelection::Default)
    );
}

#[tokio::test]
async fn wallpaper_update_rejects_unknown_token_and_never_discards_existing_token_on_failure() {
    use std::sync::atomic::Ordering;

    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // Unknown token is rejected with InvalidInput before touching store.
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceWallpaper,
            PreferenceValue::Wallpaper(WallpaperSelection::Custom {
                token: "unknown-token".to_owned(),
                display_name: "Ghost".to_owned(),
            }),
        ))
        .await,
        Err(DomainError::InvalidInput)
    );

    // Save a valid custom token, then fail a re-save of the same token.
    f.wallpaper
        .tokens
        .lock()
        .unwrap()
        .insert("wp-keep".to_owned(), "Keep".to_owned());
    let sel = WallpaperSelection::Custom {
        token: "wp-keep".to_owned(),
        display_name: "Keep".to_owned(),
    };
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceWallpaper,
            PreferenceValue::Wallpaper(sel.clone()),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );

    f.store.fail_put.store(true, Ordering::Relaxed);
    let res = with_timeout(f.service.update(
        &sid,
        PreferenceKey::AppearanceWallpaper,
        PreferenceValue::Wallpaper(sel),
    ))
    .await
    .unwrap();
    assert_eq!(res, SettingsApplyStatus::StorageFailed);
    assert!(f.wallpaper.tokens.lock().unwrap().contains_key("wp-keep"));
    assert!(
        !f.wallpaper
            .discarded
            .lock()
            .unwrap()
            .contains(&"wp-keep".to_owned())
    );
}

#[tokio::test]
async fn lc112_the_session_is_fenced_before_and_after_the_read() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // 1. Stale session before the read: source and store are never touched.
    assert_eq!(
        with_timeout(
            f.service
                .wallpaper_from_entry("stale-session", "entry-1", 1024)
        )
        .await,
        Err(DomainError::SessionChanged)
    );
    assert!(f.wallpaper_source.calls.lock().unwrap().is_empty());
    assert!(f.wallpaper.imported_bytes.lock().unwrap().is_empty());

    // 2. Session logged out while the image read is in flight: result is
    // refused and nothing is imported into the wallpaper store.
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *f.wallpaper_source.gate.lock().unwrap() = Some(ReadGate {
        entered: entered_tx,
        release: release_rx,
    });
    *f.wallpaper_source.next_image.lock().unwrap() = Some(Ok(WallpaperImage {
        bytes: b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec(),
        display_name: "late.png".to_owned(),
    }));
    let read_fut = f.service.wallpaper_from_entry(&sid, "entry-late", 1024);
    let switch_fut = async {
        entered_rx.await.unwrap();
        with_timeout(f.session.logout(LogoutInput {
            expected_session_id: Some(sid.clone()),
            attempt_id: None,
            retry_revision: None,
        }))
        .await
        .unwrap();
        let _ = release_tx.send(());
    };
    let (result, ()) = with_timeout(async { tokio::join!(read_fut, switch_fut) }).await;
    assert_eq!(result, Err(DomainError::SessionChanged));
    assert_eq!(f.wallpaper_source.calls.lock().unwrap().len(), 1);
    assert!(f.wallpaper.imported_bytes.lock().unwrap().is_empty());

    // 3. Unchanged session before and after the read: source is called with
    // the committed account and the image is imported.
    let sid2 = f.login("synthetic-b").await;
    let valid_png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    *f.wallpaper_source.next_image.lock().unwrap() = Some(Ok(WallpaperImage {
        bytes: valid_png.clone(),
        display_name: "ok.png".to_owned(),
    }));
    let picked = with_timeout(f.service.wallpaper_from_entry(&sid2, "entry-ok", 4096))
        .await
        .unwrap();
    assert_eq!(picked.display_name, "ok.png");
    assert_eq!(
        f.wallpaper_source.calls.lock().unwrap().last().unwrap(),
        &("synthetic-b".to_owned(), "entry-ok".to_owned(), 4096)
    );
    assert_eq!(
        f.wallpaper.imported_bytes.lock().unwrap().as_slice(),
        &[(valid_png.len(), "ok.png".to_owned())]
    );
}
