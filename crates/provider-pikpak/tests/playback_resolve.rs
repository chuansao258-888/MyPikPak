mod common;

use common::p6::*;
use mypikpak_core::playback::PlaybackRemote;
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, StreamGrant, VariantLabel},
};
use mypikpak_provider_pikpak::{GRANT_MAP_CAP, PikPakPlayback};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn resolve_maps_visible_variants() {
    let script = Script::new(vec![media_step(vec![("usage", "ALL")])]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("h".into())),
    );
    let d = p.resolve("a", &EntryId("media-1".into())).await.unwrap();
    assert_eq!(
        d.variants.iter().map(|v| v.label).collect::<Vec<_>>(),
        vec![VariantLabel::Original, VariantLabel::P720]
    );
    assert_eq!(
        d.variants
            .iter()
            .map(|v| v.variant_id.as_str())
            .collect::<Vec<_>>(),
        vec!["orig", "720"]
    );
    assert_eq!(
        d.variants.iter().map(|v| v.selectable).collect::<Vec<_>>(),
        vec![true, false]
    );
    script.done();
}
#[tokio::test]
async fn resolve_drops_unknown_resolutions() {
    let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4","medias":[{"media_id":"x","video":{"height":144},"link":{"url":"https://x.invalid"}},{"media_id":"ok","is_origin":true,"link":{"url":"https://ok.invalid"}}]});
    let script = Script::new(vec![media_step_body(
        "media-1",
        vec![("usage", "ALL")],
        body,
    )]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("h".into())),
    );
    assert_eq!(
        p.resolve("a", &EntryId("media-1".into()))
            .await
            .unwrap()
            .variants
            .len(),
        1
    );
    script.done();
}
#[tokio::test]
async fn resolve_marks_quota_and_vip_variants_unselectable() {
    let cases = [
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (false, false, true),
    ];
    for (quota, vip, selectable) in cases {
        let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4","medias":[{"media_id":"x","is_origin":true,"need_more_quota":quota,"vip_types":if vip { json!(["vip"]) } else { json!([]) },"link":{"url":"https://x.invalid"}}]});
        let script = Script::new(vec![
            media_step_body("media-1", vec![("usage", "ALL")], body.clone()),
            media_step_body("media-1", vec![("usage", "ALL")], body.clone()),
            media_step_body("media-1", vec![("usage", "ALL")], body),
        ]);
        let token = Arc::new(|| Some("h".into()));
        let p = PikPakPlayback::with_sleeper_and_token_source(script.clone(), ZeroSleeper, token);
        assert_eq!(
            p.resolve("a", &EntryId("media-1".into()))
                .await
                .unwrap()
                .variants[0]
                .selectable,
            selectable
        );
        let refreshed = p.refresh("a", &EntryId("media-1".into()), "x").await;
        assert_eq!(refreshed.is_ok(), selectable);
        assert!(
            p.refresh("a", &EntryId("media-1".into()), "unknown")
                .await
                .is_err()
        );
        if !selectable {
            assert!(p.resolve_grant("a", &StreamGrant::new("h".into())).is_err());
        }
        script.done();
    }
}
#[tokio::test]
async fn resolve_duration_sources() {
    let cases = vec![
        (
            json!({"medias":[{"media_id":"x","is_origin":true,"link":{"url":"https://x.invalid"},"video":{"duration":"12"}},{"media_id":"y","link":{"url":"https://y.invalid"},"video":{"duration":9}}]}),
            12_000,
        ),
        (
            json!({"medias":[{"media_id":"x","is_origin":false,"link":{"url":"https://x.invalid"}},{"media_id":"y","link":{"url":"https://y.invalid"},"video":{"duration":8,"height":720}}]}),
            8_000,
        ),
        (
            json!({"params":{"duration":"6"},"medias":[{"media_id":"x","is_origin":true,"link":{"url":"https://x.invalid"}}]}),
            6_000,
        ),
        (
            json!({"medias":[{"media_id":"x","is_origin":true,"link":{"url":"https://x.invalid"}}]}),
            0,
        ),
        (
            json!({"medias":[{"media_id":"x","is_origin":true,"link":{"url":"https://x.invalid"},"video":{"duration":"5"}}]}),
            5_000,
        ),
        (
            json!({"medias":[{"media_id":"x","is_origin":true,"link":{"url":"https://x.invalid"},"video":{"duration":4}}]}),
            4_000,
        ),
    ];
    for (medias, expected) in cases {
        let mut body =
            json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4"});
        body["medias"] = medias["medias"].clone();
        if let Some(params) = medias.get("params") {
            body["params"] = params.clone();
        }
        let script = Script::new(vec![media_step_body(
            "media-1",
            vec![("usage", "ALL")],
            body,
        )]);
        let p = PikPakPlayback::with_sleeper_and_token_source(
            script.clone(),
            ZeroSleeper,
            Arc::new(|| Some("h".into())),
        );
        assert_eq!(
            p.resolve("a", &EntryId("media-1".into()))
                .await
                .unwrap()
                .duration_ms,
            expected
        );
        script.done();
    }
}
#[tokio::test]
async fn resolve_image_has_no_variants() {
    let body = json!({"id":"media-1","name":"x.png","kind":"drive#file","mime_type":"image/png"});
    let script = Script::new(vec![media_step_body(
        "media-1",
        vec![("usage", "ALL")],
        body,
    )]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("h".into())),
    );
    assert!(
        p.resolve("a", &EntryId("media-1".into()))
            .await
            .unwrap()
            .variants
            .is_empty()
    );
    script.done();
}
#[tokio::test]
async fn resolve_missing_entry_is_not_found() {
    let mut s = vec![media_step_for("missing", vec![("usage", "ALL")])];
    s[0].status = 404;
    let script = Script::new(s);
    assert_eq!(
        PikPakPlayback::with_sleeper_and_token_source(
            script.clone(),
            ZeroSleeper,
            Arc::new(|| None)
        )
        .resolve("a", &EntryId("missing".into()))
        .await,
        Err(DomainError::DriveNotFound)
    );
    script.done();
}
#[tokio::test]
async fn resolve_without_links_is_media_unavailable() {
    let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4","medias":[{"media_id":"x","is_origin":true,"link":{}}]});
    let script = Script::new(vec![media_step_body(
        "media-1",
        vec![("usage", "ALL")],
        body,
    )]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("h".into())),
    );
    assert_eq!(
        p.resolve("a", &EntryId("media-1".into())).await,
        Err(DomainError::SourceUnreadable)
    );
    script.done();
}
#[tokio::test]
async fn resolve_rejects_non_https_links() {
    let cases = [
        (Some("http://cdn.invalid/x"), false),
        (Some("https://user:pass@cdn.invalid/x"), false),
        (Some(""), false),
        (None, false),
        (Some("HTTPS://cdn.invalid/x"), true),
    ];
    for (url, accepted) in cases {
        let link = url
            .map(|url| json!({"url": url}))
            .unwrap_or_else(|| json!({}));
        let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4","medias":[{"media_id":"x","is_origin":true,"link":link}]});
        let script = Script::new(vec![media_step_body(
            "media-1",
            vec![("usage", "ALL")],
            body,
        )]);
        let p = PikPakPlayback::with_sleeper_and_token_source(
            script.clone(),
            ZeroSleeper,
            Arc::new(|| Some("h".into())),
        );
        assert_eq!(
            p.resolve("a", &EntryId("media-1".into())).await.is_ok(),
            accepted
        );
        script.done();
    }
}
#[tokio::test]
async fn refresh_returns_a_handle_not_a_link() {
    let script = Script::new(vec![media_step(vec![("usage", "ALL")])]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("opaque-handle".into())),
    );
    let h = p
        .refresh("a", &EntryId("media-1".into()), "orig")
        .await
        .unwrap();
    assert_eq!(h.expose(), "opaque-handle");
    assert_ne!(h.expose(), "https://media.invalid/synthetic");
    assert!(!format!("{h:?}").contains("opaque-handle"));
    assert_eq!(
        p.resolve_grant("a", &h).unwrap().expose(),
        "https://media.invalid/synthetic"
    );
    script.done();
}
#[tokio::test]
async fn refresh_invalidates_the_previous_handle() {
    let counter = Arc::new(AtomicUsize::new(0));
    let token_source = {
        let counter = counter.clone();
        Arc::new(move || Some(format!("h{}", counter.fetch_add(1, Ordering::Relaxed))))
    };
    let script = Script::new(vec![
        media_step(vec![("usage", "ALL")]),
        media_step(vec![("usage", "ALL")]),
    ]);
    let p =
        PikPakPlayback::with_sleeper_and_token_source(script.clone(), ZeroSleeper, token_source);
    let a = p
        .refresh("a", &EntryId("media-1".into()), "orig")
        .await
        .unwrap();
    let b = p
        .refresh("a", &EntryId("media-1".into()), "orig")
        .await
        .unwrap();
    assert_ne!(a.expose(), b.expose());
    assert!(p.resolve_grant("a", &a).is_err());
    script.done();
}
#[tokio::test]
async fn grant_is_bound_to_the_account() {
    let script = Script::new(vec![media_step(vec![("usage", "ALL")])]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("h".into())),
    );
    let h = p
        .refresh("a", &EntryId("media-1".into()), "orig")
        .await
        .unwrap();
    assert!(p.resolve_grant("b", &h).is_err());
    assert_eq!(
        p.resolve_grant("a", &h).unwrap().expose(),
        "https://media.invalid/synthetic"
    );
    script.done();
}
#[tokio::test]
async fn refresh_keeps_other_entries_handles() {
    let counter = Arc::new(AtomicUsize::new(0));
    let token_source = {
        let counter = counter.clone();
        Arc::new(move || Some(format!("h{}", counter.fetch_add(1, Ordering::Relaxed))))
    };
    let script = Script::new(vec![
        media_step_for("entry-1", vec![("usage", "ALL")]),
        media_step_for("entry-2", vec![("usage", "ALL")]),
        media_step_for("entry-1", vec![("usage", "ALL")]),
    ]);
    let p =
        PikPakPlayback::with_sleeper_and_token_source(script.clone(), ZeroSleeper, token_source);
    let first = p
        .refresh("a", &EntryId("entry-1".into()), "orig")
        .await
        .unwrap();
    let other = p
        .refresh("a", &EntryId("entry-2".into()), "orig")
        .await
        .unwrap();
    let replacement = p
        .refresh("a", &EntryId("entry-1".into()), "orig")
        .await
        .unwrap();
    assert!(p.resolve_grant("a", &first).is_err());
    assert!(p.resolve_grant("a", &replacement).is_ok());
    assert!(p.resolve_grant("a", &other).is_ok());
    script.done();
}
#[tokio::test]
async fn refresh_keeps_other_accounts_handles() {
    let counter = Arc::new(AtomicUsize::new(0));
    let token_source = {
        let counter = counter.clone();
        Arc::new(move || Some(format!("h{}", counter.fetch_add(1, Ordering::Relaxed))))
    };
    let script = Script::new(vec![
        media_step(vec![("usage", "ALL")]),
        media_step(vec![("usage", "ALL")]),
    ]);
    let p =
        PikPakPlayback::with_sleeper_and_token_source(script.clone(), ZeroSleeper, token_source);
    let owner = p
        .refresh("a", &EntryId("media-1".into()), "orig")
        .await
        .unwrap();
    let other = p
        .refresh("b", &EntryId("media-1".into()), "orig")
        .await
        .unwrap();
    assert!(p.resolve_grant("a", &owner).is_ok());
    assert!(p.resolve_grant("b", &other).is_ok());
    script.done();
}
#[tokio::test]
async fn refresh_without_token_source_fails() {
    let script = Script::new(vec![media_step(vec![("usage", "ALL")])]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| None),
    );
    assert_eq!(
        p.refresh("a", &EntryId("media-1".into()), "orig").await,
        Err(DomainError::OutcomeUnknown)
    );
    script.done();
}
#[tokio::test]
async fn grant_map_is_bounded() {
    let steps = (0..=GRANT_MAP_CAP)
        .map(|_| media_step(vec![("usage", "ALL")]))
        .collect();
    let counter = Arc::new(AtomicUsize::new(0));
    let token_source = {
        let counter = counter.clone();
        Arc::new(move || Some(format!("h{}", counter.fetch_add(1, Ordering::Relaxed))))
    };
    let script = Script::new(steps);
    let p =
        PikPakPlayback::with_sleeper_and_token_source(script.clone(), ZeroSleeper, token_source);
    let mut first = None;
    let mut last = None;
    for index in 0..=GRANT_MAP_CAP {
        let account = format!("account-{index}");
        let handle = p
            .refresh(&account, &EntryId("media-1".into()), "orig")
            .await
            .unwrap();
        if index == 0 {
            first = Some((account.clone(), handle.clone()));
        }
        last = Some((account, handle));
    }
    let (first_account, first_handle) = first.unwrap();
    let (last_account, last_handle) = last.unwrap();
    assert!(p.resolve_grant(&first_account, &first_handle).is_err());
    assert!(p.resolve_grant(&last_account, &last_handle).is_ok());
    script.done();
}
