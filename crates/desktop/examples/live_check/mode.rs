pub(super) enum LiveMode {
    Legacy,
    Upload,
    Archive(Vec<u8>),
    Purge,
    Tar,
    Copy,
    P03,
    P03Diag,
    P04,
}
