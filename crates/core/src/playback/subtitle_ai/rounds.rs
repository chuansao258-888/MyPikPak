//! SAI-R5: which piece of the film comes next. 60 s from the position, then
//! 3 min, then 10 min each up to the end, then the part before.

use crate::limits::{
    SAI_FIRST_ROUND_MS, SAI_LATER_ROUND_MS, SAI_ROUND_MIN_MS, SAI_SECOND_ROUND_MS,
    SAI_SEEK_MOVES_START_MS,
};

/// A stretch of the film, in the time of the film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start_ms: u64,
    pub length_ms: u64,
}

impl Piece {
    pub fn between(start_ms: u64, end_ms: u64) -> Self {
        Self {
            start_ms,
            length_ms: end_ms.saturating_sub(start_ms),
        }
    }

    pub fn end_ms(&self) -> u64 {
        self.start_ms.saturating_add(self.length_ms)
    }
}

/// Where a run works: its start, and how many rounds it did from there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    start_ms: u64,
    rounds: usize,
}

impl Cursor {
    pub fn at(start_ms: u64) -> Self {
        Self {
            start_ms,
            rounds: 0,
        }
    }

    /// The first round after a start or a seek: the user waits for its lines.
    pub fn is_first_round(&self) -> bool {
        self.rounds <= 1
    }

    /// The next piece, `None` when the film is finished. `position_ms` is the
    /// place of a player that shows this film.
    pub fn next_piece(
        &mut self,
        duration_ms: u64,
        done: &[Piece],
        position_ms: Option<u64>,
    ) -> Option<Piece> {
        if let Some(position) = position_ms
            && self.is_far_from_work(position, done)
        {
            *self = Self::at(position);
        }
        let start = self.start_ms.min(duration_ms);
        let mut sorted = done.to_vec();
        sorted.sort_by_key(|piece| piece.start_ms);
        let (from, to) =
            first_gap(start, duration_ms, &sorted).or_else(|| first_gap(0, start, &sorted))?;
        let length = match self.rounds {
            0 => SAI_FIRST_ROUND_MS,
            1 => SAI_SECOND_ROUND_MS,
            _ => SAI_LATER_ROUND_MS,
        };
        self.rounds += 1;
        Some(Piece::between(from, to.min(from.saturating_add(length))))
    }

    fn is_far_from_work(&self, position: u64, done: &[Piece]) -> bool {
        let far = |from: u64, to: u64| {
            from.saturating_sub(position)
                .max(position.saturating_sub(to))
                > SAI_SEEK_MOVES_START_MS
        };
        far(self.start_ms, self.start_ms)
            && done.iter().all(|piece| far(piece.start_ms, piece.end_ms()))
    }
}

/// The first stretch between `from` and `to` that no done piece covers. `done`
/// is sorted, as `add_done` leaves it.
fn first_gap(from: u64, to: u64, done: &[Piece]) -> Option<(u64, u64)> {
    let mut at = from;
    for piece in done {
        let end = piece.start_ms.min(to);
        if end.saturating_sub(at) >= SAI_ROUND_MIN_MS {
            return Some((at, end));
        }
        at = at.max(piece.end_ms());
    }
    (to.saturating_sub(at) >= SAI_ROUND_MIN_MS).then_some((at, to))
}

/// Adds a finished piece; pieces that touch become one.
pub fn add_done(done: &mut Vec<Piece>, piece: Piece) {
    done.push(piece);
    done.sort_by_key(|piece| piece.start_ms);
    let mut joined: Vec<Piece> = Vec::with_capacity(done.len());
    for piece in done.drain(..) {
        match joined.last_mut() {
            Some(last) if piece.start_ms <= last.end_ms() => {
                *last = Piece::between(last.start_ms, last.end_ms().max(piece.end_ms()));
            }
            _ => joined.push(piece),
        }
    }
    *done = joined;
}

pub fn done_ms(done: &[Piece]) -> u64 {
    done.iter().map(|piece| piece.length_ms).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: u64 = 60_000;

    fn all_pieces(start: u64, duration: u64) -> Vec<Piece> {
        let (mut cursor, mut done, mut pieces) = (Cursor::at(start), Vec::new(), Vec::new());
        while let Some(piece) = cursor.next_piece(duration, &done, None) {
            add_done(&mut done, piece);
            pieces.push(piece);
        }
        assert_eq!(done_ms(&done), duration);
        pieces
    }

    #[test]
    fn sai_r5_rounds_grow_run_to_the_end_and_then_do_the_part_before() {
        let pieces = all_pieces(20 * MINUTE, 40 * MINUTE);
        let minutes: Vec<_> = pieces
            .iter()
            .map(|piece| (piece.start_ms / MINUTE, piece.length_ms / MINUTE))
            .collect();
        assert_eq!(
            minutes,
            [(20, 1), (21, 3), (24, 10), (34, 6), (0, 10), (10, 10)]
        );
    }

    #[test]
    fn sai_r5_a_film_of_five_hours_and_an_empty_one() {
        assert_eq!(all_pieces(0, 300 * MINUTE).len(), 32);
        assert!(all_pieces(0, 0).is_empty());
        assert_eq!(
            Cursor::at(500).next_piece(0, &[], Some(90_000)),
            None,
            "a position beyond an empty film"
        );
    }

    #[test]
    fn sai_r5_only_a_far_seek_outside_the_finished_part_moves_the_start() {
        let duration = 100 * MINUTE;
        let done = [Piece::between(10 * MINUTE, 20 * MINUTE)];
        let start_after = |position| {
            let mut cursor = Cursor {
                start_ms: 10 * MINUTE,
                rounds: 4,
            };
            let piece = cursor.next_piece(duration, &done, Some(position)).unwrap();
            (piece.start_ms, piece.length_ms)
        };
        let goes_on = (20 * MINUTE, 10 * MINUTE);
        assert_eq!(start_after(15 * MINUTE), goes_on, "inside");
        assert_eq!(start_after(21 * MINUTE), goes_on, "60 s behind the end");
        assert_eq!(start_after(9 * MINUTE), goes_on, "60 s before the start");
        assert_eq!(
            start_after(21 * MINUTE + 1),
            (21 * MINUTE + 1, MINUTE),
            "the rounds start short again"
        );
        assert_eq!(
            start_after(50 * MINUTE),
            (50 * MINUTE, MINUTE),
            "far behind"
        );
        assert_eq!(start_after(MINUTE), (MINUTE, MINUTE), "far before");
    }

    #[test]
    fn a_tiny_rest_is_no_round_and_touching_pieces_become_one() {
        let mut done = vec![];
        add_done(&mut done, Piece::between(5_000, 60_000));
        add_done(&mut done, Piece::between(0, 5_000));
        add_done(&mut done, Piece::between(60_500, 90_000));
        assert_eq!(
            done,
            [Piece::between(0, 60_000), Piece::between(60_500, 90_000)]
        );
        assert_eq!(Cursor::at(0).next_piece(90_300, &done, None), None);
    }
}

#[cfg(test)]
mod required_tests {
    use super::*;

    #[test]
    fn sai_r5_the_first_piece_starts_at_the_position() {
        assert_eq!(
            Cursor::at(120_000).next_piece(1_000_000, &[], None),
            Some(Piece::between(120_000, 180_000))
        );
    }

    #[test]
    fn sai_r5_the_part_before_comes_last() {
        let mut cursor = Cursor::at(120_000);
        let mut done = Vec::new();
        let first = cursor.next_piece(240_000, &done, None).unwrap();
        add_done(&mut done, first);
        let second = cursor.next_piece(240_000, &done, None).unwrap();
        add_done(&mut done, second);
        assert_eq!(
            cursor.next_piece(240_000, &done, None),
            Some(Piece::between(0, 120_000))
        );
    }

    #[test]
    fn sai_r5_a_far_seek_moves_the_start() {
        let mut cursor = Cursor::at(0);
        assert_eq!(
            cursor.next_piece(1_000_000, &[Piece::between(0, 60_000)], Some(180_001)),
            Some(Piece::between(180_001, 240_001))
        );
    }

    #[test]
    fn sai_r5_pieces_never_overlap() {
        let mut cursor = Cursor::at(50_000);
        let mut done = vec![
            Piece::between(80_000, 100_000),
            Piece::between(160_000, 180_000),
        ];
        while let Some(piece) = cursor.next_piece(300_000, &done, None) {
            assert!(
                done.iter()
                    .all(|other| piece.end_ms() <= other.start_ms
                        || piece.start_ms >= other.end_ms())
            );
            add_done(&mut done, piece);
        }
    }
}
