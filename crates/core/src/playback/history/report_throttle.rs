use mypikpak_domain::playback::MediaCategory;

pub const REPORT_INTERVAL_MS: u64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayProgress {
    pub position_ms: u64,
    pub duration_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayReport {
    pub position_s: u64,
    pub duration_s: u64,
}

#[derive(Default)]
pub struct ReportThrottle {
    last_sent_ms: Option<u64>,
    pending: Option<PlayReport>,
}

impl ReportThrottle {
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn remaining_ms(&self, now_ms: u64) -> Option<u64> {
        let last = self.last_sent_ms?;
        self.pending?;
        Some(REPORT_INTERVAL_MS.saturating_sub(now_ms.saturating_sub(last)))
    }
    fn valid(category: MediaCategory, progress: PlayProgress) -> Option<PlayReport> {
        if category != MediaCategory::Video {
            return None;
        }
        let position_s =
            progress.position_ms / 1_000 + u64::from(progress.position_ms % 1_000 >= 500);
        let duration_s =
            progress.duration_ms / 1_000 + u64::from(progress.duration_ms % 1_000 >= 500);
        if position_s == 0 || duration_s == 0 {
            return None;
        }
        Some(PlayReport {
            position_s,
            duration_s,
        })
    }

    /// Observe a sample using the caller's monotonic timestamp. While inside
    /// the interval, replace the pending sample to provide trailing delivery.
    pub fn tick(
        &mut self,
        now_ms: u64,
        category: MediaCategory,
        progress: PlayProgress,
    ) -> Option<PlayReport> {
        let report = Self::valid(category, progress)?;
        if self.last_sent_ms.is_none() {
            self.pending = Some(report);
            self.last_sent_ms = Some(now_ms);
            return None;
        }
        if self
            .last_sent_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < REPORT_INTERVAL_MS)
        {
            self.pending = Some(report);
            return None;
        }
        self.pending = None;
        self.last_sent_ms = Some(now_ms);
        Some(report)
    }

    /// Timer callback for the trailing edge. Failure handling belongs to the
    /// caller; consuming a report never queues it again.
    pub fn due(&mut self, now_ms: u64) -> Option<PlayReport> {
        if !self
            .last_sent_ms
            .is_some_and(|last| now_ms.saturating_sub(last) >= REPORT_INTERVAL_MS)
        {
            return None;
        }
        let report = self.pending.take()?;
        self.last_sent_ms = Some(now_ms);
        Some(report)
    }

    /// Pause, step, or close sends the newest valid sample immediately.
    pub fn flush(
        &mut self,
        now_ms: u64,
        category: MediaCategory,
        progress: PlayProgress,
    ) -> Option<PlayReport> {
        let report = Self::valid(category, progress)?;
        self.pending = None;
        self.last_sent_ms = Some(now_ms);
        Some(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hs_02_report_throttled_5s_trailing() {
        let mut throttle = ReportThrottle::default();
        let video = MediaCategory::Video;
        assert_eq!(
            throttle.tick(
                0,
                video,
                PlayProgress {
                    position_ms: 1_200,
                    duration_ms: 30_000
                }
            ),
            None
        );
        assert_eq!(
            throttle.tick(
                2_000,
                video,
                PlayProgress {
                    position_ms: 2_400,
                    duration_ms: 30_000
                }
            ),
            None
        );
        assert_eq!(
            throttle.tick(
                4_000,
                video,
                PlayProgress {
                    position_ms: 4_400,
                    duration_ms: 30_000
                }
            ),
            None
        );
        assert_eq!(throttle.due(4_999), None);
        assert_eq!(
            throttle.due(5_000),
            Some(PlayReport {
                position_s: 4,
                duration_s: 30
            })
        );
    }

    #[test]
    fn hs_02_sub_second_position_is_not_reported() {
        let mut throttle = ReportThrottle::default();
        let video = MediaCategory::Video;
        assert_eq!(
            throttle.tick(
                0,
                video,
                PlayProgress {
                    position_ms: 400,
                    duration_ms: 30_000,
                }
            ),
            None
        );
        assert!(!throttle.has_pending());
        assert_eq!(
            throttle.flush(
                1_000,
                video,
                PlayProgress {
                    position_ms: 600,
                    duration_ms: 30_000,
                }
            ),
            Some(PlayReport {
                position_s: 1,
                duration_s: 30,
            })
        );
        assert_eq!(
            throttle.flush(
                2_000,
                video,
                PlayProgress {
                    position_ms: 600,
                    duration_ms: 400,
                }
            ),
            None
        );
        assert_eq!(
            throttle.flush(
                3_000,
                video,
                PlayProgress {
                    position_ms: 600,
                    duration_ms: 600,
                }
            ),
            Some(PlayReport {
                position_s: 1,
                duration_s: 1,
            })
        );
    }

    #[test]
    fn hs_02_flush_on_pause_step_close() {
        for now in [2_000, 3_000, 4_000] {
            let mut throttle = ReportThrottle::default();
            throttle.tick(
                0,
                MediaCategory::Video,
                PlayProgress {
                    position_ms: 1_000,
                    duration_ms: 20_000,
                },
            );
            assert_eq!(
                throttle.flush(
                    now,
                    MediaCategory::Video,
                    PlayProgress {
                        position_ms: 3_900,
                        duration_ms: 20_000
                    }
                ),
                Some(PlayReport {
                    position_s: 4,
                    duration_s: 20
                })
            );
            assert_eq!(throttle.due(now + REPORT_INTERVAL_MS), None);
        }
    }

    #[test]
    fn hs_02_no_report_for_audio_image_or_zero() {
        let mut throttle = ReportThrottle::default();
        let progress = PlayProgress {
            position_ms: 1_000,
            duration_ms: 20_000,
        };
        assert_eq!(throttle.tick(0, MediaCategory::Audio, progress), None);
        assert_eq!(throttle.tick(0, MediaCategory::Image, progress), None);
        assert_eq!(
            throttle.tick(
                0,
                MediaCategory::Video,
                PlayProgress {
                    position_ms: 0,
                    duration_ms: 20_000
                }
            ),
            None
        );
        assert_eq!(
            throttle.tick(
                0,
                MediaCategory::Video,
                PlayProgress {
                    position_ms: 1_000,
                    duration_ms: 0
                }
            ),
            None
        );
    }
}
