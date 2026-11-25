use super::identity::handle_identity;
use super::*;

pub(super) fn prepared_dir(destination: &PrivatePath) -> PathBuf {
    Path::new(&destination.0).join(PREPARED_DIR)
}

pub(super) fn staging_name(id: &TransferId, owner: &str) -> String {
    format!("{}-{owner}.part", id.0)
}

pub(super) struct HandleWriter {
    pub(super) handle: Arc<OwnedHandle>,
}

impl StagingWriter for HandleWriter {
    fn append<'a>(&'a mut self, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
        let handle = Arc::clone(&self.handle);
        Box::pin(async move {
            let bytes = bytes.to_vec();
            fs_io(move || {
                let mut written_total = 0usize;
                while written_total < bytes.len() {
                    let mut written = 0u32;
                    let chunk = &bytes[written_total..];
                    let ok = unsafe {
                        WriteFile(
                            handle.as_raw_handle(),
                            chunk.as_ptr(),
                            chunk.len().min(u32::MAX as usize) as u32,
                            &mut written,
                            std::ptr::null_mut(),
                        )
                    };
                    if ok == 0 || written == 0 {
                        return Err(DomainError::FileFailed);
                    }
                    written_total += written as usize;
                }
                Ok(())
            })
            .await
        })
    }

    fn sync_data<'a>(&'a mut self) -> TransferFuture<'a, Option<FileIdentity>> {
        let handle = Arc::clone(&self.handle);
        fs_io(move || {
            if unsafe { FlushFileBuffers(handle.as_raw_handle()) } == 0 {
                return Err(DomainError::FileFailed);
            }
            Ok(handle_identity(handle.as_raw_handle()))
        })
    }

    fn close(self: Box<Self>) -> TransferFuture<'static, ()> {
        Box::pin(async move {
            drop(self);
            Ok(())
        })
    }
}

pub(super) struct HandleSegmentedWriter {
    pub(super) file: Arc<File>,
}

impl SegmentedWriter for HandleSegmentedWriter {
    fn write_at<'a>(&'a self, offset: u64, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
        use std::os::windows::fs::FileExt;
        let file = Arc::clone(&self.file);
        let bytes = bytes.to_vec();
        Box::pin(async move {
            fs_io(move || {
                let mut written = 0usize;
                while written < bytes.len() {
                    let count = file
                        .seek_write(&bytes[written..], offset + written as u64)
                        .map_err(|_| DomainError::FileFailed)?;
                    if count == 0 {
                        return Err(DomainError::FileFailed);
                    }
                    written += count;
                }
                Ok(())
            })
            .await
        })
    }

    fn sync_data<'a>(&'a self) -> TransferFuture<'a, Option<FileIdentity>> {
        let file = Arc::clone(&self.file);
        fs_io(move || {
            file.sync_data().map_err(|_| DomainError::FileFailed)?;
            Ok(handle_identity(file.as_raw_handle()))
        })
    }

    fn close(self: Arc<Self>) -> TransferFuture<'static, ()> {
        Box::pin(async move {
            drop(self);
            Ok(())
        })
    }
}
