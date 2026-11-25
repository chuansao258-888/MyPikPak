use std::sync::atomic::{AtomicUsize, Ordering};

/// Exact call counters for every fake port method (M8A-21).
#[derive(Default)]
pub struct PlaybackCounters {
    pub resolve: AtomicUsize,
    pub refresh: AtomicUsize,
    pub entry: AtomicUsize,
    pub siblings: AtomicUsize,
    pub play: AtomicUsize,
    pub pause: AtomicUsize,
    pub start: AtomicUsize,
    pub release: AtomicUsize,
    pub host_action: AtomicUsize,
    pub default_app: AtomicUsize,
    pub read_image: AtomicUsize,
    pub read_thumbnail: AtomicUsize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub resolve: usize,
    pub refresh: usize,
    pub entry: usize,
    pub siblings: usize,
    pub play: usize,
    pub pause: usize,
    pub start: usize,
    pub release: usize,
    pub host_action: usize,
    pub default_app: usize,
    pub read_image: usize,
    pub read_thumbnail: usize,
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
            release: self.release.load(Ordering::Relaxed),
            host_action: self.host_action.load(Ordering::Relaxed),
            default_app: self.default_app.load(Ordering::Relaxed),
            read_image: self.read_image.load(Ordering::Relaxed),
            read_thumbnail: self.read_thumbnail.load(Ordering::Relaxed),
        }
    }
}
