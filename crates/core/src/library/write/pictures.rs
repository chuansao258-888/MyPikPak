//! LIB-B09: which pictures of a write are asked for, and what a picture that
//! does not arrive means for the step.

use super::Runner;
use crate::cloud::links::url_host;
use mypikpak_domain::error::DomainError;

/// The picture requests of one pass over the files of an operation.
pub(super) struct PicturePass<'a> {
    /// Pictures that failed once, kept with the operation: when one fails
    /// again, the write goes on without it.
    failed_once: &'a mut Vec<String>,
    /// Hosts that refused or did not answer in this pass.
    down: Vec<(String, DomainError)>,
    failure: Option<DomainError>,
}

impl<'a> PicturePass<'a> {
    pub fn new(failed_once: &'a mut Vec<String>) -> Self {
        Self {
            failed_once,
            down: Vec::new(),
            failure: None,
        }
    }

    /// The first failure fails the step, but only here, after every picture had
    /// its turn, so that one retry settles them all.
    pub fn finish(self) -> Result<(), DomainError> {
        self.failure.map_or(Ok(()), Err)
    }

    fn down_with(&self, url: &str) -> Option<DomainError> {
        let host = url_host(url)?;
        let (_, error) = self.down.iter().find(|(down, _)| down == host)?;
        Some(*error)
    }

    fn host_failed(&mut self, url: &str, error: DomainError) {
        // An address that is not accepted was never asked for.
        if error != DomainError::InvalidInput
            && let Some(host) = url_host(url)
        {
            self.down.push((host.to_owned(), error));
        }
    }

    fn picture_failed(&mut self, url: &str, error: DomainError) {
        if !self.failed_once.iter().any(|known| known == url) {
            self.failed_once.push(url.to_owned());
            self.failure.get_or_insert(error);
        }
    }
}

impl Runner<'_> {
    /// `None`: the write goes on without this picture, or the pass fails at its
    /// end. A host that failed is not asked for its other pictures in the same
    /// pass; they count as failed like the one that was asked for.
    pub(super) async fn picture(
        &self,
        pass: &mut PicturePass<'_>,
        url: &str,
    ) -> Result<Option<Vec<u8>>, DomainError> {
        self.fence()?;
        if let Some(error) = pass.down_with(url) {
            pass.picture_failed(url, error);
            return Ok(None);
        }
        let queue = &self.ports.queue;
        match queue.sources.covers.image(queue.http.as_ref(), url).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(DomainError::SourceUnreadable) => Ok(None),
            Err(error) => {
                pass.host_failed(url, error);
                pass.picture_failed(url, error);
                Ok(None)
            }
        }
    }
}
