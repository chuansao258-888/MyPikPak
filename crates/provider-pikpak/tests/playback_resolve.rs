#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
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

struct MutableClock(Arc<std::sync::atomic::AtomicU64>);
impl mypikpak_provider_pikpak::auth::ClockSec for MutableClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

fn base64url_encode_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        let b1 = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
        let b2 = if i + 2 < bytes.len() { bytes[i + 2] } else { 0 };
        let triple = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < bytes.len() {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        }
        if i + 2 < bytes.len() {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        }
        i += 3;
    }
    out
}

fn make_jwt_with_exp(exp: u64) -> String {
    let header = base64url_encode_no_pad(br#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = base64url_encode_no_pad(format!(r#"{{"exp":{exp}}}"#).as_bytes());
    format!("{header}.{payload}.sig")
}

#[test]
fn jwt_exp_earlier_than_link_expire_wins() {
    use mypikpak_domain::drive::EntryCategory;
    use mypikpak_provider_pikpak::wire::decode_media;

    // 2030-01-01T00:00:00Z = 1_893_456_000 s; JWT exp is 12h earlier (1_893_412_800).
    let token = make_jwt_with_exp(1_893_412_800);
    let body = json!({
        "medias": [{
            "media_id": "orig",
            "is_origin": true,
            "link": {
                "url": "https://media.invalid/v",
                "token": token,
                "expire": "2030-01-01T00:00:00Z"
            }
        }]
    });
    let (_, links) = decode_media(&body, EntryCategory::Video).unwrap();
    assert_eq!(links[0].expires_at_secs, Some(1_893_412_800));
    let debug = format!("{:?}", links[0]);
    assert!(!debug.contains(&token));
}

#[test]
fn malformed_jwt_token_falls_back_to_link_expire() {
    use mypikpak_domain::drive::EntryCategory;
    use mypikpak_provider_pikpak::wire::decode_media;

    let body = json!({
        "medias": [{
            "media_id": "orig",
            "is_origin": true,
            "link": {
                "url": "https://media.invalid/v",
                "token": "not-a-valid-jwt.!!!",
                "expire": "2030-01-01T00:00:00Z"
            }
        }]
    });
    let (_, links) = decode_media(&body, EntryCategory::Video).unwrap();
    assert_eq!(links[0].expires_at_secs, Some(1_893_456_000));
}

#[tokio::test]
async fn near_expiry_grant_is_rejected_and_refreshed_via_med03() {
    use std::sync::atomic::AtomicU64;

    let clock_val = Arc::new(AtomicU64::new(1_000));
    let counter = Arc::new(AtomicUsize::new(0));
    let token_source = {
        let counter = counter.clone();
        Arc::new(move || Some(format!("h{}", counter.fetch_add(1, Ordering::Relaxed))))
    };

    // First grant expires at 1_200 (JWT exp earlier than 2099 link.expire).
    let first_body = json!({
        "id": "media-1",
        "name": "x.mp4",
        "kind": "drive#file",
        "mime_type": "video/mp4",
        "medias": [{
            "media_id": "orig",
            "is_origin": true,
            "link": {
                "url": "https://media.invalid/v1",
                "token": make_jwt_with_exp(1_200),
                "expire": "2099-01-01T00:00:00Z"
            }
        }]
    });
    let second_body = json!({
        "id": "media-1",
        "name": "x.mp4",
        "kind": "drive#file",
        "mime_type": "video/mp4",
        "medias": [{
            "media_id": "orig",
            "is_origin": true,
            "link": {
                "url": "https://media.invalid/v2",
                "token": make_jwt_with_exp(2_000),
                "expire": "2099-01-01T00:00:00Z"
            }
        }]
    });
    let script = Script::new(vec![
        media_step_body("media-1", vec![("usage", "ALL")], first_body),
        media_step_body("media-1", vec![("usage", "ALL")], second_body),
    ]);
    let p = PikPakPlayback::with_sleeper_token_and_clock(
        script.clone(),
        ZeroSleeper,
        token_source,
        Arc::new(MutableClock(clock_val.clone())),
    );
    let h1 = p
        .refresh("a", &EntryId("media-1".into()), "orig")
        .await
        .unwrap();
    // At t = 1_139 (61 s before exp 1_200), grant is still valid.
    clock_val.store(1_139, Ordering::Relaxed);
    assert_eq!(
        p.resolve_grant("a", &h1).unwrap().expose(),
        "https://media.invalid/v1"
    );
    assert_eq!(
        p.refresh_if_expired("a", &h1).await.unwrap().expose(),
        h1.expose()
    );

    // At t = 1_140 (60 s before exp 1_200), grant counts as expired and refreshes via MED-03.
    clock_val.store(1_140, Ordering::Relaxed);
    assert_eq!(
        p.resolve_grant("a", &h1),
        Err(DomainError::TransferSourceExpired)
    );
    let h2 = p.refresh_if_expired("a", &h1).await.unwrap();
    assert_ne!(h2.expose(), h1.expose());
    assert_eq!(
        p.resolve_grant("a", &h2).unwrap().expose(),
        "https://media.invalid/v2"
    );
    script.done();
}

#[tokio::test]
async fn sai_r5_a_sound_link_leaves_the_grant_of_the_player() {
    let script = Script::new(vec![
        media_step(vec![("usage", "ALL")]),
        media_step(vec![("usage", "ALL")]),
    ]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("player".into())),
    );
    let entry = EntryId("media-1".into());
    let grant = p.refresh("a", &entry, "orig").await.unwrap();
    let sound = p.sound_link("a", &entry).await.unwrap();
    assert_eq!(p.resolve_grant("a", &grant).unwrap().expose(), sound.url);
    assert!(!format!("{sound:?}").contains(&sound.url));
    script.done();
}

#[tokio::test]
async fn sai_r5_a_sound_link_takes_the_smallest_variant() {
    for (medias, expected) in [
        (
            json!([{"media_id":"o","is_origin":true,"link":{"url":"https://o.invalid"}},{"media_id":"7","video":{"height":720},"link":{"url":"https://7.invalid"}},{"media_id":"4","video":{"height":480},"link":{"url":"https://4.invalid"}}]),
            "https://4.invalid",
        ),
        (
            json!([{"media_id":"o","is_origin":true,"link":{"url":"https://o.invalid"}},{"media_id":"7","video":{"height":720},"link":{"url":"https://7.invalid"}}]),
            "https://7.invalid",
        ),
        (
            json!([{"media_id":"o","is_origin":true,"link":{"url":"https://o.invalid"}}]),
            "https://o.invalid",
        ),
    ] {
        let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4","medias":medias});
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
            p.sound_link("a", &EntryId("media-1".into()))
                .await
                .unwrap()
                .url,
            expected
        );
        script.done();
    }
}
