// The reqwest-backed `OssHttpPort` (upload data plane). `ReqwestHttpPort` is
// the only JSON-plane socket user; this is the only OSS-plane socket user, so
// `OssObjectStorage` stays testable through a scripted `OssHttpPort`
// (`transport::oss`) and nothing here is exercised without a real network.
//
// It differs from the JSON plane in two load-bearing ways: the request body is
// raw part/whole-file bytes (not JSON), and the response must expose the
// headers (the part `ETag`) plus the raw body (initiate/complete XML), neither
// of which `HttpPort` surfaces.

use crate::transport::{
    TransportError,
    oss::{OssHttpFuture, OssHttpPort, OssHttpRequest, OssHttpResponse},
};

pub struct ReqwestOssHttpPort {
    planes: std::sync::Arc<crate::transport::planes::Planes>,
}

impl ReqwestOssHttpPort {
    pub fn new() -> Result<Self, TransportError> {
        // A part or whole-file body can be several MiB, so the total request
        // budget is far wider than the 20 s JSON plane uses; a connect timeout
        // still bounds a dead host without killing a slow-but-progressing send.
        Ok(Self {
            planes: crate::transport::planes::Planes::system(),
        })
    }
    pub fn with_planes(planes: std::sync::Arc<crate::transport::planes::Planes>) -> Self {
        Self { planes }
    }
}

impl OssHttpPort for ReqwestOssHttpPort {
    fn request<'a>(&'a self, request: OssHttpRequest) -> OssHttpFuture<'a> {
        Box::pin(async move {
            let method = reqwest::Method::from_bytes(request.method.as_bytes())
                .map_err(|_| TransportError)?;
            let client = self.planes.client(crate::transport::planes::Plane::Oss);
            let mut builder = client.request(method, &request.url);
            for (name, value) in &request.headers {
                let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| TransportError)?;
                let value = reqwest::header::HeaderValue::from_str(value.expose())
                    .map_err(|_| TransportError)?;
                builder = builder.header(name, value);
            }
            if let Some(body) = request.body {
                builder = builder.body(body);
            }
            let response = builder.send().await.map_err(|_| TransportError)?;
            let status = response.status().as_u16();
            // `ETag`/`Content-MD5` are ASCII; a non-visible header value simply
            // reads as empty and the storage side treats a missing ETag as an
            // unusable answer, never a guess.
            let headers = response
                .headers()
                .iter()
                .map(|(name, value)| {
                    (
                        name.as_str().to_owned(),
                        value.to_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect();
            let body = response.bytes().await.map_err(|_| TransportError)?.to_vec();
            Ok(OssHttpResponse {
                status,
                headers,
                body,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use crate::transport::{ObjectStorage, oss::OssObjectStorage};

    /// The concrete port is object-safe and constructible so the wiring can
    /// bind `Arc<dyn OssHttpPort>`, and the storage it feeds is usable as
    /// `Arc<dyn ObjectStorage>`; no socket is opened (the client is lazy).
    #[test]
    fn wires_into_object_storage_as_dyn() {
        let port: Arc<dyn OssHttpPort> = Arc::new(ReqwestOssHttpPort::new().expect("client"));
        let storage: Arc<dyn ObjectStorage> = Arc::new(OssObjectStorage::new(port));
        assert!(Arc::strong_count(&storage) >= 1);
    }
}
