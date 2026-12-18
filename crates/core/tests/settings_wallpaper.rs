#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod settings_common;

use mypikpak_core::settings::PickedWallpaper;
use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, PreferenceValue, SettingsApplyStatus, WallpaperSelection},
};
use settings_common::{SettingsFixture, with_timeout};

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
