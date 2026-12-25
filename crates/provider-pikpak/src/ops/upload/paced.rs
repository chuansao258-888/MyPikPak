//! LUP-B20 to LUP-B24: the requests of one upload as the gate sees them.
//!
//! Every create goes out through [`PacedFile::create`], which takes a pass by
//! value, and every answer is told to the gate before it becomes a
//! `DomainError`.

use std::sync::Arc;

use mypikpak_core::transfers::{UploadAnswer, UploadPace, UploadPass};
use mypikpak_domain::{error::DomainError, transfers::OperationId};

use crate::ops::client::{Client, WriteFailure};
use crate::ops::upload::quota;
use crate::transport::{ApiRequest, ApiResponse, ApiTransport, ObjectError, Sleeper, classify};
use crate::wire::{self, WireError};

pub(crate) struct PacedFile<'a> {
    pace: Arc<UploadPace>,
    file: &'a OperationId,
}

impl<'a> PacedFile<'a> {
    pub(crate) fn new(pace: Arc<UploadPace>, file: &'a OperationId) -> Self {
        Self { pace, file }
    }

    /// The pass for ONE create; it waits for the distance to the last one.
    pub(crate) async fn pass(&self) -> Result<UploadPass, DomainError> {
        self.pace.pass(self.file).await
    }

    /// The gate has closed since this file started: nothing is repeated.
    pub(crate) fn is_cut(&self) -> bool {
        self.pace.check(self.file).is_err()
    }

    /// The one sender of `POST /drive/v1/files` for an upload, of the file and
    /// of its folders alike. One pass, one request.
    pub(crate) async fn create<T: ApiTransport, S: Sleeper>(
        &self,
        client: &Client<T, S>,
        request: ApiRequest,
        _pass: UploadPass,
    ) -> Result<ApiResponse, WriteFailure> {
        let result = client.send_write_detailed(request).await;
        let answer = match &result {
            Ok(_) => UploadAnswer::Answered,
            Err(failure) => {
                classify::upload_answer(failure.error, failure.status, failure.retry_after_ms)
            }
        };
        self.pace.report(self.file, answer);
        if let Some(quotas) = quota::take() {
            self.pace.set_quotas(&quotas);
        }
        result
    }

    /// A read that belongs to an upload step (poll, receipt, task query).
    // reuse-ignore: Client::read_watched plus the reports to the gate; the client knows no upload
    pub(crate) async fn read<T: ApiTransport, S: Sleeper>(
        &self,
        client: &Client<T, S>,
        request: ApiRequest,
    ) -> Result<ApiResponse, (DomainError, Option<WireError>)> {
        let watch = |response: &ApiResponse| {
            let answer = if classify::is_rejection_status(response.status) {
                let wire = wire::error::parse(response.status, &response.body);
                let signal = classify::signal_from_body(response.status, &response.body);
                classify::upload_answer(
                    classify::map_signal(&signal, false, classify::ErrorPolicy::Api),
                    Some(response.status),
                    wire.retry_after_ms,
                )
            } else {
                UploadAnswer::Answered
            };
            self.pace.report(self.file, answer);
            !self.is_cut()
        };
        let result = client.read_watched(request, &watch).await;
        if matches!(result, Err((_, None))) {
            self.pace.report(self.file, UploadAnswer::NoResponse);
        }
        result
    }

    /// A directory page failed that only brings a `DomainError`.
    pub(crate) fn note(&self, error: DomainError) {
        self.pace.report(self.file, UploadAnswer::of(error));
    }

    /// One answer of the object storage; `accepted` is what a success means.
    pub(crate) fn object<R>(&self, result: &Result<R, ObjectError>, accepted: UploadAnswer) {
        let answer = result
            .as_ref()
            .map_or_else(classify::object_answer, |_| accepted);
        self.pace.report(self.file, answer);
    }
}
