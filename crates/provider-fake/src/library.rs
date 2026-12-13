use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, library::*};

#[derive(Clone, Copy)]
pub enum FakeScrapeSource {
    Matched,
    Ambiguous,
    NotFound,
    Failed,
    NoCover,
}
impl ScrapeSource for FakeScrapeSource {
    fn lookup<'a>(
        &'a self,
        _: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            let candidate = |id: &str| ScrapeCandidate {
                candidate_id: id.into(),
                source: ScrapeSourceKind::Dmm,
                metadata: NfoMetadata {
                    code: code.into(),
                    title: format!("Demo {id}"),
                    actors: vec!["Demo Actor".into()],
                    tags: vec!["Demo Tag".into()],
                    fanart: if matches!(self, Self::NoCover) {
                        String::new()
                    } else {
                        "https://awsimgsrc.dmm.co.jp/demo/demoPL.jpg".into()
                    },
                    ..Default::default()
                },
                cover: if matches!(self, Self::NoCover) {
                    CoverSource::NoOfficialCover
                } else {
                    CoverSource::DmmOfficialHd
                },
                diff: Default::default(),
            };
            match self {
                Self::Matched | Self::NoCover => Ok(vec![candidate("one")]),
                Self::Ambiguous => Ok(vec![candidate("one"), candidate("two")]),
                Self::NotFound => Ok(vec![]),
                Self::Failed => Err(DomainError::NetworkFailed),
            }
        })
    }
}
