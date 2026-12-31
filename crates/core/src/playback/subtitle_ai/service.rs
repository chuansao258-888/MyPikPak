//! `SubtitleAiService`: at most one running run and a short queue, the state as
//! a watch value, and the `PlaybackObserver` of the player. It carries SAI-R1,
//! SAI-R2, SAI-R5, SAI-R7, SAI-R9 and SAI-R12, and `retain_account`, which the
//! one clean-up place calls on sign-out and on a change of the account.
