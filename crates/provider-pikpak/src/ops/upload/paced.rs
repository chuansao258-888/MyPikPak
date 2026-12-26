//! LUP-B20 to LUP-B24: the requests of one upload as the gate sees them.
//!
//! Every create goes out through [`PacedFile::create`], which takes a pass by
//! value, and every answer is told to the gate before it becomes a
//! `DomainError`.

use std::sync::Arc;

use mypikpak_core::transfers::{UploadAnswer, UploadPace, UploadPass};
use mypikpak_domain::{error::DomainError, transfers::OperationId};

use crate::ops::client::{Client, ReadWatch, WriteFailure};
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

    pub(crate) fn check_read(&self) -> Result<(), DomainError> {
        self.pace.check_read(self.file)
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
        let _ = quota::take();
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

    /// A read that belongs to an upload step (lists, entry, poll, receipt, task query).
    // reuse-ignore: Client::read_detailed plus the reports to the gate; the client knows no upload
    pub(crate) async fn read<T: ApiTransport, S: Sleeper>(
        &self,
        client: &Client<T, S>,
        request: ApiRequest,
    ) -> Result<ApiResponse, (DomainError, Option<WireError>)> {
        client.read_detailed(request, Some(self)).await
    }

    /// One answer of the object storage; `accepted` is what a success means.
    pub(crate) fn object<R>(&self, result: &Result<R, ObjectError>, accepted: UploadAnswer) {
        let answer = result
            .as_ref()
            .map_or_else(classify::object_answer, |_| accepted);
        self.pace.report(self.file, answer);
    }
}

impl ReadWatch for PacedFile<'_> {
    fn may_send(&self) -> Result<(), DomainError> {
        self.check_read()
    }

    fn saw(&self, response: Option<&ApiResponse>) -> Result<bool, DomainError> {
        self.pace.report_read(self.file, read_answer(response))?;
        Ok(self.may_send().is_ok())
    }
}

pub(crate) struct PacedList<'a> {
    pace: &'a UploadPace,
    generation: u64,
}

impl<'a> PacedList<'a> {
    pub(crate) fn new(pace: &'a UploadPace) -> Self {
        Self {
            pace,
            generation: pace.list_generation(),
        }
    }
}

impl ReadWatch for PacedList<'_> {
    fn may_send(&self) -> Result<(), DomainError> {
        self.pace.check_list(self.generation)
    }

    fn saw(&self, response: Option<&ApiResponse>) -> Result<bool, DomainError> {
        self.pace
            .report_list(self.generation, read_answer(response))
    }
}

fn read_answer(response: Option<&ApiResponse>) -> UploadAnswer {
    match response {
        None => UploadAnswer::NoResponse,
        Some(response) if classify::is_rejection_status(response.status) => {
            let wire = wire::error::parse(response.status, &response.body);
            let signal = classify::signal_from_body(response.status, &response.body);
            classify::upload_answer(
                classify::map_signal(&signal, false, classify::ErrorPolicy::Api),
                Some(response.status),
                wire.retry_after_ms,
            )
        }
        Some(_) => UploadAnswer::Answered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::client::request;
    use crate::transport::TransportFuture;
    use mypikpak_core::transfers::ports::{Clock, TransferFuture};

    struct OkTransport;
    impl ApiTransport for OkTransport {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async {
                Ok(ApiResponse {
                    status: 200,
                    body: serde_json::json!({}),
                })
            })
        }
    }

    struct StillClock;
    impl Clock for StillClock {
        fn now_ms(&self) -> u64 {
            1_000
        }
        fn sleep_until<'a>(&'a self, _deadline_ms: u64) -> TransferFuture<'a, ()> {
            Box::pin(std::future::ready(Ok(())))
        }
    }

    #[tokio::test]
    async fn lup_b28_create_discards_stale_quota_headers_before_sending() {
        let pace = Arc::new(UploadPace::new(Arc::new(StillClock)));
        let op0 = OperationId("op-0".to_owned());
        assert!(pace.admit(&op0));
        pace.report(&op0, UploadAnswer::Stored);
        assert!(!pace.end(&op0, true));

        let op1 = OperationId("op-1".to_owned());
        assert!(pace.admit(&op1));
        quota::remember(&[
            ("ratelimit-limit", "100;w=60"),
            ("ratelimit-remaining", "10"),
        ]);
        let client = Client::new(OkTransport);
        let file = PacedFile::new(pace.clone(), &op1);
        let pass = file.pass().await.expect("pass");
        assert!(
            file.create(
                &client,
                request("POST", "/drive/v1/files", vec![], None),
                pass
            )
            .await
            .is_ok()
        );
        // Stale headers from another request must not slow down the next admit.
        assert!(pace.admit(&OperationId("op-2".to_owned())));
    }
}
