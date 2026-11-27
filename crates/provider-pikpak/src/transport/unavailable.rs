use crate::transport::{ObjectCredentials, ObjectError, ObjectFuture, ObjectPart, ObjectStorage};

/// Placeholder object-storage port while `PK-UP` rows are `NOT_RUN`: every
/// call answers `NoResponse` without touching the network, so upload sessions
/// stay outcome-unknown-safe and the assembly gate keeps the capability off.
#[derive(Debug, Default)]
pub struct UnavailableObjectStorage;

impl ObjectStorage for UnavailableObjectStorage {
    fn put<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _body: bytes::Bytes,
    ) -> ObjectFuture<'a, ()> {
        Box::pin(async { Err(ObjectError::NoResponse) })
    }
    fn initiate<'a>(&'a self, _credentials: &'a ObjectCredentials) -> ObjectFuture<'a, String> {
        Box::pin(async { Err(ObjectError::NoResponse) })
    }
    fn put_part<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
        _part_number: u32,
        _body: bytes::Bytes,
    ) -> ObjectFuture<'a, String> {
        Box::pin(async { Err(ObjectError::NoResponse) })
    }
    fn complete<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
        _parts: Vec<ObjectPart>,
    ) -> ObjectFuture<'a, ()> {
        Box::pin(async { Err(ObjectError::NoResponse) })
    }
    fn abort<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
    ) -> ObjectFuture<'a, ()> {
        Box::pin(async { Err(ObjectError::NoResponse) })
    }
}
