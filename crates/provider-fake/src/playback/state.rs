use std::sync::atomic::{AtomicUsize, Ordering};

/// Exact call counters for every fake port method (M8A-21 / M8b).
#[derive(Default)]
pub struct PlaybackCounters {
    pub resolve: AtomicUsize,
    pub refresh: AtomicUsize,
    pub entry: AtomicUsize,
    pub siblings: AtomicUsize,
    pub play: AtomicUsize,
    pub pause: AtomicUsize,
    pub start: AtomicUsize,
    pub seek: AtomicUsize,
    pub set_rate: AtomicUsize,
    pub set_volume: AtomicUsize,
    pub select_track: AtomicUsize,
    pub load_subtitle: AtomicUsize,
    pub switch_variant: AtomicUsize,
    pub release: AtomicUsize,
    pub host_action: AtomicUsize,
    pub default_app: AtomicUsize,
    pub read_image: AtomicUsize,
    pub read_thumbnail: AtomicUsize,
    pub pick_subtitle: AtomicUsize,
    pub list_external: AtomicUsize,
    pub launch_external: AtomicUsize,
    pub content_id: AtomicUsize,
    pub server_subtitles: AtomicUsize,
    pub fetch_subtitle: AtomicUsize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub resolve: usize,
    pub refresh: usize,
    pub entry: usize,
    pub siblings: usize,
    pub play: usize,
    pub pause: usize,
    pub start: usize,
    pub seek: usize,
    pub set_rate: usize,
    pub set_volume: usize,
    pub select_track: usize,
    pub load_subtitle: usize,
    pub switch_variant: usize,
    pub release: usize,
    pub host_action: usize,
    pub default_app: usize,
    pub read_image: usize,
    pub read_thumbnail: usize,
    pub pick_subtitle: usize,
    pub list_external: usize,
    pub launch_external: usize,
    pub content_id: usize,
    pub server_subtitles: usize,
    pub fetch_subtitle: usize,
}

impl PlaybackCounters {
    pub fn snapshot(&self) -> Counts {
        Counts {
            resolve: self.resolve.load(Ordering::Relaxed),
            refresh: self.refresh.load(Ordering::Relaxed),
            entry: self.entry.load(Ordering::Relaxed),
            siblings: self.siblings.load(Ordering::Relaxed),
            play: self.play.load(Ordering::Relaxed),
            pause: self.pause.load(Ordering::Relaxed),
            start: self.start.load(Ordering::Relaxed),
            seek: self.seek.load(Ordering::Relaxed),
            set_rate: self.set_rate.load(Ordering::Relaxed),
            set_volume: self.set_volume.load(Ordering::Relaxed),
            select_track: self.select_track.load(Ordering::Relaxed),
            load_subtitle: self.load_subtitle.load(Ordering::Relaxed),
            switch_variant: self.switch_variant.load(Ordering::Relaxed),
            release: self.release.load(Ordering::Relaxed),
            host_action: self.host_action.load(Ordering::Relaxed),
            default_app: self.default_app.load(Ordering::Relaxed),
            read_image: self.read_image.load(Ordering::Relaxed),
            read_thumbnail: self.read_thumbnail.load(Ordering::Relaxed),
            pick_subtitle: self.pick_subtitle.load(Ordering::Relaxed),
            list_external: self.list_external.load(Ordering::Relaxed),
            launch_external: self.launch_external.load(Ordering::Relaxed),
            content_id: self.content_id.load(Ordering::Relaxed),
            server_subtitles: self.server_subtitles.load(Ordering::Relaxed),
            fetch_subtitle: self.fetch_subtitle.load(Ordering::Relaxed),
        }
    }
}
