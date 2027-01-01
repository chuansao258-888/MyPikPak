//! The right word nearest to a wrong one, for usage errors.

/// Letters to change, add or take away to get from `left` to `right`.
fn distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (at, from) in left.chars().enumerate() {
        let mut before = row[0];
        row[0] = at + 1;
        for (column, to) in right.iter().enumerate() {
            let changed = before + usize::from(from != *to);
            before = row[column + 1];
            row[column + 1] = changed.min(before + 1).min(row[column] + 1);
        }
    }
    row[right.len()]
}

pub(super) fn nearest<'a>(wrong: &str, right: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    right.min_by_key(|candidate| distance(wrong, candidate))
}
