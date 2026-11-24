#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UploadScenario {
    InstantHit,
    InstantMissWhole,
    InstantMissParts,
    PartFailOnce,
    CheckpointRejected,
    SourceChangedBeforePart,
    LostReceiptInstant,
    LostReceiptFinal,
    ReconcileConfirmed,
    ReconcileUnknown,
    #[default]
    Normal,
}

impl UploadScenario {
    pub fn parse(value: &str) -> Self {
        match value {
            "instant-hit" => Self::InstantHit,
            "instant-miss-whole" => Self::InstantMissWhole,
            "instant-miss-parts" => Self::InstantMissParts,
            "part-fail-once" => Self::PartFailOnce,
            "checkpoint-rejected" => Self::CheckpointRejected,
            "source-changed" => Self::SourceChangedBeforePart,
            "lost-receipt-instant" => Self::LostReceiptInstant,
            "lost-receipt-final" => Self::LostReceiptFinal,
            "reconcile-confirmed" => Self::ReconcileConfirmed,
            "reconcile-unknown" => Self::ReconcileUnknown,
            _ => Self::Normal,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::InstantHit => "instant-hit",
            Self::InstantMissWhole => "instant-miss-whole",
            Self::InstantMissParts => "instant-miss-parts",
            Self::PartFailOnce => "part-fail-once",
            Self::CheckpointRejected => "checkpoint-rejected",
            Self::SourceChangedBeforePart => "source-changed",
            Self::LostReceiptInstant => "lost-receipt-instant",
            Self::LostReceiptFinal => "lost-receipt-final",
            Self::ReconcileConfirmed => "reconcile-confirmed",
            Self::ReconcileUnknown => "reconcile-unknown",
            Self::Normal => "normal",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TransferScenario {
    #[default]
    Normal,
    LinkExpiredOnce,
    MidStreamFailOnce,
    Slow,
    RateLimitedOnce,
    RangeMismatch,
    RangeUnsupported,
    SegmentFailOnce,
    FolderPartial,
    Empty,
}
