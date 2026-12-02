use super::*;

/// Login-only assemblies carry no transfer filesystem; every operation fails
/// closed. Transfer commands reject on the missing store before reaching it.
pub struct DisabledFs;

macro_rules! disabled {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $out:ty) => {
        fn $name<'a>(&'a self, $($arg: $ty),*) -> TransferFuture<'a, $out> {
            $(let _ = $arg;)*
            Box::pin(async { Err(DomainError::FileFailed) })
        }
    };
}

impl TransferFileSystem for DisabledFs {
    disabled!(create_staging(id: &'a TransferId, owner: &'a str) -> StagingFile);
    disabled!(staging_size(path: &'a PrivatePath) -> Option<u64>);
    disabled!(file_identity(path: &'a PrivatePath) -> Option<FileIdentity>);
    disabled!(open_append(path: &'a PrivatePath, offset: u64) -> Box<dyn StagingWriter>);
    disabled!(
        prepare_commit(
            staging: &'a StagingFile,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            owner: &'a str,
        ) -> PreparedCommit
    );
    disabled!(
        finalize_commit(
            prepared: &'a PreparedCommit,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            candidate: &'a str,
        ) -> CommitOutcome
    );
    disabled!(discard_prepared(prepared: &'a PreparedCommit) -> ());
    disabled!(
        discard_orphan_prepared(
            destination: &'a PrivatePath,
            id: &'a TransferId,
            owner: &'a str,
        ) -> ()
    );
    disabled!(delete_owned_staging(staging: &'a StagingFile) -> DeleteOutcome);
    disabled!(delete_completed(file: &'a FinalFile) -> DeleteOutcome);
    disabled!(create_directory(destination: &'a PrivatePath, relative_dir: &'a str) -> ());
    disabled!(
        inspect_candidate(
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            candidate: &'a str,
        ) -> CandidateState
    );
    disabled!(reveal(file: &'a FinalFile) -> RevealOutcome);
}
