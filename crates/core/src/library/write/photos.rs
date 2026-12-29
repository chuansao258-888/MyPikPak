//! LC-98 R2: best-effort photos for performers still missing every local source.

use super::{Runner, known_actor_photo};
use crate::{
    library::fold_facet_query,
    limits::{SCRAPE_ACTOR_PHOTO_BUDGET_MS, SCRAPE_ACTOR_PHOTO_NAMES_PER_WORK},
};
use mypikpak_domain::{error::DomainError, library::NfoMetadata};
use std::{collections::HashSet, time::Duration};

impl Runner<'_> {
    // reuse-ignore: LC-98 R2 fills the metadata of a write; Lookup::dmm_actor is the photo run and keeps its answers
    pub(super) async fn add_missing_actor_photos(
        &self,
        metadata: &mut NfoMetadata,
    ) -> Result<(), DomainError> {
        let Some(jobs) = self.service.photo_jobs.get() else {
            return Ok(());
        };
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for name in &metadata.actors {
            if names.len() >= SCRAPE_ACTOR_PHOTO_NAMES_PER_WORK {
                break;
            }
            let folded = fold_facet_query(name);
            if folded.is_empty() || !seen.insert(folded.clone()) {
                continue;
            }
            if metadata.actor_thumbs.contains_key(name)
                || self
                    .service
                    .store
                    .find_actor_avatar(&self.account, name)?
                    .is_some()
                || self.service.store.has_actor_photo(&self.account, &folded)?
            {
                continue;
            }
            names.push(name.clone());
        }
        if names.is_empty() {
            return Ok(());
        }

        let sources = jobs.source_slot();
        let mut found = Vec::new();
        let outcome =
            tokio::time::timeout(Duration::from_millis(SCRAPE_ACTOR_PHOTO_BUDGET_MS), async {
                for name in names {
                    self.fence()?;
                    let answer = sources.dmm_photo_of(&name).await;
                    self.fence()?;
                    if let Ok(Some(photo)) = answer
                        && known_actor_photo(&photo.photo)
                    {
                        found.push((name, photo.photo));
                    }
                }
                Ok(())
            })
            .await;
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(error),
            Err(_) => self.fence()?,
        }
        for (name, photo) in found {
            metadata.actor_thumbs.entry(name).or_insert(photo);
        }
        Ok(())
    }
}
