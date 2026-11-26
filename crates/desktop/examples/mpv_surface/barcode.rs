//! Decodes the 14 per-frame barcode squares (M8-R47) from `screenshot-raw`
//! pixel data.
//!
//! Geometry verified against the shipped samples with ffmpeg frame extracts:
//! one row of 14 axis-aligned squares at the top-left, 64 px on 1080p and
//! vertical 1080x1920, 128 px on 3840x2160; leftmost square is the least
//! significant bit; white encodes 1, black encodes 0.

use crate::events::ScreenshotFrame;
use crate::ffi::{MPV_FORMAT_BYTE_ARRAY, MPV_FORMAT_NODE_ARRAY, MPV_FORMAT_NODE_MAP, MpvNode};

/// Extracts the pixel buffer from a `screenshot-raw video` reply node.
/// Two observed shapes: the classic `planes` BYTE_ARRAY of `void*[4]` and
/// this mpv build's `data` BYTE_ARRAY holding the pixels directly.
pub fn parse_screenshot(node: &MpvNode) -> Result<ScreenshotFrame, String> {
    if node.format != MPV_FORMAT_NODE_MAP {
        return Err("screenshot reply was not a map".into());
    }
    // SAFETY: format map => valid non-null list pointer per client.h.
    let list = unsafe { &*node.u.list };
    let mut format = String::new();
    let mut width = 0i64;
    let mut height = 0i64;
    let mut stride = 0i64;
    let mut plane_ptrs: Vec<usize> = Vec::new();
    let mut pixel_ba: Option<(usize, usize, bool)> = None;
    for i in 0..list.num.max(0) as usize {
        // SAFETY: mpv-owned consistent key/value arrays.
        let key = unsafe { crate::ffi::cstr_to_string(*list.keys.add(i)) };
        // SAFETY: i < num keeps values in bounds.
        let value = unsafe { &*list.values.add(i) };
        match key.as_str() {
            "format" => {
                // SAFETY: string format pairs with u.string (client.h).
                format = crate::ffi::cstr_to_string(unsafe { value.u.string })
            }
            // SAFETY: int64 format pairs with u.int64.
            "w" => width = unsafe { value.u.int64 },
            "h" => height = unsafe { value.u.int64 },
            "stride" => stride = unsafe { value.u.int64 },
            "planes" | "data" if value.format == MPV_FORMAT_BYTE_ARRAY => {
                // SAFETY: byte-array pairing per client.h.
                let ba = unsafe { &*value.u.byte_array };
                pixel_ba = Some((ba.data as usize, ba.size, key == "data"));
            }
            "planes" | "data" if value.format == MPV_FORMAT_NODE_ARRAY => {
                // Fallback: array-of-int64 plane pointers.
                // SAFETY: list pairing per client.h.
                let pl = unsafe { &*value.u.list };
                for j in 0..pl.num.max(0) as usize {
                    // SAFETY: int64 entries.
                    plane_ptrs.push(unsafe { (*pl.values.add(j)).u.int64 } as usize);
                }
            }
            _ => {}
        }
    }
    if stride <= 0 || height <= 0 || width <= 0 {
        return Err(format!(
            "screenshot map incomplete: format={format} w={width} h={height} stride={stride}"
        ));
    }
    let len = (stride as usize).saturating_mul(height as usize);
    let mut pixels = vec![0u8; len];
    if let Some((ptr, size, is_data)) = pixel_ba {
        if is_data {
            // The `data` key is always the pixel buffer; never pointers.
            // (Reinterpreting pixel bytes as void* would be an AV — this
            // exact misread once crashed the probe on an nv12-sized reply.)
            if size < len {
                return Err(format!(
                    "screenshot data too small: size={size} expected>={len} format={format}"
                ));
            }
            unsafe {
                // SAFETY: mpv guarantees `size` readable bytes in the reply
                // node's byte array until the node is freed (after this copy).
                std::ptr::copy_nonoverlapping(ptr as *const u8, pixels.as_mut_ptr(), len);
            }
        } else if size >= std::mem::size_of::<usize>() {
            // Pointer array (`planes`): at most 4 native pointers.
            let count = (size / std::mem::size_of::<usize>()).clamp(1, 4);
            // SAFETY: `count` pointers live in the byte array.
            let ptrs = unsafe { std::slice::from_raw_parts(ptr as *const usize, count) };
            plane_ptrs.extend(ptrs);
            copy_plane0(&mut pixels, &plane_ptrs, len)?;
        } else {
            return Err(format!(
                "screenshot planes byte array too small: size={size}"
            ));
        }
    } else {
        copy_plane0(&mut pixels, &plane_ptrs, len)?;
    }
    Ok(ScreenshotFrame {
        format,
        width,
        height,
        stride,
        pixels,
    })
}

fn copy_plane0(pixels: &mut [u8], plane_ptrs: &[usize], len: usize) -> Result<(), String> {
    let plane0 = plane_ptrs.first().copied().unwrap_or(0);
    if plane0 == 0 {
        return Err("screenshot has no readable plane 0 pointer".into());
    }
    unsafe {
        // SAFETY: mpv guarantees stride*height readable bytes for plane 0
        // until the reply node is freed, which happens after this copy.
        std::ptr::copy_nonoverlapping(plane0 as *const u8, pixels.as_mut_ptr(), len);
    }
    Ok(())
}

pub const BITS: usize = 14;
pub const SQUARE_1080: usize = 64;
pub const SQUARE_4K: usize = 128;

/// Square side for a video width (1080p class -> 64, 4K class -> 128).
pub fn square_size(video_width: i64) -> usize {
    if video_width >= 3000 {
        SQUARE_4K
    } else {
        SQUARE_1080
    }
}

/// Luminance mean of a 5x5 patch at the center of cell `index`.
pub fn cell_luma(frame: &ScreenshotFrame, index: usize, square: usize) -> Option<u32> {
    if frame.format != "bgr0" || square == 0 || index >= BITS {
        return None;
    }
    let stride = frame.stride as usize;
    let half = square / 2;
    let cx = (index * square + half) as i64;
    let cy = half as i64;
    if cx >= frame.width || cy >= frame.height {
        return None;
    }
    let mut sum = 0u64;
    let mut count = 0u64;
    for dy in -2..=2i64 {
        for dx in -2..=2i64 {
            let x = (cx + dx) as usize;
            let y = (cy + dy).max(0) as usize;
            let off = y * stride + x * 4;
            if off + 2 >= frame.pixels.len() {
                continue;
            }
            // SAFETY: bounds were checked immediately above.
            let (b, g, r) = unsafe {
                (
                    *frame.pixels.get_unchecked(off),
                    *frame.pixels.get_unchecked(off + 1),
                    *frame.pixels.get_unchecked(off + 2),
                )
            };
            sum += (r as u64 + g as u64 + b as u64) / 3;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    Some((sum / count) as u32)
}

pub fn cell_lumas(frame: &ScreenshotFrame, square: usize) -> Option<[u32; BITS]> {
    let mut out = [0u32; BITS];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = cell_luma(frame, i, square)?;
    }
    Some(out)
}

/// Absolute decision threshold for a compressed 0/255 square.
pub const LUMA_THRESHOLD: u32 = 128;
/// Uncertainty band around the threshold: a reading where every cell sits
/// inside it is unresolvable noise (M8-R53: reject instead of guessing).
pub const UNCERTAINTY_MARGIN: u32 = 48;

/// Thresholds 14 cell luminances into the encoded frame number. LSB is the
/// leftmost square (M8-R47). Returns None when no cell leaves the
/// uncertainty band (uniform noise / blank screenshot).
pub fn decode_lumas(lumas: &[u32; BITS]) -> Option<u32> {
    let in_band = |v: u32| {
        v >= LUMA_THRESHOLD.saturating_sub(UNCERTAINTY_MARGIN)
            && v < LUMA_THRESHOLD + UNCERTAINTY_MARGIN
    };
    if lumas.iter().all(|v| in_band(*v)) {
        return None;
    }
    let mut value = 0u32;
    for (bit, luma) in lumas.iter().enumerate() {
        if *luma >= LUMA_THRESHOLD {
            value |= 1 << bit;
        }
    }
    Some(value)
}

pub fn decode_screenshot(frame: &ScreenshotFrame, square: usize) -> Option<u32> {
    decode_lumas(&cell_lumas(frame, square)?)
}

/// Copies an mpv-owned node tree into owned serde_json values (CLEAN-05:
/// native pointers never escape this function).
pub fn node_to_json(node: &MpvNode) -> serde_json::Value {
    use crate::ffi::{MPV_FORMAT_FLAG, MPV_FORMAT_STRING};
    match node.format {
        crate::ffi::MPV_FORMAT_NONE => serde_json::Value::Null,
        MPV_FORMAT_STRING => serde_json::json!(crate::ffi::cstr_to_string(unsafe {
            // SAFETY: caller guarantees format/union pairing (client.h).
            node.u.string
        })),
        MPV_FORMAT_FLAG => serde_json::json!(
            unsafe {
                // SAFETY: caller guarantees format/union pairing.
                node.u.flag
            } != 0
        ),
        crate::ffi::MPV_FORMAT_INT64 => serde_json::json!(unsafe {
            // SAFETY: caller guarantees format/union pairing.
            node.u.int64
        }),
        crate::ffi::MPV_FORMAT_DOUBLE => serde_json::json!(unsafe {
            // SAFETY: caller guarantees format/union pairing.
            node.u.double_
        }),
        MPV_FORMAT_NODE_ARRAY | MPV_FORMAT_NODE_MAP => {
            // SAFETY: caller guarantees format/union pairing.
            let list = unsafe { node.u.list };
            if list.is_null() {
                return serde_json::Value::Null;
            }
            // SAFETY: num/keys/values are consistent for a map or array.
            let list = unsafe { &*list };
            let num = list.num.max(0) as usize;
            let is_array = node.format == MPV_FORMAT_NODE_ARRAY;
            let mut out = Vec::with_capacity(num);
            let mut map = serde_json::Map::new();
            for i in 0..num {
                // SAFETY: i < num keeps values in bounds.
                let child = unsafe { &*list.values.add(i) };
                if is_array {
                    out.push(node_to_json(child));
                } else {
                    // SAFETY: i < num keeps keys in bounds; keys are non-null.
                    let key = unsafe { crate::ffi::cstr_to_string(*list.keys.add(i)) };
                    map.insert(key, node_to_json(child));
                }
            }
            if is_array {
                serde_json::Value::Array(out)
            } else {
                serde_json::Value::Object(map)
            }
        }
        MPV_FORMAT_BYTE_ARRAY => {
            // SAFETY: caller guarantees format/union pairing.
            let ba = unsafe { &*node.u.byte_array };
            // Byte arrays are opaque here; report their size only.
            serde_json::json!({"byteArraySize": ba.size})
        }
        other => serde_json::json!({"unknownFormat": other}),
    }
}

/// Reads the value payload of an observed-property event.
pub fn node_value_from_property(p: &crate::ffi::MpvEventProperty) -> serde_json::Value {
    use crate::ffi::{MPV_FORMAT_FLAG, MPV_FORMAT_STRING};
    if p.data.is_null() {
        return serde_json::Value::Null;
    }
    match p.format {
        MPV_FORMAT_FLAG => serde_json::json!(
            unsafe {
                // SAFETY: format flag => int storage in result.
                *(p.data as *const std::os::raw::c_int)
            } != 0
        ),
        crate::ffi::MPV_FORMAT_INT64 => serde_json::json!(unsafe {
            // SAFETY: format int64 => i64 storage in result.
            *(p.data as *const i64)
        }),
        crate::ffi::MPV_FORMAT_DOUBLE => serde_json::json!(unsafe {
            // SAFETY: format double => f64 storage in result.
            *(p.data as *const f64)
        }),
        MPV_FORMAT_STRING => serde_json::json!(crate::ffi::cstr_to_string(unsafe {
            // SAFETY: format string => char* storage in result.
            *(p.data as *const *const std::os::raw::c_char)
        })),
        crate::ffi::MPV_FORMAT_NODE => {
            // SAFETY: format node => MpvNode storage in result.
            let node = unsafe { &*(p.data as *const MpvNode) };
            node_to_json(node)
        }
        _ => serde_json::Value::Null,
    }
}

pub fn json_as_number(value: &serde_json::Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
}
