//! Guard rectangle/intersection tables (M8-R52, no window created).

use crate::surface::{self, Rect};
#[test]
fn visible_window_guard_detects_intersection_table() {
    let monitor = Rect::new(0, 0, 1920, 1080);
    // Interiors intersect.
    assert!(surface::rect_intersects(
        &Rect::new(100, 100, 640, 480),
        &monitor
    ));
    // Touching edges are not intersections.
    assert!(!surface::rect_intersects(
        &Rect::new(1920, 0, 640, 480),
        &monitor
    ));
    assert!(!surface::rect_intersects(
        &Rect::new(-640, 0, 640, 480),
        &monitor
    ));
    // Fully off-screen.
    assert!(!surface::rect_intersects(
        &Rect::new(-32000, -32000, 1920, 1080),
        &monitor
    ));

    // Guard decision table over window lists.
    let cases: Vec<(Vec<(Rect, bool)>, usize)> = vec![
        (vec![(Rect::new(100, 0, 10, 10), true)], 1),
        (vec![(Rect::new(100, 0, 10, 10), false)], 0),
        (vec![(Rect::new(-9000, 0, 10, 10), true)], 0),
        (
            vec![
                (Rect::new(-9000, 0, 1920, 1080), true),
                (Rect::new(0, 0, 40, 40), true),
            ],
            1,
        ),
    ];
    for (windows, expected) in cases {
        assert_eq!(
            surface::guard_violations(&windows, &[monitor]).len(),
            expected,
            "windows {windows:?}"
        );
    }

    // The placement rule guarantees a violation-free initial window.
    let monitors = [Rect::new(0, 0, 1920, 1080), Rect::new(1920, 0, 1280, 1024)];
    let (x, y) = surface::offscreen_origin(&monitors, 1920, 1080);
    let placed = vec![(Rect::new(x, y, 1920, 1080), true)];
    assert!(surface::guard_violations(&placed, &monitors).is_empty());
}
