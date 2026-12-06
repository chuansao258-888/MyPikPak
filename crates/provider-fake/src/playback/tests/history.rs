use std::time::Duration;

use mypikpak_core::playback::PlayHistoryRemote;

use crate::playback::{FakePlayback, PlaybackScenario};

#[tokio::test]
async fn hs_08_fake_history_keeps_one_newest_event_per_video() {
    let fake = FakePlayback::new(PlaybackScenario::ImageOk);
    assert!(
        tokio::time::timeout(Duration::from_secs(10), fake.list_play(None))
            .await
            .expect("bounded list")
            .unwrap()
            .events
            .is_empty()
    );
    tokio::time::timeout(
        Duration::from_secs(10),
        fake.report_play("demo-video", 60, 10),
    )
    .await
    .expect("bounded report")
    .unwrap();
    let first = tokio::time::timeout(Duration::from_secs(10), fake.list_play(None))
        .await
        .expect("bounded read")
        .unwrap()
        .events;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].play_seconds, 10);
    tokio::time::timeout(
        Duration::from_secs(10),
        fake.report_play("demo-video", 60, 25),
    )
    .await
    .expect("bounded replacement")
    .unwrap();
    let updated = tokio::time::timeout(Duration::from_secs(10), fake.list_play(None))
        .await
        .expect("bounded read")
        .unwrap()
        .events;
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].play_seconds, 25);
    tokio::time::timeout(
        Duration::from_secs(10),
        fake.delete_play(&[updated[0].event_id.clone()]),
    )
    .await
    .expect("bounded delete")
    .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(10), fake.list_play(None))
            .await
            .expect("bounded read")
            .unwrap()
            .events
            .is_empty()
    );
    tokio::time::timeout(
        Duration::from_secs(10),
        fake.report_play("demo-video", 60, 20),
    )
    .await
    .expect("bounded report")
    .unwrap();
    tokio::time::timeout(Duration::from_secs(10), fake.clear_play())
        .await
        .expect("bounded clear")
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(10), fake.list_play(None))
            .await
            .expect("bounded read")
            .unwrap()
            .events
            .is_empty()
    );
}
