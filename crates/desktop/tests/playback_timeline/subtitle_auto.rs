use super::*;
use tokio::time::timeout;

async fn first_frame(subtitle_auto: bool) -> i64 {
    let stack = Arc::new(Stack::build_with_pump("subtitle", subtitle_auto).await);
    playback_timeline_reset();
    let opened = stack.opened().await;
    let request = playback_switch_start("viewer-1");
    stack.spawn_step(&opened.key).await.unwrap().unwrap();
    playback_switch_return("viewer-1", request);
    stack.api.push_event(1, QueuedEvent::PlaybackRestart);
    wait_until_async("switch first frame", || has_mark(request, "first_frame")).await;
    if subtitle_auto {
        wait_until_async("subtitle work finished", || {
            has_mark(request, "subtitle_auto_done")
        })
        .await;
    }
    let marks = switch_lines(request);
    let frame = marks
        .iter()
        .find(|line| mark_of(line) == "first_frame")
        .unwrap();
    if subtitle_auto {
        let done = marks
            .iter()
            .find(|line| mark_of(line) == "subtitle_auto_done")
            .unwrap();
        assert!(t_ms_of(frame) < t_ms_of(done), "{marks:?}");
    }
    stack.svc.close_window("viewer-1").await;
    t_ms_of(frame)
}

#[test]
fn vwr_b19_first_frame_no_regress() {
    let _serial = super::super::timeline_lock();
    block(async {
        let mut baseline = [0; 5];
        let mut automatic = [0; 5];
        for (base, auto) in baseline.iter_mut().zip(&mut automatic) {
            *base = timeout(Duration::from_secs(6), first_frame(false))
                .await
                .unwrap();
            *auto = timeout(Duration::from_secs(6), first_frame(true))
                .await
                .unwrap();
        }
        baseline.sort();
        automatic.sort();
        println!(
            "vwr_b19_first_frame_no_regress baseline_ms={baseline:?} auto_ms={automatic:?} best_baseline_ms={} best_auto_ms={} p50_delta_ms={}",
            baseline[0],
            automatic[0],
            automatic[2] - baseline[2]
        );
        assert!(automatic[2] <= baseline[2] + 5);
    });
}
