//! SAI-R5: voting across rounds to find the spoken language of a film.

use super::{LanguageCode, StoredRun};
use crate::limits::{SAI_LANGUAGE_MS_PER_VOTE, SAI_LANGUAGE_SURE_SUM};

/// The votes a run begins with. A run that goes on has one vote for its language
/// per finished minute: one song must not throw away the lines of half a film,
/// and a wrong first round can still be outvoted.
pub(super) fn first_votes(stored: &StoredRun) -> Vec<(LanguageCode, f32)> {
    let done_ms: u64 = stored.done_pieces.iter().map(|piece| piece.length_ms).sum();
    let mut votes = Vec::new();
    if let Some(source) = &stored.source {
        let weight = (done_ms as f32 / SAI_LANGUAGE_MS_PER_VOTE).min(SAI_LANGUAGE_SURE_SUM);
        add_votes(&mut votes, &[(source.clone(), weight)]);
    }
    votes
}

/// Adds `more` votes into `total`, keeping one entry per language.
pub fn add_votes(total: &mut Vec<(LanguageCode, f32)>, more: &[(LanguageCode, f32)]) {
    for (lang, weight) in more {
        if !weight.is_finite() || *weight <= 0.0 {
            continue;
        }
        if let Some((_, sum)) = total.iter_mut().find(|(code, _)| code == lang) {
            *sum += *weight;
        } else {
            total.push((lang.clone(), *weight));
        }
    }
}

/// The language with the highest sum of votes.
pub fn leader(votes: &[(LanguageCode, f32)]) -> Option<LanguageCode> {
    votes
        .iter()
        .max_by(|(a_code, a_sum), (b_code, b_sum)| {
            a_sum
                .total_cmp(b_sum)
                .then_with(|| b_code.as_str().cmp(a_code.as_str()))
        })
        .map(|(code, _)| code.clone())
}

/// The leader when it reaches `SAI_LANGUAGE_SURE_SUM` and has at least twice
/// the sum of every other language.
// reuse-ignore: Checks whether language votes meet the sure threshold; SAI_LANGUAGE_SURE_SUM is the threshold constant.
pub fn sure(votes: &[(LanguageCode, f32)]) -> Option<LanguageCode> {
    let top = leader(votes)?;
    let top_sum = votes
        .iter()
        .find(|(code, _)| *code == top)
        .map(|(_, sum)| *sum)?;
    if top_sum < SAI_LANGUAGE_SURE_SUM {
        return None;
    }
    let clearly_ahead = votes
        .iter()
        .filter(|(code, _)| *code != top)
        .all(|(_, sum)| top_sum >= sum * 2.0);
    clearly_ahead.then_some(top)
}
