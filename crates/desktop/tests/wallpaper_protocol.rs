use std::sync::{Arc, Mutex};

use mypikpak_core::settings::WallpaperStore;
use mypikpak_desktop::{
    extract_wallpaper_token,
    platform::{credentials::FakeCredentialStore, wallpaper::WindowsWallpaperStore},
    wallpaper_http_response,
    wiring::{AppState, SearchAssembly, SettingsAssembly, settings::InMemoryPreferenceStore},
};

#[test]
fn wallpaper_store_validates_format_magic_size_and_protocol_rejects_traversal() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("app-data");

        let png_src = dir.path().join("valid.png");
        std::fs::write(&png_src, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();

        let webp_src = dir.path().join("valid.webp");
        std::fs::write(&webp_src, b"RIFF\x24\x00\x00\x00WEBPVP8 ").unwrap();

        let bad_magic = dir.path().join("fake.png");
        std::fs::write(&bad_magic, b"NOT_A_PNG_FILE").unwrap();

        let bad_ext = dir.path().join("bad.bmp");
        std::fs::write(&bad_ext, b"BM123456").unwrap();

        let oversized = dir.path().join("huge.jpg");
        {
            let file = std::fs::File::create(&oversized).unwrap();
            file.set_len(20 * 1024 * 1024 + 1).unwrap();
        }

        let next_pick = Arc::new(Mutex::new(Some(png_src.clone())));
        let next_pick_clone = next_pick.clone();
        let store = Arc::new(WindowsWallpaperStore::new(
            data_dir.clone(),
            Arc::new(move || {
                let path = next_pick_clone.lock().unwrap().take();
                Box::pin(async move { Ok(path) })
            }),
        ));

        // Valid PNG import succeeds.
        let picked = store.import_picked().await.unwrap().unwrap();
        assert_eq!(picked.display_name, "valid.png");
        assert!(store.resolve(&picked.token).await.unwrap().is_some());

        // Invalid magic, extension, and >20MB are rejected without leaving temp files.
        assert!(store.import_from_path(&bad_magic).is_err());
        assert!(store.import_from_path(&bad_ext).is_err());
        assert!(store.import_from_path(&oversized).is_err());
        let leftover_temps: Vec<_> = std::fs::read_dir(data_dir.join("wallpapers"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp-"))
            .collect();
        assert!(leftover_temps.is_empty());

        // WebP import succeeds with image/webp MIME.
        let picked_webp = store.import_from_path(&webp_src).unwrap();

        // Protocol helper tests against AppState.
        let state = AppState::with_settings_services(
            "wallpaper-proto-test".into(),
            Arc::new(FakeCredentialStore::default()),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(InMemoryPreferenceStore::default()),
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                notifications: None,
                wallpaper: Some(store.clone()),
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            Some(store.clone()),
            None,
        )
        .unwrap();

        let png_uri: tauri::http::Uri = format!("mypikpak-wallpaper://localhost/{}", picked.token)
            .parse()
            .unwrap();
        let resp = wallpaper_http_response(&state, &png_uri);
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers().get("Content-Type").unwrap(), "image/png");

        // Windows WebView2 origin form (http://mypikpak-wallpaper.localhost/<token>) also resolves.
        let win_uri: tauri::http::Uri =
            format!("http://mypikpak-wallpaper.localhost/{}", picked.token)
                .parse()
                .unwrap();
        let win_resp = wallpaper_http_response(&state, &win_uri);
        assert_eq!(win_resp.status(), 200);
        assert_eq!(win_resp.headers().get("Content-Type").unwrap(), "image/png");

        // Bare scheme without localhost or wrong host is rejected.
        assert!(
            extract_wallpaper_token(
                &format!("mypikpak-wallpaper://{}", picked.token)
                    .parse()
                    .unwrap()
            )
            .is_none()
        );
        assert!(
            extract_wallpaper_token(
                &format!("http://other.localhost/{}", picked.token)
                    .parse()
                    .unwrap()
            )
            .is_none()
        );

        let webp_uri: tauri::http::Uri =
            format!("mypikpak-wallpaper://localhost/{}", picked_webp.token)
                .parse()
                .unwrap();
        let resp = wallpaper_http_response(&state, &webp_uri);
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers().get("Content-Type").unwrap(), "image/webp");

        // Traversal and absolute paths are rejected.
        for bad in [
            "mypikpak-wallpaper://localhost/../secret",
            "mypikpak-wallpaper://localhost/C:/Windows/win.ini",
            "mypikpak-wallpaper://localhost/unknown-token",
        ] {
            let uri: tauri::http::Uri = bad.parse().unwrap();
            let resp = wallpaper_http_response(&state, &uri);
            assert!(resp.status() == 400 || resp.status() == 404);
        }
        assert!(
            extract_wallpaper_token(&"mypikpak-wallpaper://localhost/a..b".parse().unwrap())
                .is_none()
        );

        // Discard expires token.
        store.discard(&picked.token).await.unwrap();
        let resp = wallpaper_http_response(&state, &png_uri);
        assert_eq!(resp.status(), 404);

        // Replacing an uncommitted pick deletes the superseded file, and prune_unreferenced cleans orphans.
        *next_pick.lock().unwrap() = Some(png_src.clone());
        let first_uncommitted = store.import_picked().await.unwrap().unwrap();
        assert!(
            store
                .resolve(&first_uncommitted.token)
                .await
                .unwrap()
                .is_some()
        );
        *next_pick.lock().unwrap() = Some(webp_src.clone());
        let second_uncommitted = store.import_picked().await.unwrap().unwrap();
        assert!(
            store
                .resolve(&first_uncommitted.token)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .resolve(&second_uncommitted.token)
                .await
                .unwrap()
                .is_some()
        );

        // Uncommitted pick in progress is kept by prune_unreferenced; 64-hex orphan is removed;
        // non-token alphanumeric names like holiday.png, foreign files, and .tmp-* behave as specified.
        let wp_dir = data_dir.join("wallpapers");
        let holiday_file = wp_dir.join("holiday.png");
        let orphan_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let orphan_file = wp_dir.join(format!("{orphan_hex}.png"));
        let tmp_file = wp_dir.join(".tmp-orphaned.png");
        let foreign_file = wp_dir.join("notes.txt");
        std::fs::write(&holiday_file, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        std::fs::write(&orphan_file, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        std::fs::write(&tmp_file, b"temp").unwrap();
        std::fs::write(&foreign_file, b"keep foreign").unwrap();

        store.prune_unreferenced(std::slice::from_ref(&picked_webp.token));
        assert!(
            store
                .resolve(&second_uncommitted.token)
                .await
                .unwrap()
                .is_some()
        );
        assert!(holiday_file.exists());
        assert!(!orphan_file.exists());
        assert!(!tmp_file.exists());
        assert!(foreign_file.exists());
        assert!(store.resolve(&picked_webp.token).await.unwrap().is_some());
    });
}
