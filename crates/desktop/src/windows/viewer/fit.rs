//! M8-R38 window-fit maths, split out of `viewer/service.rs` (file-length rule).

use crate::windows::viewer::MIN_VIEWER_DIM;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowFitInput {
    pub current_physical_width: u32,
    pub current_physical_height: u32,
    pub scale_factor: f64,
    pub work_area_physical_width: u32,
    pub work_area_physical_height: u32,
    pub media_width: u32,
    pub media_height: u32,
}

/// Computes the target logical window size preserving the current logical long
/// edge, matching media aspect ratio, clamped to the monitor work area and
/// minimum 480x480 (M8-R38).
pub fn compute_fit_logical_size(input: WindowFitInput) -> Option<(f64, f64)> {
    if !input.scale_factor.is_finite()
        || input.scale_factor <= 0.0
        || input.current_physical_width == 0
        || input.current_physical_height == 0
        || input.work_area_physical_width == 0
        || input.work_area_physical_height == 0
        || input.media_width == 0
        || input.media_height == 0
    {
        return None;
    }
    let cur_w = f64::from(input.current_physical_width) / input.scale_factor;
    let cur_h = f64::from(input.current_physical_height) / input.scale_factor;
    let max_w =
        (f64::from(input.work_area_physical_width) / input.scale_factor).max(MIN_VIEWER_DIM);
    let max_h =
        (f64::from(input.work_area_physical_height) / input.scale_factor).max(MIN_VIEWER_DIM);
    let long = cur_w.max(cur_h).max(MIN_VIEWER_DIM);
    let mw = f64::from(input.media_width);
    let mh = f64::from(input.media_height);

    let (mut target_w, mut target_h) = if mw >= mh {
        let w = long.min(max_w);
        let h = (w * (mh / mw)).round();
        if h > max_h {
            let clamped_h = max_h;
            ((clamped_h * (mw / mh)).round().min(max_w), clamped_h)
        } else {
            (w, h)
        }
    } else {
        let h = long.min(max_h);
        let w = (h * (mw / mh)).round();
        if w > max_w {
            let clamped_w = max_w;
            (clamped_w, (clamped_w * (mh / mw)).round().min(max_h))
        } else {
            (w, h)
        }
    };

    target_w = target_w.round().max(MIN_VIEWER_DIM).min(max_w);
    target_h = target_h.round().max(MIN_VIEWER_DIM).min(max_h);
    Some((target_w, target_h))
}
