//! APH-R4: the photo of one actor, code by code, from DMM first for censored works, then JavDB.

use super::{
    ActorPhotoRunState,
    job::{PhotoRun, stopped},
    sources::{Source, SourceState},
};
use crate::library::{
    CodeKind, fold_facet_query,
    ports::{LibraryFuture, PhotoActor},
};
use mypikpak_domain::error::DomainError;
use std::collections::HashMap;
use tokio::sync::watch;

/// What the sources say about one photo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Answer<T> {
    Found(T),
    /// Every source was asked and has none.
    Nothing,
    /// A source was skipped, refused or failed: this proves nothing.
    Unknown,
}

/// The actors one source names for one code.
#[derive(Clone, Default)]
struct Named {
    actors: Vec<PhotoActor>,
    answered: bool,
}

impl Named {
    fn photo_of(self, actor: &str) -> Answer<String> {
        match matching_actor(actor, &self.actors) {
            Some(source) => Answer::Found(source.photo.clone()),
            None if self.answered => Answer::Nothing,
            None => Answer::Unknown,
        }
    }
}

fn folded_variants(name: &str) -> Vec<String> {
    let mut out = vec![fold_facet_query(name)];
    if let Some(cut) = name.find(['（', '(']) {
        let prefix = name[..cut].trim();
        if !prefix.is_empty() {
            let folded = fold_facet_query(prefix);
            if !out.contains(&folded) {
                out.push(folded);
            }
        }
    }
    out
}

fn name_matches(actor: &str, source: &str) -> bool {
    let left = folded_variants(actor);
    let right = folded_variants(source);
    left.iter()
        .any(|one| right.iter().any(|other| one == other))
}

fn matching_actor<'a>(actor: &str, actors: &'a [PhotoActor]) -> Option<&'a PhotoActor> {
    actors
        .iter()
        .find(|source| name_matches(actor, &source.name))
}

type Step<T> = Result<T, ActorPhotoRunState>;

/// The requests of one run. Each source is asked once per code, and a picture
/// address that brought no picture is not asked again; `Err` ends the run.
pub(super) struct Lookup<'a> {
    run: &'a PhotoRun,
    cancel: watch::Receiver<bool>,
    pub sources: SourceState,
    javdb_skipped: bool,
    javdb: HashMap<String, Named>,
    dmm: HashMap<String, Named>,
    /// The first answer of an address without a picture: the works of an actor
    /// often name the same one, and it counts once against its host.
    without_picture: HashMap<String, Answer<Vec<u8>>>,
}

impl<'a> Lookup<'a> {
    pub fn new(run: &'a PhotoRun) -> Self {
        Self {
            run,
            cancel: run.cancel.clone(),
            sources: SourceState::default(),
            javdb_skipped: false,
            javdb: HashMap::new(),
            dmm: HashMap::new(),
            without_picture: HashMap::new(),
        }
    }

    /// The first photo of an actor in the order of the codes. A source that
    /// fails for one code does not end the search in the next ones.
    pub async fn actor(
        &mut self,
        actor: &str,
        codes: &[(String, CodeKind)],
    ) -> Step<Answer<Vec<u8>>> {
        let mut answer = Answer::Nothing;
        for (code, kind) in codes {
            match self.code(actor, code, *kind).await? {
                Answer::Found(photo) => return Ok(Answer::Found(photo)),
                Answer::Unknown => answer = Answer::Unknown,
                Answer::Nothing => {}
            }
        }
        Ok(answer)
    }

    // reuse-ignore: asks the sources for one code (APH-R4); WorkPhotos is the answer type of its port
    /// One code: a censored work asks DMM first, then JavDB if needed.
    async fn code(&mut self, actor: &str, code: &str, kind: CodeKind) -> Step<Answer<Vec<u8>>> {
        let dmm = if kind == CodeKind::Censored {
            let photo = self.dmm_actors(code).await?.photo_of(actor);
            let answer = self.picture(Source::DmmPictures, photo).await?;
            if matches!(answer, Answer::Found(_)) {
                return Ok(answer);
            }
            answer
        } else {
            Answer::Nothing
        };
        let photo = self.javdb_actors(code, kind).await?.photo_of(actor);
        let javdb = self.picture(Source::JavDbPictures, photo).await?;
        Ok(match (dmm, javdb) {
            (_, Answer::Found(photo)) => Answer::Found(photo),
            (Answer::Unknown, _) | (_, Answer::Unknown) => Answer::Unknown,
            _ => Answer::Nothing,
        })
    }

    // reuse-ignore: asks JavDB through PhotoSources once per code; WorkPhotos is the answer type of that port
    async fn javdb_actors(&mut self, code: &str, kind: CodeKind) -> Step<Named> {
        if let Some(known) = self.javdb.get(code) {
            return Ok(known.clone());
        }
        if self.javdb_skipped || self.sources.javdb_down() {
            return Ok(Named::default());
        }
        let request = self.run.sources.work_photos(code, Some(kind));
        let named = match self.ask(request).await? {
            Ok(page) if page.javdb_closed => {
                self.sources.javdb_door_closed();
                Named::default()
            }
            Ok(page) if page.javdb_skipped => {
                self.javdb_skipped = true;
                Named::default()
            }
            answer => self.named(Source::JavDbPages, answer.map(|page| page.actors)),
        };
        self.javdb.insert(code.to_owned(), named.clone());
        self.go_on(named)
    }

    async fn dmm_actors(&mut self, code: &str) -> Step<Named> {
        if let Some(known) = self.dmm.get(code) {
            return Ok(known.clone());
        }
        if self.sources.dmm_down() {
            return Ok(Named::default());
        }
        let answer = self.ask(self.run.sources.dmm_photos(code)).await?;
        let named = self.named(Source::Dmm, answer);
        self.dmm.insert(code.to_owned(), named.clone());
        self.go_on(named)
    }

    fn named(&mut self, source: Source, answer: Result<Vec<PhotoActor>, DomainError>) -> Named {
        let actors = match answer {
            Ok(actors) => {
                self.sources.answered(source);
                actors
            }
            // The source has no search for such a code; it was not asked.
            Err(DomainError::InvalidInput) => Vec::new(),
            Err(error) => {
                self.sources.failed(source, error);
                return Named::default();
            }
        };
        Named {
            actors,
            answered: true,
        }
    }

    async fn picture(&mut self, host: Source, photo: Answer<String>) -> Step<Answer<Vec<u8>>> {
        let photo = match photo {
            Answer::Found(photo) => photo,
            Answer::Nothing => return Ok(Answer::Nothing),
            Answer::Unknown => return Ok(Answer::Unknown),
        };
        if let Some(known) = self.without_picture.get(&photo) {
            return Ok(known.clone());
        }
        // The address was named before its host went down.
        if self.sources.picture_host_down(host) {
            return Ok(Answer::Unknown);
        }
        let picture = match self.ask(self.run.sources.fetch(&photo)).await? {
            Ok(bytes) if !bytes.is_empty() => {
                self.sources.answered(host);
                return Ok(Answer::Found(bytes));
            }
            Ok(_) | Err(DomainError::SourceUnreadable) => {
                self.sources.answered(host);
                Answer::Nothing
            }
            Err(error) => {
                self.sources.failed(host, error);
                Answer::Unknown
            }
        };
        self.without_picture.insert(photo, picture.clone());
        self.go_on(picture)
    }

    /// One request; a stop or an account change ends it without its answer.
    async fn ask<T>(&mut self, request: LibraryFuture<'_, T>) -> Step<Result<T, DomainError>> {
        let answer = tokio::select! {
            biased;
            _ = self.cancel.changed() => return Err(ActorPhotoRunState::Stopped),
            answer = request => answer,
        };
        if stopped(self.run) {
            return Err(ActorPhotoRunState::Stopped);
        }
        Ok(answer)
    }

    fn go_on<T>(&self, value: T) -> Step<T> {
        if self.sources.exhausted() {
            return Err(ActorPhotoRunState::Failed);
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aph_r4_names_match_folded_or_parenthesis_prefix_either_side() {
        assert!(name_matches("葵つかさ", "葵つかさ"));
        assert!(name_matches("葵つかさ（葵）", "葵つかさ"));
        assert!(name_matches("葵つかさ", "葵つかさ(葵)"));
        assert!(name_matches(" 葵つかさ ", "葵つかさ"));
        assert!(!name_matches("葵つかさ", "乙白さやか"));
    }
}
