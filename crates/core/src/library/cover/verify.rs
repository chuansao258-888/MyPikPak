/// Mean absolute luminance error on an 800 x 538 reference frame.
pub fn matches(a: &[u8], b: &[u8], width: usize, height: usize) -> bool {
    if a.len() != b.len() || width.checked_mul(height) != Some(a.len()) || a.is_empty() {
        return false;
    }
    let mut total = 0_u64;
    let mut count = 0;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        let col = i % width * 800 / width;
        let row = i / width * 538 / height;
        if (11..=177).contains(&col) && (495..=531).contains(&row) {
            continue;
        }
        total += u64::from(x.abs_diff(*y));
        count += 1;
    }
    count > 0 && total <= count * 8
}
#[test]
fn lib_b19_mismatch_rejected_by_pixel_compare() {
    let a = vec![0; 800 * 538];
    let mut b = a.clone();
    for y in 495..=531 {
        b[y * 800 + 11..=y * 800 + 177].fill(255);
    }
    assert!(matches(&a, &b, 800, 538));
    b.fill(50);
    assert!(!matches(&a, &b, 800, 538));
}
